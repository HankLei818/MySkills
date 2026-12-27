//! Offline, end-to-end Store checks. Every agent log and database belongs to
//! this test's temporary directory. No user home, client, network or shell is used.
use anyhow::Result;
use myskills::{
    catalog::{key, text},
    store::{Dataset, Progress, Store},
};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::Write,
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    time::{Duration, SystemTime},
};
use tempfile::TempDir;

const CODEX: &str = ".codex/sessions/2026/rollout-test.jsonl";
const FREEHAND: &str = ".freehand/sessions/thread-b/log/journal.jsonl";
const ENTRY: &str = ".codex/skills/audit/SKILL.md";

struct Workspace {
    _root: TempDir,
    home: PathBuf,
    data: PathBuf,
}

impl Workspace {
    fn new() -> Result<Self> {
        let root = tempfile::tempdir()?;
        let home = root.path().join("测试 home");
        let data = root.path().join("sqlite");
        let ws = Self {
            _root: root,
            home,
            data,
        };
        ws.write(
            ENTRY,
            "---\nname: Audit\ndescription: Check output.\n---\nCompare rows.",
        )?;
        ws.write(
            ".freehand/skills/audit/SKILL.md",
            "---\nname: audit\n---\nAlternate implementation.",
        )?;
        ws.write(
            ".agents/skills/expected/SKILL.md",
            "---\nname: expected\n---\nSeparate skill.",
        )?;
        ws.rows(CODEX,&[
            json!({"type":"session_meta","payload":{"id":"thread-a","cwd":ws.home.join("demo")}}),
            json!({"type":"event_msg","payload":{"type":"task_started"}}),
            json!({"type":"response_item","payload":{"type":"message","role":"user","content":[
                {"text":"RAW-QUESTION cat ~/.agents/skills/expected/SKILL.md"}]}}),
            json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command",
                "call_id":"a","arguments":{"cmd":"cat ~/.codex/skills/audit/SKILL.md # RAW-COMMAND"}}}),
            json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"a",
                "output":"Process exited with code 1\nRAW-RESULT"}}),
            json!({"type":"event_msg","payload":{"type":"task_started"}}),
            json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command",
                "call_id":"b","arguments":{"cmd":"cat ~/.codex/skills/audit/SKILL.md"}}}),
            json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"b",
                "output":"Process exited with code 0\nRAW-RESULT"}}),
        ])?;
        ws.rows(FREEHAND,&[
            json!({"kind":"user","text":"RAW-PROMPT"}),
            json!({"kind":"model_call","model":"sample","input_tokens":13,"output_tokens":5}),
            json!({"kind":"tool_call","tool":"bash","args":{"command":"cat ~/.freehand/skills/audit/SKILL.md"}}),
            json!({"kind":"tool_result","exit_code":0,"output":"RAW-RESULT"}),
        ])?;
        Ok(ws)
    }
    fn write(&self, rel: &str, value: &str) -> Result<()> {
        let path = self.home.join(rel);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, value)?;
        Ok(())
    }
    fn rows(&self, rel: &str, rows: &[Value]) -> Result<()> {
        self.write(
            rel,
            &rows.iter().map(|v| format!("{v}\n")).collect::<String>(),
        )
    }
    fn open(&self) -> Result<Store> {
        Store::new(self.home.clone(), self.data.clone())
    }
    fn readonly(&self) -> Result<Connection> {
        Ok(Connection::open_with_flags(
            self.data.join("index.sqlite3"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?)
    }
}

fn scan(store: &Store) -> Result<Dataset> {
    let p = Arc::new(Progress::default());
    store.scan(p.clone())?;
    let data = store.load()?;
    let total = p.total.load(Ordering::Relaxed);
    assert_eq!(p.done.load(Ordering::Relaxed), total);
    assert_eq!(data.status["done"], total);
    assert_eq!(data.status["failures"], json!({}));
    Ok(data)
}

fn codex(data: &Dataset) -> &Value {
    data.sessions
        .iter()
        .find(|r| r["agent"] == "Codex")
        .expect("synthetic Codex thread")
}

#[test]
fn receipt_edits_agree_with_clean_indexes_including_preserved_times() -> Result<()> {
    let mut stale = Vec::new();
    for case in [
        "append",
        "partial",
        "truncate",
        "rewrite",
        "replace",
        "rewrite-preserved",
        "replace-preserved",
        "middle-preserved",
    ] {
        let ws = Workspace::new()?;
        let store = ws.open()?;
        let path = ws.home.join(CODEX);
        let mut original = fs::read_to_string(&path)?.replace(
            r#""call_id":"b","output""#,
            r#""call_id":"b","skill_version":"1.2.3","output""#,
        );
        original.push_str(&format!("{}\n", json!({"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":47}}}})));
        if case == "middle-preserved" {
            let pad = format!("{}\n", json!({"padding":"x".repeat(512 * 1024)}));
            original = format!("{pad}{original}{pad}");
        }
        let offset = original[..original.find("code 0").unwrap()]
            .rfind('\n')
            .unwrap()
            + 1;
        let begin = match case {
            "append" => &original[..offset],
            "partial" => &original[..offset + 24],
            _ => &original,
        };
        fs::write(&path, begin)?;
        let previous = fs::metadata(&path)?.modified()?;
        store.scan(Default::default())?;
        let before = store.load()?;
        let pending = matches!(case, "append" | "partial");
        assert_eq!(
            codex(&before)["events"][1]["kind"],
            if pending { "inferred" } else { "read" }
        );
        if pending {
            File::options()
                .append(true)
                .open(&path)?
                .write_all(&original.as_bytes()[begin.len()..])?;
        } else if case == "truncate" {
            File::options()
                .write(true)
                .open(&path)?
                .set_len(offset as u64)?;
        } else {
            let target = if case.starts_with("replace") {
                path.with_extension("new")
            } else {
                path.clone()
            };
            fs::write(&target, original.replace("code 0", "code 1"))?;
            let modified = if case.ends_with("preserved") {
                previous
            } else {
                previous + Duration::from_secs(2)
            };
            File::options()
                .write(true)
                .open(&target)?
                .set_modified(modified)?;
            if target != path {
                fs::rename(target, &path)?;
            }
        }
        let actual = scan(&store)?;
        let fresh = scan(&Store::new(
            ws.home.clone(),
            ws.data.with_file_name("clean"),
        )?)?;
        let event = &codex(&fresh)["events"][1];
        if pending {
            assert_eq!(event["kind"], "read");
            assert_eq!(event["version"], "1.2.3");
            assert_eq!(codex(&fresh)["tokens"], 47);
            assert_eq!(codex(&fresh)["events"].as_array().unwrap().len(), 2);
        } else if case == "truncate" {
            assert_eq!(event["kind"], "inferred");
            assert!(event["resultLine"].is_null());
        } else {
            assert_eq!(event["failed"], true);
            assert_eq!(codex(&fresh)["stats"]["audit"]["failureTurn"], 2);
        }
        // Compare all fields, including event lines, evidence, versions, usage
        // and timestamps. The next scan must also reuse the corrected snapshot.
        let stable = scan(&ws.open()?)?;
        if codex(&actual) != codex(&fresh) || codex(&stable) != codex(&fresh) {
            stale.push(case);
        }
        assert_eq!(stable.status["cached"], 2);
    }
    assert!(
        stale.is_empty(),
        "incremental results diverged for {stale:?}"
    );
    Ok(())
}

