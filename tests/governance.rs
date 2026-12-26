use anyhow::Result;
use myskills::{
    catalog::text,
    organize::{self, Change, Rule},
    store::Store,
};
use serde_json::{Value, json};
use std::fs;

fn fixture() -> Result<(tempfile::TempDir, Store)> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    for (provider, name, description) in [
        (
            ".codex",
            "doc-reader",
            "Read shared project documents and verify delivery",
        ),
        (
            ".claude",
            "doc-reader",
            "Read reports and inspect the project delivery",
        ),
        (
            ".codex",
            "verify-page",
            "Verify shared project documents after delivery",
        ),
        (".agents", "geo-map", "Render earthquake geography maps"),
    ] {
        let d = home.join(provider).join("skills").join(name);
        fs::create_dir_all(&d)?;
        fs::write(
            d.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: {description}\n---\n{description}"),
        )?;
    }
    let db = Store::new(home, tmp.path().join("state"))?;
    db.inventory()?;
    Ok((tmp, db))
}

fn skill(db: &Store, name: &str, agent: &str) -> Result<Value> {
    Ok(db
        .load()?
        .skills
        .into_iter()
        .find(|s| s["slug"] == name && s["locations"][0]["agent"] == agent)
        .unwrap())
}

#[test]
fn tags_keep_local_identity_single_category_and_existing_metadata() -> Result<()> {
    let (_tmp, db) = fixture()?;
    let s = skill(&db, "doc-reader", "Codex")?;
    let id = text(&s["id"]);
    db.label(
        id,
        &json!({"group":"文档","tags":[" urgent ","Urgent","回读"],"alias":"编辑","rule":"原验收"}),
    )?;
    db.label(id, &json!({"group":"办公"}))?;
    let saved = skill(&db, "doc-reader", "Codex")?;
    assert_eq!(saved["tags"], json!(["urgent", "回读"]));
    assert_eq!(saved["group"], "办公");
    assert_eq!(saved["rule"], "原验收");
    assert_eq!(saved["alias"], "编辑");
    assert!(
        db.load()?
            .skills
            .iter()
            .all(|item| item["id"] == id || item["tags"] == json!([]))
    );
    for value in [
        json!("bad"),
        json!([""]),
        json!(["word\nword"]),
        json!(["password: abc"]),
        json!([2]),
    ] {
        assert!(
            db.label(id, &json!({"group":"非法变动","tags":value}))
                .is_err()
        );
    }
    assert_eq!(skill(&db, "doc-reader", "Codex")?["group"], "办公");
    let restore = vec![
        ("future".to_owned(), json!({"group":"归还","tags":["A"]})),
        (id.to_owned(), json!({"group":"冲突"})),
    ];
    assert!(db.organize(Change::Restore(&restore)).is_err());
    assert!(!db.load()?.categories.values().any(|n| n == "归还"));
    Ok(())
}

#[test]
fn preview_only_changes_matching_sources_and_rejects_stale_confirmation_and_undo() -> Result<()> {
    let (_tmp, db) = fixture()?;
    let rule = Rule {
        contains: "doc".into(),
        agent: "Codex".into(),
        category: Some("办公".into()),
        add: vec!["核对".into()],
        ..Default::default()
    };
    let p = db.preview_rule(&rule)?;
    assert_eq!(p.rows().len(), 2);
    assert!(db.load()?.categories.is_empty());
    let id = p.rows()[0]["id"].as_str().unwrap();
    db.label(id, &json!({"alias":"外部更新"}))?;
    assert!(db.apply_rule(&p).is_err());
    let p = db.preview_rule(&rule)?;
    let undo = db.apply_rule(&p)?;
    let ds = db.load()?;
    assert_eq!(
        ds.skills
            .iter()
            .filter(|s| s["group"] == "办公" && s["tags"] == json!(["核对"]))
            .count(),
        2
    );
    assert!(db.preview_rule(&rule)?.rows().is_empty());
    db.undo_organize(&undo)?;
    assert!(db.load()?.categories.is_empty());
    let p = db.preview_rule(&rule)?;
    let changed = myskills::catalog::source(&ds.skills[0])?.join("SKILL.md");
    fs::write(changed, "changed")?;
    db.inventory()?;
    assert!(db.apply_rule(&p).is_err());
    let undo = db.apply_rule(&db.preview_rule(&rule)?)?;
    db.label(id, &json!({"tags":["保留新编辑"]}))?;
    assert!(db.undo_organize(&undo).is_err());
    Ok(())
}

