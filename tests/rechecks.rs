use anyhow::Result;
use myskills::{
    catalog::text,
    recovery::{self, recheck},
    store::{Progress, Store},
};
use serde_json::{Value, json};
use std::{fs, path::Path, sync::atomic::Ordering};

fn install(path: &Path, name: &str) -> Result<()> {
    fs::create_dir_all(path)?;
    fs::write(
        path.join("SKILL.md"),
        format!("---\nname: {name}\n---\nCheck totals"),
    )?;
    Ok(())
}

fn workspace() -> Result<(tempfile::TempDir, Store)> {
    let root = tempfile::tempdir()?;
    let home = root.path().join("home");
    fs::create_dir_all(home.join(".codex/skills"))?;
    let store = Store::new(home, root.path().join("db"))?;
    Ok((root, store))
}

fn remove(db: &Store) -> Result<Value> {
    install(&db.home.join(".codex/skills/check"), "check")?;
    db.scan(Default::default())?;
    let ds = db.load()?;
    let targets = recovery::preview(db, &ds.skills, &[text(&ds.skills[0]["id"]).to_string()]);
    Ok(recovery::remove(db, &targets)?.receipts.remove(0))
}

#[test]
fn occupied_recovery_path_can_be_checked_again_without_replacing_the_newcomer() -> Result<()> {
    let (_tmp, db) = workspace()?;
    let pending = remove(&db)?;
    let path = db.home.join(".codex/skills/check");
    install(&path, "newcomer")?;
    let occupied = recheck::run(&db, &pending, &Progress::default())?;
    assert_eq!(occupied["check"]["after"], "occupied");
    assert!(recovery::restore(&db, &occupied, false).is_err());
    assert!(recheck::run(&db, &pending, &Progress::default()).is_err());
    assert!(fs::read_to_string(path.join("SKILL.md"))?.contains("newcomer"));
    fs::rename(&path, db.home.join("other"))?;
    let verified = recheck::run(&db, &occupied, &Progress::default())?;
    assert_eq!(verified["check"]["state"], "resolved");
    assert!(db.load()?.skills.is_empty());
    assert!(recovery::restore(&db, &pending, false).is_err());
    recovery::restore(&db, &verified, false)?;
    assert!(fs::read_to_string(path.join("SKILL.md"))?.contains("name: check"));
    assert!(recheck::list(&db)?.is_empty());
    Ok(())
}

#[test]
fn replacing_the_parent_is_not_proof_that_the_entry_is_gone() -> Result<()> {
    let (_tmp, db) = workspace()?;
    let saved = remove(&db)?;
    let parent = db.home.join(".codex/skills");
    fs::rename(&parent, db.home.join("previous"))?;
    fs::create_dir(&parent)?;
    let result = recheck::run(&db, &saved, &Progress::default())?;
    assert_eq!(result["check"]["after"], "changed");
    assert_eq!(result["check"]["state"], "unresolved");
    assert!(recovery::restore(&db, &result, false).is_err());
    recovery::restore(&db, &result, true)?;
    assert!(!parent.join("check").exists());
    assert!(
        db.inventory()?
            .iter()
            .any(|s| s["locations"][0]["scope"] == "草稿")
    );
    Ok(())
}

#[test]
fn explicit_cancel_and_a_changed_scope_leave_the_receipt_untouched() -> Result<()> {
    let (_tmp, db) = workspace()?;
    let item = remove(&db)?;
    let stopped = Progress::default();
    stopped.stop.store(true, Ordering::Release);
    assert!(recheck::run(&db, &item, &stopped).is_err());
    let mut config = db.config()?;
    config["noDirs"] = json!(["Codex"]);
    db.configure(&config)?;
    assert!(recheck::run(&db, &item, &Progress::default()).is_err());
    assert_eq!(recheck::list(&db)?, vec![item]);
    Ok(())
}

#[cfg(unix)]
fn pending_alias(db: &Store, to: &Path) -> Result<Value> {
    std::os::unix::fs::symlink(to, db.home.join(".codex/skills/check"))?;
    db.scan(Default::default())?;
    let ds = db.load()?;
    recheck::remember(db, &ds, 0, 0, 0)
}

#[cfg(unix)]
#[test]
fn unrelated_entries_are_invisible_until_a_full_scan_and_manual_evidence_can_be_cleared()
-> Result<()> {
    let (_tmp, db) = workspace()?;
    let to = db.home.join(".agents/skills/check");
    let before = pending_alias(&db, &to)?;
    let broken = recheck::run(&db, &before, &Progress::default())?;
    assert_eq!(broken["check"]["after"], "broken");
    let first = db.load()?;
    install(&to, "check")?;
    install(&db.home.join(".codex/skills/unrelated"), "unrelated")?;
    let mut edited = broken.clone();
    edited["path"] = json!(db.home.join(".codex/skills/unrelated"));
    assert!(recheck::run(&db, &edited, &Progress::default()).is_err());
    let done = recheck::run(&db, &broken, &Progress::default())?;
    assert_eq!(done["check"]["after"], "repaired");
    assert_eq!(done["path"], before["path"]);
    let ds = db.load()?;
    assert_eq!(ds.skills.len(), 1);
    assert_eq!(ds.skills[0]["slug"], "check");
    assert_eq!(ds.skills[0]["locations"][0]["broken"], false);
    assert_eq!(ds.status, first.status);
    assert!(db.check_sources(&first).is_err());
    assert_eq!(db.inventory()?.len(), 2);
    db.clear_index()?;
    assert!(recheck::list(&db)?.is_empty());
    assert!(to.join("SKILL.md").is_file());
    Ok(())
}

#[cfg(unix)]
#[test]
fn outside_or_disabled_target_does_not_authorize_an_inspection() -> Result<()> {
    for target in ["outside/check", ".agents/skills/check"] {
        let (_tmp, db) = workspace()?;
        let to = db.home.join(target);
        let saved = pending_alias(&db, &to)?;
        let mut config = db.config()?;
        config["noDirs"] = json!(["共享目录"]);
        db.configure(&config)?;
        install(&to, "check")?;
        assert!(recheck::run(&db, &saved, &Progress::default()).is_err());
        assert_eq!(recheck::list(&db)?, vec![saved]);
        assert_eq!(db.load()?.skills[0]["locations"][0]["broken"], true);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn an_unrelated_package_cannot_resolve_a_broken_link() -> Result<()> {
    let (_tmp, db) = workspace()?;
    let to = db.home.join(".agents/skills/check");
    let saved = pending_alias(&db, &to)?;
    install(&to, "different-skill")?;
    let result = recheck::run(&db, &saved, &Progress::default())?;
    assert_eq!(result["check"]["state"], "unresolved");
    assert_eq!(result["check"]["after"], "changed");
    assert_eq!(db.load()?.skills[0]["locations"][0]["broken"], true);
    Ok(())
}
