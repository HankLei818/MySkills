//! Every operation and interruption uses a disposable home.
use anyhow::Result;
use myskills::{
    catalog::text,
    recovery::{self, Target},
    store::{Progress, Store},
};
use std::{fs, path::Path, sync::atomic::Ordering};

fn install(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    fs::write(path.join("SKILL.md"), "---\nname: audit\n---\nSynthetic")?;
    Ok(())
}
fn fixture() -> Result<(tempfile::TempDir, Store)> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("test-home");
    fs::create_dir_all(home.join(".codex/skills"))?;
    let db = Store::new(home, tmp.path().join("data"))?;
    Ok((tmp, db))
}
fn selected(db: &Store) -> Result<Target> {
    let skills = db.inventory()?;
    let ids = skills
        .iter()
        .map(|s| text(&s["id"]).to_owned())
        .collect::<Vec<_>>();
    Ok(recovery::preview(db, &skills, &ids)
        .into_iter()
        .find(|t| t.allowed() && t.agent == "Codex")
        .unwrap())
}

#[test]
fn cancel_before_a_write_preserves_the_original_and_the_exact_pending_receipt() -> Result<()> {
    let (_tmp, db) = fixture()?;
    let path = db.home.join(".codex/skills/audit");
    install(&path)?;
    let target = selected(&db)?;
    let stopped = Progress::default();
    stopped.stop.store(true, Ordering::Release);
    let batch = recovery::remove_with_progress(&db, std::slice::from_ref(&target), &stopped)?;
    assert!(batch.cancelled && batch.receipts.is_empty() && batch.done == 0);
    assert!(!stopped.committing.load(Ordering::Acquire));
    assert!(path.is_dir());
    assert!(!db.data.join("recovery").exists());
    let saved = recovery::remove(&db, &[target])?;
    assert!(!saved.cancelled && saved.done == 1);
    assert_eq!(saved.receipts, recovery::entries(&db)?);
    let item = &saved.receipts[0];
    assert_eq!(item["check"]["state"], "pending");
    assert_eq!(Path::new(text(&item["path"])), path);
    assert!(item["parentIdentity"].is_string() && item["targetIdentity"].is_string());
    assert!(recovery::restore_with_progress(&db, item, false, &stopped).is_err());
    assert!(recovery::restore_with_progress(&db, item, true, &stopped).is_err());
    assert!(recovery::purge_with_progress(&db, item, &stopped).is_err());
    assert_eq!(saved.receipts, recovery::entries(&db)?);
    assert!(!path.exists() && !db.data.join("drafts").exists());
    Ok(())
}

#[test]
fn same_bytes_at_a_replaced_location_do_not_authorize_the_move() -> Result<()> {
    let (temp, db) = fixture()?;
    let path = db.home.join(".codex/skills/audit");
    install(&path)?;
    let target = selected(&db)?;
    fs::rename(&path, temp.path().join("previous"))?;
    install(&path)?;
    let blocked = recovery::remove(&db, &[target])?;
    assert!(blocked.receipts.is_empty() && blocked.done == 0 && blocked.skipped.len() == 1);
    assert!(path.join("SKILL.md").is_file());
    assert!(recovery::entries(&db)?.is_empty());
    Ok(())
}

#[test]
fn replacing_a_parent_or_occupying_the_destination_preserves_both_sides() -> Result<()> {
    let (temp, db) = fixture()?;
    let parent = db.home.join(".codex/skills");
    let path = parent.join("audit");
    install(&path)?;
    let target = selected(&db)?;
    let previous = temp.path().join("old-parent");
    fs::rename(&parent, &previous)?;
    fs::create_dir(&parent)?;
    fs::rename(previous.join("audit"), &path)?;
    assert_eq!(recovery::remove(&db, &[target])?.done, 0);
    let batch = recovery::remove(&db, &[selected(&db)?])?;
    let item = &batch.receipts[0];
    let new_parent = temp.path().join("new-parent");
    fs::rename(&parent, &new_parent)?;
    fs::rename(&previous, &parent)?;
    assert!(recovery::restore(&db, item, false).is_err());
    assert!(!path.exists());
    fs::rename(&parent, &previous)?;
    fs::rename(&new_parent, &parent)?;
    fs::write(&path, "leave this file here")?;
    assert!(recovery::restore(&db, item, false).is_err());
    assert_eq!(fs::read_to_string(&path)?, "leave this file here");
    assert_eq!(recovery::entries(&db)?, batch.receipts);
    fs::remove_file(&path)?;
    recovery::restore(&db, item, false)?;
    assert!(path.join("SKILL.md").is_file());
    assert!(recovery::entries(&db)?.is_empty());
    Ok(())
}

#[cfg(unix)]
#[test]
fn an_unchanged_link_to_a_different_directory_requires_a_new_preview() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (temp, db) = fixture()?;
    let dest = db.home.join(".agents/skills/audit");
    let link = db.home.join(".codex/skills/audit");
    install(&dest)?;
    symlink(&dest, &link)?;
    let target = selected(&db)?;
    fs::rename(&dest, temp.path().join("old"))?;
    install(&dest)?;
    assert_eq!(recovery::remove(&db, &[target])?.done, 0);
    assert!(link.is_symlink());
    let batch = recovery::remove(&db, &[selected(&db)?])?;
    let item = &batch.receipts[0];
    fs::rename(&dest, temp.path().join("current"))?;
    install(&dest)?;
    assert!(recovery::restore(&db, item, false).is_err());
    assert!(!link.is_symlink());
    assert_eq!(recovery::entries(&db)?, batch.receipts);
    assert!(dest.join("SKILL.md").is_file());
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_repaired_link_or_occupied_dangling_link_is_never_removed_or_overwritten() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (_tmp, db) = fixture()?;
    let link = db.home.join(".codex/skills/audit");
    let missing = db.home.join(".agents/skills/audit");
    symlink(&missing, &link)?;
    let broken = selected(&db)?;
    install(&missing)?;
    assert_eq!(recovery::remove(&db, &[broken])?.done, 0);
    assert!(link.is_symlink());
    let batch = recovery::remove(&db, &[selected(&db)?])?;
    symlink("do-not-overwrite", &link)?;
    assert!(recovery::restore(&db, &batch.receipts[0], false).is_err());
    assert_eq!(link.read_link()?, Path::new("do-not-overwrite"));
    assert_eq!(recovery::entries(&db)?, batch.receipts);
    Ok(())
}
