//! Read-only session readers. Only structured calls, receipts and metadata are retained.
//! Never execute shell code, open paths mentioned by the log or persist transcript text.

use crate::{
    access::{State, Tracker},
    catalog::{key, redact},
};
use anyhow::Result;
use chrono::DateTime;
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    sync::LazyLock,
    time::UNIX_EPOCH,
};
use walkdir::WalkDir;
pub mod dialog;
mod observation;
mod snapshot;
pub mod titles;
mod usage;
use usage::{Provider, Usage};

#[derive(Clone, Debug)]
pub struct Source {
    pub path: PathBuf,
    pub agent: String,
    pub format: String,
    pub mtime: f64,
    pub size: u64,
}
impl Source {
    pub(crate) fn matches_session(&self, sid: &str, old_stamp: &str, new_stamp: &str) -> bool {
        // Without a native ID the session key is path-based. A replacement
        // at that path cannot inherit another session's manual annotations.
        if key(&format!("{}/{}", self.agent, self.fallback_id())) != sid {
            return true;
        }
        let Some(id) = old_stamp
            .strip_prefix("native-5/")
            .and_then(|s| s.split('/').nth(2))
        else {
            return false;
        };
        id != "?" && new_stamp.split('/').nth(3) == Some(id)
    }

    fn fallback_id(&self) -> String {
        format!(
            "{:x}",
            Sha256::digest(self.path.to_string_lossy().as_bytes())
        )[..24]
            .into()
    }
}

pub(crate) struct IndexedSource {
    pub source: Source,
    pub stamp: String,
    pub info: String,
    pub error: Option<String>,
}

// Replay and targeted repair must agree on identity and access. Only repair
// can select a retained row, and neither accepts ambiguous duplicate logs.
pub(crate) fn scoped_source(
    db: &crate::store::Store,
    ds: &crate::store::Dataset,
    row: &Value,
    repair: bool,
) -> Result<IndexedSource> {
    use crate::{access, store};
    use anyhow::{Context, ensure};
    let agent = text(&row["agent"]);
    let id = text(&row["id"]);
    ensure!(
        ds.config["days"] != 0
            && db.setup_state()? == "ready"
            && (repair || !ds.retained.contains(id))
            && access::enabled(&ds.config, &format!("logs|{agent}")),
        "会话来源未启用或不可读"
    );
    let conn = db.db()?;
    let mut query = conn.prepare(
        "SELECT path,stamp,info,error FROM logs WHERE json_valid(info) AND json_extract(info,'$.id')=?1",
    )?;
    let mut matched = None;
    let mut recorded = query.query([id])?;
    while let Some(record) = recorded.next()? {
        let error = record.get::<_, Option<String>>(3)?;
        if error.is_some() != ds.retained.contains(id) {
            continue;
        }
        let raw = record.get::<_, String>(2)?;
        let info: Value = serde_json::from_str(&raw)?;
        if ["agent", "format", "turns", "events", "parent", "created"]
            .iter()
            .all(|k| info[*k] == row[*k])
        {
            // Activity time can come from filesystem mtime. Copying a file can
            // change it, so it may invalidate a match but cannot break a tie.
            ensure!(
                matched.is_none() && info["time"] == row["time"],
                "无法唯一确认会话来源"
            );
            matched = Some((
                record.get::<_, String>(0)?,
                record.get::<_, String>(1)?,
                raw,
                error,
            ));
        }
    }
    // Never open a path from the database. Locate the matching regular file
    // under a currently authorized transcript root, within the time window.
    let (path, stamp, info, error) = matched.context("无法唯一确认会话来源")?;
    let files = collect_matching(
        &db.home,
        &mut Tracker::new(&ds.config, &Value::Null),
        Some(Path::new(&path)),
        |a, root| a == agent && titles::plain(&db.home, root),
    );
    let src = files
        .into_iter()
        .find(|src| src.path.to_string_lossy() == path && src.format == row["format"])
        .context("未找到原始会话")?;
    ensure!(
        titles::plain(&db.home, &src.path) && store::regular(&src.path)?.len() == src.size,
        "会话日志已变动"
    );
    Ok(IndexedSource {
        source: src,
        stamp,
        info,
        error,
    })
}

pub const READERS: &[&str] = &[
    "Codex",
    "DeepSeek Harness",
    "FreeHand",
    "Pi",
    "Hanako",
    "OpenClaw",
    "Claude Code",
    "GitHub Copilot",
];

// The path prefix names a transcript directory. The component pattern restricts
// traversal beneath it, e.g. do not descend into installed packages in profiles.
const ROOTS: &[(&str, &str, &str, &str)] = &[
    ("Codex", "codex", ".codex/sessions", "**"),
    ("Codex", "codex", ".codex/archived_sessions", ""),
    ("DeepSeek Harness", "dsh", ".dsh/sessions", "*/*"),
    ("DeepSeek Harness", "dsh", ".dsh/profiles", "*/sessions/*/*"),
    ("FreeHand", "freehand", ".freehand/sessions", "*/log"),
    ("Pi", "pi", ".pi/agent/sessions", "**"),
    ("Hanako", "pi", ".hanako/agents", "*/sessions"),
    ("Hanako", "pi", ".hanako/agents", "*/subagent-sessions/*"),
    ("OpenClaw", "pi", ".openclaw/agents", "*/sessions"),
    ("Claude Code", "claude", ".claude/projects", "**"),
    (
        "Claude Code",
        "claude",
        "Library/Application Support/Claude/local-agent-mode-sessions",
        "*/*/*/.claude/projects/**",
    ),
    (
        "Claude Code",
        "claude",
        "AppData/Roaming/Claude/local-agent-mode-sessions",
        "*/*/*/.claude/projects/**",
    ),
    (
        "Claude Code",
        "claude",
        ".config/Claude/local-agent-mode-sessions",
        "*/*/*/.claude/projects/**",
    ),
    ("GitHub Copilot", "copilot", ".copilot/session-state", "*"),
];

