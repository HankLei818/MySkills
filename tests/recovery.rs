use anyhow::Result;
use myskills::{catalog, manage, recovery, store::Store};
use std::fs;

fn setup() -> Result<(tempfile::TempDir, Store)> {
    let tmp = tempfile::tempdir()?;
    let p = tmp.path().join("home");
    fs::create_dir_all(p.join(".codex/skills"))?;
    fs::create_dir_all(p.join(".claude/skills"))?;
    let db = Store::new(p, tmp.path().join("state"))?;
    Ok((tmp, db))
}

fn package(path: &std::path::Path) -> Result<()> {
    fs::create_dir_all(path)?;
    fs::write(
        path.join("SKILL.md"),
        "---\nname: summarize\n---\nSummarize",
    )?;
    Ok(())
}

fn all(db: &Store) -> Result<Vec<recovery::Target>> {
    let skills = db.inventory()?;
    let ids = skills
        .iter()
        .map(|s| catalog::text(&s["id"]).to_owned())
        .collect::<Vec<_>>();
    Ok(recovery::preview(db, &skills, &ids))
}

#[test]
fn only_chosen_positions_move_and_restore_never_clobbers() -> Result<()> {
    let (_tmp, db) = setup()?;
    let root = db.home.join(".codex/skills/summarize");
    let shared = db.home.join(".agents/skills/summarize");
    package(&root)?;
    package(&shared)?;
    let targets = all(&db)?;
    assert_eq!(targets.iter().filter(|t| t.allowed()).count(), 1);
    let result = recovery::remove(&db, &targets)?;
    assert_eq!(result.done, 1);
    assert!(shared.exists() && !root.exists());
    let item = recovery::entries(&db)?.remove(0);
    fs::create_dir(&root)?;
    assert!(recovery::restore(&db, &item, false).is_err());
    assert_eq!(fs::read_dir(&root)?.count(), 0);
    fs::remove_dir(&root)?;
    recovery::restore(&db, &item, false)?;
    assert_eq!(catalog::fingerprint(&shared), catalog::fingerprint(&root));
    assert!(recovery::entries(&db)?.is_empty());
    assert!(recovery::purge(&db, &item).is_err());
    Ok(())
}

#[test]
fn contents_and_identity_must_match_on_every_transition() -> Result<()> {
    let (_tmp, db) = setup()?;
    let root = db.home.join(".codex/skills/summarize");
    package(&root)?;
    let targets = all(&db)?;
    fs::write(root.join("SKILL.md"), "new")?;
    assert_eq!(recovery::remove(&db, &targets)?.done, 0);
    assert!(root.exists());
    let targets = all(&db)?;
    fs::rename(&root, root.with_file_name(".backup"))?;
    package(&root)?;
    fs::write(root.join("SKILL.md"), "new")?;
    assert_eq!(recovery::remove(&db, &targets)?.done, 0);
    let targets = all(&db)?;
    assert_eq!(recovery::remove(&db, &targets)?.done, 1);
    let item = recovery::entries(&db)?.remove(0);
    let saved = db
        .data
        .join("recovery")
        .join(catalog::text(&item["op"]))
        .join("summarize");
    fs::write(saved.join("SKILL.md"), "edited")?;
    assert!(recovery::purge(&db, &item).is_err());
    assert!(saved.exists());
    Ok(())
}

#[test]
fn same_content_group_must_keep_an_independent_copy() -> Result<()> {
    let (_tmp, db) = setup()?;
    for dir in [".codex/skills", ".claude/skills"] {
        package(&db.home.join(dir).join("summarize"))?;
    }
    let targets = all(&db)?;
    assert_eq!(recovery::remove(&db, &targets)?.done, 0);
    assert_eq!(recovery::remove(&db, &targets[..1])?.done, 1);
    assert_eq!(recovery::remove(&db, &targets[1..])?.done, 0);
    let item = recovery::entries(&db)?.remove(0);
    recovery::restore(&db, &item, true)?;
    assert!(all(&db)?.iter().any(|t| t.agent == "草稿"));
    Ok(())
}

