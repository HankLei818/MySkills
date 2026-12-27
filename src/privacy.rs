//! Privacy actions never open the source files. A preview holds no write lock.
//! It is consumed exactly once on the same SQLite connection that counted rows.
use crate::store::{Store, meta, regular, write_meta};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

mod report;
pub(crate) use report::save_new;
pub use report::{Report, diagnostics, diagnostics_at, export};

const FEEDBACK: &str = "suggestion_feedback";
const INDEX: &str = "index.sqlite3";
const CHANGED: &str = "本机数据已变化，请重新预览。";

fn sidecar(data: &Path, suffix: &str) -> std::io::Result<Option<u64>> {
    match regular(&data.join(format!("{INDEX}-{suffix}"))) {
        Ok(meta) => Ok(Some(meta.len())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

#[derive(Clone, Copy, Default)]
pub struct Scope {
    pub sessions: bool,
    pub feedback: bool,
}

pub struct Preview {
    scope: Scope,
    data: PathBuf,
    db: Connection,
    file: fs::Metadata,
    revision: i64,
    logs: usize,
    sessions: usize,
    feedback: usize,
    reading: bool,
}
impl Preview {
    pub fn logs(&self) -> usize {
        self.logs
    }
    pub fn sessions(&self) -> usize {
        self.sessions
    }
    pub fn feedback(&self) -> usize {
        self.feedback
    }
    pub fn has_changes(&self) -> bool {
        self.logs != 0 || self.feedback != 0 || self.reading
    }
}

fn revision(db: &Connection) -> Result<i64> {
    Ok(db.query_row("PRAGMA data_version", [], |row| row.get(0))?)
}

fn metadata(db: &Connection, key: &str) -> Result<Value> {
    let value = meta(db, key, json!({}))?;
    ensure!(value.is_object(), "设置格式异常，请先检查本机索引。");
    Ok(value)
}

fn feedback(db: &Connection) -> Result<Value> {
    let value = metadata(db, FEEDBACK)?;
    ensure!(
        value["items"].is_null() || value["items"].is_array(),
        "推荐反馈格式异常。"
    );
    Ok(value)
}

// Empty files, errors, duplicates and retained rows are all part of the index.
// Only a count of distinct IDs, never the IDs themselves, leaves SQLite.
fn log_counts(db: &Connection) -> rusqlite::Result<(usize, usize, usize, usize)> {
    db.query_row(
        "SELECT count(*),count(DISTINCT CASE WHEN json_valid(info) THEN json_extract(info,'$.id') END),
            count(CASE WHEN coalesce(error,'') != '' OR (info != '' AND NOT json_valid(info)) THEN 1 END),
            count(CASE WHEN info = '' THEN NULL
                       WHEN typeof(info) != 'text' OR NOT json_valid(info) THEN 1
                       WHEN json_type(info,'$.id') IS NOT 'text' OR json_extract(info,'$.id') = ''
                         OR json_type(info,'$.events') NOT IN ('array','null')
                         OR json_type(info,'$.reviews') NOT IN ('object','null') THEN 1 END)
         FROM logs", [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
    )
}

pub(crate) fn check_restored_records(db: &Connection) -> Result<()> {
    report::check_records(db)?;
    ensure!(log_counts(db)?.3 == 0, "会话索引记录损坏，无法恢复");
    Ok(())
}

fn index_file(data: &Path) -> Result<fs::Metadata> {
    ensure!(!crate::migration::is_snapshot(data), "快照只读。");
    for suffix in ["shm", "wal", "journal"] {
        sidecar(data, suffix)?;
    }
    Ok(regular(&data.join(INDEX))?)
}

pub fn preview(store: &Store, scope: Scope) -> Result<Preview> {
    ensure!(scope.sessions || scope.feedback, "请选择清除范围。");
    let file = index_file(&store.data)?;
    let db = Connection::open_with_flags(
        store.data.join(INDEX),
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(Duration::from_millis(500))?;
    db.execute_batch(
        "PRAGMA trusted_schema=OFF; PRAGMA secure_delete=ON; PRAGMA temp_store=MEMORY;",
    )?;
    let before = revision(&db)?;
    // No third-party triggers or cascading writes to unrelated tables.
    let extra: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema
          WHERE type='trigger' AND lower(tbl_name) IN ('logs','meta'))
         OR EXISTS (SELECT 1 FROM sqlite_schema AS s, pragma_foreign_key_list(s.name) AS f
          WHERE s.type='table' AND lower(f.[table]) IN ('logs','meta'))",
        [],
        |r| r.get(0),
    )?;
    ensure!(!extra, "索引结构已变化，无法保证清除范围。");
    let (logs, sessions, reading) = if scope.sessions {
        let (logs, sessions, _, _) = log_counts(&db)?;
        let config = crate::store::read_config(&db)?;
        metadata(&db, "last")?;
        // The default scope shown before onboarding is not an active grant.
        let reading = config["days"] != 0
            && db.query_row(
                "SELECT EXISTS (SELECT 1 FROM meta WHERE key='config')",
                [],
                |row| row.get::<_, bool>(0),
            )?;
        (logs, sessions, reading)
    } else {
        (0, 0, false)
    };
    let feedback = if scope.feedback {
        feedback(&db)?["items"].as_array().map_or(0, Vec::len)
    } else {
        0
    };
    ensure!(revision(&db)? == before, CHANGED);
    Ok(Preview {
        scope,
        data: store.data.clone(),
        db,
        file,
        revision: before,
        logs,
        sessions,
        feedback,
        reading,
    })
}

fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        a.dev() == b.dev() && a.ino() == b.ino()
    }
    #[cfg(not(unix))]
    {
        a.created().is_ok()
            && a.created().ok() == b.created().ok()
            && a.modified().ok() == b.modified().ok()
            && a.len() == b.len()
    }
}

