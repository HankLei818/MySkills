use super::*;
use crate::migration::{restore, snapshot, verify};

fn fixture(merged: bool) -> Result<(tempfile::TempDir, Store, Value, Value)> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    fs::create_dir_all(home.join(".codex"))?;
    fs::create_dir_all(home.join(".freehand"))?;
    let db = Store::new(home, tmp.path().join("workspace"))?;
    let batch = nonce()?;
    let staged = tmp.path().join(&batch);
    let package = staged.join("cart");
    fs::create_dir_all(&package)?;
    fs::create_dir(db.data.join("drafts"))?;
    let text = b"---\nname: cart\ndescription: Order totals\n---\nCheck totals.";
    fs::write(package.join("SKILL.md"), text)?;
    let entries = json!({"SKILL.md":["100644",sha(text)]});
    let mut item = json!({"batch":batch,"key":"orders","slug":"cart","files":entries,
        "digest":sha(&serde_json::to_vec(&entries)?)});
    publish(&db.data, &json!({"id":"shop"}), &mut item, &staged, merged)?;
    let skill = db.inventory()?.remove(0);
    assert_eq!(skill["id"], item["id"]);
    Ok((tmp, db, item, skill))
}

#[test]
fn restart_tracks_each_explicit_destination_and_rolls_back_only_its_live_install() -> Result<()> {
    let (_tmp, db, item, skill) = fixture(true)?;
    let id = field(&item, "batch");
    let first = progress(&db)?;
    assert_eq!(first["receipts"][0]["stage"], "retrieved");
    assert_eq!(first["receipts"][0]["merged"], true);
    assert_eq!(first["receipts"][0]["item"], item);
    let op = manage::install(&db, &skill, "FreeHand")?;
    assert_eq!(op["migration"], id);
    let path = Path::new(field(&op, "path"));
    let reopened = Store::new(db.home, db.data)?;
    let current = progress(&reopened)?;
    assert_eq!(current["receipts"][0]["stage"], "deployed");
    assert_eq!(current["receipts"][0]["undoOp"], op["op"]);
    assert_eq!(progress(&reopened)?, current);
    assert!(manage::install(&reopened, &skill, "FreeHand").is_err());
    let another = manage::install(&reopened, &skill, "Codex")?;
    assert_eq!(list(&progress(&reopened)?["receipts"]).len(), 2);
    assert!(rollback(&reopened, &nonce()?, field(&op, "op")).is_err());
    assert!(path.is_dir());
    rollback(&reopened, id, field(&op, "op"))?;
    assert!(!path.exists());
    let after = progress(&reopened)?;
    assert!(
        list(&after["receipts"])
            .iter()
            .any(|r| r["agent"] == "FreeHand" && r["stage"] == "reverted" && r["undoOp"].is_null())
    );
    assert!(Path::new(field(&another, "path")).is_dir());
    assert!(Path::new(field(&item, "path")).is_dir());
    assert!(rollback(&reopened, id, field(&op, "op")).is_err());
    Ok(())
}

#[test]
fn moved_replaced_or_unconfirmed_destinations_cannot_be_reused() -> Result<()> {
    let (tmp, db, item, skill) = fixture(false)?;
    let op = manage::install(&db, &skill, "Codex")?;
    let live = Path::new(field(&op, "path"));
    let saved = tmp.path().join("moved");
    fs::rename(live, &saved)?;
    assert_eq!(progress(&db)?["receipts"][0]["stage"], "changed");
    assert!(manage::install(&db, &skill, "Codex").is_err());
    fs::create_dir(live)?;
    fs::copy(saved.join("SKILL.md"), live.join("SKILL.md"))?;
    assert_eq!(progress(&db)?["receipts"][0]["stage"], "changed");
    assert!(rollback(&db, field(&item, "batch"), field(&op, "op")).is_err());
    assert!(manage::undo(&db, &op).is_err());
    assert!(saved.is_dir() && live.is_dir());
    let source = Path::new(field(&item, "path"));
    fs::write(source.join("SKILL.md"), "edited draft")?;
    let changed = db
        .inventory()?
        .into_iter()
        .find(|s| s["id"] == item["id"])
        .unwrap();
    assert!(manage::install(&db, &changed, "FreeHand").is_err());
    assert!(!db.home.join(".freehand/skills").exists());
    Ok(())
}

