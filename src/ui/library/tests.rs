use super::*;
use std::fs;

pub(super) fn fixture() -> Result<(tempfile::TempDir, App)> {
    let root = tempfile::tempdir()?;
    let home = root.path().join("home");
    for name in [
        ".codex/skills/git-review",
        ".claude/skills/git-review",
        ".agents/skills/alpha",
        ".agents/skills/zeta",
    ] {
        let path = home.join(name);
        fs::create_dir_all(&path)?;
        fs::write(
            path.join("SKILL.md"),
            format!(
                "---\nname: {}\ndescription: local fixture\n---\n{name}",
                path.file_name().unwrap().to_string_lossy()
            ),
        )?;
    }
    let db = Store::new(home, root.path().join("data"))?;
    db.set_appearance(&json!({"language":"zh-CN"}))?;
    assert_eq!(db.inventory()?.len(), 4);
    let ds = db.load()?;
    let mut app = App::new(&Context::default(), db, ds, false);
    app.library_section("all");
    Ok((root, app))
}
#[test]
fn groups_by_name_without_losing_package_identity() -> Result<()> {
    let (_root, mut app) = fixture()?;
    let groups = app.groups();
    assert_eq!(groups.len(), 3);
    let review = groups.iter().find(|g| g.slug == "git-review").unwrap();
    let ids = review.ids(&app.data);
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    assert_eq!(app.suggestion_count(), 1);
    app.nav.agent = "Codex".into();
    let visible = app.groups();
    let review = visible.iter().find(|g| g.slug == "git-review").unwrap();
    assert_eq!(review.sources.len(), 1);
    let only = review.ids(&app.data);
    assert!(app.edit_categories(Change::Star(&only, true), "已收藏"));
    app.apply_pending_labels();
    app.library_section("star");
    assert_eq!(app.groups()[0].ids(&app.data), only);
    app.library_section("all");
    assert!(app.edit_categories(Change::Pin(&ids, true), "已置顶"));
    app.apply_pending_labels();
    assert_eq!(app.groups()[0].slug, "git-review");
    let first = app.groups()[0].sources[0];
    app.nav.query = short(&app.data.skills[first]["version"]).to_owned();
    assert_eq!(app.groups()[0].sources.len(), 1);
    assert!(app.edit_categories(Change::Archive(&only, true), "已归档"));
    app.apply_pending_labels();
    app.library_section("archive");
    assert_eq!(app.groups()[0].ids(&app.data), only);
    app.library_section("all");
    assert_eq!(app.groups()[0].sources.len(), 1);
    let ds = app.db.load()?;
    assert_eq!(ds.skills.iter().filter(|s| s["starred"] == true).count(), 1);
    assert_eq!(ds.skills.iter().filter(|s| s["pinned"] == true).count(), 2);
    assert_eq!(
        ds.skills.iter().filter(|s| s["archived"] == true).count(),
        1
    );
    Ok(())
}
#[test]
fn shift_and_undo_are_consistent_for_multi_source_skills() -> Result<()> {
    let (_root, mut app) = fixture()?;
    let groups = app.groups();
    app.lib.toggle(&groups, 2, false);
    app.lib.toggle(&groups, 0, true);
    assert_eq!(app.lib.selected.len(), 3);
    let ids = app.lib.picked_ids(&groups, &app.data);
    assert_eq!(ids.len(), 4);
    let undo = app.db.organize(Change::Archive(&ids, true))?;
    assert!(app.db.load()?.skills.iter().all(|s| s["archived"] == true));
    app.db.undo_organize(&undo)?;
    assert!(app.db.load()?.skills.iter().all(|s| s["archived"] != true));
    app.lib.toggle(&groups, 1, false);
    assert_eq!(app.lib.picked_ids(&groups, &app.data).len(), 2);
    Ok(())
}
#[test]
fn session_filter_only_flags_outstanding_reviews() {
    let (_root, mut app) = fixture().unwrap();
    app.go(Page::Replay);
    app.nav.filter = "待核验".to_owned();
    let mut r = json!({"events":[{"skill":"a"},{"skill":"b"}],"reviews":{"a":{"result":"pass"}}});
    assert!(app.matches_session(&r, ""));
    r["reviews"]["b"] = json!({"result":"fail"});
    assert!(!app.matches_session(&r, ""));
    assert!(!app.matches_session(&json!({"events":[]}), ""));
}

