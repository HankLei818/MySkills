//! Every lab reader, including optional dashboards, checks the same SQLite
//! files and schema. Opening a list never creates a database or migrates it.
use super::*;
use crate::store::check_database;
use rusqlite::OpenFlags;
use std::time::Duration;

const NAME: &str = "lab.sqlite3";
const CREATE: &str =
    "CREATE TABLE lab(uid TEXT PRIMARY KEY, skill TEXT, kind TEXT, value TEXT, trials TEXT)";
const WAIT: Duration = Duration::from_secs(5);

fn connect(path: &Path, access: OpenFlags, wait: Duration) -> Result<Connection> {
    // macOS temp paths can start with /var, itself a link to /private/var.
    // Resolve directory aliases only. Never resolve the database filename.
    let parent = path.parent().context("缺少实验目录")?;
    ensure!(!crate::catalog::linked(parent)?, "实验目录不能是链接");
    let target = parent
        .canonicalize()?
        .join(path.file_name().context("文件名无效")?);
    let db = Connection::open_with_flags(target, access | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    db.busy_timeout(wait)?;
    db.execute_batch("PRAGMA trusted_schema=OFF")?;
    Ok(db)
}

pub(crate) fn validate(db: &Connection) -> Result<()> {
    let unsupported: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type IN ('trigger','view')
         OR upper(sql) LIKE 'CREATE VIRTUAL TABLE%')",
        [],
        |r| r.get(0),
    )?;
    ensure!(
        !unsupported,
        "实验库中存在非预期的触发器、视图或虚拟表，已停止操作"
    );
    // The list and dashboard order by insertion. WITHOUT ROWID tables can't
    // serve either view, even when every named column looks compatible.
    db.prepare("SELECT rowid FROM lab LIMIT 0")
        .context("无法识别实验库中的 lab 表，已保留原文件")?;
    let mut columns = db.prepare(
        "SELECT lower(name),upper(type),pk,hidden FROM pragma_table_xinfo(?) ORDER BY cid",
    )?;
    for (table, names) in [
        ("lab", &["uid", "skill", "kind", "value", "trials"][..]),
        ("lab_inputs", &["uid", "inputs"]),
        ("lab_batch", &["uid", "idx", "status", "record"]),
    ] {
        let mut rows = columns.query([table])?;
        let mut count = 0;
        while let Some(row) = rows.next()? {
            let field: String = row.get(0)?;
            let (kind, pk) = match field.as_str() {
                "uid" => ("TEXT", 1),
                "idx" => ("INTEGER", 2),
                _ => ("TEXT", 0),
            };
            ensure!(
                names.get(count) == Some(&field.as_str())
                    && row.get::<_, String>(1)? == kind
                    && row.get::<_, i64>(2)? == pk
                    && row.get::<_, i64>(3)? == 0,
                "无法识别实验库中的 {table} 表，已保留原文件"
            );
            count += 1;
        }
        ensure!(
            count == names.len() || (table != "lab" && count == 0),
            "无法识别实验库中的 {table} 表，已保留原文件"
        );
    }
    Ok(())
}

pub(super) fn existing(
    data: &Path,
    access: OpenFlags,
    wait: Duration,
) -> Result<Option<Connection>> {
    let path = check_database(data, NAME)?;
    if !path.try_exists()? {
        for suffix in ["-wal", "-journal", "-shm"] {
            ensure!(
                !data.join(format!("{NAME}{suffix}")).try_exists()?,
                "实验库主文件缺失，仍有恢复日志，请先核对备份"
            );
        }
        return Ok(None);
    }
    let db = connect(&path, access, wait)?;
    validate(&db)?;
    Ok(Some(db))
}

pub fn read(data: &Path, wait: Duration) -> Result<Option<Connection>> {
    existing(data, OpenFlags::SQLITE_OPEN_READ_ONLY, wait)
}

