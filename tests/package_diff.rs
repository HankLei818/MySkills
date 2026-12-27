//! Only temporary homes, installation roots, drafts and indexes are exercised.
use anyhow::Result;
use myskills::{
    catalog::{key, text},
    manage,
    organize::diff::{Relation, compare},
    store::{Dataset, Store},
};
use serde_json::json;
use std::{fs, path::Path};
use tempfile::TempDir;

const ENTRY: &str = "---\nname: audit\n---\nRAW-private-entry";
const A: &str = ".codex/skills/audit";
const B: &str = ".freehand/skills/audit";

fn package(path: &Path) -> Result<()> {
    fs::create_dir_all(path.join("scripts"))?;
    fs::write(path.join("SKILL.md"), ENTRY)?;
    fs::write(path.join("scripts/run.py"), "RAW-original")?;
    Ok(())
}

fn fixture() -> Result<(TempDir, Store, String, String)> {
    let temp = tempfile::tempdir()?;
    let home = temp.path().join("isolated-home");
    for folder in [A, B] {
        package(&home.join(folder))?;
    }
    let db = Store::new(home, temp.path().join("index"))?;
    let a = key(&db.home.join(A).to_string_lossy());
    let b = key(&db.home.join(B).to_string_lossy());
    Ok((temp, db, a, b))
}

fn scan(db: &Store) -> Result<Dataset> {
    db.scan(Default::default())?;
    db.load()
}

#[test]
fn compares_scripts_without_returning_text_or_modifying_sources() -> Result<()> {
    let (_temp, db, a, b) = fixture()?;
    let initial = scan(&db)?;
    let identical = compare(&db, &initial, &a, &b)?;
    assert_eq!(identical.relation, Relation::Identical);
    assert_eq!(identical.diff.unchanged, 2);
    assert!(identical.diff.files.is_empty());

    let script = db.home.join(B).join("scripts/run.py");
    fs::write(&script, "RAW-modified")?;
    let modified = script.metadata()?.modified()?;
    let stale = compare(&db, &initial, &a, &b).unwrap_err();
    assert!(!format!("{stale:#}").contains("isolated-home"));

    let current = scan(&db)?;
    let report = compare(&db, &current, &a, &b)?;
    assert_eq!(report.relation, Relation::Different);
    assert_eq!(report.diff.unchanged, 1);
    assert_eq!(report.diff.files.len(), 1);
    let file = &report.diff.files[0];
    assert_eq!(file.path, "scripts/run.py");
    assert!(file.content_changed() && !file.permission_changed());
    assert!(file.lines.is_empty());
    assert!(!format!("{report:?}").contains("RAW-"));
    assert!(!format!("{report:?}").contains("isolated-home"));
    assert_eq!(fs::read_to_string(&script)?, "RAW-modified");
    assert_eq!(modified, script.metadata()?.modified()?);
    assert_eq!(
        fs::read_to_string(db.home.join(A).join("scripts/run.py"))?,
        "RAW-original"
    );

    // The text preview used for existing draft/install flows is unchanged.
    let by_id = |id: &str| current.skills.iter().find(|s| s["id"] == id).unwrap();
    let preview = manage::compare_packages(&db, by_id(&a), by_id(&b))?;
    assert!(!preview.files[0].lines.is_empty());
    Ok(())
}

#[test]
fn drafts_and_binary_changes_never_expose_lines() -> Result<()> {
    let (_temp, db, a, _b) = fixture()?;
    let draft = manage::draft(&db, "audit", ENTRY, None)?;
    fs::write(db.home.join(A).join("binary"), [0, 255, 7])?;
    let ds = scan(&db)?;
    let report = compare(&db, &ds, &a, &draft)?;
    assert_eq!(report.relation, Relation::Different);
    assert_eq!(report.diff.files.len(), 2);
    assert!(report.diff.files.iter().any(|f| f.binary));
    assert!(
        report
            .diff
            .files
            .iter()
            .all(|f| f.after.is_none() && f.lines.is_empty())
    );
    let reverse = compare(&db, &ds, &draft, &a)?;
    assert!(
        reverse
            .diff
            .files
            .iter()
            .all(|f| f.before.is_none() && f.lines.is_empty())
    );
    Ok(())
}