pub fn discover(home: &Path, days: i64) -> Vec<Source> {
    discover_scoped(home, &json!({"days":days}))
}

pub fn discover_scoped(home: &Path, conf: &Value) -> Vec<Source> {
    collect(home, &mut Tracker::new(conf, &Value::Null))
}

pub(crate) fn collect(home: &Path, tracker: &mut Tracker<'_>) -> Vec<Source> {
    collect_matching(home, tracker, None, |_, _| true)
}

fn collect_matching(
    home: &Path,
    tracker: &mut Tracker<'_>,
    target: Option<&Path>,
    include: impl Fn(&str, &Path) -> bool,
) -> Vec<Source> {
    let days = tracker.config["days"].as_i64().unwrap_or(30);
    // Discovery uses the file's local modification date. It only sets the
    // reading scope, never the occurrence time of events inside the file.
    let window = crate::evidence::Window::ending(chrono::Local::now().date_naive(), days);
    let mut sources = Vec::new();
    for &(agent, format, root, pattern) in ROOTS {
        let id = format!("logs|{agent}");
        let path = home.join(root);
        if target.is_some_and(|file| !file.starts_with(&path))
            || !include(agent, &path)
            || !tracker.root(&id, &path)
        {
            continue;
        }
        if crate::catalog::linked(&path).unwrap_or(true) {
            tracker.record(&id, &path, State::Error);
            continue;
        }
        let mut parts: Vec<_> = pattern.split('/').filter(|s| !s.is_empty()).collect();
        let recursive = parts.last() == Some(&"**");
        if recursive {
            parts.pop();
        }
        let walk = WalkDir::new(&path)
            .follow_root_links(false)
            .into_iter()
            .filter_entry(|e| {
                // Replay reuses the normal scope and filename checks, but
                // never needs to stat every unrelated file in the index.
                if target.is_some_and(|file| !file.starts_with(e.path())) {
                    return false;
                }
                if e.depth() == 0 || !e.file_type().is_dir() {
                    return true;
                }
                match parts.get(e.depth() - 1) {
                    Some(&"*") => true,
                    Some(&name) => e.file_name() == name,
                    None => recursive,
                }
            });
        for entry in walk {
            let Some(e) = tracker.walk(&id, &path, entry) else {
                continue;
            };
            if !e.file_type().is_file() || e.depth() <= parts.len() {
                continue;
            }
            let name = e.file_name().to_string_lossy();
            let plain = name
                .strip_suffix(".zstd")
                .or_else(|| name.strip_suffix(".zst"))
                .unwrap_or(&name);
            let matched = match format {
                "codex" => plain.ends_with(".jsonl"),
                "dsh" => plain.starts_with("session.v") && plain.ends_with(".jsonl"),
                "freehand" => name == "journal.jsonl",
                "copilot" => name == "events.jsonl",
                _ => name.ends_with(".jsonl"),
            };
            if !matched {
                continue;
            }
            // On Windows WalkDir caches the directory entry's length, which
            // can lag behind appends until the writer closes its handle.
            // Use the same no-follow stat as replay, even for active logs.
            let meta = match e.path().symlink_metadata() {
                Ok(m) if m.is_file() && !crate::catalog::linked_meta(&m) => m,
                Ok(_) => {
                    tracker.record(&id, e.path(), State::Error);
                    continue;
                }
                Err(error) => {
                    tracker.error(&id, e.path(), &error);
                    continue;
                }
            };
            let Some(mtime) = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            else {
                continue;
            };
            if window.start.is_some_and(|start| {
                crate::evidence::local_day(mtime.as_secs_f64()).is_none_or(|d| d < start)
            }) {
                continue;
            }
            // The log may have a more restrictive ACL than its directory.
            if let Err(err) = crate::access::readable_file(e.path()) {
                tracker.error(&id, e.path(), &err);
                continue;
            }
            sources.push(Source {
                path: e.into_path(),
                agent: agent.into(),
                format: format.into(),
                mtime: mtime.as_secs_f64(),
                size: meta.len(),
            });
        }
    }
    sources.sort_unstable_by(|a, b| {
        b.mtime
            .total_cmp(&a.mtime)
            .then_with(|| a.path.cmp(&b.path))
    });
    sources
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn first<'a>(v: &'a Value, names: &[&str]) -> &'a str {
    names
        .iter()
        .map(|&n| text(&v[n]))
        .find(|s| !s.is_empty())
        .unwrap_or("")
}
fn array(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn stamp(v: &Value) -> Option<f64> {
    if let Some(number) = v.as_f64().filter(|n| n.is_finite() && *n > 0.0) {
        return Some(if number > 1e11 {
            number / 1000.0
        } else {
            number
        });
    }
    DateTime::parse_from_rfc3339(text(v))
        .ok()
        .map(|d| d.timestamp_micros() as f64 / 1e6)
}
fn basename(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
}
fn slug(s: &str) -> bool {
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\w[\w.:-]*$").unwrap());
    s.chars().count() <= 128 && NAME.is_match(s) && redact(s) == s
}
fn path_skill(path: &str) -> Option<&str> {
    let mut parts = path.rsplit(['/', '\\']);
    if !parts.next()?.eq_ignore_ascii_case("SKILL.md") {
        return None;
    }
    let name = parts.next()?;
    if parts.any(|s| matches!(s, "skills" | "builtin_skills")) {
        Some(name)
    } else {
        None
    }
}

fn shell_read(words: &[String], results: &mut Vec<String>) {
    if words.len() < 2 {
        return;
    }
    let op = basename(&words[0]).to_ascii_lowercase();
    match op.as_str() {
        "sed" => {
            static RANGE: LazyLock<Regex> =
                LazyLock::new(|| Regex::new(r"^\d+(?:,(?:\d+|\$))?p$").unwrap());
            if !words[1..words.len() - 1].iter().any(|s| RANGE.is_match(s)) {
                return;
            }
        }
        "cat" | "head" | "tail" | "bat" | "nl" | "less" | "more" | "get-content" | "gc"
        | "type" => (),
        _ => return,
    }
    for word in &words[1..] {
        if let Some(name) = path_skill(word) {
            results.push(name.to_owned());
        }
    }
}

// Small literal-only tokenizer. Split command separators outside quotes, retain
// Windows path separators, and reject substitutions, heredocs and writes.
fn shell(command: &str, results: &mut Vec<String>) {
    if command.len() > 48000
        || !command.contains("SKILL.md")
        || ["<<", ">", "`", "$(", "||", "\\\n", "function "]
            .iter()
            .any(|s| command.contains(s))
    {
        return;
    }
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut chars = command.chars().chain(['\n']).peekable();
    let mut skip = None;
    while let Some(ch) = chars.next() {
        if skip == Some('#') && ch != '\n' {
            continue;
        }
        if ch == '\\'
            && quote != Some('\'')
            && chars.peek().is_some_and(|v| matches!(v, ' ' | '\"' | '\''))
        {
            word.push(chars.next().unwrap());
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                word.push(ch);
            }
        } else if matches!(ch, '\'' | '"') {
            quote = Some(ch);
        } else if ch.is_whitespace() || matches!(ch, ';' | '|' | '&' | '#') {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            if matches!(ch, ';' | '\n' | '|' | '&' | '#') {
                // Parse quoted ranges on the right of a pipe (e.g. sed '1p;4p')
                // without treating them as extra shell commands.
                if skip.is_none() {
                    shell_read(&words, results);
                }
                words.clear();
                skip = matches!(ch, '|' | '#').then_some(ch);
            }
        } else {
            word.push(ch);
        }
    }
}

