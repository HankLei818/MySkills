use anyhow::Result;
use myskills::{
    catalog::{key, text},
    organize::{Change, Summary},
    store::Store,
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::fs;

fn workspace() -> Result<(tempfile::TempDir, Store, [String; 2])> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    let paths =
        [".codex/skills", ".claude/skills"].map(|scope| home.join(scope).join("git-review"));
    for path in &paths {
        fs::create_dir_all(path)?;
        fs::write(path.join("SKILL.md"), "Review")?;
    }
    #[cfg(unix)]
    {
        let shared = home.join(".agents/skills");
        fs::create_dir_all(&shared)?;
        std::os::unix::fs::symlink(&paths[0], shared.join("git-review"))?;
    }
    let db = Store::new(home, tmp.path().join("data"))?;
    assert_eq!(db.inventory()?.len(), 2);
    let ids = paths.map(|p| key(&p.canonicalize().unwrap().to_string_lossy()));
    Ok((tmp, db, ids))
}

fn skill(db: &Store, id: &str) -> Result<Value> {
    Ok(db
        .load()?
        .skills
        .into_iter()
        .find(|s| s["id"] == id)
        .unwrap())
}

#[test]
fn categories_follow_physical_copies_and_survive_renames() -> Result<()> {
    let (_tmp, db, [first, second]) = workspace()?;
    let initial = db.inventory()?;
    let summary = Summary::from_data(&db.load()?);
    assert_eq!((summary.personal, summary.identical), (2, 1));
    #[cfg(unix)]
    assert_eq!(summary.locations, 3);
    db.organize(Change::Create(" 审查 "))?;
    let id = db.load()?.categories.into_keys().next().unwrap();
    db.organize(Change::Assign(std::slice::from_ref(&first), &id))?;
    db.organize(Change::Rename(&id, "代码检查"))?;
    db.organize(Change::Archive(std::slice::from_ref(&first), true))?;
    let db = Store::new(db.home.clone(), db.data.clone())?;
    assert_eq!(db.inventory()?, initial);
    let a = skill(&db, &first)?;
    assert_eq!(a["group"], "代码检查");
    assert_eq!(a["category"], id);
    assert_eq!(a["archived"], true);
    assert!(skill(&db, &second)?["category"].is_null());
    let summary = Summary::from_data(&db.load()?);
    assert_eq!(summary.counts[""], 1);
    assert!(!summary.counts.contains_key(&id));
    assert_eq!(summary.suggestions, [(second, "开发工具".to_owned())]);
    Ok(())
}

#[test]
fn legacy_groups_migrate_on_edit_and_can_be_merged_removed_and_undone() -> Result<()> {
    let (_tmp, db, [first, second]) = workspace()?;
    let legacy =
        json!({&first:{"group":"工具","alias":"审查","rule":"keep"},&second:{"group":"办公"}});
    let conn = Connection::open(db.data.join("index.sqlite3"))?;
    conn.execute(
        "INSERT INTO meta VALUES ('labels', ?)",
        [legacy.to_string()],
    )?;
    let src = text(&skill(&db, &first)?["category"]).to_owned();
    let dst = text(&skill(&db, &second)?["category"]).to_owned();
    assert_ne!(src, dst);
    let raw: String =
        conn.query_row("SELECT data FROM meta WHERE key='labels'", [], |r| r.get(0))?;
    assert_eq!(serde_json::from_str::<Value>(&raw)?, legacy);
    let merge = db.organize(Change::Merge(&src, &dst))?;
    assert_eq!(db.load()?.categories.len(), 1);
    assert_eq!(skill(&db, &first)?["group"], "办公");
    let delete = db.organize(Change::Merge(&dst, ""))?;
    assert!(db.load()?.categories.is_empty());
    assert_eq!(skill(&db, &first)?["category"], "");
    assert_eq!(skill(&db, &second)?["group"], "");
    db.undo_organize(&delete)?;
    db.undo_organize(&merge)?;
    let a = skill(&db, &first)?;
    assert_eq!(a["category"], src);
    assert_eq!(a["group"], "工具");
    assert_eq!(a["alias"], "审查");
    assert_eq!(a["rule"], "keep");
    Ok(())
}

#[test]
fn stale_suggestions_and_undo_cannot_overwrite_newer_edits() -> Result<()> {
    let (_tmp, db, _) = workspace()?;
    let suggestions = Summary::from_data(&db.load()?).suggestions;
    let first = &suggestions[0].0;
    let second = &suggestions[1].0;
    let other = Store::new(db.home.clone(), db.data.clone())?;
    let archive = other.organize(Change::Archive(std::slice::from_ref(second), true))?;
    assert!(db.organize(Change::Suggest(&suggestions)).is_err());
    assert!(db.load()?.categories.is_empty());
    assert!(skill(&db, first)?["group"].is_null());
    other.undo_organize(&archive)?;
    let classify = db.organize(Change::Suggest(&suggestions))?;
    assert_eq!(db.load()?.categories.len(), 1);
    other.label(second, &json!({"group":"个人","alias":"新备注"}))?;
    assert!(db.undo_organize(&classify).is_err());
    assert_eq!(skill(&db, first)?["group"], "开发工具");
    assert_eq!(skill(&db, second)?["alias"], "新备注");
    assert_eq!(skill(&db, second)?["group"], "个人");
    Ok(())
}

#[test]
fn invalid_names_and_missing_merge_destinations_leave_categories_intact() -> Result<()> {
    let (_tmp, db, _) = workspace()?;
    db.organize(Change::Create("Tools"))?;
    let before = db.load()?.categories;
    let id = before.keys().next().unwrap();
    for name in [
        " ",
        "未分类",
        "已归档",
        "全部分类",
        " tools ",
        "a\nb",
        &"a".repeat(33),
    ] {
        assert!(db.organize(Change::Create(name)).is_err());
    }
    assert!(db.organize(Change::Merge(id, id)).is_err());
    assert!(db.organize(Change::Merge(id, "missing")).is_err());
    assert_eq!(db.load()?.categories, before);
    Ok(())
}
