use anyhow::Result;
use myskills::{
    migration::{is_snapshot, restore, restore_checked, snapshot, verify},
    store::Store,
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{fs, path::Path};

fn old(dir: &Path) -> Result<Connection> {
    fs::create_dir_all(dir)?;
    let db = Connection::open(dir.join("index.sqlite3"))?;
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
        CREATE TABLE meta(key TEXT PRIMARY KEY,data TEXT);
        CREATE TABLE notes(id INTEGER PRIMARY KEY,sid TEXT,slug TEXT,data TEXT);
        CREATE TABLE ops(id TEXT PRIMARY KEY,data TEXT);
        INSERT INTO notes VALUES(1,'local','demo','{}');
        INSERT INTO ops VALUES('abc','{}');
        CREATE TABLE task_reviews(rev INTEGER PRIMARY KEY,task TEXT NOT NULL,previous INTEGER,payload TEXT NOT NULL);
        INSERT INTO task_reviews VALUES(1,'task',NULL,'{}');")?;
    for (key, value) in [
        (
            "config",
            json!({"days":30,"skills":true,"project":true,"roots":["/old/root"],"noLogs":["A"],"noDirs":["B"]}),
        ),
        ("setup", json!("ready")),
        ("labels", json!({"id":{"group":"旧分类","tags":["保留"]}})),
        (
            "catalog",
            json!([{"id":"id","slug":"demo","locations":[{"agent":"Codex","path":"/old/demo","blocked":false}]}]),
        ),
        (
            "backup-schedule-v1",
            json!({"automatic":true,"paused":false,"next":1}),
        ),
        (
            "install:demo",
            json!({"identity":"fixed-do-not-change","path":"/old/demo"}),
        ),
    ] {
        db.execute("INSERT INTO meta VALUES(?1,?2)", [key, &value.to_string()])?;
    }
    Ok(db)
}
fn get(db: &Connection, key: &str) -> Result<Value> {
    Ok(serde_json::from_str(&db.query_row(
        "SELECT data FROM meta WHERE key=?",
        [key],
        |r| r.get::<_, String>(0),
    )?)?)
}

#[test]
fn migration_legacy_wal_chinese_paths_records_and_permissions_are_preserved() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let source = tmp.path().join("工作台 原目录");
    let old_db = old(&source)?;
    let lab = Connection::open(source.join("lab.sqlite3"))?;
    lab.execute_batch(
        r#"PRAGMA journal_mode=WAL;PRAGMA wal_autocheckpoint=0;
        CREATE TABLE lab(uid TEXT PRIMARY KEY,skill TEXT,kind TEXT,value TEXT,trials TEXT);
        INSERT INTO lab VALUES('uid','demo','plan','{}','[{"status":"pass"}]');"#,
    )?;
    let payloads = [
        "drafts/批次/示例/SKILL.md",
        "drafts/批次/示例/scripts/main.sh",
        "lab-evidence/old.json",
        "upgrades/abc/previous/SKILL.md",
        "recovery/item/示例/SKILL.md",
        ".adoptions/abc/SKILL.md",
        ".sandboxes/def/SKILL.md",
    ];
    let forbidden = [
        "iterations/private.txt",
        "git/connections.json",
        "cache/log",
        "drafts/批次/示例/.git/config",
        "drafts/批次/示例/.git-credentials",
    ];
    for name in payloads.iter().chain(forbidden.iter()) {
        let p = source.join(name);
        fs::create_dir_all(p.parent().unwrap())?;
        fs::write(&p, name.as_bytes())?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(source.join(payloads[1]), fs::Permissions::from_mode(0o755))?;
    }
    let raw = || -> Result<Vec<_>> {
        [
            "index.sqlite3",
            "index.sqlite3-wal",
            "index.sqlite3-shm",
            "lab.sqlite3",
            "lab.sqlite3-wal",
            "lab.sqlite3-shm",
        ]
        .iter()
        .map(|s| Ok(fs::read(source.join(s))?))
        .collect()
    };
    let original = raw()?;
    let archive = tmp.path().join("离线快照 一");
    let report = snapshot(&source, &archive)?;
    assert_eq!(report["databases"], json!(["index.sqlite3", "lab.sqlite3"]));
    assert_eq!(report["files"], payloads.len() + 2);
    assert!(is_snapshot(&archive) && is_snapshot(&archive.join("payload")));
    assert_eq!(verify(&archive)?["digest"], report["digest"]);
    assert_eq!(raw()?, original);
    assert_eq!(get(&old_db, "config")?["days"], 30);
    let dest = tmp.path().join("恢复 库");
    let receipt = restore_checked(&archive, &dest, report["digest"].as_str().unwrap())?;
    assert_eq!(receipt["restricted"], true);
    for n in payloads {
        assert_eq!(fs::read(dest.join(n))?, n.as_bytes());
    }
    for n in forbidden {
        assert!(!dest.join(n).exists());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_ne!(
            fs::metadata(dest.join(payloads[1]))?.permissions().mode() & 0o100,
            0
        );
        assert_eq!(
            fs::metadata(dest.join(payloads[1]))?.permissions().mode() & 0o077,
            0
        );
    }
    let current = Connection::open(dest.join("index.sqlite3"))?;
    for table in ["notes", "task_reviews"] {
        assert_eq!(
            current.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                .get::<_, i64>(0))?,
            1
        );
    }
    assert_eq!(get(&current, "labels")?, get(&old_db, "labels")?);
    assert!(get(&current, "install:demo").is_err());
    assert_eq!(
        current.query_row("SELECT count(*) FROM ops", [], |r| r.get::<_, usize>(0))?,
        2
    );
    let intent:String=current.query_row("SELECT json_extract(data,'$.intent') FROM ops WHERE json_extract(data,'$.journal')='install:demo'",[],|r|r.get(0))?;
    assert_eq!(
        serde_json::from_str::<Value>(&intent)?,
        get(&old_db, "install:demo")?
    );
    assert_eq!(
        get(&current, "catalog")?[0]["locations"][0]["blocked"],
        true
    );
    assert_eq!(get(&current, "catalog")?[0]["blocked"], true);
    assert_eq!(get(&current, "setup")?, "restored");
    let config = get(&current, "config")?;
    assert_eq!(config["days"], 0);
    assert_eq!(config["project"], false);
    assert_eq!(config["skills"], false);
    assert_eq!(config["roots"], config["disabledRoots"]);
    assert_eq!(config["noDirs"], json!(["B"]));
    assert_eq!(
        Connection::open(dest.join("lab.sqlite3"))?.query_row(
            "SELECT trials FROM lab",
            [],
            |r| r.get::<_, String>(0)
        )?,
        "[{\"status\":\"pass\"}]"
    );
    drop(current);
    let store = Store::new(tmp.path().to_owned(), dest)?;
    assert_eq!(store.setup_state()?, "restored");
    assert!(myskills::backup_schedule::load(&store)?.is_null());
    assert_eq!(verify(&archive)?["digest"], report["digest"]);
    Ok(())
}