fn exec_commands(js: &str, results: &mut Vec<String>) {
    if js.len() > 64000 || !js.contains("exec_command") || !js.contains("SKILL.md") {
        return;
    }
    static CALL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"(?:^|[\n;])\s*(?:(?:var|let|const)\s+\w+\s*=\s*)?(?:text\(\s*)?\(*\s*await\s+tools\.exec_command\(\s*\{\s*["']?cmd["']?\s*:\s*["'`]"#
    ).unwrap()
    });
    let js = js.trim_start();
    let mut from = 0;
    while let Some(found) = CALL.find_at(js, from) {
        if from == 0 && found.start() != 0 {
            break;
        }
        let quote = js.as_bytes()[found.end() - 1];
        let mut escape = false;
        let close = js.as_bytes()[found.end()..].iter().position(|&c| {
            if escape {
                escape = false;
                return false;
            }
            if c == b'\\' {
                escape = true;
            }
            c == quote
        });
        let Some(len) = close else { break };
        let literal = &js[found.end()..found.end() + len];
        from = found.end() + len + 1;
        if !js[from..].trim_start().starts_with([',', '}'])
            || (quote == b'`' && literal.contains("${"))
        {
            continue;
        }
        let command = literal
            .replace(r"\n", "\n")
            .replace("\\\"", "\"")
            .replace("\\'", "'")
            .replace("\\\\", "\\");
        shell(&command, results);
    }
}

fn skills(name: &str, args: &Value) -> (Vec<String>, bool) {
    let name = name.to_ascii_lowercase();
    let mut matches = Vec::new();
    if name == "exec" {
        exec_commands(text(args), &mut matches);
        return (matches, false);
    }
    if !matches!(
        name.as_str(),
        "skill"
            | "load_skill"
            | "activate_skill"
            | "skill_view"
            | "read"
            | "read_file"
            | "readfile"
            | "view"
            | "bash"
            | "shell"
            | "exec_command"
            | "shell_command"
            | "run_in_terminal"
    ) {
        return (matches, false);
    }
    let parsed;
    let values = if let Some(v) = args.as_str() {
        parsed = serde_json::from_str::<Value>(v).unwrap_or(Value::Null);
        &parsed
    } else {
        args
    };
    match name.as_str() {
        "skill" | "load_skill" | "activate_skill" | "skill_view" => {
            matches.push(first(values, &["skill", "name", "skill_name"]).into());
            return (matches, true);
        }
        "read" | "read_file" | "readfile" | "view" => {
            if let Some(s) = path_skill(first(values, &["file_path", "path", "filePath"])) {
                matches.push(s.into());
            }
        }
        _ => {
            let cmd = values.get("cmd").unwrap_or(&values["command"]);
            if let [_, flag, script] = array(cmd) {
                if matches!(text(flag), "-c" | "-lc" | "-Command") {
                    shell(text(script), &mut matches);
                }
            } else {
                shell(text(cmd), &mut matches);
            }
        }
    }
    (matches, false)
}