#[test]
fn replay_model_and_signal_must_match_the_same_observed_event() -> Result<()> {
    let (_root, mut app) = fixture()?;
    app.go(Page::Replay);
    let row = json!({"time":1000,"model":"later","stats":{"alpha":{"count":2},"other":{"count":1},"extra":{"count":0,"manual":true}},
    "events":[
        {"skill":"alpha","kind":"requested","model":"A","time":2,"turn":1,"failed":true},
        {"skill":"alpha","kind":"loaded","model":"B","time":3,"turn":1},
        {"skill":"other","model":"B","time":4,"failed":true,"turn":1}
    ]});
    assert_eq!(sidebar_counts(&row, &app.nav), (2, 2));
    assert!(app.matches_session(&row, "extra"));
    app.nav.mode = 1;
    app.nav.focus = "alpha".into();
    app.nav.model = "B".into();
    assert_eq!(sidebar_counts(&row, &app.nav), (1, 0));
    assert_eq!(sidebar_time(&row, &app.nav), 3);
    assert_eq!(selected_event(&row, &app.nav), Some(1));
    assert!(!app.matches_session(&row, "extra"));
    app.nav.filter = "有失败回执".into();
    assert!(!app.matches_session(&row, ""));
    app.nav.model = "A".into();
    assert!(app.matches_session(&row, ""));
    assert_eq!(sidebar_time(&row, &app.nav), 2);
    app.nav.model = "later".into();
    assert!(!app.matches_session(&row, ""));
    app.nav.model.clear();
    app.nav.focus = "extra".into();
    app.nav.filter = "有技能事件".into();
    assert!(!app.matches_session(&row, ""));
    app.nav = Nav {
        page: Page::Replay,
        filter: "补录预期".into(),
        ..Default::default()
    };
    assert!(app.matches_session(&row, ""));
    app.pick_sidebar(&row);
    assert_eq!(app.nav.focus, "extra");
    Ok(())
}

#[test]
fn library_and_focused_replay_ignore_thread_recency_and_manual_expectations() -> Result<()> {
    let (_root, mut app) = fixture()?;
    let mut ds = app.db.load()?;
    ds.sessions = vec![
        json!({"id":"late-thread","time":1000,"events":[{"skill":"alpha","time":10}],"stats":{"alpha":{"count":1},"git-review":{"count":0,"manual":true}}}),
        json!({"id":"early-thread","time":200,"events":[{"skill":"zeta","time":100},{"skill":"alpha","time":90}],"stats":{"alpha":{"count":1},"zeta":{"count":1}}}),
        json!({"id":"manual","time":400,"events":[],"stats":{"alpha":{"count":0,"manual":true}},"reviews":{"alpha":{"result":"pass"}}}),
    ];
    app.load(ds);
    app.lib.sort = 1;
    assert_eq!(app.groups()[0].slug, "zeta");
    assert_eq!(app.ids("alpha"), [1, 0]);
    assert_eq!(app.ids("git-review"), &[] as &[usize]);
    app.go(Page::Replay);
    app.nav.mode = 1;
    app.nav.focus = "alpha".into();
    assert_eq!(app.session_entries().as_slice(), [1, 0]);
    let row = &app.data.sessions[2];
    assert_eq!(sidebar_counts(row, &app.nav), (0, 0));
    assert!(!app.matches_session(row, ""));
    Ok(())
}