#[test]
fn migration_damage_overlap_occupied_swap_and_retry_do_not_publish_partial_results() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let src = tmp.path().join("src");
    drop(old(&src)?);
    let archive = tmp.path().join("snapshot");
    assert!(snapshot(&src, &src.join("nested")).is_err());
    fs::create_dir_all(src.join("drafts/batch/skill"))?;
    fs::write(src.join("drafts/batch/skill/SKILL.md"), "safe")?;
    let report = snapshot(&src, &archive)?;
    assert!(snapshot(&src, &archive).is_err());
    let dest = tmp.path().join("restored");
    assert!(restore(&archive, &archive.join("nested")).is_err());
    assert!(restore_checked(&archive, &dest, &"0".repeat(64)).is_err());
    assert!(!dest.exists());
    let payload = archive.join("payload/drafts/batch/skill/SKILL.md");
    fs::write(&payload, "evil")?;
    assert!(verify(&archive).is_err());
    assert!(restore(&archive, &dest).is_err());
    assert!(!dest.exists());
    fs::write(&payload, "safe")?;
    let extra = archive.join("payload/new-program.sh");
    fs::write(&extra, "extra")?;
    assert!(verify(&archive).is_err());
    fs::remove_file(extra)?;
    assert_eq!(verify(&archive)?["digest"], report["digest"]);
    fs::create_dir(&dest)?;
    assert!(restore(&archive, &dest).is_err());
    assert!(dest.read_dir()?.next().is_none());
    fs::remove_dir(&dest)?;
    restore(&archive, &dest)?;
    fs::write(dest.join("untouched"), "mine")?;
    assert!(restore(&archive, &dest).is_err());
    assert_eq!(fs::read_to_string(dest.join("untouched"))?, "mine");
    Ok(())
}

