use anyhow::Result;
use myskills::{
    catalog::{key, text},
    manage,
    organize::Change,
    store::Store,
};
use rusqlite::{Connection, params};
use serde_json::{Value as V, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn fixture() -> Result<(tempfile::TempDir, Store, PathBuf)> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("用户");
    let old = home.join(".agents/skills/first");
    fs::create_dir_all(&old)?;
    fs::create_dir_all(home.join(".codex/skills"))?;
    fs::write(old.join("SKILL.md"), "---\nname: report\n---\nRead")?;
    let db = Store::new(home, tmp.path().join("state"))?;
    db.inventory()?;
    Ok((tmp, db, old.canonicalize()?))
}

fn skill(db: &Store, path: &Path) -> Result<V> {
    let id = key(&path.canonicalize()?.to_string_lossy());
    Ok(db
        .load()?
        .skills
        .into_iter()
        .find(|s| s["id"] == id)
        .unwrap())
}

fn index(db: &Store) -> Result<Connection> {
    Ok(Connection::open(db.data.join("index.sqlite3"))?)
}

#[test]
fn physical_copies_remain_distinct_unless_linked_by_a_verified_install() -> Result<()> {
    let (_tmp, db, old) = fixture()?;
    let base = skill(&db, &old)?;
    let duplicate = old.with_file_name("duplicate");
    fs::create_dir(&duplicate)?;
    fs::copy(old.join("SKILL.md"), duplicate.join("SKILL.md"))?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(&old, old.with_file_name("link"))?;
    db.inventory()?;
    let same = skill(&db, &duplicate)?;
    assert_eq!(base["version"], same["version"]);
    assert_eq!(base["slug"], same["slug"]);
    assert_ne!(same["assetId"], base["assetId"]);
    assert_ne!(same["instanceId"], base["instanceId"]);
    assert_eq!(text(&base["assetId"]).len(), 32);
    assert!(same["moveCandidates"].is_null());
    #[cfg(unix)]
    assert_eq!(skill(&db, &old)?["locations"].as_array().unwrap().len(), 2);
    let receipt = manage::install(&db, &base, "Codex")?;
    db.inventory()?;
    let installed = skill(&db, Path::new(text(&receipt["path"])))?;
    assert_eq!(installed["assetId"], base["assetId"]);
    assert_ne!(installed["instanceId"], base["instanceId"]);
    assert_ne!(installed["assetId"], same["assetId"]);
    assert!(installed["origin"].is_null());
    assert_eq!(db.load()?.changes, [receipt]);
    Ok(())
}

