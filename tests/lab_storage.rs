//! Temporary SQLite fixtures only. Never discover or invoke an agent.
use anyhow::Result;
use myskills::lab;
use rusqlite::{Connection, params};
use serde_json::{Value as V, json};
use std::{fs, path::Path};

const TABLE: &str =
    "CREATE TABLE lab(uid TEXT PRIMARY KEY, skill TEXT, kind TEXT, value TEXT, trials TEXT);";
fn call(data: &Path, action: &str, mut body: V) -> Result<V> {
    body["id"] = json!("demo");
    lab::handle(action, &body, data, &[json!({"id":"demo","slug":"sample"})])
}
fn save(data: &Path) -> Result<V> {
    call(
        data,
        "save",
        json!({"name":"隔离样例","task":"核对","rule":"一致"}),
    )
}

#[test]
fn malformed_plan_fails_cleanly_without_modifying_old_schema() -> Result<()> {
    for value in [
        "[]",
        "null",
        "42",
        "{}",
        r#"{"uid":"plan","cases":[null]}"#,
        "{",
    ] {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("lab.sqlite3");
        let db = Connection::open(&path)?;
        db.execute_batch(TABLE)?;
        db.execute(
            "INSERT INTO lab VALUES('plan','demo','plan',?1,'[]')",
            [value],
        )?;
        drop(db);
        let before = fs::read(&path)?;
        for action in ["status", "export", "report", "repeat", "import"] {
            let result =
                std::panic::catch_unwind(|| call(dir.path(), action, json!({"uid":"plan"})));
            assert!(result.is_ok(), "{action} panicked on {value}");
            assert!(result.unwrap().is_err(), "{action} accepted {value}");
        }
        assert_eq!(
            fs::read(path)?,
            before,
            "failed reads or mutations must roll back"
        );
    }
    Ok(())
}

#[test]
fn damaged_draft_cannot_replace_another_case_or_overflow_its_revision() -> Result<()> {
    for (uid, rev) in [("other", 1), ("case", i64::MAX)] {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("lab.sqlite3");
        let db = Connection::open(&path)?;
        db.execute_batch(TABLE)?;
        let value = json!({"uid":uid,"frozen":false,"rev":rev,"task":"a","name":"n","rule":"r","group":"自然请求"});
        db.execute(
            "INSERT INTO lab VALUES('case','demo','case',?,NULL)",
            [value.to_string()],
        )?;
        db.execute(
            "INSERT INTO lab VALUES('other','unrelated','case','{}',NULL)",
            [],
        )?;
        drop(db);
        let bytes = fs::read(&path)?;
        assert!(
            call(
                dir.path(),
                "freeze",
                json!({"uid":"case","rev":rev,"reviewed":true})
            )
            .is_err()
        );
        assert_eq!(bytes, fs::read(path)?);
    }
    Ok(())
}

