//! File access observed during discovery. A disabled source is never probed.
//! The saved baseline contains source IDs and hashes of readable roots, not logs.
use crate::{
    catalog::{self, text},
    logreaders,
};
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Ready,
    Off,
    Missing,
    Denied,
    Lost,
    Moved,
    Offline,
    Policy,
    Error,
}
impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => "可读取",
            Self::Off => "已停用",
            Self::Missing => "未发现",
            Self::Denied => "权限不足",
            Self::Lost => "访问已撤销",
            Self::Moved => "目录已移动",
            Self::Offline => "设备离线",
            Self::Policy => "组织限制",
            Self::Error => "读取异常",
        }
    }
    pub fn issue(self) -> bool {
        !matches!(self, Self::Off | Self::Ready | Self::Missing)
    }
}

/// Only identify a policy denial when the platform actually reports one.
pub(crate) fn failure(path: &Path, error: &io::Error) -> State {
    #[cfg(windows)]
    if error.raw_os_error() == Some(1260) {
        return State::Policy;
    }
    match error.kind() {
        io::ErrorKind::PermissionDenied => State::Denied,
        io::ErrorKind::NetworkUnreachable
        | io::ErrorKind::HostUnreachable
        | io::ErrorKind::NotConnected => State::Offline,
        io::ErrorKind::NotFound => {
            #[cfg(windows)]
            if path
                .ancestors()
                .last()
                .is_some_and(|root| root.is_absolute() && matches!(root.try_exists(), Ok(false)))
            {
                return State::Offline;
            }
            #[cfg(not(windows))]
            for prefix in ["/Volumes", "/media", "/run/media", "/mnt"] {
                if let Ok(rest) = path.strip_prefix(prefix)
                    && let Some(volume) = rest.iter().next()
                    && matches!(Path::new(prefix).join(volume).try_exists(), Ok(false))
                {
                    return State::Offline;
                }
            }
            State::Missing
        }
        _ => State::Error,
    }
}

// POSIX access(2) checks ACLs and search permission without opening thousands
// of transcript files. Actual reads still handle changes after this preflight.
#[cfg(unix)]
fn access_check(path: &Path, mode: i32) -> io::Result<()> {
    use std::{
        ffi::{CString, c_char, c_int},
        os::unix::ffi::OsStrExt,
    };
    unsafe extern "C" {
        fn access(path: *const c_char, mode: c_int) -> c_int;
    }
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: the NUL-terminated path lives through this synchronous call.
    if unsafe { access(path.as_ptr(), mode) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub(crate) fn readable_file(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        access_check(path, 4)
    } // R_OK
    #[cfg(not(unix))]
    {
        fs::File::open(path).map(drop)
    }
}

pub fn probe(path: &Path) -> State {
    #[cfg(unix)]
    if let Err(err) = access_check(path, 4 | 1) {
        // R_OK | X_OK
        return failure(path, &err);
    }
    match fs::read_dir(path).and_then(|mut it| it.next().transpose()) {
        Ok(_) => State::Ready,
        Err(err) => failure(path, &err),
    }
}
fn contains(conf: &Value, key: &str, name: &str) -> bool {
    conf[key]
        .as_array()
        .is_some_and(|a| a.iter().any(|item| item == name))
}
pub fn enabled(conf: &Value, id: &str) -> bool {
    let (kind, name) = id.split_once('|').unwrap_or((id, ""));
    match kind {
        "logs" => conf["days"] != 0 && !contains(conf, "noLogs", name),
        "project" => conf["skills"] != false && conf["project"] != false,
        "skills" => {
            conf["skills"] != false
                && !contains(conf, "noDirs", name)
                && (name != "源码库" || conf["project"] != false)
        }
        "folder" => {
            contains(conf, "roots", name)
                && !contains(conf, "disabledRoots", name)
                && !contains(conf, "noDirs", "自定义")
        }
        _ => false,
    }
}

#[derive(Clone, Debug)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub paths: Vec<PathBuf>,
    pub state: State,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub sources: Vec<Source>,
    pub skills: usize,
    /// Eligible log files. Not necessarily distinct conversations.
    pub sessions: usize,
    /// Distinct conversations when every selected file has a current cache row.
    pub cached_sessions: Option<usize>,
    readable: Value,
    stale: bool,
}
impl Report {
    pub fn issues(&self) -> impl Iterator<Item = &Source> {
        self.sources.iter().filter(|s| s.state.issue())
    }
    pub fn find(&self, id: &str) -> Option<&Source> {
        self.sources.iter().find(|s| s.id == id)
    }
    pub fn partially_readable(&self, id: &str) -> bool {
        self.find(id).is_some_and(|s| s.state.issue())
            && self.readable[id]
                .as_array()
                .is_some_and(|roots| !roots.is_empty())
    }
    pub fn stale(&self) -> bool {
        self.stale
    }
    pub fn readable(&self) -> Value {
        self.readable.clone()
    }
}

