//! Native access to the existing local SQLite data, without an HTTP bridge.
use crate::{
    access,
    catalog::{self, text},
    logreaders,
};
use anyhow::{Context, Result, ensure};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};
#[derive(Clone)]
pub struct Store {
    pub home: PathBuf,
    pub data: PathBuf,
}
#[derive(Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    pub stop: AtomicBool,
    pub paused: AtomicBool,
    pub committing: AtomicBool,
}

impl Progress {
    pub(crate) fn running(&self) -> bool {
        while self.paused.load(Ordering::Acquire) && !self.stop.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(40));
        }
        !self.stop.load(Ordering::Acquire)
    }
}
#[derive(Default)]
pub struct Dataset {
    pub tasks: crate::tasks::Index,
    pub categories: std::collections::BTreeMap<String, String>,
    pub skills: Vec<Value>,
    pub sessions: Vec<Value>,
    /// Last good records from sources that couldn't be read on this scan.
    /// Keep provenance separate so the preserved record remains byte-equivalent.
    pub retained: HashSet<String>,
    pub config: Value,
    pub scope_revision: u64,
    pub status: Value,
    pub changes: Vec<Value>,
    pub versions: HashMap<String, Vec<(String, i64)>>,
}

pub fn now() -> i64 {
    Utc::now().timestamp()
}
pub(crate) fn meta(db: &Connection, k: &str, default: Value) -> Result<Value> {
    let v = db
        .query_row("select data from meta where key=?", [k], |r| {
            r.get::<_, String>(0)
        })
        .optional()?;
    let Some(raw) = v else { return Ok(default) };
    let value: Value = serde_json::from_str(&raw)?;
    match k {
        "last" => ensure!(
            value.is_object()
                && ["gaps", "coverage"]
                    .iter()
                    .all(|k| value[*k].is_null() || value[*k].is_object()),
            "上次扫描状态损坏，已保留原始索引"
        ),
        "config" => check_config(&value)?,
        _ => {}
    }
    Ok(value)
}
// Malformed opt-outs must never revert to permissive reader defaults.
fn check_config(value: &Value) -> Result<()> {
    ensure!(
        value.is_object()
            && matches!(value["days"].as_i64(), Some(-1 | 0 | 7 | 30 | 90 | 365))
            && ["skills", "project"]
                .iter()
                .all(|k| value.get(k).is_none_or(Value::is_boolean))
            && ["roots", "disabledRoots", "noDirs", "noLogs"]
                .iter()
                .all(|k| value
                    .get(k)
                    .is_none_or(|v| v.as_array().is_some_and(|a| a.iter().all(Value::is_string)))),
        "读取范围损坏，已停止扫描。请检查备份"
    );
    Ok(())
}
pub(crate) fn write_meta(db: &Connection, k: &str, v: &Value) -> Result<()> {
    db.execute(
        "insert or replace into meta values (?,?)",
        params![k, v.to_string()],
    )?;
    Ok(())
}
pub(crate) fn read_config(db: &Connection) -> Result<Value> {
    let saved = meta(db, "config", Value::Null)?;
    if !saved.is_null() {
        return Ok(saved);
    }
    let used: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM meta WHERE key IN ('setup','catalog','last'))
            OR EXISTS(SELECT 1 FROM logs)",
        [],
        |row| row.get(0),
    )?;
    ensure!(
        !used,
        "缺少原有读取范围，已停止扫描。请核对数据目录或从快照恢复"
    );
    Ok(json!({"days":30,"roots":[],"noLogs":[],"noDirs":[]}))
}
fn revision(db: &Connection) -> Result<u64> {
    meta(db, "scan_revision", json!(0))?
        .as_u64()
        .context("读取范围版本损坏")
}
// A purge can keep every permission unchanged. Mark it in the same transaction
// so even scans previewed in another window cannot rebuild the purged index.
pub(crate) fn invalidate_scans(db: &Connection) -> Result<()> {
    let next = revision(db)?.checked_add(1).context("读取范围版本已超限")?;
    write_meta(db, "scan_revision", &json!(next))
}
pub(crate) fn check_scope(db: &Connection, expected: &Value, version: u64) -> Result<()> {
    ensure!(
        revision(db)? == version && &read_config(db)? == expected,
        "读取范围或索引已在其他窗口变化，请重新核对后再试"
    );
    Ok(())
}
// The time is a failed observation or a source switch. It cannot establish
// when an inaccessible period began, or whether earlier logs still exist.
fn record_gap(status: &mut Value, agent: &str, reason: &str, at: i64) {
    if !status["gapReason"].is_object() {
        status["gapReason"] = json!({});
    }
    status["gaps"][agent] = json!(at);
    status["gapReason"][agent] = json!(reason);
}

fn enabled_pair(config: &Value, agent: &str) -> bool {
    access::enabled(config, &format!("logs|{agent}"))
        && access::enabled(config, &format!("skills|{agent}"))
}