#[derive(Default)]
struct Record {
    id: String,
    parent: String,
    project: String,
    model: String,
    created: Option<f64>,
    last: Option<f64>,
    usage: Usage,
    named: HashSet<String>,
    turns: usize,
    line: usize,
    valid: bool,
    fork: bool,
    own: bool,
    skip: bool,
    events: Vec<Value>,
    pending: HashMap<String, Vec<(usize, bool)>>,
    seen: HashSet<String>,
}

impl Record {
    fn meta(&mut self, id: &str, cwd: &str, created: Option<f64>, parent: &str) {
        self.valid = true;
        self.id = id.to_owned();
        self.parent = parent.to_owned();
        let user = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        if !cwd.is_empty() && user.as_deref() != Some(cwd.as_ref()) {
            self.project = redact(&basename(cwd).chars().take(100).collect::<String>());
        }
        self.created = created;
    }
    fn model(&mut self, name: &str) {
        if !name.is_empty() {
            self.model = name.chars().take(96).collect();
        }
    }
    fn call(&mut self, id: &str, name: &str, args: &Value, time: Option<f64>, meta: &Value) {
        let (items, native) = skills(name, args);
        let mut seen = HashSet::new();
        for item in items {
            if !slug(&item) || !seen.insert(item.clone()) {
                continue;
            }
            if !id.is_empty() {
                if !self.seen.insert(format!("{id}\0{item}")) {
                    continue;
                }
                self.pending
                    .entry(id.into())
                    .or_default()
                    .push((self.events.len(), native));
            }
            self.event(
                &item,
                if native { "requested" } else { "inferred" },
                time,
                meta,
            );
        }
    }
    fn finish(mut self, src: &Source) -> Option<Value> {
        if !self.valid || (src.format == "dsh" && self.turns == 0) {
            return None;
        }
        if self.fork && !self.own {
            self.clear_inherited();
        }
        if self.id.is_empty() {
            self.id = src.fallback_id();
        }
        let hash = |id: &str| key(&format!("{}/{}", src.agent, id));
        let parent = if self.parent.is_empty() {
            String::new()
        } else {
            hash(&self.parent)
        };
        if self.model.is_empty() {
            self.model = "未知模型".into();
        }
        if self.project.is_empty() {
            self.project = "本地".into();
        }
        observation::recovery(&mut self.events);
        let (tokens, usage) = self.usage.finish();
        let elapsed = observation::elapsed(self.created, self.last).filter(|ms| *ms > 0);
        Some(
            json!({"agent":src.agent, "format":src.format, "id":hash(&self.id), "parent":parent,
                    "project":self.project, "time":self.last.or(self.created).unwrap_or(src.mtime),
                    "activitySource": if self.last.is_some() {"event"} else if self.created.is_some() {"created"} else {"mtime"},
                    "model":redact(&self.model), "tokens":tokens, "turns":self.turns.max(1),
                    "usage":usage,"created":self.created,"elapsedMs":elapsed,"elapsedSource":elapsed.map(|_|"thread_span"),
                    "events":self.events}),
        )
    }
}

fn codex_success(output: &Value) -> Option<bool> {
    static EXIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?:Process exited with code |"exit_code"\s*:\s*)(-?\d+)"#).unwrap()
    });
    static META: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:^|\n)---\r?\n(?:name|description):").unwrap());
    let sample: String = if output.is_array() {
        array(output)
            .iter()
            .take(4)
            .map(|v| text(&v["text"]).chars().take(2048).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
            .chars()
            .take(2048)
            .collect()
    } else {
        text(output).chars().take(2048).collect()
    };
    let mut passed = None;
    for c in EXIT.captures_iter(&sample) {
        if &c[1] != "0" {
            return Some(false);
        }
        passed = Some(true);
    }
    passed.or_else(|| META.is_match(&sample).then_some(true))
}