/// Pre-0.4.1 stores have no per-root evidence. Only infer previously seen sources.
pub fn legacy(skills: &[Value], sessions: &[Value]) -> Value {
    let mut result = json!({});
    for l in skills
        .iter()
        .flat_map(|s| s["locations"].as_array().into_iter().flatten())
    {
        let name = text(&l["agent"]);
        if matches!(text(&l["scope"]), "项目" | "源码") {
            // The project switch is independent of the same agent's personal
            // directory. Turning it off must not report a revoked personal root.
            result["project"] = json!([]);
        } else if name == "自定义" {
            // Older rows stored the installation path only. The old scanner
            // descended at most five levels below a selected directory.
            for p in Path::new(text(&l["path"])).ancestors().take(6) {
                result[format!("folder|{}", p.display())] = json!([]);
            }
        } else {
            result[format!("skills|{name}")] = json!([]);
        }
    }
    for r in sessions {
        result[format!("logs|{}", text(&r["agent"]))] = json!([])
    }
    result
}

// Track independent root checks. An accessible optional root must never hide
// failure of a different root previously used by the same Agent.
pub(crate) struct Tracker<'a> {
    pub config: &'a Value,
    prior: &'a Value,
    report: Report,
}
impl<'a> Tracker<'a> {
    pub fn new(config: &'a Value, prior: &'a Value) -> Self {
        Self {
            config,
            prior,
            report: Report {
                readable: json!({}),
                ..Report::default()
            },
        }
    }
    pub fn root(&mut self, id: &str, path: &Path) -> bool {
        let mut state = if enabled(self.config, id) {
            probe(path)
        } else {
            State::Off
        };
        let hash = || catalog::key(&path.to_string_lossy());
        if state == State::Missing
            && (id.starts_with("folder|") || contains(self.prior, id, &hash()))
        {
            state = State::Moved
        }
        if state == State::Ready {
            let entry = &mut self.report.readable[id];
            if entry.is_null() {
                *entry = json!([])
            }
            let list = entry.as_array_mut().unwrap();
            let key = hash();
            if !list.iter().any(|x| x == &key) {
                list.push(json!(key));
            }
        }
        self.record(id, path, state);
        state == State::Ready
    }
    pub fn record(&mut self, id: &str, path: &Path, mut state: State) {
        if state.issue() {
            // A user may explicitly accept a partial reindex. Remember which
            // branch was skipped so it does not trigger a fresh revocation on
            // every launch while a second root is still available.
            let hash = catalog::key(&path.to_string_lossy());
            let blocked = &mut self.report.readable["_restricted"][id];
            if blocked.is_null() {
                *blocked = json!([]);
            }
            let list = blocked.as_array_mut().unwrap();
            if !list.iter().any(|v| v == &hash) {
                list.push(json!(hash));
            }
            if !self.prior[id].is_null() && !contains(&self.prior["_restricted"], id, &hash) {
                self.report.stale = true;
                if state == State::Denied {
                    state = State::Lost;
                }
            }
        }
        if let Some(row) = self.report.sources.iter_mut().find(|s| s.id == id) {
            if matches!(state, State::Missing | State::Off) {
                return;
            }
            if row.state == State::Missing {
                row.paths.clear()
            }
            if !row.paths.iter().any(|p| p == path) {
                row.paths.push(path.to_owned())
            }
            if !row.state.issue() && (state.issue() || row.state != State::Ready) {
                row.path = path.to_owned();
                row.state = state;
            }
            return;
        }
        let name = match id.split_once('|') {
            Some(("folder", _)) => catalog::name(path),
            Some((_, name)) => name,
            None => "项目目录",
        };
        self.report.sources.push(Source {
            id: id.to_owned(),
            name: name.to_owned(),
            path: path.to_owned(),
            paths: vec![path.to_owned()],
            state,
        })
    }
    pub fn error(&mut self, id: &str, path: &Path, err: &io::Error) {
        let state = failure(path, err);
        if state != State::Missing {
            self.record(id, path, state)
        }
    }
    pub fn walk(
        &mut self,
        id: &str,
        root: &Path,
        entry: walkdir::Result<walkdir::DirEntry>,
    ) -> Option<walkdir::DirEntry> {
        match entry {
            Ok(e) => Some(e),
            Err(error) => {
                let path = error.path().unwrap_or(root);
                if let Some(io) = error.io_error() {
                    self.error(id, path, io)
                } else {
                    self.record(id, path, State::Error)
                }
                None
            }
        }
    }
    pub fn problems(&self) -> Vec<String> {
        self.report
            .issues()
            .map(|s| format!("{} · {}", s.name, s.state.label()))
            .collect()
    }
    pub fn finish(mut self) -> Report {
        for row in &mut self.report.sources {
            if !self.prior[&row.id].is_null() && row.state == State::Missing {
                row.state = State::Moved;
                self.report.stale = true
            }
        }
        self.report
    }
}

