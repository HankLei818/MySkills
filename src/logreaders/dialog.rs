//! On-demand replay of a bounded set of local turns. The result has no
//! serialization or debug implementation and never enters a Dataset.
use super::*;
use crate::store::{self, Dataset, Store};
use anyhow::{Context, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicBool, Ordering},
};

mod automation;
mod other;
mod prompt;

/// A notification decision does not establish that the task succeeded.
#[derive(Default, Clone, Copy)]
pub struct Automation {
    pub triggered: bool,
    pub at: Option<chrono::DateTime<chrono::FixedOffset>>,
    pub notify: Option<bool>,
}

#[derive(Default)]
pub struct Exchange {
    pub question: String,
    pub answer: String,
    pub started: Option<i64>,
    pub automation: Option<Automation>,
    pub truncated: bool,
    pub(crate) origin: Option<String>,
}

const QUESTION_LIMIT: usize = 8_192;
const ANSWER_LIMIT: usize = 32_768;
const PART: char = '\u{1f}';

#[derive(Clone, Copy, PartialEq, Eq)]
enum Input {
    Other,
    CodexMessage,
    CodexEvent,
}

// Only recognized text fields reach this function. Do not render HTML,
// follow links, or include hidden thought blocks embedded in ordinary text.
fn strip_hidden(text: &str) -> String {
    static HIDDEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)<(/?)(think|thinking|thought|reasoning|analysis|system-reminder|system|instructions|developer|skill|environment_context|subagent_notification|send_user_message_question_reply)\b[^>]*>").unwrap()
    });
    let mut visible = String::new();
    let mut offset = 0;
    let mut hidden = Vec::new();
    for tag in HIDDEN.captures_iter(text) {
        let span = tag.get(0).unwrap();
        if hidden.is_empty() {
            if &tag[1] == "/" {
                return String::new();
            }
            visible.push_str(&text[offset..span.start()]);
        }
        if &tag[1] == "/" {
            if hidden.pop() != Some(tag[2].to_ascii_lowercase()) {
                return String::new();
            }
        } else {
            hidden.push(tag[2].to_ascii_lowercase());
        }
        offset = span.end();
    }
    if hidden.is_empty() {
        visible.push_str(&text[offset..]);
    }
    visible
}

fn clean(value: &str, limit: usize) -> (String, bool) {
    static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)bearer\s+\S+|-----BEGIN[ A-Z0-9]*PRIVATE KEY-----[\s\S]*").unwrap()
    });
    let text: String = value.chars().filter(|c| {
        (!c.is_control() || matches!(c, '\n' | '\t'))
        && !matches!(c, '\u{200b}'..='\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
    }).collect();
    let visible = strip_hidden(&text);
    let redacted = redact(visible.trim());
    let masked = PRIVATE.replace_all(&redacted, "[已遮蔽]");
    let mut chars = masked.chars();
    let result = chars.by_ref().take(limit).collect();
    (result, chars.next().is_some())
}

#[derive(Default)]
struct Reader {
    id: String,
    conflict: bool,
    seeded: bool,
    fork: bool,
    parent: String,
    own: bool,
    turn: usize,
    // None is used for the one-turn-at-a-time automation scan and adapter tests.
    requested: Option<BTreeSet<usize>>,
    classify: bool,
    human_input: bool,
    turn_id: String,
    authoritative: bool,
    question_clipped: bool,
    items: BTreeMap<usize, Exchange>,
    automated: BTreeSet<usize>,
}