#[test]
fn scan_and_restart_preserve_distinct_skills_and_private_evidence() -> Result<()> {
    let ws = Workspace::new()?;
    let original = [CODEX, FREEHAND, ENTRY].map(|p| fs::read(ws.home.join(p)).unwrap());
    let store = ws.open()?;
    let first = scan(&store)?;
    assert_eq!(first.status["cached"], 0);
    assert_eq!(first.sessions.len(), 2);
    let audits: Vec<_> = first
        .skills
        .iter()
        .filter(|s| s["slug"] == "audit")
        .collect();
    assert_eq!(audits.len(), 2);
    assert_ne!(audits[0]["id"], audits[1]["id"]);
    assert_ne!(audits[0]["version"], audits[1]["version"]);
    let thread = codex(&first);
    assert_eq!(thread["id"], key("Codex/thread-a"));
    assert_eq!(thread["project"], "demo");
    assert_eq!(thread["stats"]["audit"]["count"], 2);
    assert_eq!(thread["stats"]["audit"]["failureTurn"], 1);
    assert_eq!(thread["stats"]["audit"]["recovered"], true);
    assert!(thread["stats"]["expected"].is_null());
    assert!(thread["reviews"].is_null());
    assert_eq!(thread["events"][1]["line"], 7);
    assert_eq!(thread["events"][1]["resultLine"], 8);
    let other = first
        .sessions
        .iter()
        .find(|r| r["agent"] == "FreeHand")
        .unwrap();
    assert_eq!(other["stats"]["audit"]["inferred"], true);
    assert_eq!(other["tokens"], 18);
    assert!(!json!(first.sessions).to_string().contains("RAW-"));
    let id = text(
        &audits
            .iter()
            .find(|s| s["locations"][0]["agent"] == "Codex")
            .unwrap()["id"],
    );
    store.label(id, &json!({"alias":"核对","group":"回归"}))?;
    drop(store);

    let restarted = ws.open()?;
    assert_eq!(restarted.load()?.sessions.len(), 2);
    let cached = scan(&restarted)?;
    assert_eq!(cached.status["cached"], 2);
    assert_eq!(
        cached.skills.iter().find(|s| s["id"] == id).unwrap()["alias"],
        "核对"
    );
    assert_eq!(cached.versions[id].len(), 1);
    assert_eq!(
        [CODEX, FREEHAND, ENTRY].map(|p| fs::read(ws.home.join(p)).unwrap()),
        original
    );
    let raw: i64 = ws.readonly()?.query_row(
        "SELECT count(*) FROM logs WHERE info LIKE '%RAW-%'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(raw, 0);

    ws.write(ENTRY, "---\nname: Audit\n---\nChanged content")?;
    writeln!(
        File::options().append(true).open(ws.home.join(FREEHAND))?,
        "{}",
        json!({"kind":"user","text":"RAW-NEW"})
    )?;
    let changed = scan(&restarted)?;
    assert_eq!(changed.status["cached"], 1);
    assert_eq!(changed.versions[id].len(), 2);
    assert_eq!(
        changed
            .sessions
            .iter()
            .find(|s| s["agent"] == "FreeHand")
            .unwrap()["turns"],
        2
    );
    Ok(())
}

#[test]
fn stale_review_is_rejected_and_undo_survives_reopen() -> Result<()> {
    let ws = Workspace::new()?;
    let store = ws.open()?;
    let sid = key("Codex/thread-a");
    scan(&store)?;
    let fail =
        json!({"first":"fail","result":"fail","note":"Checked two rows. token=FAKE-PRIVATE-NOTE"});
    store.review(&sid, "audit", 0, Some(fail.clone()))?;
    let note = codex(&ws.open()?.load()?)["reviews"]["audit"].clone();
    let rev = note["rev"].as_i64().unwrap();
    assert_eq!(note["result"], "fail");
    assert!(!text(&note["note"]).contains("FAKE-PRIVATE-NOTE"));
    assert!(store.review(&sid, "audit", 0, Some(fail)).is_err());
    assert!(
        store
            .review(&sid, "audit", rev, Some(json!({"note":"   "})))
            .is_err()
    );
    let pass = json!({"first":"fail","result":"pass","note":"Both rows now match."});
    store.review(&sid, "audit", rev, Some(pass))?;
    let updated = codex(&store.load()?)["reviews"]["audit"].clone();
    assert_eq!(updated["result"], "pass");
    assert!(store.review(&sid, "audit", rev, None).is_err());
    store.review(&sid, "audit", updated["rev"].as_i64().unwrap(), None)?;
    drop(store);

    let store = ws.open()?;
    let restored = codex(&store.load()?)["reviews"]["audit"].clone();
    assert_eq!(restored["result"], "fail");
    assert_eq!(restored["note"], note["note"]);
    assert!(restored["rev"].as_i64().unwrap() > rev);
    store.review(&sid, "audit", restored["rev"].as_i64().unwrap(), None)?;
    let data = ws.open()?.load()?;
    assert!(codex(&data)["reviews"]["audit"]["result"].is_null());
    assert_eq!(codex(&data)["stats"]["audit"]["count"], 2);
    let private: i64 = ws.readonly()?.query_row(
        "SELECT count(*) FROM notes WHERE data LIKE '%FAKE-PRIVATE-NOTE%'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(private, 0);
    Ok(())
}

#[test]
fn undo_manual_expectation_never_creates_a_phantom_event() -> Result<()> {
    let ws = Workspace::new()?;
    let store = ws.open()?;
    let sid = key("Codex/thread-a");
    scan(&store)?;
    store.review(
        &sid,
        "expected",
        0,
        Some(json!({"result":"fail","note":"Expected but not observed."})),
    )?;
    let data = store.load()?;
    assert_eq!(codex(&data)["stats"]["expected"]["manual"], true);
    assert_eq!(codex(&data)["stats"]["expected"]["count"], 0);
    let rescanned = scan(&ws.open()?)?;
    for ds in [&data, &rescanned] {
        let summary = myskills::advisor::summarize(ds, "expected");
        assert_eq!(
            (summary.total, summary.expected_only, summary.failed),
            (0, 1, 0)
        );
        let exported = myskills::evidence::export(ds, 0, Some("expected"), None);
        assert_eq!(exported["count"], 0);
        assert_eq!(exported["unknownTime"], json!([]));
    }
    let rev = codex(&data)["reviews"]["expected"]["rev"].as_i64().unwrap();
    store.review(&sid, "expected", rev, None)?;
    let restored = ws.open()?.load()?;
    assert!(codex(&restored)["stats"]["expected"].is_null());
    assert_eq!(codex(&restored)["events"].as_array().unwrap().len(), 2);
    Ok(())
}

#[test]
fn independent_log_and_directory_scopes_and_clear_keep_annotations() -> Result<()> {
    let ws = Workspace::new()?;
    let store = ws.open()?;
    let sid = key("Codex/thread-a");
    let old = SystemTime::now() - Duration::from_secs(14 * 86400);
    File::options()
        .write(true)
        .open(ws.home.join(FREEHAND))?
        .set_modified(old)?;
    let initial = scan(&store)?;
    assert_eq!(initial.sessions.len(), 2);
    store.review(
        &sid,
        "audit",
        0,
        Some(json!({"result":"pass","note":"Independent check"})),
    )?;
    store.configure(&json!({"days":7,"roots":[],"noLogs":[],"noDirs":["Codex"]}))?;
    let limited = scan(&store)?;
    assert_eq!(limited.sessions.len(), 1);
    assert_eq!(codex(&limited)["id"], sid);
    assert!(
        limited
            .skills
            .iter()
            .all(|s| s["locations"][0]["agent"] != "Codex")
    );
    store.configure(&json!({"days":-1,"roots":[],"noLogs":["Codex"],"noDirs":[]}))?;
    let partial = scan(&store)?;
    assert_eq!(partial.sessions.len(), 1);
    assert_eq!(partial.sessions[0]["agent"], "FreeHand");
    assert!(
        partial
            .skills
            .iter()
            .any(|s| s["locations"][0]["agent"] == "Codex")
    );
    store.clear()?;
    drop(store);

    let reopened = ws.open()?;
    assert_eq!(reopened.config()?["days"], 0);
    assert!(scan(&reopened)?.sessions.is_empty());
    assert_eq!(reopened.load()?.skills.len(), 3);
    assert!(ws.home.join(CODEX).is_file() && ws.home.join(FREEHAND).is_file());
    reopened.configure(&initial.config)?;
    let restored = scan(&reopened)?;
    assert_eq!(restored.sessions.len(), 2);
    assert_eq!(codex(&restored)["reviews"]["audit"]["result"], "pass");
    Ok(())
}

#[test]
fn paused_scan_resumes_and_invalid_configuration_is_atomic() -> Result<()> {
    let ws = Workspace::new()?;
    let store = ws.open()?;
    let config = store.config()?;
    for bad in [
        json!({"days":42}),
        json!({"days":7,"roots":[ws.home]}),
        json!({"days":7,"roots":[ws.data]}),
        json!({"days":7,"roots":["relative"]}),
    ] {
        assert!(store.configure(&bad).is_err());
        assert_eq!(store.config()?, config);
    }
    let progress = Arc::new(Progress::default());
    progress.stop.store(true, Ordering::Relaxed);
    store.scan(progress)?;
    let paused = store.load()?;
    assert_eq!(paused.status["paused"], true);
    assert_eq!(paused.status["done"], 0);
    assert!(paused.sessions.is_empty());
    let resumed = scan(&ws.open()?)?;
    assert_eq!(resumed.status["paused"], false);
    assert_eq!(resumed.sessions.len(), 2);
    Ok(())
}

#[test]
fn duplicate_session_prefers_complete_history_and_broken_archive_is_retried() -> Result<()> {
    let ws = Workspace::new()?;
    let store = ws.open()?;
    let archive = ".codex/archived_sessions/old.jsonl.zst";
    ws.write(archive, "damaged compressed data")?;
    store.scan(Arc::new(Progress::default()))?;
    let first = store.load()?;
    assert_eq!(first.status["failures"]["Codex"], 1);
    assert_eq!(first.sessions.len(), 2);
    store.scan(Arc::new(Progress::default()))?;
    let retry = store.load()?;
    assert_eq!(retry.status["cached"], 2);
    assert_eq!(retry.status["failures"]["Codex"], 1);

    let prefix = fs::read_to_string(ws.home.join(CODEX))?
        .lines()
        .take(5)
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(
        ws.home.join(archive),
        zstd::encode_all(prefix.as_bytes(), 1)?,
    )?;
    let repaired = scan(&ws.open()?)?;
    assert_eq!(repaired.status["total"], 3);
    assert_eq!(repaired.sessions.len(), 2);
    assert_eq!(codex(&repaired)["turns"], 2);
    assert_eq!(codex(&repaired)["stats"]["audit"]["recovered"], true);
    Ok(())
}
#[test]
fn stale_windows_cannot_restore_permissions_or_repopulate_a_cleared_index() -> Result<()> {
    let ws = Workspace::new()?;
    let first = ws.open()?;
    let second = ws.open()?;
    let prior = scan(&first)?;
    let pending = Arc::new(Progress::default());
    pending.paused.store(true, Ordering::Release);
    let guard = Arc::clone(&pending);
    let task = std::thread::spawn(move || second.scan_from(guard, None, false, Some(&prior)));
    first.clear_index()?;
    pending.paused.store(false, Ordering::Release);
    assert!(task.join().unwrap().is_err());
    let cleared = first.load()?;
    assert!(cleared.sessions.is_empty() && cleared.skills.is_empty());
    assert_eq!(first.setup_state()?, "cleared");
    let refreshed = scan(&first)?;
    assert!(!refreshed.sessions.is_empty());
    let preview = myskills::privacy::preview(
        &first,
        myskills::privacy::Scope {
            sessions: true,
            feedback: false,
        },
    )?;
    myskills::privacy::clear(&first, preview)?;
    assert!(
        first
            .scan_from(Default::default(), None, false, Some(&refreshed))
            .is_err()
    );
    assert!(
        first
            .scan_from(
                Default::default(),
                Some(&refreshed.config),
                true,
                Some(&refreshed)
            )
            .is_err()
    );
    assert!(
        first
            .save_preferences(&refreshed.config, None, Some(&refreshed))
            .is_err()
    );
    assert_eq!(first.config()?["days"], 0);
    assert!(first.load()?.sessions.is_empty());
    Ok(())
}

#[test]
fn interrupted_scope_never_publishes_a_partial_index_or_new_preferences() -> Result<()> {
    let ws = Workspace::new()?;
    let db = ws.open()?;
    let before = scan(&db)?;
    let mut conf = before.config.clone();
    conf["skills"] = json!(false);
    conf["days"] = json!(0);
    let progress = Arc::new(Progress::default());
    progress.paused.store(true, Ordering::Release);
    let pending = progress.clone();
    let store = db.clone();
    let worker = std::thread::spawn(move || store.scan_scope(pending, &conf, true));
    std::thread::sleep(std::time::Duration::from_millis(80));
    assert!(!worker.is_finished());
    assert_eq!(db.load()?.sessions, before.sessions);
    progress.stop.store(true, Ordering::Release);
    worker.join().unwrap()?;
    let after = ws.open()?.load()?;
    assert_eq!(after.config, before.config);
    assert_eq!(after.sessions, before.sessions);
    assert_eq!(after.skills, before.skills);
    assert_eq!(after.status, before.status);
    Ok(())
}

#[test]
fn broken_previously_readable_log_keeps_evidence_until_repaired() -> Result<()> {
    let ws = Workspace::new()?;
    let db = ws.open()?;
    let file = ws.home.join(CODEX);
    let archive = file.with_extension("jsonl.zst");
    let contents = fs::read(&file)?;
    let bytes = zstd::encode_all(contents.as_slice(), 1)?;
    fs::write(&archive, &bytes)?;
    fs::rename(&file, ws.home.join("test-backup.txt"))?;
    let before = scan(&db)?;
    fs::write(&archive, "invalid archive")?;
    db.scan(Default::default())?;
    let failed = db.load()?;
    assert_eq!(failed.status["retained"], 1);
    assert_eq!(failed.status["failures"]["Codex"], 1);
    let usage = myskills::recovery::impact::Index::read(&before);
    let access = usage.get("Codex", "audit").unwrap();
    assert_eq!(access.unknown_time, 1);
    assert!(
        access.last.is_none(),
        "undated reads have no latest timestamp"
    );
    assert_eq!(usage.totals()["Codex"]["loaded"], 0);
    assert_eq!(usage.totals()["Codex"]["accesses"], 1);
    assert_eq!(codex(&failed), codex(&before));
    assert!(
        failed
            .retained
            .contains(codex(&before)["id"].as_str().unwrap())
    );
    assert!(
        myskills::recovery::impact::Index::read(&failed)
            .get("Codex", "audit")
            .is_none()
    );
    fs::write(&archive, bytes)?;
    assert_eq!(scan(&db)?.status["retained"], 0);
    Ok(())
}

#[test]
fn damaged_jsonl_keeps_the_last_good_snapshot_until_repair_or_exclusion() -> Result<()> {
    let ws = Workspace::new()?;
    let store = ws.open()?;
    let original = fs::read_to_string(ws.home.join(CODEX))?;
    let expected = scan(&store)?;
    for (bad, reason) in [
        ("{\"type\":\"session_meta\"", "damaged"),
        ("{\"type\":\"unsupported\"}\n", "unknown"),
        ("", "empty"),
        (
            &format!("{original}{{\"type\":\"response_item\""),
            "damaged",
        ),
    ] {
        ws.write(CODEX, bad)?;
        store.scan(Default::default())?;
        let current = ws.open()?.load()?;
        assert_eq!(current.sessions, expected.sessions, "{reason}");
        assert_eq!(current.status["retained"], 1, "{reason}");
        assert_eq!(current.status["coverage"]["Codex"][reason], 1);
        assert_eq!(current.status["coverage"]["Codex"]["retained"], 1);
    }
    ws.write(CODEX, &original)?;
    let fixed = scan(&store)?;
    assert_eq!(fixed.sessions.len(), expected.sessions.len());
    assert_eq!(codex(&fixed)["events"], codex(&expected)["events"]);
    assert_eq!(fixed.status["retained"], 0);
    assert!(fixed.retained.is_empty());
    assert_eq!(fixed.status["coverage"]["Codex"]["indexed"], 1);
    ws.write(CODEX, "{")?;
    store.scan(Default::default())?;
    let mut conf = store.config()?;
    conf["noLogs"] = json!(["Codex"]);
    store.scan_scope(Default::default(), &conf, false)?;
    let narrowed = ws.open()?.load()?;
    assert_eq!(narrowed.sessions.len(), 1);
    assert_eq!(narrowed.status["retained"], 0);
    assert!(narrowed.status["coverage"]["Codex"].is_null());
    Ok(())
}

#[test]
fn deliberate_exclusions_and_normal_empty_files_stay_distinct_in_cache() -> Result<()> {
    let ws = Workspace::new()?;
    let store = ws.open()?;
    scan(&store)?;
    ws.rows(
        CODEX,
        &[json!({"type":"session_meta","payload":{"source":{"subagent":{"other":"guardian"}}}})],
    )?;
    ws.write(".codex/sessions/blank.jsonl", " \n")?;
    for _ in 0..2 {
        let data = scan(&store)?;
        assert_eq!(data.sessions.len(), 1);
        assert_eq!(data.status["coverage"]["Codex"]["skipped"], 1);
        assert_eq!(data.status["coverage"]["Codex"]["empty"], 1);
        assert_eq!(data.status["retained"], 0);
    }
    Ok(())
}

#[test]
fn event_models_are_observations_at_call_time_not_the_last_model() -> Result<()> {
    let ws = Workspace::new()?;
    let store = ws.open()?;
    let mut rows = vec![json!({"type":"session_meta","payload":{"id":"test"}})];
    for name in ["", "A", "B"] {
        if !name.is_empty() {
            rows.push(json!({"type":"turn_context","payload":{"model":name}}))
        }
        rows.push(json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command","arguments":{"cmd":"cat ~/.codex/skills/audit/SKILL.md"}}}));
    }
    ws.rows(CODEX, &rows)?;
    let data = scan(&store)?;
    let r = codex(&data);
    let models = myskills::evidence::events(r)
        .map(|e| myskills::evidence::model(r, e))
        .collect::<Vec<_>>();
    assert_eq!(models, ["未知模型", "A", "B"]);
    assert_eq!(r["model"], "B");
    assert_eq!(r["activitySource"], "mtime");
    assert_eq!(myskills::evidence::last(r, "audit"), None);
    Ok(())
}

#[test]
fn targeted_reread_ignores_cache_preserves_annotations_and_repairs_retained_rows() -> Result<()> {
    let ws = Workspace::new()?;
    let store = ws.open()?;
    let id = key("Codex/thread-a");
    scan(&store)?;
    store.review(
        &id,
        "audit",
        0,
        Some(json!({"first":"fail","result":"fail","note":"recheck"})),
    )?;
    store.split_task(&id, 2, true)?;
    let codex_path = ws.home.join(CODEX);
    let body = fs::read_to_string(&codex_path)?;
    let failed = body.replace("code 0", "code 1");
    fs::write(&codex_path, &failed)?;
    let expected = store.load()?;
    let old_other = expected
        .sessions
        .iter()
        .find(|s| s["agent"] == "FreeHand")
        .unwrap();
    let connection = Connection::open(ws.data.join("index.sqlite3"))?;
    // Simulate an incorrect but apparently current cache entry.
    let path = codex_path.canonicalize()?;
    let metadata = path.metadata()?;
    let source = myskills::logreaders::Source {
        path,
        agent: "Codex".into(),
        format: "codex".into(),
        size: metadata.len(),
        mtime: metadata
            .modified()?
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_secs_f64(),
    };
    assert_eq!(
        connection.execute(
            "UPDATE logs SET stamp=? WHERE path=?",
            rusqlite::params![source.stamp(), source.path.to_string_lossy()]
        )?,
        1
    );
    ws.write(FREEHAND, "invalid")?;
    let progress = Arc::new(Progress::default());
    store.reread_session(&expected, &id, progress.clone())?;
    assert_eq!(progress.total.load(Ordering::Acquire), 1);
    assert_eq!(progress.done.load(Ordering::Acquire), 1);
    let current = ws.open()?.load()?;
    assert_eq!(current.config, expected.config);
    assert_eq!(current.status, expected.status);
    assert!(current.sessions.contains(old_other));
    assert_eq!(codex(&current)["events"][1]["failed"], true);
    assert_eq!(codex(&current)["reviews"], codex(&expected)["reviews"]);
    assert_eq!(
        connection.query_row(
            "SELECT count(*) FROM task_splits WHERE sid=? AND turn=2",
            [&id],
            |r| r.get::<_, i64>(0)
        )?,
        1
    );
    assert!(
        store
            .reread_session(&expected, &id, Default::default())
            .is_err()
    );
    ws.write(CODEX, "{")?;
    store.scan(Default::default())?;
    let retained = store.load()?;
    assert_eq!(retained.status["retained"], 2);
    assert!(
        store
            .reread_session(&retained, &id, Default::default())
            .is_err()
    );
    assert_eq!(store.load()?.sessions, retained.sessions);
    ws.write(CODEX, &body)?;
    store.reread_session(&retained, &id, Default::default())?;
    let repaired = store.load()?;
    assert_eq!(repaired.status["retained"], 1);
    assert_eq!(repaired.status["failures"], json!({"FreeHand": 1}));
    assert_eq!(repaired.status["coverage"]["Codex"]["indexed"], 1);
    assert!(!repaired.retained.contains(&id));
    assert_eq!(codex(&repaired)["stats"]["audit"]["recovered"], true);
    assert_eq!(codex(&repaired)["reviews"], codex(&expected)["reviews"]);
    Ok(())
}

#[test]
fn reread_rejects_stale_permissions_missing_sources_and_changed_or_ambiguous_identity() -> Result<()>
{
    let ws = Workspace::new()?;
    let store = ws.open()?;
    let id = key("Codex/thread-a");
    let initial = scan(&store)?;
    let path = ws.home.join(CODEX);
    let original = fs::read_to_string(&path)?;
    ws.write(CODEX, &original.replace("thread-a", "thread-z"))?;
    assert!(
        store
            .reread_session(&initial, &id, Default::default())
            .is_err()
    );
    fs::remove_file(&path)?;
    assert!(
        store
            .reread_session(&initial, &id, Default::default())
            .is_err()
    );
    assert_eq!(store.load()?.sessions, initial.sessions);
    ws.write(CODEX, &original)?;
    ws.write(".codex/sessions/duplicate.jsonl", &original)?;
    let ambiguous = scan(&store)?;
    assert!(
        store
            .reread_session(&ambiguous, &id, Default::default())
            .is_err()
    );
    assert_eq!(store.load()?.sessions, ambiguous.sessions);
    store.clear()?;
    assert!(
        store
            .reread_session(&ambiguous, &id, Default::default())
            .is_err()
    );
    assert!(store.load()?.sessions.is_empty());
    Ok(())
}

#[test]
fn reread_cannot_publish_after_late_cancellation_revocation_or_disappearance() -> Result<()> {
    for kind in ["stop", "revoke", "remove"] {
        let ws = Workspace::new()?;
        let store = ws.open()?;
        let before = scan(&store)?;
        let path = ws.home.join(CODEX);
        fs::write(
            &path,
            fs::read_to_string(&path)?.replace("code 0", "code 1"),
        )?;
        // Hold the publication lock until parsing has completed.
        let mut connection = Connection::open(ws.data.join("index.sqlite3"))?;
        let lock =
            connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let progress = Arc::new(Progress::default());
        let worker = {
            let p = progress.clone();
            let store = store.clone();
            std::thread::spawn(move || store.reread_session(&before, &key("Codex/thread-a"), p))
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while progress.done.load(Ordering::Acquire) != 1
            && !worker.is_finished()
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(progress.done.load(Ordering::Acquire), 1);
        assert!(!progress.committing.load(Ordering::Acquire));
        match kind {
            "stop" => progress.stop.store(true, Ordering::Release),
            "revoke" => {
                lock.execute(
                    "UPDATE meta SET data=json_set(data,'$.days',0) WHERE key='config'",
                    [],
                )?;
                lock.execute("DELETE FROM logs", [])?;
            }
            _ => fs::remove_file(path)?,
        }
        lock.commit()?;
        assert!(worker.join().unwrap().is_err(), "{kind}");
        let current = store.load()?;
        if kind == "revoke" {
            assert!(current.sessions.is_empty());
            assert_eq!(current.config["days"], 0);
        } else {
            assert_eq!(codex(&current)["events"][1]["kind"], "read");
        }
    }
    Ok(())
}

#[test]
fn obsolete_size_and_mtime_tokens_are_never_reused() -> Result<()> {
    let ws = Workspace::new()?;
    let store = ws.open()?;
    let initial = scan(&store)?;
    let connection = Connection::open(ws.data.join("index.sqlite3"))?;
    connection.execute("UPDATE logs SET stamp='native-4/1/0.000000'", [])?;
    let next = scan(&store)?;
    assert_eq!(next.status["cached"], 0);
    assert_eq!(next.sessions, initial.sessions);
    assert_eq!(scan(&store)?.status["cached"], 2);
    Ok(())
}

#[test]
fn path_based_identity_cannot_transfer_annotations_to_a_replacement() -> Result<()> {
    let ws = Workspace::new()?;
    let store = ws.open()?;
    let initial = scan(&store)?;
    let row = initial
        .sessions
        .iter()
        .find(|s| s["agent"] == "FreeHand")
        .unwrap();
    let file = ws.home.join(FREEHAND);
    let replacement = file.with_extension("new");
    fs::write(
        &replacement,
        fs::read_to_string(&file)?.replace("sample", "second"),
    )?;
    fs::rename(replacement, &file)?;
    assert!(
        store
            .reread_session(&initial, text(&row["id"]), Default::default())
            .is_err()
    );
    assert_eq!(initial.sessions, store.load()?.sessions);
    Ok(())
}
