use super::*;
use dialogs::Check;
use myskills::migration;
use std::time::Instant;

fn contains(out: &FullOutput, label: &str) -> bool {
    out.shapes.iter().any(|s|matches!(&s.shape,Shape::Text(t) if t.galley.job.text==label && s.clip_rect.expand(2.).contains_rect(t.visual_bounding_rect())))
}

fn version_list() -> Result<(Harness, String)> {
    let mut h = Harness::new()?;
    let dir = h.app.db.home.join(".codex/skills/alpha");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("SKILL.md"), "second source")?;
    let draft = myskills::manage::draft(&h.app.db, "alpha", "candidate", None)?;
    h.app.db.inventory()?;
    h.app.reload();
    let origins: Vec<_> = h
        .app
        .data
        .skills
        .iter()
        .filter(|s| s["slug"] == "alpha" && s["id"] != draft)
        .map(|s| text(&s["id"]).to_owned())
        .collect();
    assert_eq!(origins.len(), 2);
    h.app.go(Page::Library);
    h.app.nav.id.clone_from(&origins[1]);
    h.app.nav.tab = 2;
    Ok((h, origins[1].clone()))
}

fn click_draft_comparison(h: &mut Harness) {
    let position = h
        .settle()
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t)
                if t.galley.job.text == "对照实验"
                    && t.pos.x > 310.
                    && s.clip_rect.contains(t.visual_bounding_rect().center()) =>
            {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
        .next_back()
        .expect("draft action");
    h.click(position);
}

#[test]
fn draft_comparison_keeps_the_selected_installation() -> Result<()> {
    let (mut h, second) = version_list()?;
    h.app.nav.focus.clone_from(&second);
    click_draft_comparison(&mut h);
    assert_eq!(h.app.nav.page, Page::Labs);
    assert_eq!(h.app.nav.id, second);
    Ok(())
}

#[test]
fn draft_comparison_does_not_substitute_another_version_after_a_refresh() -> Result<()> {
    let (mut h, _) = version_list()?;
    click_draft_comparison(&mut h);
    h.label("选择实验基线");
    h.app.reload();
    let frame = h.settle();
    assert!(!contains(&frame, "选作基线"));
    assert_eq!(h.app.nav.page, Page::Library);
    Ok(())
}

#[test]
fn draft_comparison_asks_before_choosing_between_originals() -> Result<()> {
    let (mut h, second) = version_list()?;
    click_draft_comparison(&mut h);
    assert_eq!(h.app.nav.page, Page::Library);
    h.size = vec2(960., 660.);
    h.label("选择实验基线");
    let buttons: Vec<_> = h
        .settle()
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t)
                if t.galley.job.text == "选作基线"
                    && s.clip_rect.contains(t.visual_bounding_rect().center()) =>
            {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
        .collect();
    assert_eq!(buttons.len(), 2);
    h.click(buttons[1]);
    assert_eq!(h.app.nav.page, Page::Labs);
    assert_eq!(h.app.nav.id, second);
    Ok(())
}

#[test]
fn restored_snapshot_has_no_active_scope_until_user_decides() -> Result<()> {
    let mut h = Harness::new()?;
    let root = h._root.path();
    let archive = root.join("本机快照");
    let target = root.join("恢复副本");
    migration::snapshot(&h.app.db.data, &archive)?;
    migration::restore(&archive, &target)?;
    let db = Store::new(h.app.db.home.clone(), target)?;
    h.app = App::new(&h.ctx, db.clone(), db.load()?, true);
    h.size = vec2(960., 660.);
    h.app.start_at("", None);
    let screen = h.settle();
    assert!(contains(&screen, "已恢复本机副本"));
    assert!(h.app.task.is_none());
    h.click_text("检查设置");
    assert!(matches!(h.app.nav.page, Page::Settings));
    assert_eq!(h.app.settings["days"], 0);
    assert_eq!(db.load()?.sessions.len(), 1);
    assert!(db.scan(Default::default()).is_err());
    Ok(())
}

#[test]
fn migration_rollback_requires_the_corresponding_local_receipt_and_confirmation() -> Result<()> {
    use myskills::backup_ui::MigrationAction;
    let mut h = Harness::new()?;
    let db = h.app.db.clone();
    fs::create_dir_all(db.home.join(".codex"))?;
    let source = h
        .app
        .data
        .skills
        .iter()
        .find(|s| s["slug"] == "alpha")
        .unwrap();
    let mut original = manage::install(&db, source, "Codex")?;
    let dest = PathBuf::from(text(&original["path"]));
    let id = text(&original["op"]).to_owned();
    let request = |receipt: &str| MigrationAction::Undo {
        receipt: receipt.into(),
        op: id.clone(),
    };
    h.app.reload();
    h.app.go(Page::Backup);
    h.app.handle_migration_action(request("foreign"));
    assert!(matches!(h.app.dialog, Dialog::None));
    // Even if a stale UI links a real installation to a different receipt,
    // confirmation must consult the durable installation journal.
    let other = "a".repeat(32);
    original["migration"] = json!(other);
    let mut view = db.load()?;
    view.changes = vec![original.clone()];
    h.app.load(view);
    h.app.handle_migration_action(request("wrong"));
    assert!(matches!(h.app.dialog, Dialog::None));
    h.app.handle_migration_action(request(&other));
    assert!(matches!(h.app.dialog, Dialog::Undo(_)));
    h.wait_visible_label("确认回退");
    assert!(dest.is_dir());
    h.click_text("确认回退");
    h.wait_idle();
    assert_eq!(catalog::fingerprint(&dest), original["version"]);
    assert_eq!(db.load()?.changes[0]["undone"], false);
    Ok(())
}