impl Reader {
    fn identify(&mut self, id: &str) {
        if self.id.is_empty() {
            self.id = id.to_owned();
        } else if !id.is_empty() && self.id != id {
            self.conflict = true;
        }
    }
    fn reset(&mut self) {
        self.turn = 0;
        self.items.clear();
        self.automated.clear();
        self.turn_id.clear();
        self.authoritative = false;
        self.question_clipped = false;
        self.human_input = false;
    }
    fn begin(&mut self, time: &Value) {
        if self.turn == 0 {
            self.items.clear();
        } else {
            self.finish_turn();
        }
        self.turn += 1;
        self.turn_id.clear();
        self.authoritative = false;
        self.question_clipped = false;
        self.human_input = false;
        if let Some(item) = self.current() {
            item.started = stamp(time).map(|seconds| seconds as i64);
        }
    }
    // The full-session filter discards each turn before moving on. It never
    // accumulates transcript text, even for very long scheduled sessions.
    fn finish_turn(&mut self) {
        if self.classify
            && let Some(turn) = self.items.remove(&self.turn.max(1))
            && turn.automation.is_some()
            && !self.human_input
        {
            self.automated.insert(self.turn.max(1));
        }
    }
    fn wanted(&self) -> bool {
        self.requested
            .as_ref()
            .is_none_or(|set| set.contains(&self.turn.max(1)))
    }
    fn current(&mut self) -> Option<&mut Exchange> {
        let turn = self.turn.max(1);
        self.wanted().then(|| self.items.entry(turn).or_default())
    }
    fn get(&self, n: usize) -> Option<&Exchange> {
        self.items.get(&n.max(1))
    }
    fn user_parts<'a>(&mut self, parts: impl Iterator<Item = &'a str>, source: Input) {
        if !self.wanted() {
            return;
        }
        // An injected block may start and end in different text parts.
        // Strip it before filtering the remaining parts independently.
        let grouped = parts.collect::<Vec<_>>().join("\u{1f}");
        let grouped = match source {
            Input::Other => grouped,
            _ => prompt::without_context(grouped),
        };
        for part in strip_hidden(&grouped).split(PART) {
            let text = match source {
                Input::Other => std::borrow::Cow::Borrowed(part),
                _ => prompt::request(part),
            };
            if !user_text(&text) {
                continue;
            }
            // A context-only event must never replace a real fallback question.
            if source == Input::CodexEvent && !self.authoritative {
                self.authoritative = true;
                self.question_clipped = false;
                self.human_input = false;
                if let Some(item) = self.current() {
                    item.question.clear();
                    item.automation = None;
                    item.truncated = false;
                }
            }
            self.question(&text);
        }
    }
    fn question(&mut self, raw: &str) {
        if !self.wanted() || raw.trim().is_empty() {
            return;
        }
        if let Some(trigger) = automation::trigger(raw) {
            if let Some(item) = self.current() {
                item.automation = Some(trigger);
            }
            return;
        }
        if automation::control_block(raw) {
            return;
        }
        if self.classify {
            self.human_input |= !strip_hidden(raw).trim().is_empty();
            return;
        }
        let Some(item) = self.current() else { return };
        let sep = if item.question.is_empty() { "" } else { "\n\n" };
        let left = QUESTION_LIMIT.saturating_sub(item.question.chars().count() + sep.len());
        let (q, clipped) = clean(raw, left);
        if !q.is_empty() {
            item.question.push_str(sep);
            item.question.push_str(&q);
        }
        item.truncated |= clipped;
        self.question_clipped |= clipped;
    }
    fn clear_answer(&mut self) {
        let clipped = self.question_clipped;
        if let Some(item) = self.current() {
            item.clear_reply();
            item.truncated = clipped;
        }
    }
    fn answer(&mut self, raw: &str) {
        let q_clipped = self.question_clipped;
        let classify = self.classify;
        if let Some(item) = self.current() {
            item.clear_reply();
            let visible = item.reply_body(raw);
            if classify {
                return;
            }
            let (answer, clipped) = clean(&visible, ANSWER_LIMIT);
            item.answer = answer;
            item.truncated = q_clipped || clipped;
        }
    }
}

// User-role envelopes may also contain app-injected context, tool and
// attachment markers or the contents of an activated skill.
fn user_text(s: &str) -> bool {
    let s = s.trim_start_matches('\u{feff}').trim();
    !s.is_empty()
        && ![
            "# AGENTS.md instructions",
            "[Request interrupted by user",
            "This session is being continued from a previous conversation",
            "<environment_context",
            "<app-context",
            "<developer",
            "<permissions ",
            "<system",
            "<local-command-",
            "<command-name>",
            "<command-message>",
            "<task-notification>",
            "<teammate-message",
            "<subagent_notification",
            "<send_user_message_question_reply",
            "<skill>",
            "<instructions>",
            "<INSTRUCTIONS>",
            "<user_instructions>",
            "<turn_aborted",
            "<image",
            "</image",
            "<attachment",
            "<collaboration_mode",
            "<agent_context",
            "<session_context",
            "<conversation_context",
            "<additional_context",
            "<context_window",
            "<current_time_reminder",
            "<command_sessions",
            "<tool_result",
            "<user_message>",
            "<thought>",
            "<think>",
            "<thinking>",
            "<reasoning>",
            "<analysis>",
        ]
        .iter()
        .any(|prefix| s.starts_with(prefix))
}