#[test]
fn draft_only_and_undo_are_recoverable() -> Result<()> {
    let (_tmp, db) = setup()?;
    manage::draft(&db, "summarize", "summarize", None)?;
    let src = db.inventory()?.remove(0);
    let op = manage::install(&db, &src, "Codex")?;
    manage::undo(&db, &op)?;
    let item = recovery::entries(&db)?.remove(0);
    recovery::restore(&db, &item, false)?;
    assert!(db.home.join(".codex/skills/summarize/SKILL.md").is_file());
    let draft = all(&db)?.into_iter().find(|t| t.agent == "草稿").unwrap();
    assert_eq!(recovery::remove(&db, &[draft])?.done, 1);
    let item = recovery::entries(&db)?.remove(0);
    recovery::purge(&db, &item)?;
    assert!(recovery::entries(&db)?.is_empty());
    Ok(())
}

fn undone_install(db: &Store) -> Result<serde_json::Value> {
    manage::draft(db, "summarize", "first", None)?;
    let op = manage::install(db, &db.inventory()?.remove(0), "Codex")?;
    manage::undo(db, &op)?;
    assert_eq!(db.load()?.changes[0]["undone"], true);
    Ok(recovery::entries(db)?.remove(0))
}

#[test]
fn restored_install_can_upgrade_and_be_undone_again() -> Result<()> {
    let (_tmp, db) = setup()?;
    let item = undone_install(&db)?;
    let db = Store::new(db.home.clone(), db.data.clone())?;
    recovery::restore(&db, &item, false)?;
    assert!(recovery::entries(&db)?.is_empty());
    let id = manage::draft(&db, "summarize", "second", None)?;
    let skills = db.inventory()?;
    let draft = skills.iter().find(|s| s["id"] == id).unwrap();
    let changes = db.load()?.changes;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["undone"], false);
    assert!(manage::Upgrade::preview(&skills, &changes, draft, "Codex").is_some());
    manage::undo(&db, &changes[0])?;
    assert!(!db.home.join(".codex/skills/summarize").exists());
    assert_eq!(recovery::entries(&db)?.len(), 1);
    Ok(())
}

#[test]
fn draft_or_mismatched_identity_never_reactivates_an_install() -> Result<()> {
    for as_draft in [true, false] {
        let (_tmp, db) = setup()?;
        let item = undone_install(&db)?;
        let mut op = db.load()?.changes.remove(0);
        if !as_draft {
            op["identity"] = serde_json::json!("replacement");
            db.save_op(&op)?;
        }
        recovery::restore(&db, &item, as_draft)?;
        assert_eq!(db.load()?.changes, [op]);
        assert_eq!(db.home.join(".codex/skills/summarize").exists(), !as_draft);
        assert!(recovery::entries(&db)?.is_empty());
    }
    Ok(())
}

#[test]
fn legacy_rollback_reconnects_only_its_own_installation() -> Result<()> {
    let (_tmp, db) = setup()?;
    manage::draft(&db, "summarize", "legacy", None)?;
    let mut op = manage::install(&db, &db.inventory()?.remove(0), "Codex")?;
    let old = db.data.join("recovery").join(catalog::text(&op["op"]));
    fs::create_dir_all(&old)?;
    fs::rename(catalog::text(&op["path"]), old.join("summarize"))?;
    op["undone"] = serde_json::json!(true);
    db.save_op(&op)?;
    let item = recovery::entries(&db)?.remove(0);
    recovery::restore(&db, &item, false)?;
    let restored = db.load()?.changes.remove(0);
    assert_eq!(restored["op"], op["op"]);
    assert_eq!(restored["undone"], false);
    manage::undo(&db, &restored)?;
    assert_eq!(recovery::entries(&db)?.len(), 1);
    Ok(())
}

#[test]
fn legacy_rollback_rejects_a_mismatched_parent_without_consuming_its_copy() -> Result<()> {
    let (_tmp, db) = setup()?;
    manage::draft(&db, "summarize", "legacy", None)?;
    let mut op = manage::install(&db, &db.inventory()?.remove(0), "Codex")?;
    let old = db.data.join("recovery").join(catalog::text(&op["op"]));
    fs::create_dir_all(&old)?;
    let target = std::path::Path::new(catalog::text(&op["path"])).to_owned();
    fs::rename(&target, old.join("summarize"))?;
    op["undone"] = serde_json::json!(true);
    op["parentIdentity"] = serde_json::json!("another directory");
    db.save_op(&op)?;
    let item = recovery::entries(&db)?.remove(0);
    assert!(recovery::restore(&db, &item, false).is_err());
    assert!(!target.exists());
    assert_eq!(recovery::entries(&db)?, [item]);
    assert_eq!(db.load()?.changes, [op]);
    Ok(())
}