#[test]
fn no_equality_for_missing_identity_oversize_or_replaced_roots() -> Result<()> {
    let (temp, db, a, b) = fixture()?;
    let mut old = scan(&db)?;
    let root = db.home.join(B);
    fs::rename(&root, temp.path().join("previous"))?;
    package(&root)?;
    assert!(compare(&db, &old, &a, &b).is_err());
    old = scan(&db)?;
    old.skills.iter_mut().find(|s| s["id"] == a).unwrap()["locations"][0]["targetIdentity"] =
        json!(null);
    assert!(compare(&db, &old, &a, &b).is_err());

    fs::File::create(root.join("oversize"))?.set_len(32 * 1024 * 1024 + 1)?;
    let oversized = scan(&db)?;
    let entry = oversized.skills.iter().find(|s| s["id"] == b).unwrap();
    assert!(text(&entry["version"]).is_empty());
    assert!(compare(&db, &oversized, &a, &b).is_err());
    assert!(compare(&db, &oversized, &b, &b).is_err());
    Ok(())
}

#[test]
fn revoked_or_unconfirmed_sources_and_forged_locations_are_rejected() -> Result<()> {
    let (_temp, db, a, b) = fixture()?;
    let mut ds = scan(&db)?;
    ds.skills.iter_mut().find(|s| s["id"] == b).unwrap()["locations"][0]["agent"] = json!("Codex");
    assert!(compare(&db, &ds, &a, &b).is_err());
    let current = db.load()?;
    let sql = rusqlite::Connection::open(db.data.join("index.sqlite3"))?;
    sql.execute(
        "update meta set data=? where key='setup'",
        [json!("restored").to_string()],
    )?;
    assert!(compare(&db, &current, &a, &b).is_err());
    sql.execute(
        "update meta set data=? where key='setup'",
        [json!("ready").to_string()],
    )?;
    let mut config = db.config()?;
    config["noDirs"] = json!(["Codex"]);
    db.configure(&config)?;
    assert!(compare(&db, &current, &a, &b).is_err());
    assert!(compare(&db, &db.load()?, &a, &b).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn two_links_share_one_package_and_every_alias_is_rechecked() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (_temp, db, a, b) = fixture()?;
    let links = [
        db.home.join(".agents/skills/audit"),
        db.home.join(".pi/agent/skills/audit"),
    ];
    for link in &links {
        fs::create_dir_all(link.parent().unwrap())?;
        symlink(db.home.join(A), link)?;
    }
    let ds = scan(&db)?;
    assert_eq!(ds.skills.len(), 2);
    let report = compare(&db, &ds, &a, &a)?;
    assert_eq!(report.relation, Relation::SameTarget);
    assert_eq!((report.left_locations, report.right_locations), (3, 3));
    assert_eq!(report.diff.unchanged, 2);
    fs::remove_file(&links[1])?;
    symlink(db.home.join(B), &links[1])?;
    assert!(compare(&db, &ds, &a, &b).is_err());
    assert!(compare(&db, &ds, &a, &a).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn permission_only_changes_are_visible_and_unreadable_or_linked_children_fail_closed() -> Result<()>
{
    use std::os::unix::fs::{PermissionsExt, symlink};
    let (temp, db, a, b) = fixture()?;
    let scripts = db.home.join(A).join("scripts");
    fs::set_permissions(scripts.join("run.py"), fs::Permissions::from_mode(0o755))?;
    let ds = scan(&db)?;
    let report = compare(&db, &ds, &a, &b)?;
    let file = &report.diff.files[0];
    assert!(file.permission_changed() && !file.content_changed());
    let original = scripts.metadata()?.permissions();
    fs::set_permissions(&scripts, fs::Permissions::from_mode(0o000))?;
    if fs::read_dir(&scripts).is_err() {
        assert!(compare(&db, &ds, &a, &b).is_err());
        assert!(compare(&db, &scan(&db)?, &a, &b).is_err());
    }
    fs::set_permissions(&scripts, original)?;
    let outside = temp.path().join("elsewhere");
    fs::write(&outside, "RAW-other")?;
    symlink(&outside, scripts.join("link"))?;
    assert!(compare(&db, &ds, &a, &b).is_err());
    assert!(compare(&db, &scan(&db)?, &a, &b).is_err());
    assert_eq!(fs::read_to_string(&outside)?, "RAW-other");
    Ok(())
}