// Session summaries use the same envelope parser as replay, but an assistant
// receipt, context injection or a quoted XML example cannot prove the origin.
// The first manual or ambiguous turn permanently rules out folding this log.
#[derive(Default)]
pub(super) struct Schedule {
    confirmed: usize,
    turn_id: String,
    rejected: bool,
}

impl Schedule {
    pub(super) fn observe(&mut self, row: &Value, turns: usize) {
        if self.rejected {
            return;
        }
        let p = &row["payload"];
        let kind = (text(&row["type"]), text(&p["type"]));
        if kind == ("event_msg", "task_started") {
            self.rejected = self.confirmed + 1 != turns;
            self.turn_id.clear();
            self.turn_id.push_str(text(&p["turn_id"]));
            return;
        }
        if p["isMeta"] == true {
            return;
        }
        match kind {
            ("event_msg", "user_message") => self.input(p, turns, &p["message"], false),
            ("response_item", "message") if p["role"] == "user" => {
                let parts = array(&p["content"]);
                self.rejected = parts.is_empty();
                for part in parts.iter().filter(|b| b["isMeta"] != true) {
                    if part["type"] != "input_text" {
                        self.rejected = true;
                        break;
                    }
                    self.input(p, turns, &part["text"], true);
                    if self.rejected {
                        break;
                    }
                }
            }
            ("event_msg", "task_aborted" | "turn_aborted") => self.rejected = true,
            _ => (),
        }
    }

    fn input(&mut self, p: &Value, turns: usize, value: &Value, may_be_context: bool) {
        let raw = text(value);
        // Tool-injected skill and environment blocks can accompany the prompt.
        // An interactive question reply is still human input, even though its
        // wire representation is deliberately omitted from the visible Q&A.
        if may_be_context
            && !raw.trim().is_empty()
            && !user_text(raw)
            && !raw.contains("<send_user_message_question_reply")
        {
            return;
        }
        if turns == 0
            || (!self.turn_id.is_empty()
                && p["turn_id"].as_str().is_some_and(|id| id != self.turn_id))
            || !automation::complete_trigger(raw)
        {
            self.rejected = true;
        } else {
            // Codex can mirror the same prompt in two forms within one turn.
            self.confirmed = turns;
        }
    }

    pub(super) fn only(&self, turns: usize) -> bool {
        !self.rejected && turns != 0 && self.confirmed == turns
    }
}

fn codex_row(r: &mut Reader, row: &Value) {
    let p = &row["payload"];
    let kind = text(&p["type"]);
    match text(&row["type"]) {
        "session_meta" => {
            let native = first(p, &["id", "session_id"]);
            let sub = &p["source"]["subagent"];
            r.conflict |= native.is_empty() || sub["other"] == "guardian";
            if r.id.is_empty() {
                r.identify(native);
                r.fork = !text(&p["forked_from_id"]).is_empty();
                r.parent = first(&sub["thread_spawn"], &["parent_thread_id"]).to_owned();
            } else if native != r.id {
                // A child may repeat a declared parent header. In that
                // case only accept turns attributed to the child itself.
                if !r.own && r.turn == 0 && native == r.parent {
                    r.fork = true;
                }
                if !r.fork || r.own {
                    r.conflict = true;
                }
            }
        }
        "token_usage_record" if p["thread_id"] == r.id && !r.id.is_empty() => r.own = true,
        "event_msg" if kind == "task_started" => {
            // A fork may replay the parent's entire transcript first. Match
            // the evidence reader's first turn attributed to this thread.
            if r.fork && !r.own {
                r.reset();
            }
            r.begin(&row["timestamp"]);
            r.turn_id = text(&p["turn_id"]).to_owned();
            let root = text(&p["root_turn_id"]);
            if !root.is_empty()
                && root != r.turn_id
                && let Some(item) = r.current()
            {
                item.origin = Some(key(root));
            }
        }
        _ if !r.turn_id.is_empty() && p["turn_id"].as_str().is_some_and(|id| id != r.turn_id) => {}
        "event_msg" if matches!(kind, "turn_aborted" | "task_aborted") => r.clear_answer(),
        "event_msg" if p["isMeta"] != true => match kind {
            "user_message" => r.user_parts(std::iter::once(text(&p["message"])), Input::CodexEvent),
            "task_complete" if !text(&p["last_agent_message"]).trim().is_empty() => {
                r.answer(text(&p["last_agent_message"]))
            }
            "agent_message" if p["phase"] == "final_answer" => r.answer(text(&p["message"])),
            _ => (),
        },
        "response_item" if kind == "message" && p["isMeta"] != true => {
            if p["role"] == "user" && !r.authoritative {
                r.user_parts(
                    array(&p["content"])
                        .iter()
                        .filter(|b| b["type"] == "input_text" && b["isMeta"] != true)
                        .filter_map(|b| b["text"].as_str()),
                    Input::CodexMessage,
                );
            } else if p["role"] == "assistant" && p["phase"] == "final_answer" {
                let reply = array(&p["content"])
                    .iter()
                    .filter(|b| b["type"] == "output_text" && b["isMeta"] != true)
                    .filter_map(|b| b["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                r.answer(&reply);
            }
        }
        _ => (),
    }
}

#[derive(Clone, Copy)]
enum Target<'a> {
    Turns(&'a [usize]),
    Origin(&'a str),
    Automation,
}

// Recognize only complete, top-level Codex envelope tags. Discard tool
// receipts, compactions and other non-message data before growing the buffer.
fn skip_codex(prefix: &[u8], other_turn: bool) -> bool {
    static SKIP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r#"^\s*\{(?:"timestamp":"[^"]*",)?(?:"ordinal":(?:[0-9]+|"[0-9]+"|null),)?"type":"(?:"#,
            r#"(?:turn_context|compacted)"|"#,
            r#"event_msg","payload":\{"type":"(?:item_completed|token_count|agent_reasoning)"|"#,
            r#"response_item","payload":\{"type":"(?:reasoning|function_call|function_call_output|custom_tool_call|custom_tool_call_output|web_search_call|image_generation_call)")"#,
        )).unwrap()
    });
    static MESSAGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^\s*\{(?:"timestamp":"[^"]*",)?(?:"ordinal":(?:[0-9]+|"[0-9]+"|null),)?"type":"response_item""#).unwrap()
    });
    let prefix = String::from_utf8_lossy(prefix);
    SKIP.is_match(&prefix) || (other_turn && MESSAGE.is_match(&prefix))
}