#[test]
fn saved_tag_filters_keep_exact_source_scope_and_reject_removed_categories() -> Result<()> {
    let (_tmp, mut app) = fixture()?;
    let old = app.groups();
    let ids = old
        .iter()
        .find(|g| g.slug == "git-review")
        .unwrap()
        .ids(&app.data);
    assert!(app.edit_categories(
        Change::Label(&ids[0], &json!({"group":"开发","tags":["Alpha","回读"]})),
        "保存"
    ));
    app.apply_pending_labels();
    assert!(app.edit_categories(
        Change::Label(&ids[1], &json!({"group":"开发","tags":["Alpha"]})),
        "保存"
    ));
    app.apply_pending_labels();
    let category = app.data.categories.keys().next().unwrap().clone();
    app.nav.tags = vec!["alpha".into()];
    assert_eq!(app.groups()[0].sources.len(), 2);
    app.nav.tags.push("回读".into());
    app.nav.category = Some(category.clone());
    app.lib.sort = 3;
    let before = app.groups();
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].ids(&app.data), ids[..1]);
    assert!(Arc::ptr_eq(&before, &app.groups()));
    let filter = app.db.save_filter("回读", &app.current_filter())?;
    app.go(Page::Matrix);
    assert_eq!(app.nav.tags, vec!["alpha", "回读"]);
    app.library_section("all");
    assert_eq!(app.groups().len(), 3);
    assert!(app.edit_categories(Change::Rename(&category, "研发"), "改名"));
    app.apply_pending_labels();
    app.reuse_filter(&filter["filter"])?;
    assert_eq!(app.groups()[0].ids(&app.data), ids[..1]);
    assert_eq!(app.lib.sort, 3);
    assert!(app.edit_categories(Change::Merge(&category, ""), "移除"));
    app.apply_pending_labels();
    app.go(Page::Home);
    assert!(app.reuse_filter(&filter["filter"]).is_err());
    assert_eq!(app.nav.page, Page::Home);
    app.library_section("all");
    app.nav.query = "回读".into();
    assert_eq!(app.groups()[0].ids(&app.data), ids[..1]);
    app.clear_library_filters();
    assert_eq!(app.groups().len(), 3);
    app.nav.filter = "同名异版".into();
    assert_eq!(app.groups()[0].ids(&app.data), ids);
    Ok(())
}

#[test]
fn prepared_search_and_thread_relations_follow_the_current_dataset() -> Result<()> {
    let (_root, mut app) = fixture()?;
    let mut ds = app.db.load()?;
    ds.sessions = vec![
        json!({"id":"grandchild","parent":"child","events":[],"model":"tail","agent":"Alpha"}),
        json!({"id":"parent","project":"Case","agent":"Alpha","model":"last","events":[{"skill":"alpha","model":"Old","time":50},{"model":"New","skill":"beta","failed":true,"time":100}],"stats":{"alpha":{"count":1},"beta":{"count":1},"manual":{"manual":true}}}),
        json!({"id":"child","parent":"parent","events":[],"project":"图表","agent":"Beta"}),
        json!({"id":"unrelated","events":[],"model":"empty","agent":"Beta"}),
    ];
    app.load(ds);
    app.go(Page::Replay);
    let related = app.threads.related(&app.data.sessions, "child");
    assert_eq!(
        related.iter().map(|r| text(&r["id"])).collect::<Vec<_>>(),
        ["parent", "grandchild"]
    );
    for filter in [
        "",
        "有技能事件",
        "有失败回执",
        "待核验",
        "补录预期",
        "主会话",
    ] {
        for q in [
            "",
            "Alpha",
            "child",
            "case",
            "图表",
            "tail",
            "old",
            "New",
            "Manual",
            "new\nbeta",
            "last",
            "missing",
        ] {
            app.nav.filter = filter.to_owned();
            app.nav.query = q.to_owned();
            let expected = app
                .data
                .sessions
                .iter()
                .enumerate()
                .filter_map(|(i, r)| app.matches_session(r, &q.to_lowercase()).then_some(i))
                .collect::<Vec<_>>();
            assert_eq!(*app.session_entries(), expected, "{filter} {q}");
        }
    }
    app.nav.filter.clear();
    app.nav.model = "Old".into();
    app.nav.query = "new".into();
    assert!(app.session_entries().is_empty());
    app.nav.query = "alpha".into();
    assert_eq!(*app.session_entries(), [1]);
    app.load(app.db.load()?);
    assert!(app.threads.terms.is_empty());
    assert!(app.threads.related(&app.data.sessions, "child").is_empty());
    assert!(app.session_entries().is_empty());
    Ok(())
}
