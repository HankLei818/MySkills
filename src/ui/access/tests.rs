use super::*;
use std::fs;

fn temp_app() -> Result<(tempfile::TempDir, App, Context)> {
    let dir = tempfile::tempdir()?;
    let home = dir.path().join("用户");
    fs::create_dir_all(home.join(".agents/skills/hello"))?;
    fs::write(
        home.join(".agents/skills/hello/SKILL.md"),
        "---\nname: hello\n---\n只读测试\n",
    )?;
    let db = Store::new(home, dir.path().join("state"))?;
    db.set_appearance(&json!({"language":"zh-CN"}))?;
    let ctx = Context::default();
    let data = db.load()?;
    Ok((dir, App::new(&ctx, db, data, false), ctx))
}

#[test]
fn draft_source_switches_are_independent() {
    let mut cfg = json!({"skills":true,"project":true,"days":-1,"noLogs":[],"noDirs":[]});
    let mut days = 0;
    Group::Skills.toggle(&mut cfg, &mut days);
    assert!(!Group::Project.active(&cfg));
    Group::Project.toggle(&mut cfg, &mut days);
    assert_eq!(cfg["project"], false);
    Group::Skills.toggle(&mut cfg, &mut days);
    set_source(&mut cfg, "skills|Codex", false);
    assert!(!myskills::access::enabled(&cfg, "skills|Codex"));
    assert!(myskills::access::enabled(&cfg, "logs|Codex"));
    Group::Logs.toggle(&mut cfg, &mut days);
    assert_eq!(cfg["days"], 0);
    Group::Logs.toggle(&mut cfg, &mut days);
    assert_eq!(cfg["days"], -1);
    set_source(&mut cfg, "skills|Codex", true);
    assert!(list(&cfg["noDirs"]).is_empty());

    // Upgrade from the old global custom-directory exclusion to independent grants.
    cfg["noDirs"] = json!(["自定义"]);
    cfg["roots"] = json!(["one", "two"]);
    set_source(&mut cfg, "folder|one", true);
    assert!(myskills::access::enabled(&cfg, "folder|one"));
    assert!(!myskills::access::enabled(&cfg, "folder|two"));
}

#[test]
fn a_rejected_folder_does_not_replace_the_existing_one() -> Result<()> {
    let (_root, mut app, _) = temp_app()?;
    let chosen = app.db.home.join("work|space");
    #[cfg(windows)]
    let chosen = chosen.with_file_name("workspace");
    fs::create_dir(&chosen)?;
    let path = chosen.to_str().unwrap();
    register_folder(&app.db, &mut app.settings, &chosen, None)?;
    let key = format!("folder|{path}");
    assert!(myskills::access::enabled(&app.settings, &key));
    set_source(&mut app.settings, &key, false);
    assert!(!myskills::access::enabled(&app.settings, &key));
    assert!(register_folder(&app.db, &mut app.settings, &chosen, None).is_err());
    assert!(register_folder(&app.db, &mut app.settings, &app.db.home, Some(path)).is_err());
    assert!(register_folder(&app.db, &mut app.settings, &app.db.data, Some(path)).is_err());
    assert_eq!(list(&app.settings["roots"]).len(), 1);
    forget_folder(&mut app.settings, path);
    assert!(list(&app.settings["disabledRoots"]).is_empty());
    assert!(list(&app.settings["roots"]).is_empty());
    assert!(chosen.is_dir());
    Ok(())
}

#[test]
fn welcome_is_idle_and_a_late_check_cannot_replace_the_draft() -> Result<()> {
    let (_root, mut app, ctx) = temp_app()?;
    app.poll_check(&ctx);
    assert!(!app.access.checking());
    app.request_check();
    app.poll_check(&ctx);
    app.settings["skills"] = json!(false);
    let until = Instant::now() + Duration::from_secs(5);
    while app.access.checking() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
        app.poll_check(&ctx);
    }
    assert_eq!(app.access.report.as_ref().unwrap().skills, 0);
    app.settings["assistant"] = json!("FreeHand");
    app.poll_check(&ctx);
    assert!(!app.access.checking());
    app.access.stop_check();
    app.settings["skills"] = json!(true);
    app.poll_check(&ctx);
    assert!(!app.access.checking() && app.access.report.is_none());
    Ok(())
}