#[cfg(unix)]
#[test]
fn relative_link_restores_only_to_the_previewed_target() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (_tmp, db) = setup()?;
    let link = db.home.join(".codex/skills/summarize");
    let shared = db.home.join(".agents/skills/summarize");
    let relative = std::path::Path::new("../../.agents/skills/summarize");
    symlink(relative, &link)?;
    assert_eq!(recovery::remove(&db, &all(&db)?)?.done, 1);
    let item = recovery::entries(&db)?.remove(0);
    package(&shared)?;
    assert!(recovery::restore(&db, &item, false).is_err());
    assert!(!link.is_symlink());
    recovery::purge(&db, &item)?;
    symlink(relative, &link)?;
    assert_eq!(recovery::remove(&db, &all(&db)?)?.done, 1);
    let item = recovery::entries(&db)?.remove(0);
    let other = shared.with_file_name("other");
    fs::rename(&shared, &other)?;
    symlink(&other, &shared)?;
    assert!(recovery::restore(&db, &item, false).is_err());
    assert!(!link.is_symlink());
    fs::remove_file(&shared)?;
    fs::rename(&other, &shared)?;
    recovery::restore(&db, &item, false)?;
    assert_eq!(link.read_link()?, relative);
    assert_eq!(link.canonicalize()?, shared);
    Ok(())
}