pub(super) fn write(data: &Path, create: bool) -> Result<Connection> {
    let access = OpenFlags::SQLITE_OPEN_READ_WRITE;
    if let Some(db) = existing(data, access, WAIT)? {
        return Ok(db);
    }
    ensure!(create, "未找到本机实验库，请先保存用例");
    fs::create_dir_all(data)?;
    // Publish a complete schema without replacing a file that appeared after
    // the check. An interrupted initialization can only leave a private temp file.
    let temp = tempfile::NamedTempFile::new_in(data)?;
    connect(temp.path(), access, WAIT)?.execute_batch(CREATE)?;
    temp.persist_noclobber(data.join(NAME))
        .context("无法创建实验库，请刷新后重试")?;
    existing(data, access, WAIT)?.context("实验库位置已变化")
}

pub(super) fn upgrade(tx: &Connection) -> Result<()> {
    // Only upgrade a recognized lab, in the same transaction as the edit.
    validate(tx)?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS lab_inputs(uid TEXT PRIMARY KEY, inputs TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS lab_batch(uid TEXT NOT NULL,idx INTEGER NOT NULL,status TEXT NOT NULL,
          record TEXT NOT NULL,PRIMARY KEY(uid,idx))")?;
    Ok(())
}

pub(super) fn has_inputs(db: &Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE lower(name)='lab_inputs')",
        [],
        |r| r.get(0),
    )?)
}

fn populated(v: &V) -> bool {
    v.as_str().is_some_and(|s| !s.trim().is_empty())
}

pub fn record(raw: &str, uid: &str, kind: &str) -> Result<V> {
    let v: V = serde_json::from_str(raw).context("实验记录不是有效的 JSON，请核对备份")?;
    ensure!(
        v.is_object() && !uid.is_empty() && v["uid"] == uid,
        "实验记录结构或编号异常，请核对备份"
    );
    let valid = match kind {
        "case" => {
            v["frozen"].is_boolean()
                && v["rev"].as_i64().is_some_and(|n| n > 0)
                && ["name", "task", "rule"].iter().all(|k| populated(&v[*k]))
        }
        "plan" => {
            let agents = list(&v["agents"]);
            let cases = list(&v["cases"]);
            let mut ids = HashSet::new();
            (1..=2).contains(&agents.len())
                && agents.iter().all(populated)
                && (1..=40).contains(&cases.len())
                && cases.iter().all(|c| {
                    ids.insert(&c["uid"])
                        && ["uid", "task", "rule"].iter().all(|k| populated(&c[*k]))
                })
                && (1..=5).contains(&v["repeat"].as_i64().unwrap_or_default())
                && (1..=3600).contains(&v["timeout"].as_i64().unwrap_or_default())
                && ["skill", "version", "model", "environment", "name"]
                    .iter()
                    .all(|k| populated(&v[*k]))
                && (v["comparison"].is_null()
                    || matches!(v["comparison"].as_str(), Some(SWITCH | VERSION | PROMPT)))
        }
        _ => false,
    };
    ensure!(valid, "实验记录不完整，已保留原记录，请核对备份");
    if kind == "plan" {
        let cases = list(&v["cases"]);
        if cases.iter().any(|c| c.get("role").is_some()) {
            ensure!(
                comparison(&v) == VERSION,
                "仅版本对照可以指定修复题和保护题"
            );
            cases::validate(cases)?;
        }
    }
    Ok(v)
}

pub fn trials(raw: &str, plan: &V) -> Result<Vec<V>> {
    let rows: Vec<V> = serde_json::from_str(raw).context("实验结果结构损坏，请核对备份")?;
    let expected = slots(plan);
    ensure!(
        !rows.is_empty()
            && rows.len() == expected.len()
            && expected.iter().zip(&rows).all(|(slot, row)| {
                matches_slot(slot, row)
                    && populated(&row["evidence"])
                    && valid_outcome(row["outcome"].as_str().unwrap_or_default())
            }),
        "实验结果与冻结计划不符，已保留原记录，请核对备份"
    );
    Ok(rows)
}