#[test]
fn confirm_move_inherits_local_metadata_versions_and_lab_keys_without_rewriting_evidence()
-> Result<()> {
    let (_tmp, db, first) = fixture()?;
    let initial = skill(&db, &first)?;
    let id = text(&initial["id"]);
    db.label(
        id,
        &json!({"group":"写作","alias":"季报","rule":"回读验证"}),
    )?;
    db.organize(Change::Star(&[id.to_owned()], true))?;
    db.organize(Change::Pin(&[id.to_owned()], true))?;
    db.organize(Change::Archive(&[id.to_owned()], true))?;
    let upstream = json!({"host":"github.com","name":"sample/report","url":"https://github.com/sample/report","branch":"main","path":"skills/report"});
    index(&db)?.execute(
        "INSERT INTO meta VALUES (?,?)",
        params![format!("upstream/{id}"), upstream.to_string()],
    )?;
    let lab = Connection::open(db.data.join("lab.sqlite3"))?;
    lab.execute_batch(
        "CREATE TABLE lab(uid TEXT PRIMARY KEY,skill TEXT,kind TEXT,value TEXT,trials TEXT)",
    )?;
    lab.execute("INSERT INTO lab VALUES ('case',?,'case','{}',NULL)", [id])?;
    lab.execute(
        "INSERT INTO lab VALUES ('trial',?,'plan','{ \"immutable\": true }','[9]')",
        [id],
    )?;
    fs::write(first.join("SKILL.md"), "---\nname: report\n---\nUpdated")?;
    db.inventory()?;
    let changed = skill(&db, &first)?;
    assert_ne!(initial["version"], changed["version"]);
    assert_eq!(changed["assetId"], initial["assetId"]);
    let last = db.home.join(".codex/skills/新位置");
    fs::rename(&first, &last)?;
    db.inventory()?;
    let new = skill(&db, &last)?;
    assert_ne!(new["assetId"], changed["assetId"]);
    assert!(new["alias"].is_null());
    let choice = &new["moveCandidates"][0];
    assert_eq!(choice["id"], id);
    db.confirm_move(choice)?;
    assert!(db.confirm_move(choice).is_err());
    let reopened = Store::new(db.home.clone(), db.data.clone())?;
    reopened.inventory()?;
    let current = skill(&reopened, &last)?;
    for k in [
        "assetId",
        "instanceId",
        "group",
        "category",
        "alias",
        "starred",
        "pinned",
        "archived",
        "rule",
        "origin",
        "version",
    ] {
        assert_eq!(current[k], changed[k], "field {k}");
    }
    assert_eq!(current["legacyIds"], json!([id]));
    assert_eq!(current["origin"]["name"], "sample/report");
    assert!(current["origin"]["url"].is_null());
    let new_id = text(&current["id"]);
    let ds = reopened.load()?;
    let row = ds.skills.iter().position(|r| r["id"] == new_id).unwrap();
    let search = &myskills::organize::Summary::from_data(&ds).search[row];
    for term in [
        id,
        new_id,
        "sample/report",
        text(&current["instanceId"]),
        text(&current["assetId"]),
    ] {
        assert!(search.contains(term));
    }
    assert_eq!(reopened.load()?.versions[new_id].len(), 2);
    assert_eq!(
        lab.query_row("SELECT COUNT(*) FROM lab WHERE skill=?", [new_id], |r| {
            r.get::<_, usize>(0)
        })?,
        2
    );
    assert_eq!(
        lab.query_row(
            "SELECT value || trials FROM lab WHERE uid='trial'",
            [],
            |r| r.get::<_, String>(0)
        )?,
        "{ \"immutable\": true }[9]"
    );
    assert_eq!(
        myskills::repository::upstream::binding(&reopened, new_id)?,
        upstream
    );
    assert!(myskills::repository::upstream::binding(&reopened, id)?.is_null());
    // The old path may later be used for unrelated work.
    fs::create_dir(&first)?;
    fs::write(first.join("SKILL.md"), "another purpose")?;
    reopened.inventory()?;
    let reused = skill(&reopened, &first)?;
    assert_ne!(reused["assetId"], changed["assetId"]);
    assert!(reused["alias"].is_null());
    assert_eq!(reopened.load()?.versions[id].len(), 1);
    Ok(())
}