#[cfg(unix)]
#[test]
fn migration_refuses_links_even_in_recovery_and_never_opens_the_target() -> Result<()> {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir()?;
    let src = tmp.path().join("data");
    drop(old(&src)?);
    let archive = tmp.path().join("snapshot");
    fs::create_dir_all(src.join("recovery/receipt"))?;
    let outside = tmp.path().join("outside");
    fs::create_dir(&outside)?;
    fs::write(outside.join("original"), "unchanged")?;
    let link = src.join("recovery/receipt/old");
    symlink(&outside, &link)?;
    assert!(
        snapshot(&src, &archive)
            .unwrap_err()
            .to_string()
            .contains("恢复区")
    );
    assert!(!archive.exists());
    fs::remove_file(link)?;
    let redirect = tmp.path().join("redirect");
    symlink(&outside, &redirect)?;
    assert!(snapshot(&src, &redirect.join("archive")).is_err());
    snapshot(&src, &archive)?;
    assert!(restore(&archive, &redirect.join("restored")).is_err());
    symlink(&outside, archive.join("payload/drafts"))?;
    assert!(verify(&archive).is_err());
    assert_eq!(fs::read_dir(&outside)?.count(), 1);
    Ok(())
}

#[test]
fn migration_keeps_real_local_recovery_receipts_and_does_not_rebind_copied_files() -> Result<()> {
    use myskills::{manage, recovery};
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    fs::create_dir_all(home.join(".codex/skills"))?;
    let old = Store::new(home.clone(), tmp.path().join("source"))?;
    manage::draft(&old, "summarize", "first", None)?;
    let op = manage::install(&old, &old.inventory()?.remove(0), "Codex")?;
    manage::undo(&old, &op)?;
    let item = recovery::entries(&old)?.remove(0);
    let archive = tmp.path().join("snapshot");
    snapshot(&old.data, &archive)?;
    assert!(Store::new(home.clone(), archive.join("payload")).is_err());
    let dest = tmp.path().join("copy");
    restore(&archive, &dest)?;
    let copy = Store::new(home.clone(), dest)?;
    let mut archived = item.clone();
    archived["historical"] = json!(true);
    assert_eq!(recovery::entries(&copy)?, vec![archived.clone()]);
    assert!(recovery::restore(&copy, &archived, false).is_err());
    assert!(recovery::purge(&copy, &archived).is_err());
    let op = copy.load()?.changes.remove(0);
    assert_eq!(op["wasUndone"], true);
    assert!(op["undone"].is_null());
    assert!(recovery::restore(&copy, &item, false).is_err());
    assert!(recovery::restore(&copy, &item, true).is_err());
    assert!(recovery::purge(&copy, &item).is_err());
    assert!(!home.join(".codex/skills/summarize").exists());
    assert_eq!(recovery::entries(&old)?, vec![item.clone()]);
    recovery::restore(&old, &item, false)?;
    assert!(home.join(".codex/skills/summarize/SKILL.md").is_file());
    Ok(())
}