fn codex(r: &mut Record, row: &Value) {
    let p = &row["payload"];
    let ts = stamp(&row["timestamp"]);
    match text(&row["type"]) {
        "session_meta" if !r.valid => {
            // Forked logs repeat the parent header. Only the first one identifies this file.
            let sub = &p["source"]["subagent"];
            if sub["other"] == "guardian" {
                r.skip = true;
                return;
            }
            let parent = [
                &p["parent_thread_id"],
                &sub["thread_spawn"]["parent_thread_id"],
                &p["forked_from_id"],
            ]
            .into_iter()
            .map(text)
            .find(|s| !s.is_empty())
            .unwrap_or("");
            r.meta(
                first(p, &["id", "session_id"]),
                text(&p["cwd"]),
                stamp(&p["timestamp"]).or(ts),
                parent,
            );
            r.fork = !text(&p["forked_from_id"]).is_empty();
        }
        "turn_context" => r.model(text(&p["model"])),
        "event_msg" => match text(&p["type"]) {
            "task_started" => {
                if r.fork && !r.own {
                    // Discard inherited events until the first turn whose usage is
                    // attributed to this thread. Keep its calls before the receipt.
                    r.clear_inherited();
                }
                r.begin();
                r.last = ts.or(r.last);
            }
            "task_complete" => r.last = ts.or(r.last),
            "user_message" => r.selection(text(&p["message"])),
            "token_count" if !r.own => {
                r.usage
                    .snapshot(&p["info"]["total_token_usage"], "codex.cumulative");
            }
            _ => (),
        },
        "token_usage_record" if p["thread_id"].as_str() == Some(r.id.as_str()) => {
            if !r.own {
                if r.fork {
                    r.turns = 1;
                }
                r.usage = Usage::default();
            }
            r.own = true;
            r.last = ts.or(r.last);
            if p["thread_token_usage"].is_object() {
                r.usage.snapshot(&p["thread_token_usage"], "codex.thread");
            } else if p["usage"].is_object() && !text(&p["response_id"]).is_empty() {
                r.usage
                    .message(Provider::Codex, text(&p["response_id"]), &p["usage"]);
            }
        }
        "response_item" => {
            r.last = ts.or(r.last);
            let id = text(&p["call_id"]);
            match text(&p["type"]) {
                "function_call" | "custom_tool_call" => r.call(
                    id,
                    text(&p["name"]),
                    p.get("input").unwrap_or(&p["arguments"]),
                    ts,
                    p,
                ),
                "function_call_output" | "custom_tool_call_output"
                    if r.pending.contains_key(id) =>
                {
                    r.result(id, codex_success(&p["output"]), ts, p)
                }
                "message" if p["role"] == "user" => {
                    static BLOCK: LazyLock<Regex> = LazyLock::new(|| {
                        Regex::new(
                        r"^\s*<skill>\s*<name>([\w.:-]+)</name>\s*<path>[^<]+[/\\]SKILL\.md</path>").unwrap()
                    });
                    for block in array(&p["content"]) {
                        let contents = text(&block["text"]);
                        if contents.trim_end().ends_with("</skill>")
                            && let Some(c) = BLOCK.captures(contents)
                            && slug(&c[1])
                        {
                            r.event(&c[1], "loaded", ts, block);
                        } else if block["type"] == "input_text" {
                            r.selection(contents);
                        }
                    }
                }
                _ => (),
            }
        }
        _ => (),
    }
}

fn dsh(r: &mut Record, row: &Value) {
    let (k, d, ts) = (text(&row["type"]), &row["data"], stamp(&row["time"]));
    match k {
        "session" => {
            r.meta(
                text(&row["id"]),
                text(&row["cwd"]),
                stamp(&row["createdAt"]),
                basename(text(&row["parentSession"])),
            );
            r.skip = row["isSeeded"] == true;
        }
        "session/end-seed" if (d["inherited"] == true || r.skip) => {
            r.skip = false;
            r.clear_inherited();
        }
        "model/selection" | "request/context" => r.model(text(&d["model"])),
        "subagent/descriptor" => r.model(text(&d["agentModel"])),
        _ if !r.skip => {
            r.last = ts.or(r.last);
            match k {
                "turn/start" => r.begin(),
                "user/message" => r.selection_parts(&d["content"]),
                "assistant/message" => {
                    r.model(text(&d["message"]["model"]));
                    r.usage
                        .message(Provider::Dsh, text(&d["message"]["id"]), &d["usage"]);
                }
                "tool/call" => r.call(text(&d["callId"]), text(&d["name"]), &d["arguments"], ts, d),
                "tool/result" => {
                    let m = &d["message"];
                    r.result(
                        text(&m["toolCallId"]),
                        m["isError"].as_bool().map(|v| !v),
                        ts,
                        &d["meta"],
                    );
                }
                _ => (),
            }
        }
        _ => (),
    }
}

fn freehand(r: &mut Record, row: &Value) {
    let ts = stamp(&row["ts"]);
    r.last = ts.or(r.last);
    match text(&row["kind"]) {
        "user" => {
            r.valid = true;
            if r.turns == 0 {
                r.created = r.created.or(ts);
            }
            r.begin();
            r.selection(text(&row["text"]));
        }
        "model_call" => {
            r.model(text(&row["model"]));
            r.usage
                .message(Provider::FreeHand, text(&row["request_id"]), row);
        }
        // No stable IDs in the journal. A nearby success cannot prove this call ran.
        "tool_call" => r.call("", text(&row["tool"]), &row["args"], ts, row),
        _ => (),
    }
}

fn message(r: &mut Record, row: &Value, source: &Source) {
    let ts = stamp(&row["timestamp"]);
    r.last = ts.or(r.last);
    match text(&row["type"]) {
        "session" => r.meta(text(&row["id"]), text(&row["cwd"]), ts, ""),
        "model_change" => r.model(text(&row["modelId"])),
        "message" | "user" | "assistant" => {
            let id = text(&row["sessionId"]);
            if !r.valid && !id.is_empty() {
                let stem = source
                    .path
                    .file_stem()
                    .and_then(|v| v.to_str())
                    .unwrap_or("");
                let child = stem.starts_with("agent-");
                r.meta(
                    if child { stem } else { id },
                    text(&row["cwd"]),
                    ts,
                    if child { id } else { "" },
                );
            }
            let m = &row["message"];
            let blocks = array(&m["content"]);
            match text(&m["role"]) {
                "user" => {
                    if row["isMeta"] != true && !blocks.iter().any(|v| v["type"] == "tool_result") {
                        r.begin();
                        r.selection_parts(&m["content"]);
                    }
                    for v in blocks.iter().filter(|v| v["type"] == "tool_result") {
                        r.result(text(&v["tool_use_id"]), Some(v["is_error"] != true), ts, v);
                    }
                }
                "assistant" => {
                    r.model(text(&m["model"]));
                    let provider = if source.format == "claude" {
                        Provider::Claude
                    } else {
                        Provider::Pi
                    };
                    let id = m["id"].as_str().unwrap_or_else(|| text(&row["id"]));
                    r.usage.message(provider, id, &m["usage"]);
                    for v in blocks
                        .iter()
                        .filter(|v| matches!(text(&v["type"]), "tool_use" | "toolCall"))
                    {
                        r.call(
                            text(&v["id"]),
                            text(&v["name"]),
                            v.get("input").unwrap_or(&v["arguments"]),
                            ts,
                            v,
                        );
                    }
                }
                "toolResult" => r.result(
                    text(&m["toolCallId"]),
                    m["isError"].as_bool().map(|v| !v),
                    ts,
                    m,
                ),
                _ => (),
            }
        }
        _ => (),
    }
}