#[test]
fn status_is_read_only_for_missing_and_legacy_databases() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let data = dir.path().join("尚无用例");
    let path = data.join("lab.sqlite3");
    assert_eq!(
        call(&data, "status", json!({}))?,
        json!({"cases":[],"plans":[]})
    );
    assert!(!path.exists());
    fs::create_dir_all(&data)?;
    let db = Connection::open(&path)?;
    db.execute_batch(TABLE)?;
    db.execute("INSERT INTO lab VALUES('draft','demo','case',?,NULL)",[r#"{"uid":"draft","rev":1,"name":"旧用例","task":"t","rule":"r","group":"自然请求","frozen":false}"#])?;
    let before = fs::read(&path)?;
    db.execute_batch("BEGIN IMMEDIATE")?;
    let readonly = lab::database::read(&data, std::time::Duration::from_millis(30))?.unwrap();
    assert_eq!(
        readonly.query_row("PRAGMA busy_timeout", [], |r| r.get::<_, i64>(0))?,
        30
    );
    assert!(readonly.is_readonly(rusqlite::DatabaseName::Main)?);
    drop(readonly);
    assert_eq!(
        call(&data, "status", json!({}))?["cases"][0]["name"],
        "旧用例"
    );
    db.execute_batch("ROLLBACK")?;
    assert_eq!(before, fs::read(&path)?);
    assert_eq!(
        call(
            &data,
            "freeze",
            json!({"uid":"draft","rev":1,"reviewed":true})
        )?["case"]["rev"],
        2
    );
    let count:i64=db.query_row("SELECT count(*) FROM sqlite_schema WHERE type='table' AND name IN ('lab_inputs','lab_batch')",[],|r|r.get(0))?;
    assert_eq!(count, 2);
    Ok(())
}

#[test]
fn refuse_foreign_empty_incompatible_or_active_schema_before_writing() -> Result<()> {
    for ddl in [
        String::new(),
        "CREATE TABLE meta(key TEXT PRIMARY KEY,data TEXT);".into(),
        "CREATE TABLE lab(uid TEXT,skill TEXT,kind TEXT,value TEXT,trials TEXT);".into(),
        "CREATE TABLE lab(uid TEXT PRIMARY KEY,skill TEXT,kind TEXT,value TEXT,trials TEXT) WITHOUT ROWID;".into(),
        "CREATE VIEW lab AS SELECT 1 uid,2 skill,3 kind,4 value,5 trials;".into(),
        format!("{TABLE} CREATE TABLE lab_inputs(uid TEXT PRIMARY KEY, payload BLOB);"),
        format!("{TABLE} CREATE TABLE lab_batch(uid TEXT,idx INTEGER,status TEXT,record TEXT);"),
        format!(
            "{TABLE} CREATE TRIGGER change_case AFTER INSERT ON lab BEGIN DELETE FROM lab; END;"
        ),
    ] {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("lab.sqlite3");
        Connection::open(&path)?.execute_batch(&ddl)?;
        let bytes = fs::read(&path)?;
        assert!(save(dir.path()).is_err(), "accepted {ddl}");
        assert!(
            call(dir.path(), "status", json!({})).is_err(),
            "accepted {ddl}"
        );
        assert_eq!(fs::read(path)?, bytes);
    }
    Ok(())
}

#[test]
fn a_v041_report_without_auxiliary_tables_remains_readable_and_immutable() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("lab.sqlite3");
    let db = Connection::open(&path)?;
    db.execute_batch(TABLE)?;
    let plan = json!({"uid":"plan","skill":"sample","name":"legacy","version":"v1","agents":["Codex"],
        "model":"m","environment":"e","timeout":30,"repeat":1,"cases":[{"uid":"case","name":"c","task":"x","rule":"success"}]});
    let trials = [false, true].map(|on| {
        json!({"case":"case","agent":"Codex","model":"m","environment":"e","repeat":1,
        "mode":if on {"on"} else {"off"},"version":on.then_some("v1"),
        "ruleHash":"68e7a69974a641064a6a5ae8b1a00997939a325ec585a49e9fe82b386a21726a",
        "isolated":true,"loaded":on,"outcome":if on {"pass"} else {"fail"},"evidence":"验收留痕",
        "elapsedMs":null,"tokens":null})
    });
    db.execute(
        "INSERT INTO lab VALUES('plan','demo','plan',?,?)",
        params![plan.to_string(), json!(trials).to_string()],
    )?;
    drop(db);
    let before = fs::read(&path)?;
    assert_eq!(
        call(dir.path(), "status", json!({}))?["plans"][0]["done"],
        true
    );
    let report = call(dir.path(), "report", json!({"uid":"plan"}))?;
    assert_eq!(report["scores"][0]["valid"], 1);
    assert_eq!(report["scores"][0]["improved"], 1);
    assert_eq!(before, fs::read(&path)?);
    Ok(())
}

#[test]
fn never_recreate_a_database_over_detached_recovery_files() -> Result<()> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let dir = tempfile::tempdir()?;
        let journal = dir.path().join(format!("lab.sqlite3{suffix}"));
        fs::write(&journal, "orphaned recovery file")?;
        assert!(save(dir.path()).is_err());
        assert!(!dir.path().join("lab.sqlite3").exists());
        assert_eq!(fs::read_to_string(journal)?, "orphaned recovery file");
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn reject_symbolic_and_hard_links_for_database_and_all_sidecars() -> Result<()> {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        for hard in [true, false] {
            let dir = tempfile::tempdir()?;
            let target = dir.path().join("separate.db");
            Connection::open(&target)?.execute_batch(TABLE)?;
            let bytes = fs::read(&target)?;
            let path = dir.path().join(format!("lab.sqlite3{suffix}"));
            if !suffix.is_empty() {
                save(dir.path())?;
            }
            if hard {
                fs::hard_link(&target, &path)?;
            } else {
                std::os::unix::fs::symlink(&target, &path)?;
            }
            assert!(
                call(dir.path(), "status", json!({})).is_err(),
                "{suffix} hard={hard}"
            );
            assert!(save(dir.path()).is_err());
            assert_eq!(fs::read(&target)?, bytes);
            assert!(path.symlink_metadata().is_ok());
        }
    }
    Ok(())
}

#[test]
fn invalid_trial_shapes_do_not_create_a_report() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("lab.sqlite3");
    let db = Connection::open(&path)?;
    db.execute_batch(TABLE)?;
    let plan = json!({"uid":"plan","skill":"sample","name":"name","version":"v1","agents":["Codex"],
        "model":"m","environment":"e","timeout":30,"repeat":1,"cases":[{"uid":"case","name":"c","task":"x","rule":"success"}]});
    for trials in ["[]", "[1,2]", "[{}]", "[{},{}]", "null"] {
        db.execute(
            "INSERT OR REPLACE INTO lab VALUES('plan','demo','plan',?,?)",
            params![plan.to_string(), trials],
        )?;
        assert!(
            call(dir.path(), "report", json!({"uid":"plan"})).is_err(),
            "accepted {trials}"
        );
    }
    Ok(())
}
