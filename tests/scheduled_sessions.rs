//! Disposable Codex transcripts. Classification must use the original input,
//! independently of what the assistant says or whether a skill call failed.
use anyhow::Result;
use myskills::{
    catalog::key,
    logreaders::dialog,
    store::{Dataset, Store},
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

const TRIGGER: &str = "<heartbeat>\n<automation_id>RAW-SCHEDULER</automation_id>\n<current_time_iso>2026-12-26T03:00:00Z</current_time_iso>\n<instructions>RAW-INSTRUCTIONS</instructions>\n</heartbeat>";
const RECEIPT: &str = "<heartbeat><automation_id>RAW-SCHEDULER</automation_id><decision>DONT_NOTIFY</decision><message>RAW-REPLY</message></heartbeat>";

fn file(home: &Path, n: usize) -> PathBuf {
    home.join(format!(".codex/sessions/synthetic-{n}.jsonl"))
}

fn header(n: usize) -> Value {
    json!({"type":"session_meta","timestamp":1798340400,"payload":{"id":format!("case-{n}"),"cwd":"Paper Kite"}})
}
fn start(turn: usize) -> Value {
    json!({"type":"event_msg","payload":{"type":"task_started","turn_id":turn.to_string()}})
}
fn input(text: &str) -> Value {
    json!({"type":"event_msg","payload":{"type":"user_message","message":text}})
}
fn role(text: &str) -> Value {
    json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":text}]}})
}
fn rows(path: &Path, data: &[Value]) -> Result<()> {
    let mut file = File::options().append(true).create(true).open(path)?;
    for row in data {
        writeln!(file, "{row}")?;
    }
    Ok(())
}

fn indexed(data: &Dataset, n: usize) -> &Value {
    let id = key(&format!("Codex/case-{n}"));
    data.sessions.iter().find(|r| r["id"] == id).unwrap()
}

#[test]
fn twenty_matching_sessions_fold_only_complete_checks_and_reclassify_one_append() -> Result<()> {
    let root = tempfile::tempdir()?;
    let home = root.path().join("home");
    fs::create_dir_all(home.join(".codex/sessions"))?;
    let store = Store::new(home.clone(), root.path().join("index"))?;
    for n in 0..20 {
        let mut log = vec![header(n), start(1)];
        match n {
            0..=3 => log.push(input(TRIGGER)),
            4..=7 => log.push(role(TRIGGER)),
            8..=11 => log.extend([role(TRIGGER), input(TRIGGER)]),
            12 => log.extend([input(TRIGGER), input("RAW-follow-up")]),
            13 => log.extend([role("RAW-follow-up"), input(TRIGGER)]),
            14 => log.push(input(TRIGGER)),
            15 => log.push(input("RAW-manual")),
            16 => log.push(input(&format!("Explain this XML: {TRIGGER}"))),
            17 => log.push(role(&format!("```xml\n{TRIGGER}\n```"))),
            18 => log.push(input(
                "<heartbeat><automation_id>RAW-SCHEDULER</automation_id></heartbeat>",
            )),
            19 => log.push(input(TRIGGER.trim_end_matches("</heartbeat>"))),
            _ => unreachable!(),
        }
        let code = usize::from(n < 2);
        log.extend([
            json!({"type":"response_item","payload":{"type":"function_call","name":"skill","call_id":"audit","arguments":{"name":"cart-tests"}}}),
            json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"audit","output":format!("Process exited with code {code}")}}),
            json!({"type":"event_msg","payload":{"type":"task_complete","last_agent_message":RECEIPT}}),
            start(2),
            if n==14 { role("RAW-follow-up") } else { input(TRIGGER) },
            json!({"type":"event_msg","payload":{"type":"task_complete","last_agent_message":"RAW-REPLY"}}),
        ]);
        rows(&file(&home, n), &log)?;
    }
    store.scan(Default::default())?;
    let data = store.load()?;
    assert_eq!(data.sessions.len(), 20);
    assert_eq!(data.status["failures"], json!({}));
    let mut failures = 0;
    for n in 0..20 {
        let row = indexed(&data, n);
        assert_eq!(row["project"], "Paper Kite");
        assert_eq!(row["turns"], 2);
        assert_eq!(row["scheduledOnly"] == true, n < 12, "case {n}");
        if row["scheduledOnly"] == true && row["events"][0]["failed"] == true {
            failures += 1;
        }
    }
    assert_eq!(failures, 2);
    let sql = Connection::open(store.data.join("index.sqlite3"))?;
    let secrets: u64 = sql.query_row("SELECT count(*) FROM logs WHERE info LIKE '%RAW-%' OR info LIKE '%heartbeat%' OR info LIKE '%synthetic-%'", [], |r|r.get(0))?;
    assert_eq!(secrets, 0);
    store.scan(Default::default())?;
    assert_eq!(store.load()?.status["cached"], 20);
    rows(&file(&home, 5), &[start(3), input("RAW-follow-up")])?;
    store.scan(Default::default())?;
    let updated = store.load()?;
    assert_eq!(updated.status["cached"], 19);
    assert_eq!(indexed(&updated, 5)["turns"], 3);
    assert!(indexed(&updated, 5).get("scheduledOnly").is_none());
    for n in (0..20).filter(|&n| n != 5) {
        assert_eq!(indexed(&data, n), indexed(&updated, n));
    }
    let scheduled =
        dialog::automated_turns(&store, &updated, &key("Codex/case-5"), &Default::default())?;
    assert_eq!(scheduled.into_iter().collect::<Vec<_>>(), [1, 2]);
    Ok(())
}