fn copilot(r: &mut Record, row: &Value) {
    let ts = stamp(&row["timestamp"]);
    r.last = ts.or(r.last);
    let d = &row["data"];
    match text(&row["type"]) {
        "session.start" => {
            r.meta(text(&d["sessionId"]), text(&d["context"]["cwd"]), ts, "");
            r.model(text(&d["selectedModel"]));
        }
        "user.message" => {
            r.begin();
            r.selection(text(&d["content"]));
        }
        "assistant.usage" => {
            r.model(text(&d["model"]));
            r.usage.message(Provider::Copilot, text(&d["requestId"]), d);
        }
        "tool.execution_start" => r.call(
            text(&d["toolCallId"]),
            text(&d["toolName"]),
            &d["arguments"],
            ts,
            d,
        ),
        "tool.execution_complete" => {
            r.result(text(&d["toolCallId"]), d["success"].as_bool(), ts, d)
        }
        _ => (),
    }
}

fn metadata(path: &Path) -> Option<Value> {
    let meta = path.parent()?.parent()?.join("session.json");
    let m = meta.symlink_metadata().ok()?;
    if !m.is_file() || crate::catalog::linked_meta(&m) {
        return None;
    }
    serde_json::from_reader(File::open(meta).ok()?.take(1024 * 1024)).ok()
}

pub fn parse(source: &Source) -> Result<Option<Value>> {
    Ok(inspect_with(source, || true)?.record)
}

/// Keep the decision separate from the extracted evidence. A partial file may
/// still have usable turns on first discovery, but must not replace a good copy.
pub(crate) struct Observation {
    pub kind: &'static str,
    pub record: Option<Value>,
}

fn open_log(source: &Source) -> Result<Box<dyn Read>> {
    anyhow::ensure!(source.path.symlink_metadata()?.is_file(), "文件已变动");
    let file = File::open(&source.path)?;
    Ok(match source.path.extension().and_then(|v| v.to_str()) {
        Some("zst" | "zstd") => Box::new(zstd::stream::read::Decoder::new(file)?),
        _ => Box::new(file),
    })
}

