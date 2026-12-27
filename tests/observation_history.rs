//! A saved time window, an applied scan, and a package's first continuous
//! observation must remain separate across restarts and partial scans.
use anyhow::Result;
use myskills::{
    access, privacy,
    store::{Dataset, Progress, Store, now},
};
use rusqlite::Connection;
use serde_json::json;
use std::{fs, sync::atomic::Ordering};
use tempfile::TempDir;

const SKILL: &str = ".codex/skills/audit";
const LOG: &str = ".codex/sessions/example.jsonl";

fn fixture() -> Result<(TempDir, Store)> {
    let temp = tempfile::tempdir()?;
    let home = temp.path().join("test-home");
    fs::create_dir_all(home.join(SKILL))?;
    fs::write(home.join(SKILL).join("SKILL.md"), "audit")?;
    fs::create_dir_all(home.join(".codex/sessions"))?;
    let rows = [
        json!({"type":"session_meta","payload":{"id":"test"}}),
        json!({"type":"event_msg","timestamp":now(),"payload":{"type":"task_started"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"text":"Synthetic"}]}}),
    ];
    fs::write(
        home.join(LOG),
        rows.iter()
            .map(|row| format!("{row}\n"))
            .collect::<String>(),
    )?;
    let store = Store::new(home, temp.path().join("data"))?;
    Ok((temp, store))
}

fn scan(db: &Store) -> Result<Dataset> {
    db.scan(Default::default())?;
    db.load()
}

fn index(db: &Store) -> Result<Connection> {
    Ok(Connection::open(db.data.join("index.sqlite3"))?)
}

fn backdate_catalog(db: &Store) -> Result<i64> {
    let old = now() - 120 * 86_400;
    index(db)?.execute(
        "UPDATE meta SET data=json_set(data,'$[0].observedSince',?) WHERE key='catalog'",
        [old],
    )?;
    Ok(old)
}

#[test]
fn only_continuous_observations_of_the_same_target_and_version_survive() -> Result<()> {
    let (temp, db) = fixture()?;
    let initial = scan(&db)?;
    assert_eq!(
        initial.skills[0]["observedSince"],
        initial.status["inventory"]
    );
    let old = backdate_catalog(&db)?;
    assert_eq!(db.inventory()?[0]["observedSince"], old);
    assert_eq!(scan(&db)?.skills[0]["observedSince"], old);

    let folder = db.home.join(SKILL);
    fs::rename(&folder, temp.path().join("retired"))?;
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("SKILL.md"), "audit")?;
    let replaced = scan(&db)?;
    assert_eq!(initial.skills[0]["id"], replaced.skills[0]["id"]);
    assert_eq!(initial.skills[0]["version"], replaced.skills[0]["version"]);
    assert_eq!(
        replaced.skills[0]["observedSince"],
        replaced.status["inventory"]
    );

    backdate_catalog(&db)?;
    fs::write(folder.join("run.py"), "print(1)")?;
    let changed = scan(&db)?;
    assert_eq!(
        changed.skills[0]["observedSince"],
        changed.status["inventory"]
    );
    fs::File::create(folder.join("too-large"))?.set_len(32 * 1024 * 1024 + 1)?;
    let incomplete = scan(&db)?;
    assert!(incomplete.skills[0]["observedSince"].is_null());
    Ok(())
}

#[test]
fn an_applied_window_is_not_widened_by_saving_preferences_or_refreshing_skills() -> Result<()> {
    let (_temp, db) = fixture()?;
    let original = scan(&db)?;
    assert_eq!(original.status["scanDays"], 30);
    assert_eq!(original.status["coverage"]["Codex"]["indexed"], 1);
    let mut config = db.config()?;
    config["days"] = json!(90);
    db.configure(&config)?;
    db.inventory()?;
    assert_eq!(db.load()?.status["scanDays"], 30);
    assert_eq!(scan(&db)?.status["scanDays"], 90);
    config["noLogs"] = json!(["Codex"]);
    db.configure(&config)?;
    let closed = db.load()?;
    assert_eq!(closed.status["gapReason"]["Codex"], "off");
    assert!(closed.status["gaps"]["Codex"].is_number());
    config["noLogs"] = json!([]);
    db.configure(&config)?;
    assert!(!access::covered(&db.load()?, "Codex", now() - 90 * 86_400));
    let reopened = scan(&db)?;
    assert_eq!(reopened.status["gapReason"]["Codex"], "off");
    assert!(!access::covered(&reopened, "Codex", now() - 90 * 86_400));
    Ok(())
}