fn scan_gaps(status: &mut Value, prior: &Value, config: &Value, report: &access::Report, at: i64) {
    for agent in logreaders::READERS {
        let source = report.find(&format!("logs|{agent}")).map(|s| s.state);
        let reason = if !enabled_pair(config, agent) {
            "off"
        } else if matches!(source, None | Some(access::State::Missing)) {
            "missing"
        } else if source != Some(access::State::Ready) {
            "restricted"
        } else if status["failures"][agent].as_u64().is_some_and(|n| n > 0) {
            ["damaged", "unreadable", "unknown", "empty"]
                .into_iter()
                .find(|k| {
                    status["coverage"][agent][*k]
                        .as_u64()
                        .is_some_and(|n| n > 0)
                })
                .unwrap_or("unknown")
        } else if !enabled_pair(prior, agent) && status["finished"].is_number() {
            // Reopening a source today cannot prove it was available yesterday.
            "off"
        } else {
            continue;
        };
        record_gap(status, agent, reason, at);
    }
}

// A location's path and version can both recur after a reinstall. Inherit
// observation time only when the last inventory saw the same physical target.
fn observed_package(skill: &Value) -> Option<(&str, &str, &str)> {
    let id = text(&skill["id"]);
    let version = text(&skill["version"]);
    let locations = skill["locations"].as_array()?;
    let identity = text(&locations.first()?["targetIdentity"]);
    (!id.is_empty()
        && !version.is_empty()
        && !identity.is_empty()
        && skill["blocked"] != true
        && locations.iter().all(|loc| {
            loc["targetIdentity"] == identity && loc["broken"] == false && loc["blocked"] == false
        }))
    .then_some((id, version, identity))
}

pub(crate) fn regular(path: &Path) -> std::io::Result<fs::Metadata> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(unix)]
    let shared = match std::os::unix::fs::MetadataExt::nlink(&meta) {
        // A connection closing its WAL can unlink the entry while lstat is
        // in flight. The observed file has already gone away.
        0 => return Err(std::io::ErrorKind::NotFound.into()),
        1 => false,
        _ => true,
    };
    #[cfg(not(unix))]
    let shared = false;
    if !meta.is_file() || catalog::linked_meta(&meta) || shared {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    #[cfg(windows)]
    verify_windows_file(path, &meta)?;
    Ok(meta)
}

#[cfg(windows)]
fn verify_windows_file(path: &Path, meta: &fs::Metadata) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    if let Err(error) = crate::manage::owned_windows_entry(path, meta) {
        // SQLite may remove a WAL or SHM between the metadata query and
        // opening the handle. Only a confirmed disappearance counts as absent.
        if let Err(missing) = path.symlink_metadata()
            && missing.kind() == ErrorKind::NotFound
        {
            return Err(missing);
        }
        return Err(Error::new(ErrorKind::InvalidInput, error));
    }
    Ok(())
}

#[cfg(all(test, windows))]
#[test]
fn windows_disappearing_journal_is_distinct_from_a_shared_file() -> Result<()> {
    use std::io::ErrorKind;
    let tmp = tempfile::tempdir()?;
    let journal = tmp.path().join("index.sqlite3-wal");
    fs::write(&journal, b"")?;
    let observed = journal.symlink_metadata()?;
    fs::remove_file(&journal)?;
    assert_eq!(
        verify_windows_file(&journal, &observed).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    let other = tmp.path().join("private");
    fs::write(&other, b"private")?;
    fs::hard_link(&other, &journal)?;
    assert_eq!(
        verify_windows_file(&journal, &observed).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert!(check_database(tmp.path(), "index.sqlite3").is_err());
    Ok(())
}

/// Validate the whole SQLite family before opening it. SQLite will also
/// follow paths for rollback journals and the WAL independently of the main DB.
pub(crate) fn check_database(data: &Path, name: &str) -> Result<PathBuf> {
    let path = data.join(name);
    for file in [
        path.clone(),
        data.join(format!("{name}-wal")),
        data.join(format!("{name}-shm")),
        data.join(format!("{name}-journal")),
    ] {
        match regular(&file) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(e).context("数据库或日志不可用。请检查权限，并使用无链接的独立文件");
            }
        }
    }
    Ok(path)
}
pub(crate) fn validate_index(db: &Connection) -> Result<()> {
    db.prepare("SELECT key,data FROM meta LIMIT 0")
        .context("无法识别 MySkills 索引，已保留原文件")?;
    ensure!(
        db.prepare("SELECT path,stamp,info,error FROM logs LIMIT 0")
            .is_ok()
            || db
                .prepare("SELECT id,sid,slug,data FROM notes LIMIT 0")
                .is_ok(),
        "没有发现 MySkills 会话或复核表，已保留原文件"
    );
    Ok(())
}