#[test]
fn snapshot_keeps_private_counts_but_grants_no_control_over_old_locations() -> Result<()> {
    let (tmp, db, item, skill) = fixture(false)?;
    let op = manage::install(&db, &skill, "Codex")?;
    db.db()?.execute_batch("INSERT INTO notes (sid,slug,data) VALUES ('s','cart','{}');
        CREATE TABLE IF NOT EXISTS task_reviews(rev INTEGER PRIMARY KEY,task TEXT NOT NULL,previous INTEGER,payload TEXT NOT NULL);
        INSERT INTO task_reviews(task,payload) VALUES('t','{}');")?;
    Connection::open(db.data.join("lab.sqlite3"))?.execute_batch(
        "CREATE TABLE lab(uid TEXT PRIMARY KEY,skill TEXT,kind TEXT,value TEXT,trials TEXT);
         INSERT INTO lab VALUES ('e','s','plan','{}','[]'),('p','s','plan','{}',NULL),('c','s','case','{}',NULL);")?;
    let private = tmp.path().join("private");
    let report = snapshot(&db.data, &private)?;
    assert_eq!(
        report["counts"],
        json!({"notes":1,"taskReviews":1,"reviews":2,"plans":2,"experiments":1})
    );
    assert_eq!(verify(&private)?["counts"], report["counts"]);
    let copy = tmp.path().join("new");
    assert_eq!(restore(&private, &copy)?["counts"], report["counts"]);
    let restored = Store::new(db.home.clone(), copy)?;
    let before = progress(&restored)?;
    assert_eq!(before["restricted"], true);
    assert_eq!(before["workspace"]["digest"], report["digest"]);
    assert_eq!(before["workspace"]["verified"], true);
    assert_eq!(before["workspace"]["reviews"], 2);
    assert_eq!(before["experiments"], 1);
    assert_eq!(before["receipts"][0]["stage"], "historical");
    assert!(!before.to_string().contains("SKILL.md"));
    assert_eq!(
        handle("status", &json!({}), &restored.data, &[])?["restricted"],
        true
    );
    assert!(handle("create", &json!({}), &restored.data, &[]).is_err());
    assert!(!restored.data.join("git").exists());
    assert!(rollback(&restored, field(&item, "batch"), field(&op, "op")).is_err());
    restored.finish_setup(&db.config()?, false)?;
    assert_eq!(progress(&restored)?["restricted"], false);
    assert_eq!(progress(&restored)?["receipts"][0]["stage"], "historical");
    assert!(manage::undo(&restored, &op).is_err());
    assert!(rollback(&restored, field(&item, "batch"), field(&op, "op")).is_err());
    assert!(Path::new(field(&op, "path")).is_dir());
    assert_eq!(progress(&db)?["receipts"][0]["stage"], "deployed");
    Ok(())
}

#[test]
fn restart_after_publication_waits_for_confirmation_and_repairs_only_the_receipt() -> Result<()> {
    let (_tmp, db, item, skill) = fixture(false)?;
    let op = manage::install(&db, &skill, "Codex")?;
    let path = Path::new(field(&op, "path"));
    let identity = manage::package_identity(path)?;
    // Reproduce the boundary after the rename but before the atomic swap
    // of the install intent for its final operation record.
    {
        let mut conn = db.db()?;
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM ops WHERE id=?", [field(&op, "op")])?;
        store::write_meta(
            &tx,
            &format!("install:{}", catalog::key(&path.to_string_lossy())),
            &op,
        )?;
        tx.commit()?;
    }
    let db = Store::new(db.home, db.data)?;
    for _ in 0..2 {
        let record = &progress(&db)?["receipts"][0];
        assert_eq!(record["stage"], "changed");
        assert!(record["undoOp"].is_null());
        assert_eq!(manage::pending_installs(&db)?, 1);
        assert!(rollback(&db, field(&item, "batch"), field(&op, "op")).is_err());
    }
    let pending = manage::interrupted(&db)?.remove(0);
    assert_eq!(pending["installed"], true);
    manage::recover_interrupted(&db, &pending)?;
    assert!(manage::recover_interrupted(&db, &pending).is_err());
    assert_eq!(manage::package_identity(path)?, identity);
    assert_eq!(manage::pending_installs(&db)?, 0);
    assert_eq!(progress(&db)?["receipts"][0]["stage"], "deployed");
    Ok(())
}

#[test]
fn aborted_fetch_leaves_no_claim_and_replaced_drafts_are_never_auto_retrieved() -> Result<()> {
    let (tmp, db, item, _) = fixture(false)?;
    let batch = nonce()?;
    let staged = tmp.path().join(&batch);
    fs::create_dir_all(staged.join("cart"))?;
    fs::write(staged.join("cart/SKILL.md"), "Another skill")?;
    let conflict = db.data.join("drafts").join(&batch);
    fs::create_dir_all(&conflict)?;
    fs::write(conflict.join("leave-me"), "original")?;
    let mut second = json!({"batch":batch,"key":"cart","slug":"cart"});
    assert!(publish(&db.data, &json!({"id":"shop"}), &mut second, &staged, false).is_err());
    assert_eq!(fs::read_to_string(conflict.join("leave-me"))?, "original");
    let path = Path::new(field(&item, "path"));
    fs::rename(path, tmp.path().join("moved"))?;
    let db = Store::new(db.home, db.data)?;
    let report = progress(&db)?;
    assert_eq!(list(&report["receipts"]).len(), 1);
    assert_eq!(report["receipts"][0]["stage"], "changed");
    assert!(!path.exists());
    Ok(())
}