#[test]
fn compact_permission_dialogs_keep_their_actions_visible() -> Result<()> {
    let (_root, mut app, ctx) = temp_app()?;
    app.access.report = Some(inspect(&app.db.home, &app.db.data, &app.settings, &V::Null));
    let mut source = app
        .access
        .report
        .as_ref()
        .unwrap()
        .find("skills|共享目录")
        .unwrap()
        .clone();
    source.state = State::Lost;
    let size = Rect::from_min_size(Pos2::ZERO, vec2(960., 660.));
    for dark in [true, false] {
        style::apply(&ctx, dark, false);
        for (popup, expected) in [
            (Popup::Sources(Group::Skills), "完成"),
            (Popup::Repair(source.clone()), "重新检查"),
            (
                Popup::Grant {
                    path: source.path.clone(),
                    previous: None,
                },
                "允许读取",
            ),
            (Popup::Write(source.path.clone()), "保持只读"),
            (Popup::Help, "知道了"),
        ] {
            app.access.popup = Some(popup);
            let mut out = FullOutput::default();
            for _ in 0..3 {
                out = ctx.run(
                    RawInput {
                        screen_rect: Some(size),
                        ..Default::default()
                    },
                    |ctx| {
                        app.access_modal(ctx);
                    },
                );
            }
            let visible = out.shapes.iter().any(|v| match &v.shape {
                Shape::Text(t) if t.galley.job.text == expected => {
                    let rect = Rect::from_min_size(t.pos, t.galley.size());
                    size.contains_rect(rect) && v.clip_rect.expand(2.).contains_rect(rect)
                }
                _ => false,
            });
            assert!(visible, "{expected} must be visible (dark={dark})");
        }
    }
    Ok(())
}