fn from_file(
    src: &Source,
    indexed: u64,
    sid: &str,
    target: Target<'_>,
    stop: &AtomicBool,
) -> Result<Reader> {
    let mut reader = Reader {
        requested: match target {
            Target::Turns(numbers) => Some(numbers.iter().copied().collect()),
            Target::Origin(_) => Some(BTreeSet::new()),
            Target::Automation => None,
        },
        classify: matches!(target, Target::Automation),
        ..Default::default()
    };
    let last = match target {
        Target::Turns(ns) => ns.iter().copied().max().unwrap_or(0),
        _ => usize::MAX,
    };
    if src.format == "freehand" {
        let meta = src
            .path
            .parent()
            .and_then(Path::parent)
            .context("会话目录异常")?
            .join("session.json");
        if meta.try_exists()? {
            store::regular(&meta)?;
            if let Some(m) = metadata(&src.path) {
                reader.identify(text(&m["id"]));
            }
        }
    }
    let mut input = open_log(src)?;
    if src.path.extension().is_some_and(|ext| ext == "jsonl") {
        input = Box::new(input.take(indexed));
    }
    let mut file = BufReader::with_capacity(128 * 1024, input);
    let mut line = Vec::new();
    const MAX_LINE: u64 = 16 * 1024 * 1024;
    loop {
        ensure!(!stop.load(Ordering::Relaxed), "已取消读取");
        line.clear();
        let n = Read::by_ref(&mut file)
            .take(384)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        let more = n == 384 && !line.ends_with(b"\n");
        if src.format == "codex" && skip_codex(&line, !reader.wanted()) {
            if more {
                file.skip_until(b'\n')?;
            }
            continue;
        }
        if more {
            Read::by_ref(&mut file)
                .take(MAX_LINE + 1 - n as u64)
                .read_until(b'\n', &mut line)?;
            ensure!(line.len() as u64 <= MAX_LINE, "单条会话记录过大");
        }
        if line.trim_ascii().is_empty() {
            continue;
        }
        let row: Value = serde_json::from_slice(&line).context("会话记录不完整")?;
        if src.format == "codex" {
            codex_row(&mut reader, &row);
            if let Target::Origin(code) = target
                && row["type"] == "event_msg"
                && row["payload"]["type"] == "task_started"
                && !reader.turn_id.is_empty()
                && key(&reader.turn_id) == code
            {
                ensure!(
                    reader.requested.as_ref().is_some_and(BTreeSet::is_empty),
                    "主会话轮次不唯一"
                );
                reader.requested = Some(BTreeSet::from([reader.turn]));
                if let Some(item) = reader.current() {
                    item.started = stamp(&row["timestamp"]).map(|seconds| seconds as i64);
                }
            }
        } else {
            other::accept(&mut reader, &row, src);
        }
        // A DeepSeek seed can be marked as inherited only after several
        // turns. Its end marker can still reset the entire turn counter.
        if reader.conflict {
            break;
        }
        if src.format != "dsh" && reader.turn > last && (!reader.fork || reader.own) {
            break;
        }
    }
    if reader.id.is_empty() && src.format == "freehand" {
        reader.id = src.fallback_id();
    }
    ensure!(
        !reader.conflict
            && !reader.id.is_empty()
            && key(&format!("{}/{}", src.agent, reader.id)) == sid,
        "会话来源不匹配"
    );
    reader.finish_turn();
    if reader.seeded || reader.fork && !reader.own {
        reader.reset();
    }
    if let Some(requested) = &reader.requested {
        for &number in requested {
            reader.items.entry(number).or_default();
        }
    }
    Ok(reader)
}