/// Both a restored legacy image and a live workspace start with these tables.
/// Only the live workspace should enable WAL.
pub(crate) fn ensure_index_tables(db: &Connection) -> Result<()> {
    // Resolve a single session for replay or repair without decoding every
    // other log. Empty and malformed rows have no usable session ID.
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY,data TEXT);
         CREATE TABLE IF NOT EXISTS logs(path TEXT PRIMARY KEY,stamp TEXT,info TEXT,error TEXT);
         CREATE INDEX IF NOT EXISTS logs_session ON logs(json_extract(info,'$.id'))
            WHERE json_valid(info);
         CREATE TABLE IF NOT EXISTS notes(id INTEGER PRIMARY KEY,sid TEXT,slug TEXT,data TEXT);
         CREATE TABLE IF NOT EXISTS versions(sid TEXT,version TEXT,created INT,PRIMARY KEY(sid,version));
         CREATE TABLE IF NOT EXISTS ops(id TEXT PRIMARY KEY,data TEXT);",
    )?;
    Ok(())
}

pub fn default_data(home: &Path) -> PathBuf {
    if let Ok(p) = std::env::var("MYSKILLS_DATA") {
        return p.into();
    }
    if let Ok(exe) = std::env::current_exe() {
        for a in exe.ancestors().skip(1).take(6) {
            if a.join("Cargo.toml").is_file() && a.join("src/catalog.rs").is_file() {
                return a.join(".myskills");
            }
        }
    }
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData/Local"))
            .join("MySkills")
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support/MySkills")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"))
            .join("myskills")
    }
}