#[test]
fn saved_views_roundtrip_and_refuse_unrecognised_fields_or_stale_deletes() -> Result<()> {
    let (_tmp, db) = fixture()?;
    let body = json!({"query":"doc","tags":["核验"],"agent":"Codex","personal":true,"sort":2,"category":null});
    let first = db.save_filter("核验文档", &body)?;
    assert!(db.save_filter("核验文档", &body).is_err());
    assert!(
        db.save_filter("任意字段", &json!({"roots":["/tmp"]}))
            .is_err()
    );
    let id = text(&first["id"]);
    db.rename_filter(id, 1, "待回读")?;
    assert!(db.delete_filter(id, 1).is_err());
    let reopened = Store::new(db.home.clone(), db.data.clone())?;
    let saved = reopened.saved_filters()?;
    assert_eq!(saved[0]["name"], "待回读");
    assert_eq!(saved[0]["filter"]["tags"], body["tags"]);
    assert_eq!(saved[0]["filter"]["agent"], "Codex");
    reopened.delete_filter(id, 2)?;
    assert!(reopened.saved_filters()?.is_empty());
    Ok(())
}

#[test]
fn responsibility_matches_are_auditable_exclude_same_name_and_never_merge() -> Result<()> {
    let (_tmp, db) = fixture()?;
    let s = skill(&db, "doc-reader", "Codex")?;
    let ds = db.load()?;
    let result = organize::related(&ds, text(&s["id"]))?;
    assert_eq!(result.len(), 1);
    assert_eq!(result[0]["slug"], "verify-page");
    assert!(
        result[0]["terms"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "documents")
    );
    assert_eq!(result[0]["together"], 0);
    assert!(result[0]["pass"].is_null() && result[0]["fail"].is_null());
    assert!(db.load()?.categories.is_empty());
    Ok(())
}

#[test]
fn rules_validate_selectors_archives_tag_boundaries_and_single_location_matches() -> Result<()> {
    let (_tmp, db) = fixture()?;
    let s = skill(&db, "doc-reader", "Codex")?;
    let id = text(&s["id"]);
    db.label(
        id,
        &json!({"tags":["保留","移除"],"group":"文档","archived":true}),
    )?;
    let mut rule = Rule {
        add: vec!["新增".into()],
        ..Default::default()
    };
    assert!(db.preview_rule(&rule).is_err());
    rule.agent = "Codex".into();
    rule.contains = "doc-reader".into();
    assert!(
        db.preview_rule(&rule)?.rows().is_empty(),
        "global rules ignore archived copies"
    );
    rule.ids = vec![id.to_owned()];
    rule.scope = "不存在".into();
    assert!(db.preview_rule(&rule)?.rows().is_empty());
    rule.scope.clear();
    rule.remove = vec!["新增".into()];
    assert!(db.preview_rule(&rule).is_err());
    rule.remove = vec!["移除".into()];
    let p = db.preview_rule(&rule)?;
    assert_eq!(p.rows()[0]["before"]["tags"], json!(["保留", "移除"]));
    assert_eq!(p.rows()[0]["after"]["tags"], json!(["保留", "新增"]));
    db.apply_rule(&p)?;
    let s = skill(&db, "doc-reader", "Codex")?;
    assert_eq!(s["group"], "文档");
    assert_eq!(s["archived"], true);
    rule.ids.push("missing".into());
    assert!(db.preview_rule(&rule).is_err());
    assert!(
        organize::normalize_tags(&json!((0..25).map(|n| n.to_string()).collect::<Vec<_>>()))
            .is_err()
    );
    assert!(organize::normalize_tags(&json!(["中".repeat(33)])).is_err());
    Ok(())
}

#[test]
fn examples_distinguish_verified_delivery_from_unconfirmed_and_alias_mentions() -> Result<()> {
    use myskills::tasks::{Part, Task};
    let (_tmp, db) = fixture()?;
    let mut ds = db.load()?;
    let current = skill(&db, "doc-reader", "Codex")?;
    ds.sessions = vec![
        json!({"id":"both","events":[{"turn":1,"skill":"doc-reader","kind":"loaded","trigger":"named"},{"turn":1,"skill":"verify-page","kind":"read","trigger":"named"},{"turn":2,"skill":"verify-page","kind":"loaded"}]}),
        json!({"id":"candidate","events":[{"turn":1,"skill":"verify-page","kind":"loaded"},{"turn":1,"skill":"doc-reader","kind":"requested"}]}),
        json!({"id":"ignored","events":[{"turn":1,"skill":"verify-page","kind":"inferred"},{"turn":1,"skill":"verify-page","kind":"loaded","failed":true}]}),
        json!({"id":"unverified","events":[{"turn":1,"skill":"verify-page","kind":"read"}]}),
    ];
    for (i, (outcome, evidence)) in [
        ("pass", "回读一致"),
        ("fail", "password: leaked"),
        ("pass", "无法归因"),
        ("fail", ""),
    ]
    .into_iter()
    .enumerate()
    {
        ds.tasks.items.push(Task {
            id: format!("t{i}"),
            parts: vec![Part {
                session: i,
                start: 1,
                end: 1,
            }],
            review: json!({"final":outcome,"evidence":evidence}),
            ..Default::default()
        });
    }
    let p = &organize::related(&ds, text(&current["id"]))?[0];
    assert_eq!(p["together"], 1);
    assert_eq!(p["sourceTasks"], 1);
    assert_eq!(p["tasks"], 3);
    assert_eq!(p["triggers"], json!(["named"]));
    assert_eq!(p["sourcePass"], 1);
    assert_eq!(p["sourceFail"], 0);
    assert_eq!(p["pass"], 1);
    assert_eq!(p["fail"], 1);
    let examples = p["examples"].as_array().unwrap();
    assert_eq!(examples.len(), 2);
    assert!(
        examples
            .iter()
            .any(|e| e["sid"] == "both" && e["event"] == 1 && e["together"] == true)
    );
    assert!(
        examples
            .iter()
            .any(|e| e["sid"] == "candidate" && e["event"] == 0 && e["together"] == false)
    );
    assert!(!p.to_string().contains("leaked"));
    Ok(())
}