#[test]
fn migration_rejects_a_damaged_commit_and_recognizes_a_real_checkpoint_tail() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let live = temp.path().join("live");
    let db = old(&live)?;
    let src = temp.path().join("stopped");
    fs::create_dir(&src)?;
    let archive = temp.path().join("snapshot");
    let wal = src.join("index.sqlite3-wal");
    let bytes = fs::read(live.join("index.sqlite3-wal"))?;
    let page = u32::from_be_bytes(bytes[8..12].try_into()?) as usize;
    let frame = bytes.len() - page - 24;
    assert!(frame > 32 && bytes[frame + 4..frame + 8] != [0; 4]);
    fs::copy(live.join("index.sqlite3"), src.join("index.sqlite3"))?;
    for field in [8, 12] {
        let mut bad = bytes.clone();
        bad[frame + field] ^= 1;
        fs::write(&wal, &bad)?;
        assert!(
            snapshot(&src, &archive).is_err(),
            "lost final commit at {field}"
        );
        assert!(!archive.exists());
        assert_eq!(fs::read(&wal)?, bad);
    }
    db.execute_batch(
        "PRAGMA wal_checkpoint(RESTART); UPDATE meta SET data='\"cleared\"' WHERE key='setup';",
    )?;
    let reused = fs::read(live.join("index.sqlite3-wal"))?;
    assert!(reused.len() > 32 + page + 24);
    assert_ne!(reused[16..24], bytes[16..24]);
    snapshot(&live, &archive)?;
    verify(&archive)?;
    assert_eq!(get(&db, "setup")?, "cleared");
    Ok(())
}

#[test]
fn migration_rejects_corrupted_wal_journal_missing_experiment_db_and_unrelated_databases()
-> Result<()> {
    let tmp = tempfile::tempdir()?;
    let live = tmp.path().join("live");
    let _writer = old(&live)?;
    let src = tmp.path().join("source");
    fs::create_dir(&src)?;
    let archive = tmp.path().join("snapshot");
    let wal = src.join("index.sqlite3-wal");
    let main = src.join("index.sqlite3");
    fs::copy(live.join("index.sqlite3"), &main)?;
    let mut rows = fs::read(live.join("index.sqlite3-wal"))?;
    let last = rows.len() - 1;
    rows[last] ^= 1;
    fs::write(&wal, &rows)?;
    assert!(snapshot(&src, &archive).is_err());
    assert!(!archive.exists());
    fs::write(&wal, &rows[..last])?;
    assert!(snapshot(&src, &archive).is_err());
    fs::remove_file(&wal)?;
    fs::remove_file(&main)?;
    Connection::open(&main)?.execute_batch("CREATE TABLE unrelated(text TEXT);")?;
    assert!(snapshot(&src, &archive).is_err());
    fs::remove_file(main)?;
    drop(old(&src)?);
    let journal = src.join("index.sqlite3-journal");
    fs::write(&journal, "interrupted")?;
    assert!(snapshot(&src, &archive).is_err());
    fs::remove_file(journal)?;
    let orphan = src.join("lab.sqlite3-wal");
    fs::write(&orphan, "orphan")?;
    assert!(snapshot(&src, &archive).is_err());
    fs::remove_file(orphan)?;
    snapshot(&src, &archive)?;
    assert_eq!(verify(&archive)?["databases"], json!(["index.sqlite3"]));
    Ok(())
}