#[test]
fn same_bytes_and_multiple_missing_locations_require_a_specific_confirmed_choice() -> Result<()> {
    let (tmp, db, old) = fixture()?;
    let other = old.with_file_name("other");
    fs::create_dir(&other)?;
    fs::copy(old.join("SKILL.md"), other.join("SKILL.md"))?;
    db.inventory()?;
    let a = skill(&db, &old)?;
    let b = skill(&db, &other)?;
    db.label(text(&a["id"]), &json!({"alias":"sales"}))?;
    db.label(text(&b["id"]), &json!({"alias":"engineering"}))?;
    let dest = old.with_file_name("new");
    fs::rename(&other, &dest)?;
    fs::rename(&old, tmp.path().join("offline"))?;
    db.inventory()?;
    let incoming = skill(&db, &dest)?;
    let choices = incoming["moveCandidates"].as_array().unwrap();
    assert_eq!(choices.len(), 2);
    let selected = choices.iter().find(|c| c["id"] == b["id"]).unwrap();
    assert_ne!(incoming["assetId"], b["assetId"]);
    let mut edited = selected.clone();
    edited["assetId"] = a["assetId"].clone();
    assert!(db.confirm_move(&edited).is_err());
    db.confirm_move(selected)?;
    let after = skill(&db, &dest)?;
    assert_eq!(after["alias"], "engineering");
    assert_eq!(after["assetId"], b["assetId"]);
    assert!(after["moveCandidates"].is_null());
    let final_path = dest.with_file_name("third");
    fs::rename(&dest, &final_path)?;
    db.inventory()?;
    let subsequent = skill(&db, &final_path)?;
    let from = subsequent["moveCandidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == after["id"])
        .unwrap();
    db.confirm_move(from)?;
    let moved = skill(&db, &final_path)?;
    assert_eq!(moved["legacyIds"], json!([b["id"], after["id"]]));
    assert_eq!(moved["instanceId"], b["instanceId"]);
    Ok(())
}

#[test]
fn revoked_sources_reappearing_paths_edits_and_metadata_conflicts_do_not_merge() -> Result<()> {
    let (_tmp, db, old) = fixture()?;
    let a = skill(&db, &old)?;
    db.label(text(&a["id"]), &json!({"alias":"original"}))?;
    let path = db.home.join(".codex/skills/report");
    fs::rename(&old, &path)?;
    db.inventory()?;
    let incoming = skill(&db, &path)?;
    let choice = &incoming["moveCandidates"][0];
    let mut cfg = db.config()?;
    cfg["noDirs"] = json!(["共享目录"]);
    db.configure(&cfg)?;
    assert!(skill(&db, &path)?["moveCandidates"].is_null());
    assert!(db.confirm_move(choice).is_err());
    cfg["noDirs"] = json!([]);
    db.configure(&cfg)?;
    fs::create_dir(&old)?;
    assert!(db.confirm_move(choice).is_err());
    fs::remove_dir(&old)?;
    let body = fs::read(path.join("SKILL.md"))?;
    fs::write(path.join("SKILL.md"), "edited")?;
    assert!(db.confirm_move(choice).is_err());
    fs::write(path.join("SKILL.md"), body)?;
    db.label(text(&incoming["id"]), &json!({"alias":"new"}))?;
    assert!(db.confirm_move(choice).is_err());
    let fresh = skill(&db, &path)?;
    assert!(db.confirm_move(&fresh["moveCandidates"][0]).is_err());
    assert_eq!(skill(&db, &path)?["alias"], "new");
    db.keep_separate(&fresh)?;
    db.inventory()?;
    assert!(skill(&db, &path)?["moveCandidates"].is_null());
    assert_eq!(skill(&db, &path)?["assetId"], incoming["assetId"]);
    Ok(())
}

#[test]
fn old_catalog_is_imported_before_the_first_scan_and_failed_confirmation_is_atomic() -> Result<()> {
    let (_tmp, db, old) = fixture()?;
    let base = skill(&db, &old)?;
    db.label(text(&base["id"]), &json!({"alias":"before"}))?;
    let conn = index(&db)?;
    conn.execute_batch("DROP TABLE skill_moves; DROP TABLE skill_identity")?;
    let dest = old.with_file_name("new-path");
    fs::rename(&old, &dest)?;
    db.inventory()?;
    let next = skill(&db, &dest)?;
    let choice = &next["moveCandidates"][0];
    assert_eq!(choice["id"], base["id"]);
    let lab = Connection::open(db.data.join("lab.sqlite3"))?;
    lab.execute_batch(
        "CREATE TABLE lab(uid TEXT PRIMARY KEY,skill TEXT,kind TEXT,value TEXT,trials TEXT)",
    )?;
    lab.execute(
        "INSERT INTO lab VALUES ('case',?,'case','{}',NULL)",
        [text(&base["id"])],
    )?;
    conn.execute_batch(
        "CREATE TRIGGER reject BEFORE INSERT ON skill_moves BEGIN SELECT RAISE(ABORT,'full'); END;",
    )?;
    assert!(db.confirm_move(choice).is_err());
    assert_eq!(skill(&db, &dest)?["assetId"], next["assetId"]);
    assert!(skill(&db, &dest)?["alias"].is_null());
    assert_eq!(
        lab.query_row("SELECT skill FROM lab", [], |r| r.get::<_, String>(0))?,
        base["id"]
    );
    conn.execute_batch("DROP TRIGGER reject")?;
    db.confirm_move(choice)?;
    assert_eq!(skill(&db, &dest)?["alias"], "before");
    Ok(())
}

#[test]
fn pre_upgrade_receipts_are_checked_on_the_first_authorized_rescan() -> Result<()> {
    let (_tmp, db, first) = fixture()?;
    let source = skill(&db, &first)?;
    let receipt = manage::install(&db, &source, "Codex")?;
    db.inventory()?;
    let installed_path = Path::new(text(&receipt["path"]));
    fs::create_dir_all(db.home.join(".claude/skills"))?;
    let next = manage::install(&db, &skill(&db, installed_path)?, "Claude Code")?;
    db.inventory()?;
    let conn = index(&db)?;
    conn.execute_batch("DROP TABLE skill_moves; DROP TABLE skill_identity")?;
    let migrated = skill(&db, &first)?;
    let initial_target = skill(&db, installed_path)?;
    // Merely loading a 0.4.x index never probes the physical package.
    assert_ne!(initial_target["assetId"], migrated["assetId"]);
    db.inventory()?;
    let target = skill(&db, installed_path)?;
    assert_eq!(target["assetId"], migrated["assetId"]);
    assert_eq!(target["instanceId"], initial_target["instanceId"]);
    let linked = skill(&db, Path::new(text(&next["path"])))?;
    assert_eq!(linked["assetId"], target["assetId"]);
    assert_ne!(linked["instanceId"], target["instanceId"]);
    assert_eq!(db.load()?.changes, [next, receipt]);
    Ok(())
}
