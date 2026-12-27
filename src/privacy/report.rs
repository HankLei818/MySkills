//! Construct a new allowlisted document. Never redact a copy of a source record
//! or add error messages, file names, command lines or configuration strings.
use super::*;
use rusqlite::{Error, ErrorCode};
use std::io::Write;

type Status<T> = std::result::Result<T, &'static str>;

fn status(err: Error) -> &'static str {
    match err.sqlite_error_code() {
        Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => "damaged",
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => "busy",
        Some(ErrorCode::Unknown) => "incomplete",
        _ => "unreadable",
    }
}

// A normal read-only SQLite connection to a closed WAL database can still
// create a new -shm or -wal file. Use SQLite's immutable reader for a clean,
// checkpointed database and never ignore outstanding journal contents.
fn readonly(data: &Path) -> Status<Connection> {
    let path = data.join(INDEX);
    let file = regular(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "missing",
        _ => "unreadable",
    })?;
    if file.len() == 0 {
        return Err("damaged");
    }
    let wal = sidecar(data, "wal").map_err(|_| "unreadable")?;
    let shm = sidecar(data, "shm").map_err(|_| "unreadable")?;
    if sidecar(data, "journal")
        .map_err(|_| "unreadable")?
        .unwrap_or(0)
        > 0
    {
        return Err("busy");
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let db = if wal.unwrap_or(0) > 0 {
        if shm.is_none() {
            return Err("busy");
        }
        Connection::open_with_flags(&path, flags)
    } else {
        let path = path.canonicalize().map_err(|_| "unreadable")?;
        let path = path.to_str().ok_or("unreadable")?;
        #[cfg(windows)]
        let path = format!("/{}", path.trim_start_matches(r"\\?\").replace('\\', "/"));
        let escaped = path
            .replace('%', "%25")
            .replace('?', "%3f")
            .replace('#', "%23");
        Connection::open_with_flags(
            format!("file:{escaped}?immutable=1"),
            flags | OpenFlags::SQLITE_OPEN_URI,
        )
    }
    .map_err(status)?;
    db.busy_timeout(Duration::from_millis(250))
        .map_err(status)?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;")
        .map_err(status)?;
    Ok(db)
}

// Mirror the live reader's shape checks without initializing optional tables
// or returning any source values (including malformed JSON or parse errors).
pub(super) fn check_records(db: &Connection) -> Result<()> {
    crate::store::read_config(db)?;
    ensure!(
        meta(db, "scan_revision", json!(0))?.is_u64(),
        "读取范围版本损坏"
    );
    metadata(db, "last")?;
    feedback(db)?;
    crate::organize::Labels::read(db)?;
    let malformed: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM meta AS m WHERE key='catalog'
         AND (NOT json_valid(data) OR json_type(data) IS NOT 'array'
              OR EXISTS (SELECT 1 FROM json_each(m.data) WHERE type!='object')))
         OR EXISTS (SELECT 1 FROM notes WHERE NOT json_valid(data) OR json_type(data) IS NOT 'object')
         OR EXISTS (SELECT 1 FROM ops WHERE NOT json_valid(data) OR json_type(data) IS NOT 'object')",
        [], |row|row.get(0)
    )?;
    ensure!(!malformed, "索引记录损坏");
    for (table, query) in [
        (
            "skill_identity",
            "SELECT EXISTS (SELECT 1 FROM skill_identity WHERE NOT json_valid(observed) OR json_type(observed) IS NOT 'object')",
        ),
        (
            "task_reviews",
            "SELECT EXISTS (SELECT 1 FROM task_reviews WHERE NOT json_valid(payload)
              OR json_type(payload) IS NOT 'object'
              OR json_type(payload,'$.expectations') NOT IN ('null','object')
              OR (json_type(payload,'$.expectations')='object'
                AND EXISTS (SELECT 1 FROM json_each(payload,'$.expectations') WHERE type!='object')))",
        ),
    ] {
        let present: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?)",
            [table],
            |row| row.get(0),
        )?;
        if present {
            let malformed: bool = db.query_row(query, [], |row| row.get(0))?;
            ensure!(!malformed, "历史数据损坏");
        }
    }
    Ok(())
}

fn counts(data: &Path) -> Status<Value> {
    let mut db = readonly(data)?;
    let tx = db.transaction().map_err(status)?;
    let good: bool = tx
        .query_row("PRAGMA quick_check(1)", [], |r| {
            Ok(r.get::<_, String>(0)? == "ok")
        })
        .map_err(status)?;
    if !good {
        return Err("damaged");
    }
    let tables: usize = tx
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type='table'
        AND name IN ('logs','meta','notes','versions','ops')",
            [],
            |r| r.get(0),
        )
        .map_err(status)?;
    if tables != 5 {
        return Err("incomplete");
    }
    check_records(&tx).map_err(|_| "damaged")?;
    let (logs, sessions, errors, malformed) = log_counts(&tx).map_err(status)?;
    if malformed > 0 {
        return Err("damaged");
    }
    let (skills,feedback,notes,changes,versions):(usize,usize,usize,usize,usize) = tx.query_row(
        "SELECT coalesce((SELECT json_array_length(data) FROM meta WHERE key='catalog'),0),
         coalesce((SELECT json_array_length(data,'$.items') FROM meta WHERE key='suggestion_feedback'),0),
         (SELECT count(*) FROM notes),(SELECT count(*) FROM ops),(SELECT count(*) FROM versions)",
        [], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))
    ).map_err(|_|"damaged")?;
    Ok(
        json!({"skills":skills,"sessions":sessions,"logs":logs,"errors":errors,
        "feedback":feedback,"notes":notes,"changes":changes,"versions":versions}),
    )
}

pub fn diagnostics_at(data: &Path) -> Result<Value> {
    let mut result = json!({
        "schema": 1, "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
        "sqlite": rusqlite::version(),
    });
    match counts(data) {
        Ok(counts) => {
            result["index"] = json!("ok");
            result["counts"] = counts;
        }
        Err(state) => result["index"] = json!(state),
    }
    Ok(result)
}

pub fn diagnostics(store: &Store) -> Result<Value> {
    diagnostics_at(&store.data)
}

/// The native preview and the saved file always use the same immutable bytes.
/// An arbitrary caller-supplied JSON document cannot be passed as a report.
pub struct Report {
    json: String,
    index: String,
}
impl Report {
    pub fn read(store: &Store) -> Result<Self> {
        let summary = diagnostics(store)?;
        Ok(Self {
            json: serde_json::to_string_pretty(&summary)? + "\n",
            index: crate::catalog::text(&summary["index"]).into(),
        })
    }
    pub fn index(&self) -> &str {
        &self.index
    }
    pub fn text(&self) -> &str {
        &self.json
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        ensure!(
            path.extension()
                .is_some_and(|v| v.eq_ignore_ascii_case("json")),
            "请保存为新的 JSON 文件。"
        );
        save_new(path, self.json.as_bytes())
    }
}

pub(crate) fn save_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let name = path
        .file_name()
        .context("未写入文件，请选择新的文件名和可写位置。")?;
    ensure!(
        !name.eq_ignore_ascii_case(crate::migration::MANIFEST),
        "快照只读。"
    );
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?;
    ensure!(!crate::migration::is_snapshot(&dir), "快照只读。");
    let target = dir.join(name);
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(target)
        .map_err(|e| e.error)
        .context("未写入文件，请选择新的文件名和可写位置。")?;
    Ok(())
}

pub fn export(store: &Store, path: &Path) -> Result<()> {
    Report::read(store)?.save(path)
}