/// Inspect metadata only. No transcript content, skill body or package hashes
/// are read for the estimate. Log file counts may include duplicate sessions.
pub fn inspect(home: &Path, data: &Path, conf: &Value, previous: &Value) -> Report {
    collect(home, data, conf, previous, true).3
}

pub type Discovery = (Vec<Value>, Vec<String>, Vec<logreaders::Source>, Report);

pub fn discover(home: &Path, data: &Path, conf: &Value, previous: &Value) -> Discovery {
    collect(home, data, conf, previous, false)
}
fn collect(home: &Path, data: &Path, conf: &Value, previous: &Value, preview: bool) -> Discovery {
    let mut tracker = Tracker::new(conf, previous);
    let (rows, issues) = catalog::collect(home, data, &mut tracker, preview);
    let files = logreaders::collect(home, &mut tracker);
    let mut report = tracker.finish();
    report.sessions = files.len();
    let mut names = HashMap::new();
    if preview {
        if files.is_empty() {
            report.cached_sessions = Some(0);
        }
        if (!rows.is_empty() || !files.is_empty())
            && let Ok(db) = Connection::open_with_flags(
                data.join("index.sqlite3"),
                OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            && db
                .busy_timeout(std::time::Duration::from_millis(40))
                .is_ok()
            && let Ok(tx) = db.unchecked_transaction()
        {
            if !rows.is_empty() {
                names = cached_names(&tx).unwrap_or_default();
            }
            report.cached_sessions = cached_sessions(&tx, &files);
        }
    }
    report.skills = rows
        .iter()
        .map(|v| {
            names
                .get(text(&v["id"]))
                .map_or_else(|| text(&v["slug"]), String::as_str)
        })
        .collect::<HashSet<_>>()
        .len();
    (rows, issues, files, report)
}

fn cached_names(db: &Connection) -> rusqlite::Result<HashMap<String, String>> {
    let mut query = db.prepare(
        "SELECT json_extract(value,'$.id'), json_extract(value,'$.slug')
        FROM meta, json_each(meta.data) WHERE meta.key='catalog'",
    )?;
    query
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}
fn cached_sessions(db: &Connection, files: &[logreaders::Source]) -> Option<usize> {
    if files.is_empty() {
        return Some(0);
    }
    let mut query = db
        .prepare(
            "SELECT CASE WHEN info<>'' THEN json_extract(info,'$.id') END
         FROM logs WHERE path=?1 AND stamp IN (?2,?2||'#empty') AND error IS NULL",
        )
        .ok()?;
    let mut ids = HashSet::new();
    for file in files {
        let id: Option<String> = query
            .query_row(params![file.path.to_string_lossy(), file.stamp()], |row| {
                row.get(0)
            })
            .ok()?;
        if let Some(id) = id {
            ids.insert(id);
        }
    }
    Some(ids.len())
}

/// Absence of a recorded event is useful only within a verifiable observation
/// window. An unrelated disabled client does not invalidate this installation.
pub fn covered(ds: &crate::store::Dataset, agent: &str, cutoff: i64) -> bool {
    let status = &ds.status;
    let health = &status["coverage"][agent];
    logreaders::READERS.contains(&agent)
        && ["logs", "skills"].iter().all(|kind| {
            let id = format!("{kind}|{agent}");
            enabled(&ds.config, &id)
                && !contains(status, "restricted", &id)
                && status["readable"][&id]
                    .as_array()
                    .is_some_and(|v| !v.is_empty())
                && status["readable"]["_restricted"][&id].is_null()
        })
        && health["indexed"].as_u64().unwrap_or_default() > 0
        && ["damaged", "unknown", "unreadable", "retained"]
            .iter()
            .all(|k| health[k].as_u64().unwrap_or_default() == 0)
        && status["failures"][agent].as_u64().unwrap_or_default() == 0
        && status["gaps"][agent].as_i64().unwrap_or_default() <= cutoff
}