/// Only the explicitly selected turn is retained. This function runs outside
/// the render thread. Closing the panel cancels both parsing and delivery.
pub fn read(
    db: &Store,
    ds: &Dataset,
    sid: &str,
    turn: usize,
    stop: &AtomicBool,
) -> Result<Exchange> {
    Ok(read_turns(db, ds, sid, &[turn], stop)?
        .remove(&turn)
        .unwrap_or_default())
}

/// Resolve one visible page against a single source snapshot in one pass.
/// A missing text field stays empty. A failed check rejects the entire page.
pub fn read_turns(
    db: &Store,
    ds: &Dataset,
    sid: &str,
    turns: &[usize],
    stop: &AtomicBool,
) -> Result<BTreeMap<usize, Exchange>> {
    ensure!((1..=12).contains(&turns.len()), "每次可读取 1 至 12 轮");
    Ok(lookup(db, ds, sid, Target::Turns(turns), stop)?.items)
}

/// Identify automated Codex turns with no human question. No message text
/// leaves this call, and nothing is written to the session index.
pub fn automated_turns(
    db: &Store,
    ds: &Dataset,
    sid: &str,
    stop: &AtomicBool,
) -> Result<BTreeSet<usize>> {
    Ok(lookup(db, ds, sid, Target::Automation, stop)?.automated)
}

/// Resolve an explicit child root_turn_id against the main thread's native
/// turn_id. Never guess from timestamps, positional offsets or similar text.
pub fn read_origin(
    db: &Store,
    ds: &Dataset,
    sid: &str,
    child: &Exchange,
    stop: &AtomicBool,
) -> Result<(usize, Exchange)> {
    let code = child.origin.as_deref().context("未记录主会话轮次")?;
    lookup(db, ds, sid, Target::Origin(code), stop)?
        .items
        .pop_first()
        .context("主会话中没有对应轮次")
}

fn lookup(
    db: &Store,
    ds: &Dataset,
    sid: &str,
    target: Target<'_>,
    stop: &AtomicBool,
) -> Result<Reader> {
    ensure!(!stop.load(Ordering::Relaxed), "已取消读取");
    db.check_sources(ds)?;
    let row = ds
        .sessions
        .iter()
        .find(|s| s["id"] == sid)
        .context("会话已不在索引中")?;
    let turns = row["turns"].as_u64().unwrap_or(1) as usize;
    match target {
        Target::Turns(ns) => ensure!(ns.iter().all(|n| (1..=turns).contains(n)), "轮次不在范围内"),
        Target::Origin(_) => ensure!(
            row["agent"] == "Codex" && text(&row["parent"]).is_empty(),
            "不是可核对的主会话"
        ),
        Target::Automation if row["agent"] != "Codex" => return Ok(Reader::default()),
        Target::Automation => (),
    }
    let indexed = scoped_source(db, ds, row, false)?;
    let source = indexed.source;
    let bytes = source
        .indexed_size(&indexed.stamp)
        .context("会话日志已更新")?;
    db.check_sources(ds)?;
    let reply = from_file(&source, bytes, sid, target, stop)?;
    ensure!(
        reply
            .items
            .keys()
            .chain(reply.automated.iter())
            .all(|&n| n <= turns),
        "会话轮次已变化"
    );
    ensure!(
        !stop.load(Ordering::Relaxed)
            && titles::plain(&db.home, &source.path)
            && store::regular(&source.path)?.len() >= bytes,
        "会话日志已变动"
    );
    db.check_sources(ds)?;
    Ok(reply)
}

#[cfg(test)]
mod tests;