// Keep the skill permission baseline. Clearing it could hide subsequent
// revocation of a project directory during an otherwise unrelated scan.
fn clear_sessions(db: &Connection) -> Result<()> {
    let mut config = crate::store::read_config(db)?;
    config["days"] = json!(0);
    let mut status = metadata(db, "last")?;
    if let Some(values) = status.as_object_mut() {
        for key in [
            "retained",
            "coverage",
            "failures",
            "gaps",
            "gapReason",
            "scanDays",
            "paused",
            "total",
            "done",
            "cached",
            "bytes",
            "verificationBytes",
            "logScanMs",
        ] {
            values.remove(key);
        }
    }
    if let Some(readable) = status.get_mut("readable").and_then(Value::as_object_mut) {
        readable.retain(|k, _| !k.starts_with("logs|"));
        if let Some(blocked) = readable
            .get_mut("_restricted")
            .and_then(Value::as_object_mut)
        {
            blocked.retain(|k, _| !k.starts_with("logs|"));
        }
    }
    if let Some(values) = status.get_mut("restricted").and_then(Value::as_array_mut) {
        values.retain(|v| !v.as_str().is_some_and(|k| k.starts_with("logs|")));
    }
    db.execute("DELETE FROM logs", [])?;
    db.execute("DELETE FROM meta WHERE key='replay_position'", [])?;
    crate::store::invalidate_scans(db)?;
    write_meta(db, "config", &config)?;
    write_meta(db, "last", &status)
}

/// Transactional logical cleanup. It cannot erase independent snapshots or
/// guarantee forensic erasure of older database pages retained by other readers.
pub fn clear(store: &Store, mut preview: Preview) -> Result<()> {
    ensure!(preview.has_changes(), "所选范围没有需要清除的数据。");
    ensure!(
        preview.data == store.data && same_file(&preview.file, &index_file(&store.data)?),
        CHANGED
    );
    let tx = preview
        .db
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    ensure!(revision(&tx)? == preview.revision, CHANGED);
    if preview.scope.sessions && (preview.logs != 0 || preview.reading) {
        clear_sessions(&tx)?;
    }
    if preview.scope.feedback && preview.feedback > 0 {
        let mut items = feedback(&tx)?;
        items["items"] = json!([]);
        write_meta(&tx, FEEDBACK, &items)?;
    }
    tx.commit().context("清除未完成，请重新预览。")
}