#[test]
fn snapshot_preview_checks_current_files_and_cancels_without_writes() -> Result<()> {
    let mut h = Harness::new()?;
    let src = h._root.path().join("快照");

    migration::snapshot(&h.app.db.data, &src)?;
    for _ in 0..2 {
        h.app.start_at("privacy", None);
        h.size = vec2(960., 660.);
        h.click_text("快照与恢复");
        assert!(contains(&h.settle(), "选择快照核验"));
        h.app.snapshots.verify(src.clone());
        let start = Instant::now();
        while h.app.snapshots.busy() {
            h.draw(vec![]);
            assert!(start.elapsed() < Duration::from_secs(8));
            std::thread::yield_now();
        }
        assert!(matches!(&h.app.snapshots.check,Check::Checked(Ok(v)) if v["action"]=="verify"));
        h.app.snapshots.select(h._root.path(), true);
        let dest = h.app.snapshots.destination.clone().unwrap();
        for _ in 0..5 {
            h.settle();
        }
        assert!(contains(&h.settle(), "取消"));
        h.click_text("取消");
        assert!(!dest.exists() && h.app.snapshots.destination.is_none());
        for _ in 0..5 {
            h.settle();
        }
        assert!(contains(&h.settle(), "选择快照核验"));
        h.click_text("收起快照");
        h.app.switch_theme(&h.ctx);
    }
    Ok(())
}

#[test]
fn recovery_screen_keeps_raw_error_and_path_collapsed() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("index.sqlite3"), "damaged-file")?;
    let ctx = Context::default();
    let mut recovery = Recovery::new(
        &ctx,
        dir.path().to_owned(),
        dir.path().to_owned(),
        anyhow::anyhow!("fake-sensitive-name"),
    );
    for dpi in [1., 1.25, 1.5, 2.] {
        let mut rendered = FullOutput::default();
        for _ in 0..5 {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 660.))),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(dpi);
            rendered = ctx.run(input, |c| recovery.draw(c));
        }
        assert!(contains(&rendered, "English"));
        assert!(contains(&rendered, "Can’t open the workspace right now"));
        assert!(contains(&rendered, "Choose snapshot to verify"));
        assert!(!rendered.shapes.iter().any(|s|matches!(&s.shape,Shape::Text(t) if t.galley.job.text.contains("fake-sensitive-name") || t.galley.job.text.contains(dir.path().to_string_lossy().as_ref()))));
    }
    assert_eq!(
        fs::read_to_string(dir.path().join("index.sqlite3"))?,
        "damaged-file"
    );
    Ok(())
}

#[test]
fn welcome_background_does_not_cover_the_restore_action() -> Result<()> {
    let mut h = Harness::unconfigured(None)?;
    for size in [vec2(960., 660.), vec2(1360., 868.)] {
        h.size = size;
        let frame = h.settle();
        let mut shapes = frame.shapes.iter();
        let label = shapes
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.job.text == "从快照恢复" => {
                    Some(t.visual_bounding_rect())
                }
                _ => None,
            })
            .expect("missing recovery action");
        assert!(
            !shapes.any(|s| matches!(&s.shape, Shape::Mesh(m)
                if m.texture_id == TextureId::default()
                    && s.clip_rect.intersect(m.calc_bounds()).contains(label.center())
                    && m.vertices.iter().all(|v| v.color.is_opaque()))),
            "background painted over recovery at {size:?}"
        );
        h.app.switch_theme(&h.ctx);
    }
    Ok(())
}

#[test]
fn fresh_install_can_review_a_snapshot_before_granting_access() -> Result<()> {
    let mut h = Harness::unconfigured(None)?;
    for size in [vec2(960., 660.), vec2(1360., 868.)] {
        h.size = size;
        h.click_text("从快照恢复");
        assert!(contains(&h.settle(), "选择快照核验"));
        assert!(!contains(&h.settle(), "创建快照"));
        assert!(!h.app.access.checking() && h.app.task.is_none());
        assert!(h.app.db.load()?.skills.is_empty());
        assert_eq!(h.app.db.setup_state()?, "new");
        h.click_text("返回引导");
        assert!(contains(&h.settle(), "自定义设置"));
        h.app.switch_theme(&h.ctx);
    }
    h.app.start_at("snapshots", None);
    assert!(contains(&h.settle(), "选择快照核验"));
    Ok(())
}
