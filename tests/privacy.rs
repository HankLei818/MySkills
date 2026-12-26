//! All data used here is synthetic. No user home, CLI or external service.
use anyhow::Result;
use myskills::{
    privacy::{self, Scope},
    store::Store,
    suggestions::{Action, Feedback},
};
use rusqlite::{Connection, params};
use serde_json::{Value as V, json};
use std::{fs, path::Path};

const PRIVATE: &str = "private-session-技能名-XYZ";
const SESSIONS: Scope = Scope {
    sessions: true,
    feedback: false,
};
const FEEDBACK: Scope = Scope {
    sessions: false,
    feedback: true,
};
const BOTH: Scope = Scope {
    sessions: true,
    feedback: true,
};

fn fixture() -> Result<(tempfile::TempDir, Store)> {
    let root = tempfile::tempdir()?;
    let home = root.path().join(PRIVATE);
    fs::create_dir(&home)?;
    fs::write(home.join("session.jsonl"), PRIVATE)?;
    let dir = if cfg!(windows) {
        "应用 #%"
    } else {
        "应用 #?%"
    };
    let db = Store::new(home, root.path().join(dir))?;
    let conn = connection(&db)?;
    let row = json!({"id":PRIVATE, "agent":"Codex","events":[{"kind":"read","skill":PRIVATE,"command":PRIVATE}],"tokens":818181});
    for i in 0..2 {
        conn.execute(
            "INSERT INTO logs VALUES (?1,?2,?3,?4)",
            params![
                format!("{PRIVATE}-{i}"),
                PRIVATE,
                row.to_string(),
                if i > 0 { Some(PRIVATE) } else { None }
            ],
        )?;
    }
    conn.execute("INSERT INTO logs VALUES ('bad', '', '',?1)", [PRIVATE])?;
    conn.execute("INSERT INTO notes VALUES (1,?1,?1,'{}')", [PRIVATE])?;
    conn.execute("INSERT INTO versions VALUES (?1,?1,1)", [PRIVATE])?;
    conn.execute("INSERT INTO ops VALUES (?1,'{}')", [PRIVATE])?;
    conn.execute_batch("CREATE TABLE recovery_receipts(id TEXT PRIMARY KEY,data TEXT NOT NULL);
        INSERT INTO recovery_receipts VALUES ('x','{}');
        CREATE TABLE task_reviews(rev INTEGER PRIMARY KEY, task TEXT NOT NULL,previous INTEGER,payload TEXT NOT NULL);
        INSERT INTO task_reviews VALUES (1,'t',NULL,'{}');")?;
    for (k, v) in [
        (
            "catalog",
            json!([{"id":"i1","name":PRIVATE,"slug":PRIVATE}]),
        ),
        (
            "config",
            json!({"days":90,"noLogs":["freehand"],"assistant":PRIVATE,"skills":true}),
        ),
        (
            "last",
            json!({"done":5,"inventory":17,"readable":{"skills|Codex":["ok"],"logs|Codex":["hidden"],"_restricted":{"project":["ok"],"logs|Codex":["hidden"]}},"restricted":["project","logs|Codex"],"coverage":{"Codex":{"indexed":2}},"failures":{"Codex":1}}),
        ),
        ("future-private-key", json!({"api_key": PRIVATE})),
    ] {
        conn.execute("INSERT INTO meta VALUES (?1,?2)", params![k, v.to_string()])?;
    }
    let mut feedback = Feedback::read(&db)?;
    feedback.settings(&db, true, true)?;
    feedback.record(
        &db,
        "run",
        &json!({"slug":PRIVATE,"version":"v1"}),
        "Codex",
        Action::Adopt,
    )?;
    fs::write(db.data.join("lab.sqlite3"), PRIVATE)?;
    fs::write(db.data.join("draft-note"), PRIVATE)?;
    Ok((root, db))
}

fn connection(db: &Store) -> Result<Connection> {
    Ok(Connection::open(db.data.join("index.sqlite3"))?)
}
fn metadata(db: &Store, key: &str) -> Result<V> {
    let value: String =
        connection(db)?.query_row("SELECT data FROM meta WHERE key=?", [key], |r| r.get(0))?;
    Ok(serde_json::from_str(&value)?)
}
fn count(db: &Store, table: &str) -> Result<usize> {
    Ok(connection(db)?.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?)
}
fn names(path: &Path) -> Result<Vec<std::ffi::OsString>> {
    let mut files = fs::read_dir(path)?
        .map(|f| f.unwrap().file_name())
        .collect::<Vec<_>>();
    files.sort();
    Ok(files)
}

#[test]
fn diagnostics_are_read_only_allowlisted_and_saved_without_clobbering() -> Result<()> {
    let (root, db) = fixture()?;
    let before = names(&db.data)?;
    let summary = privacy::diagnostics(&db)?;
    assert_eq!(summary["index"], "ok");
    assert_eq!(summary["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(summary["counts"]["logs"], 3);
    assert_eq!(summary["counts"]["sessions"], 1);
    assert_eq!(summary["counts"]["feedback"], 1);
    assert_eq!(summary["counts"]["skills"], 1);
    assert_eq!(summary["counts"]["errors"], 2);
    assert_eq!(before, names(&db.data)?);
    let output = root.path().join("故障诊断.json");
    privacy::export(&db, &output)?;
    let raw = fs::read_to_string(&output)?;
    assert_eq!(serde_json::from_str::<V>(&raw)?, summary);
    for forbidden in [
        PRIVATE,
        "818181",
        "api_key",
        "command",
        "assistant",
        "Codex",
        "path",
        "tokens",
        "freehand",
        "应用",
        root.path().to_str().unwrap(),
    ] {
        assert!(!raw.contains(forbidden), "leaked {forbidden}");
    }
    fs::write(&output, "sentinel")?;
    assert!(privacy::export(&db, &output).is_err());
    assert_eq!(fs::read_to_string(&output)?, "sentinel");
    assert!(privacy::export(&db, &db.data.join("lab.sqlite3")).is_err());
    Ok(())
}

#[test]
fn missing_damaged_and_unexpected_indexes_yield_safe_status_only() -> Result<()> {
    let root = tempfile::tempdir()?;
    let data = root.path().join(PRIVATE);
    assert_eq!(privacy::diagnostics_at(&data)?["index"], "missing");
    assert!(!data.exists());
    fs::create_dir(&data)?;
    let index = data.join("index.sqlite3");
    fs::write(&index, PRIVATE)?;
    let report = privacy::diagnostics_at(&data)?;
    assert_eq!(report["index"], "damaged");
    assert!(!report.to_string().contains(PRIVATE));
    assert_eq!(fs::read_to_string(&index)?, PRIVATE);
    fs::remove_file(&index)?;
    Connection::open(&index)?.execute_batch("CREATE TABLE unrelated(name TEXT);")?;
    assert_eq!(privacy::diagnostics_at(&data)?["index"], "incomplete");
    assert_eq!(names(&data)?.len(), 1);
    Ok(())
}

#[test]
fn combined_clear_is_atomic_scoped_and_disables_reading_without_touching_sources() -> Result<()> {
    let (_root, db) = fixture()?;
    let preview = privacy::preview(&db, BOTH)?;
    assert_eq!(preview.logs(), 3);
    assert_eq!(preview.sessions(), 1);
    assert_eq!(preview.feedback(), 1);
    drop(preview);
    assert_eq!(count(&db, "logs")?, 3);
    assert_eq!(Feedback::read(&db)?.rows().len(), 1);
    let preview = privacy::preview(&db, BOTH)?;
    privacy::clear(&db, preview)?;
    assert_eq!(count(&db, "logs")?, 0);
    assert_eq!(
        db.config()?,
        json!({"days":0,"noLogs":["freehand"],"assistant":PRIVATE,"skills":true})
    );
    let last = metadata(&db, "last")?;
    assert!(last["coverage"].is_null());
    assert!(last["failures"].is_null());
    assert_eq!(last["inventory"], 17);
    assert_eq!(
        last["readable"],
        json!({"skills|Codex":["ok"],"_restricted":{"project":["ok"]}})
    );
    assert_eq!(last["restricted"], json!(["project"]));
    assert_eq!(metadata(&db, "future-private-key")?["api_key"], PRIVATE);
    assert_eq!(metadata(&db, "catalog")?[0]["slug"], PRIVATE);
    let feedback = Feedback::read(&db)?;
    assert!(feedback.rows().is_empty() && feedback.disabled() && feedback.personal());
    for table in [
        "notes",
        "versions",
        "ops",
        "recovery_receipts",
        "task_reviews",
    ] {
        assert_eq!(count(&db, table)?, 1);
    }
    for file in [
        db.home.join("session.jsonl"),
        db.data.join("lab.sqlite3"),
        db.data.join("draft-note"),
    ] {
        assert_eq!(fs::read_to_string(file)?, PRIVATE);
    }
    assert!(!privacy::preview(&db, BOTH)?.has_changes());
    Ok(())
}

#[test]
fn every_scope_is_separate_and_preview_detects_same_count_changes() -> Result<()> {
    let (_root, db) = fixture()?;
    assert!(privacy::preview(&db, Scope::default()).is_err());
    let preview = privacy::preview(&db, BOTH)?;
    let mut feedback = Feedback::read(&db)?;
    feedback.settings(&db, false, true)?;
    assert!(privacy::clear(&db, preview).is_err());
    assert_eq!(count(&db, "logs")?, 3);
    let preview = privacy::preview(&db, SESSIONS)?;
    connection(&db)?.execute("UPDATE logs SET stamp='changed' WHERE path='bad'", [])?;
    assert!(privacy::clear(&db, preview).is_err());
    assert_eq!(db.config()?["days"], 90);
    let two = privacy::preview(&db, SESSIONS)?;
    privacy::clear(&db, privacy::preview(&db, SESSIONS)?)?;
    assert!(privacy::clear(&db, two).is_err());
    assert_eq!(Feedback::read(&db)?.rows().len(), 1);
    let (_root2, db2) = fixture()?;
    let preview = privacy::preview(&db2, FEEDBACK)?;
    assert!(privacy::clear(&db, preview).is_err());
    privacy::clear(&db2, privacy::preview(&db2, FEEDBACK)?)?;
    assert!(Feedback::read(&db2)?.rows().is_empty());
    assert_eq!(count(&db2, "logs")?, 3);
    assert_eq!(db2.config()?["days"], 90);
    Ok(())
}

#[test]
fn damaged_feedback_and_database_side_effects_cannot_erase_unselected_data() -> Result<()> {
    let (_root, db) = fixture()?;
    connection(&db)?.execute(
        "UPDATE meta SET data=? WHERE key='suggestion_feedback'",
        [PRIVATE],
    )?;
    assert!(privacy::preview(&db, BOTH).is_err());
    assert_eq!(count(&db, "logs")?, 3);
    assert!(!privacy::diagnostics(&db)?.to_string().contains(PRIVATE));
    connection(&db)?.execute_batch(
        "CREATE TRIGGER unexpected AFTER DELETE ON logs BEGIN DELETE FROM notes; END;",
    )?;
    assert!(
        privacy::preview(&db, SESSIONS)
            .and_then(|p| privacy::clear(&db, p))
            .is_err()
    );
    assert_eq!(count(&db, "notes")?, 1);
    assert_eq!(count(&db, "logs")?, 3);
    Ok(())
}

#[cfg(unix)]
#[test]
fn refuses_linked_indexes_and_exports() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (root, db) = fixture()?;
    let elsewhere = root.path().join("elsewhere");
    let index = db.data.join("index.sqlite3");
    fs::rename(&index, &elsewhere)?;
    symlink(&elsewhere, &index)?;
    assert!(privacy::preview(&db, BOTH).is_err());
    assert_eq!(privacy::diagnostics(&db)?["index"], "unreadable");
    let output = root.path().join("diagnostic.json");
    let protected = root.path().join("protected");
    fs::write(&protected, PRIVATE)?;
    symlink(&protected, &output)?;
    assert!(privacy::export(&db, &output).is_err());
    assert_eq!(fs::read_to_string(&protected)?, PRIVATE);
    Ok(())
}

#[test]
fn wal_counts_are_current_but_export_bytes_never_change_after_preview() -> Result<()> {
    let (root, db) = fixture()?;
    let conn = connection(&db)?;
    conn.execute_batch(
        "PRAGMA wal_autocheckpoint=0; INSERT INTO logs VALUES ('x','','{\"id\":\"other\"}',NULL);",
    )?;
    assert!(db.data.join("index.sqlite3-wal").metadata()?.len() > 0);
    let report = privacy::Report::read(&db)?;
    assert_eq!(
        serde_json::from_str::<V>(report.text())?["counts"]["sessions"],
        2
    );
    conn.execute("DELETE FROM logs WHERE path='x'", [])?;
    assert_eq!(privacy::diagnostics(&db)?["counts"]["sessions"], 1);
    let path = root.path().join("snapshot-of-counts.json");
    report.save(&path)?;
    assert_eq!(fs::read_to_string(&path)?, report.text());
    Ok(())
}

#[test]
fn a_failure_writing_the_second_scope_rolls_back_the_first() -> Result<()> {
    let (_root, db) = fixture()?;
    connection(&db)?.execute_batch(
        "ALTER TABLE meta RENAME TO old_meta;
        CREATE TABLE meta(key TEXT PRIMARY KEY, data TEXT,
         CHECK(key!='suggestion_feedback' OR json_array_length(data,'$.items')>0));
        INSERT INTO meta SELECT * FROM old_meta; DROP TABLE old_meta;",
    )?;
    let before = metadata(&db, "last")?;
    let plan = privacy::preview(&db, BOTH)?;
    assert!(privacy::clear(&db, plan).is_err());
    assert_eq!(db.config()?["days"], 90);
    assert_eq!(count(&db, "logs")?, 3);
    assert_eq!(metadata(&db, "last")?, before);
    assert_eq!(Feedback::read(&db)?.rows().len(), 1);
    Ok(())
}

#[test]
fn snapshot_roots_are_read_only_and_exports_cannot_create_snapshot_markers() -> Result<()> {
    let (_root, db) = fixture()?;
    let marker = db.data.join("myskills-snapshot.json");
    let report = privacy::Report::read(&db)?;
    assert!(report.save(&marker).is_err());
    assert!(!marker.exists());
    let stage = db.data.join(".myskills-stage-example").join("payload");
    fs::create_dir_all(&stage)?;
    assert!(report.save(&stage.join("report.json")).is_err());
    let plan = privacy::preview(&db, BOTH)?;
    fs::write(&marker, "{}")?;
    assert!(report.save(&db.data.join("report.json")).is_err());
    assert!(privacy::clear(&db, plan).is_err());
    assert!(privacy::preview(&db, BOTH).is_err());
    assert_eq!(count(&db, "logs")?, 3);
    Ok(())
}

#[test]
fn malformed_settings_do_not_get_a_clean_diagnostic_result() -> Result<()> {
    let (_root, db) = fixture()?;
    connection(&db)?.execute("UPDATE meta SET data=? WHERE key='config'", [PRIVATE])?;
    let report = privacy::diagnostics(&db)?;
    assert_eq!(report["index"], "damaged");
    assert!(!report.to_string().contains(PRIVATE));
    assert!(privacy::preview(&db, BOTH).is_err());
    assert_eq!(count(&db, "logs")?, 3);
    Ok(())
}

fn damaged_summary(db: &Store) -> Result<()> {
    let summary = privacy::diagnostics(db)?;
    assert_eq!(summary["index"], "damaged");
    assert!(summary.get("counts").is_none());
    assert!(!summary.to_string().contains(PRIVATE));
    Ok(())
}

#[test]
fn valid_json_with_invalid_scope_or_session_shape_is_not_a_clean_index() -> Result<()> {
    let (_root, db) = fixture()?;
    let sql = connection(&db)?;
    for (key, invalid) in [
        ("config", json!({"days":13})),
        ("config", json!({"days":30,"noLogs":PRIVATE})),
        ("last", json!({"gaps":[],"private":PRIVATE})),
        ("catalog", json!([PRIVATE])),
    ] {
        let original = metadata(&db, key)?;
        sql.execute(
            "UPDATE meta SET data=? WHERE key=?",
            params![invalid.to_string(), key],
        )?;
        assert!(db.load().is_err());
        damaged_summary(&db)?;
        sql.execute(
            "UPDATE meta SET data=? WHERE key=?",
            params![original.to_string(), key],
        )?;
    }
    for invalid in [
        json!({}),
        json!({"id":PRIVATE,"events":42}),
        json!({"id":PRIVATE,"reviews":[]}),
    ] {
        sql.execute(
            "UPDATE logs SET info=? WHERE path='bad'",
            [invalid.to_string()],
        )?;
        assert!(db.load().is_err());
        damaged_summary(&db)?;
    }
    sql.execute("UPDATE logs SET info='' WHERE path='bad'", [])?;
    assert_eq!(privacy::diagnostics(&db)?["index"], "ok");
    Ok(())
}

#[test]
fn invalid_identity_and_review_objects_are_reported_without_panicking_or_rewriting_rows()
-> Result<()> {
    let (_root, db) = fixture()?;
    db.load()?;
    let sql = connection(&db)?;
    for (table, column) in [
        ("skill_identity", "observed"),
        ("task_reviews", "payload"),
        ("notes", "data"),
    ] {
        let read = format!("SELECT {column} FROM {table} LIMIT 1");
        let update = format!("UPDATE {table} SET {column}=?");
        let original = sql.query_row(&read, [], |row| row.get::<_, String>(0))?;
        for bad in [json!([PRIVATE]), json!(PRIVATE), V::Null] {
            let raw = bad.to_string();
            sql.execute(&update, [&raw])?;
            let error = db.load().err().expect("corrupt record must stop loading");
            assert!(!error.to_string().contains(PRIVATE));
            assert_eq!(sql.query_row(&read, [], |r| r.get::<_, String>(0))?, raw);
            damaged_summary(&db)?;
        }
        sql.execute(&update, [original])?;
    }
    assert_eq!(privacy::diagnostics(&db)?["index"], "ok");
    db.load()?;
    Ok(())
}

#[test]
fn shared_index_is_never_used_for_diagnostics_or_clearing() -> Result<()> {
    let (root, db) = fixture()?;
    let index = db.data.join("index.sqlite3");
    let other = root.path().join("second-index");
    fs::hard_link(&index, &other)?;
    let before = fs::read(&other)?;
    assert_eq!(privacy::diagnostics(&db)?["index"], "unreadable");
    assert!(privacy::preview(&db, BOTH).is_err());
    assert_eq!(fs::read(other)?, before);
    Ok(())
}

#[test]
fn undo_does_not_promote_a_damaged_review_to_the_current_revision() -> Result<()> {
    let (_root, db) = fixture()?;
    let id = db.load()?.tasks.items[0].id.clone();
    db.review_task(&id, 0, json!({"reason":"earlier"}))?;
    let before = db.load()?.tasks.items[0].review["rev"].as_i64().unwrap();
    db.review_task(&id, before, json!({"reason":"latest"}))?;
    let current = db.load()?.tasks.items[0].review["rev"].as_i64().unwrap();
    connection(&db)?.execute("UPDATE task_reviews SET payload='[]' WHERE rev=?", [before])?;
    assert!(db.undo_task_review(&id, current).is_err());
    let after = db.load()?;
    assert_eq!(after.tasks.items[0].review["reason"], "latest");
    assert_eq!(after.tasks.items[0].review["rev"], current);
    damaged_summary(&db)?;
    Ok(())
}

#[test]
fn clear_never_activates_an_unconfigured_workspace_or_replaces_a_missing_scope() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = Store::new(tmp.path().to_owned(), tmp.path().join("fresh"))?;
    assert!(!privacy::preview(&db, SESSIONS)?.has_changes());
    assert_eq!(db.setup_state()?, "new");
    assert_eq!(privacy::diagnostics(&db)?["index"], "ok");
    let (_root, db) = fixture()?;
    connection(&db)?.execute("DELETE FROM meta WHERE key='config'", [])?;
    damaged_summary(&db)?;
    assert!(privacy::preview(&db, SESSIONS).is_err());
    assert_eq!(count(&db, "logs")?, 3);
    Ok(())
}

#[test]
fn clear_invalidates_prior_scans_only_for_committed_session_changes() -> Result<()> {
    let (_root, db) = fixture()?;
    let before = db.load()?;
    privacy::clear(&db, privacy::preview(&db, FEEDBACK)?)?;
    db.check_sources(&before)?;
    privacy::clear(&db, privacy::preview(&db, SESSIONS)?)?;
    assert!(db.check_sources(&before).is_err());
    let after = db.load()?;
    assert!(after.scope_revision > before.scope_revision);
    assert!(after.sessions.is_empty());
    assert_eq!(after.config["days"], 0);
    Ok(())
}

#[test]
fn corrupt_nested_review_fields_and_scan_revision_do_not_reach_an_editor() -> Result<()> {
    let (_root, db) = fixture()?;
    let sql = connection(&db)?;
    for record in [
        json!({"expectations":[]}),
        json!({"expectations":{"demo":PRIVATE}}),
    ] {
        sql.execute("UPDATE task_reviews SET payload=?", [record.to_string()])?;
        assert!(db.load().is_err());
        damaged_summary(&db)?;
    }
    sql.execute("UPDATE task_reviews SET payload='{}'", [])?;
    for (key, value) in [
        ("scan_revision", json!(PRIVATE)),
        ("labels", json!({"i1":[PRIVATE]})),
    ] {
        sql.execute(
            "INSERT INTO meta(key,data) VALUES(?,?)",
            params![key, value.to_string()],
        )?;
        assert!(db.load().is_err());
        damaged_summary(&db)?;
        sql.execute("DELETE FROM meta WHERE key=?", [key])?;
    }
    assert_eq!(privacy::diagnostics(&db)?["index"], "ok");
    db.load()?;
    Ok(())
}