#[test]
fn compact_user_can_change_range_pick_a_source_and_finish_without_scrolling() -> Result<()> {
    let (_root, mut app, ctx) = temp_app()?;
    app.access.report = Some(inspect(&app.db.home, &app.db.data, &app.settings, &V::Null));
    app.access.scope = Some(app.settings.clone());
    let frame = |app: &mut App, events| {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 660.))),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    ui.set_width(790.);
                    app.access_panel(ui);
                });
                app.access_modal(ctx);
            },
        )
    };
    let click = |app: &mut App, name: &str| {
        frame(app, vec![]);
        frame(app, vec![]);
        let pos = frame(app, vec![])
            .shapes
            .iter()
            .find_map(|v| match &v.shape {
                Shape::Text(text) if text.galley.job.text == name => {
                    Some(text.pos + text.galley.size() / 2.)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {name}"));
        for pressed in [true, false] {
            frame(
                app,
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
    };
    click(&mut app, "近 90 天");
    assert_eq!(app.settings["days"], 90);
    click(&mut app, "选择来源");
    assert!(matches!(
        app.access.popup,
        Some(Popup::Sources(Group::Skills))
    ));
    click(&mut app, "完成");
    assert!(!app.access.is_open());
    click(&mut app, "需要哪些权限？");
    assert!(matches!(app.access.popup, Some(Popup::Help)));
    click(&mut app, "知道了");
    assert!(!app.access.is_open());
    Ok(())
}

#[test]
fn translated_source_status_stays_clear_of_controls() -> Result<()> {
    use myskills::i18n::{self, Locale};
    let (_root, mut app, ctx) = temp_app()?;
    let path = app.db.home.join("sample");
    let source = Source {
        id: "skills|Codex".into(),
        name: "Codex".into(),
        paths: vec![path.clone()],
        path,
        state: State::Policy,
    };
    let mut report = Report::default();
    report.sources.push(source.clone());
    report.sources.push(Source {
        id: "skills|Pi".into(),
        name: "Pi".into(),
        state: State::Ready,
        ..source.clone()
    });
    app.access.scope = Some(app.settings.clone());
    app.access.report = Some(report);
    let bounds = |out: &FullOutput, label: &str| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    let rect = t.visual_bounding_rect();
                    assert!(
                        s.clip_rect.expand(1.).contains_rect(rect),
                        "{label}: {rect:?} outside {:?}",
                        s.clip_rect
                    );
                    // Long source names can use the full-name tooltip. Statuses must fit.
                    if t.galley.elided {
                        assert_eq!(label, source_title(&source), "status should fit: {label}");
                        assert!(rect.width() > 80., "keep the source name readable");
                    }
                    Some(rect)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing label: {label}"))
    };
    for locale in Locale::ALL {
        i18n::activate(locale);
        for (size, dark) in [
            (vec2(960., 660.), false),
            (vec2(960., 660.), true),
            (vec2(1360., 868.), false),
            (vec2(1360., 868.), true),
        ] {
            style::apply(&ctx, dark, size.x < 1000.);
            let render = |app: &mut App, click: Option<Pos2>| {
                let mut out = FullOutput::default();
                for frame in 0..5 {
                    let mut events = Vec::new();
                    if let Some(pos) = click
                        && frame < 2
                    {
                        events.push(Event::PointerMoved(pos));
                        events.push(Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed: frame == 0,
                            modifiers: Modifiers::NONE,
                        });
                    }
                    out = ctx.run(
                        RawInput {
                            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            if !app.access_modal(ctx) {
                                CentralPanel::default().show(ctx, |ui| {
                                    let mut rect = ui.available_rect_before_wrap();
                                    rect.set_width(if size.x < 1000. { 680. } else { 790. });
                                    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                                        app.access_panel(ui);
                                    });
                                });
                            }
                        },
                    );
                }
                out
            };
            app.access.popup = Some(Popup::Sources(Group::Skills));
            let out = render(&mut app, None);
            for state in [State::Ready, State::Policy] {
                let status = bounds(&out, tr(state.label()));
                let switch = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Rect(r)
                            if r.rect.size() == vec2(39., 23.)
                                && r.rect.y_range().contains(status.center().y) =>
                        {
                            Some(r.rect)
                        }
                        _ => None,
                    })
                    .expect("source toggle");
                assert!(
                    status.right() + 6. <= switch.left(),
                    "{locale:?} {state:?}: {status:?} reaches switch {switch:?}"
                );
            }
            let out = render(
                &mut app,
                Some(bounds(&out, tr(source.state.label())).center()),
            );
            assert!(matches!(&app.access.popup, Some(Popup::Repair(s)) if s.id == source.id));
            let status = bounds(&out, tr(source.state.label()));
            assert!(bounds(&out, &source_title(&source)).right() + 14. < status.left());
            app.access.popup = None;
            let out = render(&mut app, None);
            let title = bounds(&out, &source_title(&source));
            let status = bounds(&out, tr(source.state.label()));
            let warning = bounds(&out, &msg!("{n} 个来源需要处理", 1));
            assert!(
                !warning.intersects(title),
                "{locale:?}: {warning:?} overlaps {title:?}"
            );
            assert!(title.right() + 14. < status.left());
            let arrow = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Path(path)
                        if path.points.len() == 3
                            && path.points[1].x > title.right()
                            && (path.points[1].y - status.center().y).abs() < 3. =>
                    {
                        Some(s.shape.visual_bounding_rect())
                    }
                    _ => None,
                })
                .expect("repair arrow");
            assert!(
                status.right() + 5. < arrow.left(),
                "{locale:?}: {status:?} reaches {arrow:?}"
            );
        }
    }
    Ok(())
}