#[test]
fn dependency_review_only_checks_verified_package_references_and_rejects_changes() -> Result<()> {
    let (_tmp, db) = fixture()?;
    let s = skill(&db, "doc-reader", "Codex")?;
    let root = myskills::catalog::source(&s)?;
    fs::create_dir_all(root.join("scripts"))?;
    fs::write(root.join("scripts/verify.py"), "print(1)")?;
    fs::write(
        root.join("SKILL.md"),
        "---\nname: doc-reader\ndescription: 检查文档正文并验证交付结果\n---\nRun scripts/verify.py with $verify-page; ignore ../outside",
    )?;
    fs::write(
        db.home.join(".codex/skills/verify-page/SKILL.md"),
        "---\nname: verify-page\ndescription: 核对文档正文，验证交付结果\n---\n",
    )?;
    let peer = skill(&db, "verify-page", "Codex")?;
    assert!(organize::review_dependencies(&db, &s, &peer).is_err());
    db.inventory()?;
    let s = skill(&db, "doc-reader", "Codex")?;
    let peer = skill(&db, "verify-page", "Codex")?;
    let dependency = &organize::review_dependencies(&db, &s, &peer)?[0];
    assert_eq!(dependency["extra"], 1);
    assert_eq!(dependency["referenced"], json!(["scripts/verify.py"]));
    assert_eq!(dependency["peer"], true);
    let mut spoof = peer.clone();
    spoof["slug"] = json!("verify");
    assert!(organize::review_dependencies(&db, &s, &spoof).is_err());
    assert_eq!(
        organize::related(&db.load()?, text(&s["id"]))?[0]["slug"],
        "verify-page"
    );
    let mut config = db.config()?;
    config["noDirs"] = json!(["Codex"]);
    db.configure(&config)?;
    assert!(
        organize::review_dependencies(&db, &s, &peer)
            .unwrap_err()
            .to_string()
            .contains("停用")
    );
    config["noDirs"] = json!([]);
    db.configure(&config)?;
    fs::write(root.join("scripts/verify.py"), "print(2)")?;
    let peer = skill(&db, "verify-page", "Codex")?;
    assert!(organize::review_dependencies(&db, &s, &peer).is_err());
    Ok(())
}

#[test]
fn large_cached_catalog_does_not_rescan_or_expand_access_on_local_edits() -> Result<()> {
    let (tmp, db) = fixture()?;
    let mut config = db.config()?;
    config["skills"] = json!(false);
    db.configure(&config)?;
    let stale = tmp.path().join("never-create-a-source");
    let skills = (0..1536)
        .map(|i| {
            let slug = format!("document-{}", i / 2);
            json!({
                "id":format!("virtual-{i}"),"slug":slug,"desc":"verify document format for project",
                "version":if i%4<2 {"same"}else if i%2==0 {"first"}else{"second"},
                "locations":[{"agent":"Codex","scope":"个人","path":stale.join(&slug)}],
            })
        })
        .collect();
    let ds = myskills::store::Dataset {
        skills,
        ..Default::default()
    };
    let conn = rusqlite::Connection::open(db.data.join("index.sqlite3"))?;
    let catalog = serde_json::to_string(&ds.skills)?;
    conn.execute("update meta set data=? where key='catalog'", [&catalog])?;
    let summary = organize::Summary::from_data(&ds);
    assert_eq!(summary.identical, 384);
    assert_eq!(summary.divergent, 384);
    assert_eq!(summary.identical_ids.len(), 768);
    assert_eq!(summary.search.len(), 1536);
    let suggestions = organize::related(&ds, "virtual-0")?;
    assert_eq!(suggestions.len(), 12);
    assert!(suggestions.iter().all(|s| s["slug"] != "document-0"));
    let rule = Rule {
        contains: "document".into(),
        add: vec!["复核".into()],
        ..Default::default()
    };
    let preview = db.preview_rule(&rule)?;
    assert_eq!(preview.rows().len(), 1536);
    let undo = db.apply_rule(&preview)?;
    assert!(db.preview_rule(&rule)?.rows().is_empty());
    db.undo_organize(&undo)?;
    db.save_filter("复核", &json!({"tags":["复核"],"scope":"个人"}))?;
    assert_eq!(db.config()?, config);
    let after: String = conn.query_row("select data from meta where key='catalog'", [], |r| {
        r.get(0)
    })?;
    assert_eq!(after, catalog);
    assert!(!stale.exists());
    Ok(())
}