impl Store {
    pub fn new(home: PathBuf, data: PathBuf) -> Result<Self> {
        let candidate = data.ancestors().find_map(|p| p.canonicalize().ok());
        ensure!(
            !crate::migration::is_snapshot(&data)
                && !candidate.is_some_and(|p| crate::migration::is_snapshot(&p)),
            "快照只能用于校验或恢复。请指定一个独立的数据目录"
        );
        #[cfg(unix)]
        let create = !data.try_exists()?;
        fs::create_dir_all(&data)?;
        #[cfg(unix)]
        if create {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&data, fs::Permissions::from_mode(0o700))?;
        }
        let me = Self {
            home: home.canonicalize()?,
            data: data.canonicalize()?,
        };
        let path = me.data.join("index.sqlite3");
        let existing = path.try_exists()?;
        if existing {
            ensure!(
                fs::symlink_metadata(&path)?.len() > 0,
                "索引文件为空，请先核对数据目录与备份"
            );
        }
        if !existing {
            for suffix in ["wal", "shm", "journal"] {
                ensure!(
                    !me.data
                        .join(format!("index.sqlite3-{suffix}"))
                        .try_exists()?,
                    "原索引文件缺失，仍有数据库日志。请检查原目录或从快照恢复"
                );
            }
        }
        let db = me.open_index(!existing)?;
        if existing {
            // Check the workspace before switching journal modes or adding tables.
            validate_index(&db)?;
        }
        db.execute_batch("PRAGMA journal_mode=WAL;")?;
        ensure_index_tables(&db)?;
        Ok(me)
    }
    pub(crate) fn db(&self) -> Result<Connection> {
        self.open_index(false)
    }
    fn open_index(&self, create: bool) -> Result<Connection> {
        let path = check_database(&self.data, "index.sqlite3")?;
        let mut access =
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW;
        if create {
            access |= rusqlite::OpenFlags::SQLITE_OPEN_CREATE;
        }
        let c = Connection::open_with_flags(path, access)?;
        c.busy_timeout(Duration::from_secs(10))?;
        Ok(c)
    }
    pub fn config(&self) -> Result<Value> {
        read_config(&self.db()?)
    }
    pub fn check_sources(&self, data: &Dataset) -> Result<()> {
        check_scope(&self.db()?, &data.config, data.scope_revision)
    }
    /// Only a local session key and turn number, never a title or an excerpt.
    pub fn replay_position(&self) -> Result<Option<(String, usize)>> {
        let position = meta(&self.db()?, "replay_position", Value::Null)?;
        Ok(serde_json::from_value::<(String, usize)>(position)
            .ok()
            .filter(|(_, n)| *n > 0))
    }

    pub fn save_replay_position(&self, ds: &Dataset, sid: &str, n: usize) -> Result<()> {
        let mut db = self.db()?;
        // A resume hint is optional. Never block navigation on another writer.
        db.busy_timeout(Duration::ZERO)?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        check_scope(&tx, &ds.config, ds.scope_revision)?;
        ensure!(
            !ds.retained.contains(sid)
                && n > 0
                && sid.len() == 20
                && sid.bytes().all(|b| b.is_ascii_hexdigit()),
            "会话记录不完整"
        );
        write_meta(&tx, "replay_position", &json!([sid, n]))?;
        tx.commit()?;
        Ok(())
    }

    /// Display preferences are independent of uncommitted changes to scan sources.
    pub fn appearance(&self) -> Result<Value> {
        meta(&self.db()?, "appearance", json!({}))
    }
    pub fn set_appearance(&self, value: &Value) -> Result<()> {
        write_meta(&self.db()?, "appearance", value)
    }
    fn validate(&self, c: &Value) -> Result<()> {
        check_config(c)?;
        let current = self.config()?;
        for value in c["roots"].as_array().into_iter().flatten() {
            let root = Path::new(text(value));
            let registered = current["roots"]
                .as_array()
                .is_some_and(|v| v.contains(value));
            let disabled = c["disabledRoots"]
                .as_array()
                .is_some_and(|v| v.contains(value));
            ensure!(
                root.is_absolute()
                    && root.parent().is_some()
                    && root != self.home
                    && !root.starts_with(&self.data),
                "请选择技能目录"
            );
            if disabled || registered && !root.is_dir() {
                continue;
            }
            let canonical = root.canonicalize()?;
            ensure!(
                canonical.is_dir()
                    && canonical != self.home
                    && canonical.parent().is_some()
                    && !canonical.starts_with(&self.data),
                "请选择技能目录"
            )
        }
        Ok(())
    }
    pub fn configure(&self, c: &Value) -> Result<()> {
        self.save_preferences(c, None, None)
    }
    /// Drop derived data only. Preserve labels, reviews, recovery records and source preferences.
    pub fn clear_index(&self) -> Result<()> {
        self.clear_index_from(None)
    }
    pub fn clear_index_from(&self, expected: Option<&Dataset>) -> Result<()> {
        let mut db = self.db()?;
        let tx = db.transaction()?;
        if let Some(data) = expected {
            check_scope(&tx, &data.config, data.scope_revision)?;
        }
        let config = read_config(&tx)?;
        invalidate_scans(&tx)?;
        write_meta(&tx, "config", &config)?;
        tx.execute("delete from logs", [])?;
        tx.execute("DELETE FROM meta WHERE key='replay_position'", [])?;
        crate::recovery::remember_references(&tx, &[])?;
        tx.execute(
            "delete from meta where key in ('catalog','last','cleanup_rechecks')",
            [],
        )?;
        write_meta(&tx, "setup", &json!("cleared"))?;
        tx.commit()?;
        Ok(())
    }
    pub fn setup_state(&self) -> Result<String> {
        let db = self.db()?;
        let state = meta(&db, "setup", Value::Null)?;
        if let Some(s) = state.as_str() {
            return Ok(s.to_owned());
        }
        let legacy:bool=db.query_row("select exists(select 1 from meta where key in ('config','catalog','last')) or exists(select 1 from logs)",[], |r|r.get(0))?;
        Ok(if legacy { "upgrade" } else { "new" }.to_owned())
    }
    pub fn finish_setup(&self, c: &Value, skipped: bool) -> Result<()> {
        self.save_preferences(c, Some(skipped), None)
    }
    pub fn save_preferences(
        &self,
        c: &Value,
        skipped: Option<bool>,
        expected: Option<&Dataset>,
    ) -> Result<()> {
        if let Some(data) = expected {
            self.check_sources(data)?;
        }
        self.validate(c)?;
        let mut db = self.db()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if let Some(data) = expected {
            check_scope(&tx, &data.config, data.scope_revision)?;
        }
        let prior = read_config(&tx)?;
        let switched = logreaders::READERS
            .iter()
            .copied()
            .filter(|agent| enabled_pair(&prior, agent) != enabled_pair(c, agent))
            .collect::<Vec<_>>();
        if !switched.is_empty() {
            let mut status = meta(&tx, "last", json!({}))?;
            if status["finished"].is_number() {
                let at = now();
                for agent in switched {
                    record_gap(&mut status, agent, "off", at);
                }
                write_meta(&tx, "last", &status)?;
            }
        }
        invalidate_scans(&tx)?;
        write_meta(&tx, "config", c)?;
        if let Some(skipped) = skipped {
            write_meta(
                &tx,
                "setup",
                &json!(if skipped { "skipped" } else { "ready" }),
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn clear(&self) -> Result<()> {
        let mut db = self.db()?;
        let tx = db.transaction()?;
        let mut c = read_config(&tx)?;
        c["days"] = json!(0);
        invalidate_scans(&tx)?;
        tx.execute("delete from logs", [])?;
        tx.execute("DELETE FROM meta WHERE key='replay_position'", [])?;
        write_meta(&tx, "config", &c)?;
        write_meta(&tx, "last", &json!({}))?;
        tx.commit()?;
        Ok(())
    }
    pub fn label(&self, id: &str, props: &Value) -> Result<()> {
        self.organize(crate::organize::Change::Label(id, props))
            .map(|_| ())
    }
    pub fn load(&self) -> Result<Dataset> {
        let mut db = self.db()?;
        let tx = db.transaction()?;
        let mut data = Dataset {
            config: read_config(&tx)?,
            scope_revision: revision(&tx)?,
            status: meta(&tx, "last", json!({}))?,
            ..Default::default()
        };
        tx.commit()?;
        data.status["pendingInstalls"] = json!(crate::manage::pending_installs(self)?);
        data.skills = serde_json::from_value(meta(&db, "catalog", json!([]))?)?;
        crate::organize::Labels::read(&db)?.apply(&mut data)?;
        let mut records = HashMap::<String, Value>::new();
        let mut q = db.prepare("select info, coalesce(error,'')<>'' from logs where info!=''")?;
        for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))? {
            let (info, retained) = row?;
            let mut record: Value = serde_json::from_str(&info)?;
            ensure!(
                record.is_object()
                    && !text(&record["id"]).is_empty()
                    && (record["events"].is_null() || record["events"].is_array())
                    && (record["reviews"].is_null() || record["reviews"].is_object()),
                "会话索引记录损坏，请检查快照"
            );
            let id = text(&record["id"]).to_owned();
            let size = |r: &Value| {
                (
                    r["turns"].as_i64().unwrap_or(0),
                    r["events"].as_array().map_or(0, Vec::len),
                )
            };
            if records.get(&id).is_some_and(|prev| {
                (!data.retained.contains(&id), size(prev)) >= (!retained, size(&record))
            }) {
                continue;
            }
            let mut stats = json!({});
            let mut legacy_failures = std::collections::HashSet::new();
            for event in record["events"].as_array().into_iter().flatten() {
                let slug = text(&event["skill"]);
                let st = &mut stats[slug];
                if st.is_null() {
                    *st = json!({"turn":event["turn"],"count":0})
                }
                st["count"] = json!(st["count"].as_u64().unwrap_or(0) + 1);
                let kind = text(&event["kind"]);
                if event["failed"] == true {
                    st["failureTurn"] = event["turn"].clone();
                    st["recovered"] = json!(event["recoveredByLine"].is_number());
                    if event.get("recoveredByLine").is_none() {
                        legacy_failures.insert(slug);
                    } else {
                        legacy_failures.remove(slug);
                    }
                } else if legacy_failures.contains(slug) && matches!(kind, "read" | "loaded") {
                    st["recovered"] = json!(true)
                }
                st[kind] = json!(true)
            }
            record["stats"] = stats;
            if retained {
                data.retained.insert(id.clone());
            } else {
                data.retained.remove(&id);
            }
            records.insert(id, record);
        }
        let mut notes = db.prepare("select id,sid,slug,data from notes where id in (select max(id) from notes group by sid,slug)")?;
        let mut rows = notes.query([])?;
        while let Some(row) = rows.next()? {
            if let Some(r) = records.get_mut(&row.get::<_, String>(1)?) {
                let mut note: Value = serde_json::from_str(&row.get::<_, String>(3)?)?;
                let slug = row.get::<_, String>(2)?;
                ensure!(note.is_object(), "复核记录损坏，请检查快照");
                note["rev"] = json!(row.get::<_, i64>(0)?);
                if !note["at"].is_null() && r["stats"][&slug].is_null() {
                    r["stats"][&slug] = json!({"turn":1,"count":0,"manual":true})
                }
                r["reviews"][slug] = note;
            }
        }
        data.sessions = records.into_values().collect();
        // The reader can produce equal millisecond timestamps. Do not allow
        // the HashMap's random seed to reorder those rows on every refresh.
        let millis = |r: &Value| (r["time"].as_f64().unwrap_or_default() * 1000.) as i64;
        data.sessions.sort_unstable_by(|a, b| {
            millis(b)
                .cmp(&millis(a))
                .then_with(|| text(&a["id"]).cmp(text(&b["id"])))
        });
        let mut ops = db.prepare("select data from ops order by rowid desc")?;
        for op in ops.query_map([], |r| r.get::<_, String>(0))? {
            data.changes.push(serde_json::from_str(&op?)?)
        }
        let mut vers =
            db.prepare("select sid,version,created from versions order by created desc")?;
        let mut rows = vers.query([])?;
        while let Some(v) = rows.next()? {
            data.versions
                .entry(v.get(0)?)
                .or_default()
                .push((v.get(1)?, v.get(2)?))
        }
        crate::identity::attach(&db, &mut data)?;
        data.tasks = crate::tasks::Index::read(&db, &data.sessions)?;
        Ok(data)
    }
    pub fn review(&self, sid: &str, slug: &str, rev: i64, update: Option<Value>) -> Result<()> {
        let mut db = self.db()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let prev = tx
            .query_row(
                "select id,data from notes where sid=? and slug=? order by id desc limit 1",
                [sid, slug],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
            .unwrap_or_default();
        ensure!(prev.0 == rev, "判定已变化，请刷新后重试");
        let saved = if let Some(mut v) = update {
            ensure!(
                !text(&v["note"]).trim().is_empty() && text(&v["note"]).chars().count() <= 800,
                "请填写复核依据，最多 800 字"
            );
            for k in ["result", "first"] {
                ensure!(matches!(text(&v[k]), "pass" | "fail" | ""), "未知判定")
            }
            v["note"] = json!(catalog::redact(text(&v["note"])));
            v["previous"] = json!(rev);
            v["at"] = json!(now());
            v.to_string()
        } else {
            ensure!(rev > 0, "无可撤销的判定");
            let old: Value = serde_json::from_str(&prev.1)?;
            tx.query_row(
                "select data from notes where sid=? and slug=? and id=?",
                params![sid, slug, old["previous"].as_i64().unwrap_or(0)],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .unwrap_or("{}".into())
        };
        tx.execute(
            "insert into notes(sid,slug,data) values(?,?,?)",
            params![sid, slug, saved],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn inventory(&self) -> Result<Vec<Value>> {
        let mut db = self.db()?;
        let version = revision(&db)?;
        let conf = read_config(&db)?;
        let (mut skills, issues) = catalog::scan(&self.home, &self.data, &conf);
        let tx = db.transaction()?;
        check_scope(&tx, &conf, version)?;
        write_meta(&tx, "config", &conf)?;
        let mut last = meta(&tx, "last", json!({}))?;
        last["problems"] = json!(issues);
        Self::save_catalog(&tx, &mut skills, &mut last)?;
        write_meta(&tx, "last", &last)?;
        tx.commit()?;
        Ok(skills)
    }
    fn save_catalog(tx: &Connection, skills: &mut [Value], status: &mut Value) -> Result<()> {
        let at = now();
        let last_inventory = status["inventory"]
            .as_i64()
            .filter(|t| (1..=at).contains(t));
        let old = if last_inventory.is_some() {
            meta(tx, "catalog", Value::Null)?
        } else {
            Value::Null
        };
        let previous = old
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| (text(&s["id"]), s))
            .collect::<HashMap<_, _>>();
        for skill in skills.iter_mut() {
            if let Some(key) = observed_package(skill) {
                let since = previous
                    .get(key.0)
                    .filter(|old| observed_package(old) == Some(key))
                    .and_then(|old| old["observedSince"].as_i64())
                    .filter(|since| (1..=last_inventory.unwrap_or_default()).contains(since))
                    .unwrap_or(at);
                skill["observedSince"] = json!(since);
            }
        }
        status["inventory"] = json!(at);
        Self::publish_catalog(tx, skills, at)
    }

    // A check of one installation updates the index without advancing the
    // timestamp or the coverage of the last full inventory.
    pub(crate) fn publish_catalog(tx: &Connection, skills: &[Value], at: i64) -> Result<()> {
        crate::recovery::remember_references(tx, skills)?;
        crate::identity::record(tx, skills)?;
        for s in skills.iter() {
            let v = text(&s["version"]);
            if !v.is_empty() {
                tx.execute(
                    "insert or ignore into versions values(?,?,?)",
                    params![text(&s["id"]), v, at],
                )?;
            }
        }
        write_meta(tx, "catalog", &json!(skills))
    }
    pub fn scan(&self, p: Arc<Progress>) -> Result<()> {
        self.scan_from(p, None, false, None)
    }
    /// Rebuild exactly one indexed record. Unlike an incremental scan, this
    /// never trusts an unchanged stamp or touches skill files and annotations.
    pub fn reread_session(&self, expected: &Dataset, sid: &str, p: Arc<Progress>) -> Result<()> {
        use crate::i18n::tr;
        p.total.store(1, Ordering::Release);
        ensure!(p.running(), tr("已取消读取"));
        self.check_sources(expected)?;
        let row = expected
            .sessions
            .iter()
            .find(|s| s["id"] == sid)
            .context(tr("会话已不在索引中"))?;
        let previous = logreaders::scoped_source(self, expected, row, true)?;
        let source = &previous.source;
        let bytes = AtomicU64::new(0);
        ensure!(p.running(), tr("已取消读取"));
        self.check_sources(expected)?;
        let parsed = source.inspect_stable(|| p.running(), &bytes);
        ensure!(p.running(), tr("已取消读取"));
        let (stamp, result) = parsed.context(tr("会话日志已变动"))?;
        let info = result
            .record
            .filter(|_| result.kind == "indexed")
            .context(tr("会话记录不完整"))?;
        ensure!(
            info["id"] == sid
                && info["agent"] == row["agent"]
                && info["format"] == row["format"]
                && source.matches_session(sid, &previous.stamp, &stamp),
            tr("无法唯一确认会话来源")
        );
        p.done.store(1, Ordering::Release);
        let mut db = self.db()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        check_scope(&tx, &expected.config, expected.scope_revision)?;
        // A writer may have held the database lock while the log was removed,
        // replaced, or moved out of scope. Recheck after acquiring the lock.
        let current = logreaders::scoped_source(self, expected, row, true)?;
        ensure!(
            current.source.path == source.path && current.source.verified_stamp(&bytes)? == stamp,
            tr("会话日志已变动")
        );
        p.committing.store(true, Ordering::Release);
        if p.stop.load(Ordering::Acquire) {
            p.committing.store(false, Ordering::Release);
            anyhow::bail!(tr("已取消读取"));
        }
        let raw = info.to_string();
        ensure!(tx.execute(
            "UPDATE logs SET stamp=?,info=?,error=NULL WHERE path=? AND stamp=? AND info=? AND error IS ?",
            params![stamp, raw, source.path.to_string_lossy(), previous.stamp, previous.info, previous.error],
        )? == 1, tr("会话日志已变动"));
        if let Some(error) = &previous.error {
            let agent = source.agent.as_str();
            let mut status = meta(&tx, "last", json!({}))?;
            ensure!(
                (status["coverage"][agent].is_object() || status["coverage"][agent].is_null())
                    && (status["failures"].is_object() || status["failures"].is_null()),
                tr("上次扫描状态损坏，已保留原始索引")
            );
            let decrement = |field: &mut Value| {
                *field = json!(field.as_u64().unwrap_or_default().saturating_sub(1));
            };
            decrement(&mut status["retained"]);
            decrement(&mut status["coverage"][agent]["retained"]);
            decrement(&mut status["coverage"][agent][error]);
            let indexed = &mut status["coverage"][agent]["indexed"];
            *indexed = json!(indexed.as_u64().unwrap_or_default() + 1);
            decrement(&mut status["failures"][agent]);
            if status["failures"][agent] == 0
                && let Some(failures) = status["failures"].as_object_mut()
            {
                failures.remove(agent);
            }
            // Keep the last full scan's timestamp and observation gaps intact.
            write_meta(&tx, "last", &status)?;
        }
        if stamp != previous.stamp || raw != previous.info || previous.error.is_some() {
            invalidate_scans(&tx)?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn scan_scope(&self, p: Arc<Progress>, conf: &Value, accept_loss: bool) -> Result<()> {
        self.scan_from(p, Some(conf), accept_loss, None)
    }
    /// Check the permissions seen when opening the window, before discovery and
    /// again at commit. Only an explicit scope change can unlock a restored copy.
    pub fn scan_from(
        &self,
        p: Arc<Progress>,
        proposed: Option<&Value>,
        accept_loss: bool,
        expected: Option<&Dataset>,
    ) -> Result<()> {
        let mut db = self.db()?;
        let tx = db.transaction()?;
        let version = revision(&tx)?;
        let baseline = read_config(&tx)?;
        if let Some(data) = expected {
            check_scope(&tx, &data.config, data.scope_revision)?;
        }
        let state = meta(&tx, "setup", Value::Null)?;
        ensure!(
            proposed.is_some() || state != "restored",
            "请先在工作台确认恢复后的读取范围，再扫描"
        );
        let conf = proposed.unwrap_or(&baseline);
        let mut status = meta(&tx, "last", json!({}))?;
        tx.commit()?;
        self.validate(conf)?;
        if status["readable"].is_null() && status["finished"].is_number() {
            let old = self.load()?;
            status["readable"] = crate::access::legacy(&old.skills, &old.sessions);
        }
        if !p.running() {
            if status["finished"].is_null() {
                let tx = db.transaction()?;
                check_scope(&tx, &baseline, version)?;
                status["paused"] = json!(true);
                status["done"] = json!(0);
                let at = now();
                for agent in logreaders::READERS {
                    if enabled_pair(&baseline, agent) {
                        record_gap(&mut status, agent, "paused", at);
                    }
                }
                if meta(&tx, "config", Value::Null)?.is_null() {
                    write_meta(&tx, "config", &baseline)?;
                    write_meta(&tx, "setup", &json!("new"))?;
                }
                write_meta(&tx, "last", &status)?;
                tx.commit()?;
            }
            return Ok(());
        }
        let (mut skills, issues, mut files, report) =
            crate::access::discover(&self.home, &self.data, conf, &status["readable"]);
        ensure!(
            accept_loss || !report.stale(),
            "部分目录已无法访问，保留了上次索引。请在「权限与数据源」中检查后重试。"
        );
        if !p.running() {
            return Ok(());
        }
        let mut old = HashMap::new();
        {
            let mut q = db.prepare("select path,stamp,error,info<>'' from logs")?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                old.insert(
                    r.get::<_, String>(0)?,
                    (
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, bool>(3)?,
                    ),
                );
            }
        }
        let verification_bytes = AtomicU64::new(0);
        let started = std::time::Instant::now();
        let total = files.len();
        p.total.store(total, Ordering::Relaxed);
        let bytes: u64 = files.iter().map(|s| s.size).sum();
        let keep: HashSet<_> = files
            .iter()
            .map(|s| s.path.to_string_lossy().into_owned())
            .collect();
        let mut coverage = json!({});
        let mut count = |agent: &str, kind: &str| {
            let n = &mut coverage[agent][kind];
            *n = json!(n.as_u64().unwrap_or_default() + 1);
        };
        files.retain(|s| {
            let Some((prev, err, has_record)) = old.get(s.path.to_string_lossy().as_ref()) else {
                return true;
            };
            if err.is_some() {
                return true;
            }
            let Ok(stamp) = s.verified_stamp(&verification_bytes) else {
                return true;
            };
            let (base, kind) = prev
                .split_once('#')
                .unwrap_or((prev, if *has_record { "indexed" } else { "skipped" }));
            if base != stamp {
                return true;
            }
            count(&s.agent, kind);
            false
        });
        let cached = total - files.len();
        p.done.store(cached, Ordering::Relaxed);
        let mut errors = HashMap::<String, usize>::new();
        db.execute_batch(
            "CREATE TEMP TABLE pending(path TEXT PRIMARY KEY,stamp TEXT,info TEXT,error TEXT)",
        )?;
        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| -> Result<()> {
            let (send, recv) = std::sync::mpsc::sync_channel(32);
            for _ in 0..4 {
                let (send, p, files, next) = (send.clone(), p.clone(), &files, &next);
                let verification_bytes = &verification_bytes;
                scope.spawn(move || {
                    while p.running() {
                        let Some(s) = files.get(next.fetch_add(1, Ordering::Relaxed)) else {
                            break;
                        };
                        let r = s.inspect_stable(|| p.running(), verification_bytes);
                        if send.send((s, r)).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(send);
            let mut tx = db.transaction()?;
            for (s, parsed) in recv {
                let (mut stamp, logreaders::Observation { kind, record }) =
                    parsed.unwrap_or_else(|_| {
                        (
                            String::new(),
                            logreaders::Observation {
                                kind: "unreadable",
                                record: None,
                            },
                        )
                    });
                let had_record = old
                    .get(s.path.to_string_lossy().as_ref())
                    .is_some_and(|r| r.2);
                let retry = matches!(kind, "damaged" | "unknown" | "unreadable")
                    || kind == "empty" && had_record;
                let error = retry.then_some(kind);
                count(&s.agent, kind);
                if retry {
                    *errors.entry(s.agent.clone()).or_default() += 1;
                    if had_record {
                        count(&s.agent, "retained");
                    }
                }
                let info = record.map(|v| v.to_string()).unwrap_or_default();
                if kind == "empty" {
                    stamp.push_str("#empty");
                }
                tx.execute(
                    "insert or replace into pending values(?,?,?,?)",
                    params![s.path.to_string_lossy(), stamp, info, error],
                )?;
                if p.done.fetch_add(1, Ordering::Relaxed) % 100 == 99 {
                    tx.commit()?;
                    tx = db.transaction()?;
                }
            }
            tx.commit()?;
            Ok(())
        })?;
        if !p.running() {
            return Ok(());
        }
        p.committing.store(true, Ordering::Release);
        if p.stop.load(Ordering::Acquire) {
            p.committing.store(false, Ordering::Release);
            return Ok(());
        }
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        check_scope(&tx, &baseline, version)?;
        if conf != &baseline || state != "ready" {
            invalidate_scans(&tx)?;
        }
        for k in old.keys().filter(|k| !keep.contains(*k)) {
            tx.execute("delete from logs where path=?", [k])?;
        }
        // A transient read/decompression failure should not erase a previously
        // valid session. Keep that row's old stamp and force a retry next time.
        tx.execute(
            "insert into logs select * from pending where true
            on conflict(path) do update set
            stamp=case when excluded.error is null then excluded.stamp else logs.stamp end,
            info=case when excluded.error is null or logs.info='' then excluded.info else logs.info end,
            error=excluded.error",
            [],
        )?;
        let retained: u64 = coverage
            .as_object()
            .into_iter()
            .flat_map(|v| v.values())
            .filter_map(|v| v["retained"].as_u64())
            .sum();
        status["retained"] = json!(retained);
        status["coverage"] = coverage;
        Self::save_catalog(&tx, &mut skills, &mut status)?;
        status["problems"] = json!(issues);
        status["readable"] = report.readable();
        status["restricted"] = json!(report.issues().map(|s| s.id.clone()).collect::<Vec<_>>());
        status["failures"] = json!(errors);
        let finished = now();
        scan_gaps(&mut status, &baseline, conf, &report, finished);
        status["scanDays"] = conf["days"].clone();
        status["paused"] = json!(false);
        status["total"] = json!(total);
        status["done"] = json!(p.done.load(Ordering::Relaxed));
        status["cached"] = json!(cached);
        status["verificationBytes"] = json!(verification_bytes.load(Ordering::Relaxed));
        status["logScanMs"] = json!(started.elapsed().as_millis());
        status["bytes"] = json!(bytes);
        status["finished"] = json!(finished);
        write_meta(&tx, "last", &status)?;
        write_meta(&tx, "config", conf)?;
        write_meta(&tx, "setup", &json!("ready"))?;
        tx.execute(
            "DELETE FROM meta WHERE key='replay_position' AND NOT EXISTS (
            SELECT 1 FROM logs WHERE info <> '' AND json_valid(info)
                AND json_extract(info,'$.id')=json_extract(meta.data,'$[0]')
        )",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn save_op(&self, op: &Value) -> Result<()> {
        self.db()?.execute(
            "insert or replace into ops values(?,?)",
            params![text(&op["op"]), op.to_string()],
        )?;
        Ok(())
    }
}