#[test]
fn migration_digest_pins_the_verified_archive_when_the_entire_directory_is_replaced() -> Result<()>
{
    let tmp = tempfile::tempdir()?;
    let src = tmp.path().join("src");
    drop(old(&src)?);
    let target = tmp.path().join("target");
    let archive = tmp.path().join("snapshot");
    snapshot(&src, &archive)?;
    let report = verify(&archive)?;
    let old_digest = report["digest"].as_str().unwrap();
    fs::rename(&archive, tmp.path().join("original"))?;
    fs::create_dir_all(src.join("drafts"))?;
    fs::write(src.join("drafts/replacement"), "new")?;
    snapshot(&src, &archive)?;
    assert_ne!(verify(&archive)?["digest"], old_digest);
    assert!(restore_checked(&archive, &target, old_digest).is_err());
    assert!(!target.exists());
    restore_checked(&tmp.path().join("original"), &target, old_digest)?;
    assert!(!target.join("drafts/replacement").exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn migration_works_from_readonly_source_without_creating_sqlite_sidecars() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir()?;
    let src = tmp.path().join("src");
    drop(old(&src)?);
    let db = src.join("index.sqlite3");
    let original = fs::read(&db)?;
    fs::set_permissions(&db, fs::Permissions::from_mode(0o400))?;
    fs::set_permissions(&src, fs::Permissions::from_mode(0o500))?;
    let archive = tmp.path().join("archive");
    let capture = snapshot(&src, &archive);
    fs::set_permissions(&src, fs::Permissions::from_mode(0o700))?;
    capture?;
    assert_eq!(fs::read_dir(&src)?.count(), 1);
    assert_eq!(fs::read(&db)?, original);
    assert_eq!(fs::metadata(&db)?.permissions().mode() & 0o777, 0o400);
    verify(&archive)?;
    let copied = archive.join("payload/index.sqlite3.image");
    let original_copy = fs::read(&copied)?;
    fs::set_permissions(&copied, fs::Permissions::from_mode(0o700))?;
    assert!(verify(&archive).is_err());
    fs::set_permissions(&copied, fs::Permissions::from_mode(0o600))?;
    fs::hard_link(&copied, tmp.path().join("unrelated"))?;
    assert!(verify(&archive).is_err());
    assert_eq!(fs::read(&copied)?, original_copy);
    Ok(())
}

#[test]
fn migration_interrupted_stage_is_never_opened_as_live_data_or_a_snapshot() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let src = tmp.path().join("ordinary");
    drop(old(&src)?);
    let stage = tmp.path().join(".myskills-stage-interrupted");
    assert!(snapshot(&src, &stage).is_err());
    assert!(snapshot(&src, &tmp.path().join("myskills-snapshot.json")).is_err());
    fs::rename(&src, &stage)?;
    assert!(is_snapshot(&stage));
    let child = stage.join("payload");
    assert!(is_snapshot(&child));
    assert!(Store::new(tmp.path().to_owned(), child.clone()).is_err());
    assert!(!child.exists());
    let dest = tmp.path().join("retry");
    assert!(snapshot(&stage, &dest).is_err());
    fs::rename(&stage, &src)?;
    snapshot(&src, &dest)?;
    fs::rename(&dest, &stage)?;
    assert!(verify(&stage).is_err());
    assert!(restore(&stage, &dest).is_err());
    assert!(!dest.exists());
    Ok(())
}

fn deployed() -> Result<(tempfile::TempDir, Store, Value)> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    let src = home.join(".agents/skills/example");
    fs::create_dir_all(&src)?;
    fs::write(src.join("SKILL.md"), "first")?;
    fs::create_dir_all(home.join(".codex/skills"))?;
    fs::create_dir_all(home.join(".pi/agent/skills"))?;
    let db = Store::new(home, tmp.path().join("source"))?;
    db.finish_setup(
        &json!({"days":0,"skills":true,"project":false,"roots":[]}),
        false,
    )?;
    let source = db.inventory()?.remove(0);
    let op = myskills::manage::install(&db, &source, "Codex")?;
    db.inventory()?;
    Ok((tmp, db, op))
}

fn reauthorized(root: &Path, db: &Store, name: &str) -> Result<Store> {
    let archive = root.join(format!("archive-{name}"));
    let copy = root.join(format!("copy-{name}"));
    snapshot(&db.data, &archive)?;
    restore(&archive, &copy)?;
    let copy = Store::new(db.home.clone(), copy)?;
    assert_eq!(copy.setup_state()?, "restored");
    let mut config = copy.config()?;
    config["skills"] = json!(true);
    copy.scan_scope(Default::default(), &config, true)?;
    Ok(copy)
}