#[test]
fn uncertain_or_broken_triggers_stay_visible_and_legacy_rows_need_no_global_rebuild() -> Result<()>
{
    let root = tempfile::tempdir()?;
    let home = root.path().join("home");
    fs::create_dir_all(home.join(".codex/sessions"))?;
    let store = Store::new(home.clone(), root.path().join("index"))?;
    let mut mismatched = input(TRIGGER);
    mismatched["payload"]["turn_id"] = json!("different");
    let variants = [
        vec![input(TRIGGER)],
        vec![input(TRIGGER), start(2), start(3), input(TRIGGER)],
        vec![input(TRIGGER), start(2)],
        vec![input(&TRIGGER.replace("2026-12-26T03:00:00Z", "bad-time"))],
        vec![input(&TRIGGER.replace("RAW-SCHEDULER", ""))],
        vec![input(RECEIPT)],
        vec![mismatched],
        vec![input(TRIGGER), role("RAW-follow-up")],
        vec![
            input(TRIGGER),
            role("<send_user_message_question_reply>RAW-answer</send_user_message_question_reply>"),
        ],
        vec![
            input(TRIGGER),
            json!({"type":"event_msg","payload":{"type":"task_aborted"}}),
        ],
        vec![input(TRIGGER)],
    ];
    for (n, extra) in variants.iter().enumerate() {
        let path = file(&home, n);
        rows(&path, &[header(n), start(1)])?;
        rows(&path, extra)?;
        if n + 1 == variants.len() {
            File::options().append(true).open(&path)?.write_all(b"{")?;
        }
    }
    store.scan(Default::default())?;
    let data = store.load()?;
    assert_eq!(data.sessions.len(), variants.len());
    assert_eq!(indexed(&data, 0)["scheduledOnly"], true);
    for n in 1..variants.len() {
        assert!(indexed(&data, n).get("scheduledOnly").is_none(), "case {n}");
    }
    // Simulate an unchanged, pre-classification row. Missing evidence does
    // not authorize hiding it or rereading unrelated files on upgrade.
    let sql = Connection::open(store.data.join("index.sqlite3"))?;
    sql.execute("UPDATE logs SET info=json_remove(info,'$.scheduledOnly') WHERE json_extract(info,'$.scheduledOnly')=1", [])?;
    store.scan(Default::default())?;
    let legacy = store.load()?;
    assert!(indexed(&legacy, 0).get("scheduledOnly").is_none());
    assert_eq!(legacy.status["cached"], variants.len() - 1);
    store.reread_session(&legacy, &key("Codex/case-0"), Default::default())?;
    assert_eq!(indexed(&store.load()?, 0)["scheduledOnly"], true);
    Ok(())
}