fn inspect_with(source: &Source, running: impl Fn() -> bool) -> Result<Observation> {
    let mut reader = BufReader::with_capacity(128 * 1024, open_log(source)?);
    let mut r = Record::default();
    let mut schedule = dialog::Schedule::default();
    if source.format == "freehand"
        && let Some(m) = metadata(&source.path)
    {
        r.meta(text(&m["id"]), text(&m["cwd"]), stamp(&m["created"]), "");
    }
    let mut line = Vec::new();
    let mut damaged = false;
    let mut nonempty = false;
    loop {
        anyhow::ensure!(running(), "已取消读取");
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        r.line += 1;
        let bytes = line.trim_ascii();
        if bytes.is_empty() {
            continue;
        }
        nonempty = true;
        // Validate even non-evidence records, including a half-written tail.
        // Don't persist text, error messages or invalid lines.
        let Ok(row) = serde_json::from_slice::<Value>(bytes) else {
            damaged = true;
            continue;
        };
        if !row.is_object() {
            damaged = true;
            continue;
        }
        match source.format.as_str() {
            "codex" => {
                if row["type"] == "session_meta" && !row["payload"].is_object() {
                    damaged = true;
                    continue;
                }
                codex(&mut r, &row);
                schedule.observe(&row, r.turns);
                if r.skip {
                    return Ok(Observation {
                        kind: "skipped",
                        record: None,
                    });
                }
            }
            "dsh" => dsh(&mut r, &row),
            "freehand" => freehand(&mut r, &row),
            "pi" | "claude" => message(&mut r, &row, source),
            "copilot" => copilot(&mut r, &row),
            _ => {
                return Ok(Observation {
                    kind: "unknown",
                    record: None,
                });
            }
        }
    }
    let valid = r.valid;
    let scheduled_only = !damaged && !r.fork && !r.id.is_empty() && schedule.only(r.turns);
    let mut record = if nonempty { r.finish(source) } else { None };
    if scheduled_only && let Some(row) = &mut record {
        row["scheduledOnly"] = json!(true);
    }
    let kind = if damaged {
        "damaged"
    } else if !nonempty {
        "empty"
    } else if !valid {
        "unknown"
    } else if record.is_some() {
        "indexed"
    } else {
        "skipped"
    };
    Ok(Observation { kind, record })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture(home: &Path, name: &str, rows: &[Value]) -> PathBuf {
        let path = home.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut data = Vec::new();
        for row in rows {
            serde_json::to_writer(&mut data, row).unwrap();
            data.push(b'\n');
        }
        if name.ends_with(".zst") || name.ends_with(".zstd") {
            data = zstd::encode_all(data.as_slice(), 1).unwrap();
        }
        fs::write(&path, data).unwrap();
        path
    }
    fn single(home: &Path) -> Value {
        let sources = discover(home, -1);
        assert_eq!(sources.len(), 1);
        parse(&sources[0]).unwrap().unwrap()
    }
    fn cx(kind: &str, payload: Value) -> Value {
        json!({"type":kind,"timestamp":"2026-12-01T10:10:15+08:00","payload":payload})
    }
    fn call(id: &str, cmd: &str) -> Value {
        cx(
            "response_item",
            json!({"type":"function_call","name":"exec_command","call_id":id,
           "arguments":json!({"cmd":cmd}).to_string()}),
        )
    }

    #[test]
    fn fork_retains_first_header_and_only_own_calls() {
        let dir = tempfile::tempdir().unwrap();
        fixture(
            dir.path(),
            ".codex/sessions/2026/rollout-example.jsonl.zst",
            &[
                cx(
                    "session_meta",
                    json!({"id":"child","parent_thread_id":"parent","forked_from_id":"parent",
                                      "cwd":r"C:\Users\private\demo"}),
                ),
                cx("session_meta", json!({"id":"parent"})),
                cx("event_msg", json!({"type":"task_started"})),
                call("old", "cat ~/.agents/skills/ancestor/SKILL.md"),
                cx(
                    "token_usage_record",
                    json!({"thread_id":"parent","thread_token_usage":{"total_tokens":123}}),
                ),
                cx("event_msg", json!({"type":"task_started"})),
                cx(
                    "response_item",
                    json!({"type":"custom_tool_call","name":"exec","call_id":"x",
               "input":r#"text(await tools.exec_command({cmd:"cat ~/.agents/skills/self/SKILL.md"}))"#}),
                ),
                cx(
                    "token_usage_record",
                    json!({"thread_id":"child","thread_token_usage":{"total_tokens":17}}),
                ),
                cx(
                    "response_item",
                    json!({"type":"custom_tool_call_output","call_id":"x",
                                      "output":[{"type":"text","text":"{\"exit_code\":0}"}]}),
                ),
                cx(
                    "response_item",
                    json!({"type":"function_call_output","call_id":"old","output":"Process exited with code 1"}),
                ),
            ],
        );
        let row = single(dir.path());
        assert_eq!(row["id"], key("Codex/child"));
        assert_eq!(row["parent"], key("Codex/parent"));
        assert_eq!(row["project"], "demo");
        assert_eq!(row["turns"], 1);
        assert_eq!(row["tokens"], 17);
        assert_eq!(array(&row["events"]).len(), 1);
        let e = &row["events"][0];
        assert_eq!(e["turn"], 1);
        assert_eq!(e["skill"], "self");
        assert_eq!(e["line"], 7);
        assert_eq!(e["resultLine"], 9);
        assert_eq!(e["kind"], "read");
    }

    #[test]
    fn inherited_calls_before_the_first_task_are_not_local() {
        let dir = tempfile::tempdir().unwrap();
        fixture(
            dir.path(),
            ".codex/sessions/child.jsonl",
            &[
                cx(
                    "session_meta",
                    json!({"id":"child","forked_from_id":"parent"}),
                ),
                cx("session_meta", json!({"id":"parent"})),
                call("parent-call", "cat ~/.agents/skills/inherited/SKILL.md"),
                cx("event_msg", json!({"type":"task_started"})),
                call(
                    "child-call",
                    "pwd | sed -n '1p;4p' && cat ~/.agents/skills/current/SKILL.md",
                ),
                cx("token_usage_record", json!({"thread_id":"child"})),
            ],
        );
        let row = single(dir.path());
        assert_eq!(array(&row["events"]).len(), 1);
        assert_eq!(row["events"][0]["skill"], "current");
    }

    #[test]
    fn excludes_guardian_and_unknown_locations() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fixture(root, ".codex/log/rollout.jsonl", &[json!({})]);
        fixture(
            root,
            ".dsh/profiles/test/node_modules/p/session.v4.jsonl",
            &[json!({})],
        );
        fixture(
            root,
            ".codex/archived_sessions/guardian.jsonl.zst",
            &[cx(
                "session_meta",
                json!({"id":"guardian","source":{"subagent":{"other":"guardian"}}}),
            )],
        );
        assert!(discover(root, 0).is_empty());
        let found = discover(root, 30);
        assert_eq!(found.len(), 1);
        assert!(parse(&found[0]).unwrap().is_none());
    }

    #[test]
    fn code_examples_and_messages_are_not_calls() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let cmd = "cat ~/.agents/skills/ignored/SKILL.md";
        let path = fixture(
            dir.path(),
            ".codex/sessions/example.jsonl",
            &[
                cx("session_meta", json!({"id":"s","cwd":"/home/private/demo"})),
                cx("event_msg", json!({"type":"task_started"})),
                cx(
                    "response_item",
                    json!({"type":"message","role":"user","content":[{"text":cmd}]}),
                ),
                cx(
                    "response_item",
                    json!({"type":"custom_tool_call","name":"exec",
                "input":"const example = `\nawait tools.exec_command({cmd:'cat ~/.agents/skills/ignored/SKILL.md'})\n`"}),
                ),
                call(
                    "a",
                    "python3 - <<'PY'\ncat ~/.agents/skills/ignored/SKILL.md\nPY",
                ),
                call("b", "ls ~/.agents/skills/ignored/SKILL.md"),
                call("c", "cat ~/.agents/skills/ignored/SKILL.md >file"),
                call(
                    "d",
                    "echo 'test;cat ~/.agents/skills/ignored/SKILL.md; test'",
                ),
                call("e", "cat ~/.agents/skills/ignored/SKILL.md.test"),
            ],
        );
        fs::OpenOptions::new()
            .append(true)
            .open(path)
            .unwrap()
            .write_all(b"{\"type\":\"session_meta\",")
            .unwrap();
        let row = single(dir.path());
        assert!(array(&row["events"]).is_empty());
        assert!(!row.to_string().contains("ignored"));
        assert!(!row.to_string().contains("private"));
    }

    #[test]
    fn failed_request_and_native_injection_are_distinct() {
        let dir = tempfile::tempdir().unwrap();
        fixture(
            dir.path(),
            ".codex/sessions/example.jsonl",
            &[
                cx("session_meta", json!({"id":"id"})),
                cx("event_msg", json!({"type":"task_started"})),
                call("x", "sed -n '1,80p' ~/.codex/skills/example/SKILL.md"),
                cx(
                    "response_item",
                    json!({"type":"function_call_output","call_id":"x","output":"Process exited with code 1"}),
                ),
                cx(
                    "response_item",
                    json!({"type":"message","role":"user","content":[
                {"text":"<skill>\n<name>native</name>\n<path>/x/SKILL.md</path>\n</skill>"}]}),
                ),
            ],
        );
        let row = single(dir.path());
        assert_eq!(row["events"][0]["failed"], true);
        assert_eq!(row["events"][0]["kind"], "requested");
        assert_eq!(row["events"][1]["kind"], "loaded");
    }

    #[test]
    fn deepseek_excludes_seed_and_pairs_by_id() {
        let dir = tempfile::tempdir().unwrap();
        fixture(
            dir.path(),
            ".dsh/profiles/p/sessions/work/sid/session.v4.jsonl.zstd",
            &[
                json!({"type":"session","id":"sid","createdAt":1700000000000_u64,"isSeeded":true}),
                json!({"type":"turn/start"}),
                json!({"type":"tool/call","data":{"callId":"ignored","name":"skill","arguments":{"name":"skip"}}}),
                json!({"type":"session/end-seed","data":{"inherited":true}}),
                json!({"type":"turn/start"}),
                json!({"type":"assistant/message","data":{"usage":{"totalTokens":204}}}),
                json!({"type":"tool/call","data":{"callId":"x","name":"skill","arguments":"{\"name\":\"native\"}"}}),
                json!({"type":"tool/call","data":{"callId":"y","name":"skill","arguments":{"name":"other"}}}),
                json!({"type":"tool/result","data":{"message":{"toolCallId":"y","isError":true}}}),
                json!({"type":"tool/result","data":{"message":{"toolCallId":"x","isError":false}}}),
            ],
        );
        let row = single(dir.path());
        assert_eq!(row["turns"], 1);
        assert_eq!(row["tokens"], 204);
        assert_eq!(row["time"], 1700000000.0);
        assert_eq!(row["events"][0]["kind"], "loaded");
        assert_eq!(row["events"][1]["kind"], "requested");
    }

    #[test]
    fn freehand_and_windows_shell_no_proximity_attribution() {
        let dir = tempfile::tempdir().unwrap();
        fixture(
            dir.path(),
            ".freehand/sessions/demo/log/journal.jsonl",
            &[
                json!({"kind":"user","text":"private"}),
                json!({"kind":"model_call","model":"demo","input_tokens":2,"output_tokens":3}),
                json!({"kind":"tool_call","tool":"bash","args":{"command":r#"Get-Content 'C:\Users\A B\.agents\skills\name\SKILL.md'"#}}),
                json!({"kind":"tool_result","tool":"bash","exit_code":0}),
            ],
        );
        let row = single(dir.path());
        assert_eq!(row["events"][0]["kind"], "inferred");
        assert_eq!(row["events"][0]["skill"], "name");
        assert_eq!(row["tokens"], 5);
    }

    #[test]
    fn pi_and_claude_content_blocks() {
        let dir = tempfile::tempdir().unwrap();
        fixture(
            dir.path(),
            ".claude/projects/test/a.jsonl",
            &[
                json!({"type":"user","sessionId":"a","message":{"role":"user","content":"hello"}}),
                json!({"type":"assistant","message":{"role":"assistant","content":[
                {"type":"tool_use","id":"a","name":"Skill","input":{"skill":"test"}}]}}),
                json!({"type":"user","message":{"role":"user","content":[
                {"type":"tool_result","tool_use_id":"a","content":"private"}]}}),
            ],
        );
        let row = single(dir.path());
        assert_eq!(row["turns"], 1);
        assert_eq!(row["events"][0]["kind"], "loaded");
        fixture(
            dir.path(),
            ".pi/agent/sessions/sid/b.jsonl",
            &[
                json!({"type":"session","id":"b"}),
                json!({"type":"message","message":{"role":"user","content":"private"}}),
                json!({"type":"message","message":{"role":"assistant","content":[
                {"type":"toolCall","id":"x","name":"read","arguments":{"path":"~/.pi/agent/skills/pi/SKILL.md"}}]}}),
                json!({"type":"message","message":{"role":"toolResult","toolCallId":"x","isError":false}}),
            ],
        );
        let source = discover(dir.path(), -1)
            .into_iter()
            .find(|s| s.format == "pi")
            .unwrap();
        assert_eq!(
            parse(&source).unwrap().unwrap()["events"][0]["kind"],
            "read"
        );
    }
}