#[test]
fn migration_archived_install_cannot_undo_or_upgrade_the_original_after_reauthorization()
-> Result<()> {
    use myskills::{manage, recovery};
    let (root, old, op) = deployed()?;
    let live = Path::new(op["path"].as_str().unwrap()).join("SKILL.md");
    let copy = reauthorized(root.path(), &old, "first")?;
    assert!(manage::undo(&copy, &op).is_err());
    let item = copy.load()?.changes.remove(0);
    assert!(recovery::undo_install(&copy, &item).is_err());
    assert_eq!(item["historical"], true);
    assert_eq!(item["wasUndone"], false);
    assert!(item["undone"].is_null());
    assert_eq!(fs::read_to_string(&live)?, "first");
    let next = reauthorized(root.path(), &copy, "again")?;
    assert_eq!(next.load()?.changes[0], item);
    manage::draft(&copy, "example", "second", None)?;
    copy.inventory()?;
    let data = copy.load()?;
    let draft = data
        .skills
        .iter()
        .find(|v| v["locations"][0]["scope"] == "草稿")
        .unwrap();
    assert!(manage::Upgrade::preview(&data.skills, &data.changes, draft, "Codex").is_none());
    let installed = data
        .skills
        .iter()
        .find(|v| v["locations"][0]["agent"] == "Codex")
        .unwrap();
    let adopted = manage::adopt(&copy, &manage::preview_adoption(&copy, installed, "Codex")?)?;
    assert_ne!(adopted["op"], op["op"]);
    let newer = copy.load()?;
    let plan = manage::Upgrade::preview(&newer.skills, &newer.changes, draft, "Codex").unwrap();
    let upgraded = manage::upgrade(&copy, &plan)?;
    assert_eq!(fs::read_to_string(&live)?, "second");
    manage::undo(&copy, &upgraded)?;
    assert_eq!(fs::read_to_string(&live)?, "first");
    assert_eq!(old.load()?.changes[0], op);
    manage::undo(&old, &op)?;
    assert!(!live.exists());
    Ok(())
}

#[test]
fn migration_old_install_intents_are_history_even_when_the_same_staged_package_still_exists()
-> Result<()> {
    use myskills::{catalog, manage};
    let (root, old, op) = deployed()?;
    let live = Path::new(op["path"].as_str().unwrap());
    let stage = live.with_file_name(format!(".myskills-install-{}", catalog::text(&op["op"])));
    fs::rename(live, &stage)?;
    let db = Connection::open(old.data.join("index.sqlite3"))?;
    let journal = format!("install:{}", catalog::key(catalog::text(&op["path"])));
    db.execute(
        "INSERT INTO meta VALUES (?1,?2)",
        [&journal, &op.to_string()],
    )?;
    db.execute("DELETE FROM ops WHERE id=?", [catalog::text(&op["op"])])?;
    drop(db);
    let pending = manage::interrupted(&old)?.remove(0);
    assert_eq!(pending["recoverable"], true);
    let copy = reauthorized(root.path(), &old, "pending")?;
    assert!(manage::recover_interrupted(&copy, &pending).is_err());
    assert_eq!(manage::pending_installs(&copy)?, 0);
    assert!(
        manage::interrupted(&copy)?
            .iter()
            .all(|r| r["recoverable"] != true)
    );
    assert!(
        copy.load()?
            .changes
            .iter()
            .any(|r| r["historical"] == true && r["op"] == op["op"])
    );
    assert!(stage.exists() && !live.exists());
    manage::recover_interrupted(&old, &pending)?;
    assert!(live.exists() && !stage.exists());
    Ok(())
}

