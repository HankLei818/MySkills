use super::super::tests::fixture;
use super::*;

fn frame(app: &mut App, ctx: &Context, events: Vec<Event>) -> FullOutput {
    ctx.run(
        RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 660.))),
            ..Default::default()
        },
        |ctx| {
            app.apply_pending_labels();
            CentralPanel::default().show(ctx, |ui| app.feedback(ui));
            app.dialog_view(ctx);
        },
    )
}
fn click(app: &mut App, ctx: &Context, label: &str) {
    let mut labels = vec![];
    let mut previous = None;
    let started = std::time::Instant::now();
    let pos = loop {
        let f = frame(app, ctx, vec![]);
        labels.clear();
        let target = f.shapes.iter().find_map(|item| {
            let Shape::Text(t) = &item.shape else {
                return None;
            };
            labels.push(t.galley.job.text.clone());
            (t.galley.job.text == label)
                .then(|| (Rect::from_min_size(t.pos, t.galley.size()), item.clip_rect))
        });
        if let Some((rect, clip)) = target
            && previous == target
        {
            assert!(
                clip.expand(1.).contains_rect(rect),
                "clipped {label} {rect:?} {clip:?}"
            );
            break rect.center();
        }
        previous = target;
        assert!(
            started.elapsed().as_secs() < 5,
            "missing or unstable {label} in {labels:?}"
        );
        std::thread::yield_now();
    };
    frame(app, ctx, vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(
            app,
            ctx,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
    frame(app, ctx, vec![]);
}

#[test]
fn compact_governance_confirm_undo_saved_views_and_related_dialog() -> Result<()> {
    let (_tmp, mut app) = fixture()?;
    let ctx = Context::default();
    style::setup(&ctx);
    for dark in [false, true] {
        style::apply(&ctx, dark, true);
        app.library_section("all");
        app.start_rules();
        app.lib.governance.rule.contains = "fixture".into();
        app.lib.governance.rule.category = Some("开发".into());
        app.lib.governance.add = "回读、审核".into();
        click(&mut app, &ctx, "预览更改");
        assert_eq!(app.lib.governance.preview.as_ref().unwrap().rows().len(), 4);
        assert!(app.db.load()?.categories.is_empty());
        click(&mut app, &ctx, "确认应用到 4 份来源");
        assert!(matches!(app.dialog, Dialog::None));
        assert_eq!(
            app.data
                .skills
                .iter()
                .filter(|s| s["tags"] == json!(["回读", "审核"]))
                .count(),
            4
        );
        click(&mut app, &ctx, "撤销");
        assert!(app.db.load()?.categories.is_empty());
        let id = app.data.skills[0]["id"].as_str().unwrap().to_owned();
        app.start_tags(vec![id.clone()]);
        app.lib.governance.add = "个人".into();
        click(&mut app, &ctx, "预览更改");
        click(&mut app, &ctx, "确认应用到 1 份来源");
        assert_eq!(app.data.skills[0]["tags"], json!(["个人"]));
        app.nav.tags = vec!["个人".into()];
        app.manage_filters();
        app.lib.governance.name = "私人".into();
        click(&mut app, &ctx, "保存当前筛选");
        click(&mut app, &ctx, "改名");
        app.lib.governance.rename = "常用标签".into();
        click(&mut app, &ctx, "保存名称");
        assert_eq!(app.db.saved_filters()?[0]["name"], "常用标签");
        app.nav.tags.clear();
        click(&mut app, &ctx, "使用");
        assert_eq!(app.nav.tags, vec!["个人"]);
        app.manage_filters();
        click(&mut app, &ctx, "删除");
        assert_eq!(app.db.saved_filters()?.len(), 1);
        click(&mut app, &ctx, "确认删除筛选");
        assert!(app.db.saved_filters()?.is_empty());
        app.dialog = Dialog::None;
        app.start_tags(vec![id.clone()]);
        app.lib.governance.rule.remove = vec!["个人".into()];
        click(&mut app, &ctx, "预览更改");
        click(&mut app, &ctx, "确认应用到 1 份来源");
        assert!(app.groups().is_empty());
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| app.skill_sidebar(ui));
        });
        assert!(!app.no_match, "the empty-state overlay must not hide Undo");
        click(&mut app, &ctx, "撤销");
        assert_eq!(app.groups().len(), 1);
        assert!(app.edit_categories(Change::Label(&id, &json!({"tags":[]})), "重置"));
        app.apply_pending_labels();
        app.library_section("all");
        let s = app.data.skills[0].clone();
        app.start_related(&s);
        click(&mut app, &ctx, "核对两份包内依赖");
        assert_eq!(
            app.lib
                .governance
                .dependencies
                .values()
                .filter(|v| !matches!(v, dialogs::Check::Idle))
                .count(),
            1
        );
        click(&mut app, &ctx, "查看此来源");
        assert!(matches!(app.dialog, Dialog::None));
        assert_ne!(s["slug"], app.skill().unwrap()["slug"]);
    }
    Ok(())
}