#[test]
fn cancelled_before_first_scan_or_damaged_logs_never_prove_idle_time() -> Result<()> {
    let (_temp, db) = fixture()?;
    let stopped = Progress::default();
    stopped.stop.store(true, Ordering::Release);
    db.scan(stopped.into())?;
    let paused = db.load()?;
    assert!(paused.status["scanDays"].is_null());
    assert_eq!(paused.status["gapReason"]["Codex"], "paused");
    let first = scan(&db)?;
    assert_eq!(first.status["paused"], false);
    assert_eq!(
        first.status["gaps"]["Codex"],
        paused.status["gaps"]["Codex"]
    );
    assert_eq!(first.status["gapReason"]["FreeHand"], "missing");
    let file = db.home.join(LOG);
    let valid = fs::read(&file)?;
    for (bad, kind) in [("{", "damaged"), ("{}", "unknown"), ("", "empty")] {
        fs::write(&file, bad)?;
        let damaged = scan(&db)?;
        assert_eq!(damaged.status["gapReason"]["Codex"], kind);
        assert_eq!(damaged.status["gaps"]["Codex"], damaged.status["finished"]);
        assert_eq!(damaged.status["coverage"]["Codex"]["retained"], 1);
    }
    fs::write(file, valid)?;
    let repaired = scan(&db)?;
    assert_eq!(repaired.status["retained"], 0);
    assert_eq!(repaired.status["gapReason"]["Codex"], "empty");
    assert!(!access::covered(&repaired, "Codex", now() - 30 * 86_400));
    Ok(())
}

#[test]
fn legacy_or_restored_catalog_cannot_inherit_an_unverified_age() -> Result<()> {
    let (_temp, db) = fixture()?;
    scan(&db)?;
    backdate_catalog(&db)?;
    index(&db)?.execute_batch(
        "UPDATE meta SET data=json_remove(data,'$.scanDays','$.inventory','$.gapReason') WHERE key='last';
         UPDATE meta SET data=json_remove(data,'$[0].locations[0].targetIdentity') WHERE key='catalog';",
    )?;
    assert!(db.load()?.status["scanDays"].is_null());
    let upgraded = scan(&db)?;
    assert_eq!(
        upgraded.skills[0]["observedSince"],
        upgraded.status["inventory"]
    );
    backdate_catalog(&db)?;
    index(&db)?.execute_batch(
        "UPDATE meta SET data=json_set(data,'$[0].blocked',json('true'),'$[0].locations[0].blocked',json('true')) WHERE key='catalog';
         UPDATE meta SET data=json_quote('restored') WHERE key='setup';
         UPDATE meta SET data=json_set(data,'$.days',0,'$.skills',json('false')) WHERE key='config';",
    )?;
    assert!(db.scan(Default::default()).is_err());
    db.scan_scope(Default::default(), &upgraded.config, true)?;
    let restored = db.load()?;
    assert_eq!(
        restored.skills[0]["observedSince"],
        restored.status["inventory"]
    );
    assert_eq!(restored.status["gapReason"]["Codex"], "off");
    Ok(())
}

#[test]
fn privacy_clear_removes_session_coverage_but_preserves_skill_observations() -> Result<()> {
    let (_temp, db) = fixture()?;
    let original = scan(&db)?;
    let plan = privacy::preview(
        &db,
        privacy::Scope {
            sessions: true,
            feedback: false,
        },
    )?;
    privacy::clear(&db, plan)?;
    let clean = db.load()?;
    assert!(clean.sessions.is_empty());
    for key in [
        "scanDays",
        "gaps",
        "gapReason",
        "coverage",
        "verificationBytes",
        "logScanMs",
    ] {
        assert!(clean.status[key].is_null(), "{key}");
    }
    assert_eq!(
        clean.skills[0]["observedSince"],
        original.skills[0]["observedSince"]
    );
    db.clear_index()?;
    let cleared = db.load()?;
    assert!(cleared.skills.is_empty());
    // load() adds a live count even when no saved scan status exists.
    assert_eq!(cleared.status, json!({"pendingInstalls":0}));
    let conn = Connection::open(db.data.join("index.sqlite3"))?;
    let saved: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM meta WHERE key IN ('catalog', 'last'))",
        [],
        |row| row.get(0),
    )?;
    assert!(!saved);
    Ok(())
}