#[test]
fn migration_preserves_failed_dispatches_without_retrying_from_copied_receipts() -> Result<()> {
    use myskills::{catalog, manage, store::Progress};
    let (root, old, op) = deployed()?;
    let data = old.load()?;
    let source = data.skills.iter().find(|s| s["id"] == op["id"]).unwrap();
    let plan = manage::preview_distribution(&old, std::slice::from_ref(source), &["Pi".into()])?;
    let stop = Progress::default();
    stop.stop.store(true, std::sync::atomic::Ordering::Release);
    let batch = manage::distribute(&old, &plan, &stop)?;
    assert_eq!(batch["counts"]["failed"], 1);
    let id = catalog::text(&batch["id"]);
    let retry = manage::retry_distribution(&old, id)?;
    let copy = reauthorized(root.path(), &old, "batch")?;
    assert!(manage::retry_distribution(&copy, id).is_err());
    assert!(manage::distribute(&copy, &retry, &Progress::default()).is_err());
    let before = manage::distribution_history(&copy)?.remove(0);
    assert_eq!(before["historical"], true);
    assert_eq!(before["rows"], batch["rows"]);
    assert!(!old.home.join(".pi/agent/skills/example").exists());
    assert_eq!(
        manage::distribute(&old, &retry, &Progress::default())?["counts"]["installed"],
        1
    );
    Ok(())
}

#[test]
fn migration_archives_uncommitted_upgrade_intents_before_consulting_live_paths() -> Result<()> {
    use myskills::{catalog::text, manage};
    let (root, old, _) = deployed()?;
    manage::draft(&old, "example", "second", None)?;
    old.inventory()?;
    let ds = old.load()?;
    let draft = ds
        .skills
        .iter()
        .find(|s| s["locations"][0]["scope"] == "草稿")
        .unwrap();
    let plan = manage::Upgrade::preview(&ds.skills, &ds.changes, draft, "Codex").unwrap();
    let op = manage::upgrade(&old, &plan)?;
    let live = Path::new(text(&op["path"])).join("SKILL.md");
    let conn = Connection::open(old.data.join("index.sqlite3"))?;
    conn.execute("DELETE FROM ops WHERE id=?", [text(&op["op"])])?;
    drop(conn);
    let before = manage::interrupted(&old)?.remove(0);
    assert_eq!(before["recoverable"], true);
    let copy = reauthorized(root.path(), &old, "interrupted")?;
    assert!(manage::interrupted(&copy)?.is_empty());
    assert!(
        copy.load()?
            .changes
            .iter()
            .any(|item| item["historical"] == true
                && item["op"] == op["op"]
                && item["action"] == "升级中断")
    );
    assert!(manage::recover_interrupted(&copy, &before).is_err());
    assert_eq!(fs::read_to_string(&live)?, "second");
    manage::recover_interrupted(&old, &before)?;
    assert_eq!(fs::read_to_string(&live)?, "first");
    Ok(())
}

#[test]
fn migration_bad_dispatch_rows_fail_without_publishing_or_mutating_the_source() -> Result<()> {
    let (root, old, _) = deployed()?;
    let db = Connection::open(old.data.join("index.sqlite3"))?;
    let key = "distribution:broken";
    for (i, batch) in [json!(17), json!({"rows":[[]]})].iter().enumerate() {
        db.execute(
            "INSERT OR REPLACE INTO meta VALUES(?,?)",
            [key, &batch.to_string()],
        )?;
        let archive = root.path().join(format!("broken-{i}"));
        assert!(snapshot(&old.data, &archive).is_err());
        assert!(!archive.exists());
        assert_eq!(get(&db, key)?, *batch);
    }
    Ok(())
}

#[test]
fn migration_declines_unreadable_records_before_publishing_a_snapshot() -> Result<()> {
    let (root, old, _) = deployed()?;
    let db = Connection::open(old.data.join("index.sqlite3"))?;
    db.execute("INSERT INTO logs VALUES('bad','1','[]',NULL)", [])?;
    let archive = root.path().join("bad-sessions");
    assert!(old.load().is_err());
    assert!(snapshot(&old.data, &archive).is_err());
    assert!(!archive.exists());
    assert_eq!(
        db.query_row("SELECT info FROM logs WHERE path='bad'", [], |r| r
            .get::<_, String>(0))?,
        "[]"
    );
    Ok(())
}