#[cfg(unix)]
#[test]
fn only_leaf_links_move_and_purge_does_not_follow() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (_tmp, db) = setup()?;
    let shared = db.home.join(".agents/skills/summarize");
    let link = db.home.join(".codex/skills/summarize");
    package(&shared)?;
    symlink(&shared, &link)?;
    let targets = all(&db)?;
    assert_eq!(recovery::remove(&db, &targets)?.done, 1);
    assert!(shared.is_dir() && !link.is_symlink());
    let item = recovery::entries(&db)?.remove(0);
    recovery::restore(&db, &item, false)?;
    assert_eq!(link.read_link()?, shared);
    let targets = all(&db)?;
    assert_eq!(recovery::remove(&db, &targets)?.done, 1);
    let item = recovery::entries(&db)?.remove(0);
    recovery::purge(&db, &item)?;
    assert!(shared.join("SKILL.md").exists());
    symlink("../missing", &link)?;
    let targets = all(&db)?;
    assert_eq!(recovery::remove(&db, &targets)?.done, 1);
    let item = recovery::entries(&db)?.remove(0);
    recovery::restore(&db, &item, false)?;
    assert_eq!(link.read_link()?, std::path::Path::new("../missing"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn reject_linked_parents_and_references_added_after_preview() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (tmp, db) = setup()?;
    let root = db.home.join(".codex/skills/summarize");
    package(&root)?;
    let targets = all(&db)?;
    symlink(&root, db.home.join(".claude/skills/live"))?;
    assert_eq!(recovery::remove(&db, &targets)?.done, 0);
    assert!(root.join("SKILL.md").exists());
    let external = tmp.path().join("elsewhere");
    package(&external.join("nested"))?;
    symlink(&external, db.home.join(".codex/skills/parent"))?;
    let targets = all(&db)?;
    assert!(
        targets
            .iter()
            .filter(|t| t.path.ends_with("nested"))
            .all(|t| !t.allowed())
    );
    fs::create_dir_all(db.data.join("outer"))?;
    symlink(db.data.join("outer"), db.data.join("recovery"))?;
    assert!(recovery::remove(&db, &targets).map_or(true, |result| result.done == 0));
    assert!(root.exists() && external.join("nested").exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn changed_link_is_preserved_and_unknown_ancestors_never_followed() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (_tmp, db) = setup()?;
    let root = db.home.join(".codex/skills/summarize");
    symlink(".first", &root)?;
    let targets = all(&db)?;
    fs::remove_file(&root)?;
    symlink(".second", &root)?;
    assert_eq!(recovery::remove(&db, &targets)?.done, 0);
    assert_eq!(root.read_link()?, std::path::Path::new(".second"));
    let targets = all(&db)?;
    fs::create_dir(root.parent().unwrap().join(".second"))?;
    assert_eq!(recovery::remove(&db, &targets)?.done, 0);
    assert!(root.is_symlink());
    Ok(())
}

#[test]
fn retained_decisions_survive_reopen_and_modified_receipts_are_rejected() -> Result<()> {
    let (_tmp, db) = setup()?;
    let root = db.home.join(".codex/skills/summarize");
    package(&root)?;
    recovery::keep(&db, &["test-identity".into()])?;
    let reopened = Store::new(db.home.clone(), db.data.clone())?;
    assert!(recovery::kept(&reopened)?.contains("test-identity"));
    recovery::keep(&db, &[])?;
    assert!(recovery::kept(&db)?.is_empty());
    let t = all(&db)?;
    assert_eq!(recovery::remove(&db, &t)?.done, 1);
    let mut item = recovery::entries(&reopened)?.remove(0);
    item["path"] = serde_json::json!(db.data.join("outside"));
    assert!(recovery::restore(&db, &item, false).is_err());
    assert!(recovery::purge(&db, &item).is_err());
    assert_eq!(recovery::entries(&db)?.len(), 1);
    assert!(!db.data.join("outside").exists());
    Ok(())
}

#[test]
fn nested_skills_and_version_control_directories_require_manual_review() -> Result<()> {
    let (_tmp, db) = setup()?;
    let root = db.home.join(".codex/skills/summarize");
    package(&root)?;
    fs::create_dir(root.join(".git"))?;
    let target = all(&db)?;
    assert!(!target[0].allowed());
    fs::remove_dir(root.join(".git"))?;
    package(&root.join("inner"))?;
    let target = all(&db)?;
    assert!(!target[0].allowed());
    Ok(())
}

#[cfg(unix)]
#[test]
fn disabling_projects_retains_known_aliases_without_blocking_unrelated_locations() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (_tmp, db) = setup()?;
    let root = db.home.join(".codex/skills/summarize");
    let other = db.home.join(".codex/skills/check");
    let link = db.home.join("Projects/工作区/.claude/skills/alias");
    package(&root)?;
    package(&other)?;
    fs::write(other.join("SKILL.md"), "Check")?;
    fs::create_dir_all(link.parent().unwrap())?;
    symlink(&root, &link)?;
    assert_eq!(db.inventory()?.len(), 2);
    assert!(recovery::ensure_independent(&db, &root).is_err());
    db.configure(&serde_json::json!({"days":0,"project":false}))?;
    db.inventory()?;
    let db = Store::new(db.home.clone(), db.data.clone())?;
    assert!(recovery::ensure_independent(&db, &root).is_err());
    recovery::ensure_independent(&db, &other)?;
    let targets = all(&db)?;
    assert!(!targets.iter().find(|t| t.path == root).unwrap().allowed());
    assert_eq!(recovery::remove(&db, &targets)?.done, 1);
    assert!(!other.exists() && root.is_dir() && link.is_symlink());
    Ok(())
}

#[test]
fn disabled_unrelated_roots_do_not_block_personal_package_removal() -> Result<()> {
    let (_tmp, db) = setup()?;
    let root = db.home.join(".codex/skills/summarize");
    let custom = db.home.join("not-selected");
    package(&root)?;
    db.configure(&serde_json::json!({
        "days":0,"noDirs":["Claude Code"],"roots":[custom],"disabledRoots":[custom]
    }))?;
    let targets = all(&db)?;
    recovery::ensure_independent(&db, &root)?;
    assert_eq!(recovery::remove(&db, &targets)?.done, 1);
    assert!(!root.exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn supplementary_check_is_per_alias_preview_only_and_rechecked_before_removal() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (_tmp, db) = setup()?;
    let root = db.home.join(".codex/skills/summarize");
    let project = db.home.join("Projects/work/.claude/skills");
    let a = project.join("a");
    let b = project.join("b");
    package(&root)?;
    fs::create_dir_all(&project)?;
    symlink(&root, &a)?;
    symlink(&root, &b)?;
    db.inventory()?;
    // Simulate a pre-0.4.2 catalog without the alias registry.
    rusqlite::Connection::open(db.data.join("index.sqlite3"))?
        .execute("DELETE FROM meta WHERE key='known_skill_links'", [])?;
    let conf = serde_json::json!({"days":0,"project":false});
    db.scan_scope(Default::default(), &conf, false)?;
    let db = Store::new(db.home.clone(), db.data.clone())?;
    fs::remove_file(&a)?;
    let mut target = all(&db)?.remove(0);
    assert_eq!(target.references.pending, [a.clone(), b.clone()]);
    let untouched = target.clone();
    target.check_once(&db, &project.join("not-recorded"));
    assert_eq!(target, untouched);
    target.check_once(&db, &a);
    assert_eq!(target.references.cleared, 1);
    assert_eq!(target.references.pending, std::slice::from_ref(&b));
    assert!(target.references.confirmed.is_empty());
    assert!(!target.allowed());
    target.check_once(&db, &b);
    assert_eq!(target.references.confirmed, std::slice::from_ref(&b));
    assert!(!target.allowed());
    assert_eq!(db.config()?, conf);
    fs::remove_file(&b)?;
    let mut target = all(&db)?.remove(0);
    assert!(target.needs_check());
    target.check_once(&db, &a);
    target.check_once(&db, &b);
    assert!(target.allowed());
    assert!(!all(&db)?[0].allowed());
    assert!(recovery::ensure_independent(&db, &root).is_err());
    symlink(&root, &b)?;
    assert_eq!(
        recovery::remove(&db, std::slice::from_ref(&target))?.done,
        0
    );
    assert!(root.is_dir() && b.is_symlink());
    fs::remove_file(&b)?;
    assert_eq!(recovery::remove(&db, &[target])?.done, 1);
    assert_eq!(db.config()?, conf);
    recovery::restore(&db, &recovery::entries(&db)?.remove(0), false)?;
    assert!(root.is_dir());
    Ok(())
}

#[cfg(unix)]
#[test]
fn disabled_custom_root_and_replaced_parent_stay_unresolved() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (tmp, db) = setup()?;
    let root = db.home.join(".codex/skills/summarize");
    let custom = db.home.join("external");
    let alias = custom.join("a");
    package(&root)?;
    fs::create_dir_all(&custom)?;
    symlink(&root, &alias)?;
    db.configure(&serde_json::json!({"days":0,"roots":[custom]}))?;
    db.inventory()?;
    db.configure(&serde_json::json!({"days":0,"roots":[custom],"disabledRoots":[custom]}))?;
    fs::rename(&custom, tmp.path().join("saved"))?;
    let other = tmp.path().join("empty");
    fs::create_dir(&other)?;
    symlink(&other, &custom)?;
    let mut target = all(&db)?.remove(0);
    assert!(target.needs_check());
    target.check_once(&db, &alias);
    assert!(target.needs_check() && !target.allowed());
    assert!(target.problem.contains("权限或指向不明"));
    assert_eq!(recovery::remove(&db, &[target])?.done, 0);
    assert!(root.exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn unlink_is_independent_of_removing_target_and_rechecks_consent() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (_tmp, db) = setup()?;
    let root = db.home.join(".codex/skills/summarize");
    let alias = db.home.join(".claude/skills/alias");
    package(&root)?;
    symlink(&root, &alias)?;
    let rows = all(&db)?;
    let link = rows.iter().find(|r| r.path == alias).unwrap();
    let entity = rows.iter().find(|r| r.path == root).unwrap();
    assert!(link.allowed() && link.is_link() && !entity.allowed());
    assert_eq!(entity.references.confirmed, std::slice::from_ref(&alias));
    db.configure(&serde_json::json!({"days":0,"noDirs":["Claude Code"]}))?;
    assert_eq!(recovery::remove(&db, &rows)?.done, 0);
    assert!(alias.is_symlink());
    assert!(all(&db)?[0].needs_check());
    db.configure(&serde_json::json!({"days":0}))?;
    assert_eq!(recovery::remove(&db, &all(&db)?)?.done, 1);
    assert!(root.is_dir() && !alias.is_symlink());
    recovery::ensure_independent(&db, &root)?;
    Ok(())
}
