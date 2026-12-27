use super::*;
use myskills::i18n::Locale;

fn priority_frame(ctx: &Context, app: &mut App, width: f32, events: Vec<Event>) -> FullOutput {
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 320.))),
            events,
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| app.replay_priorities(ui, 12.));
        },
    )
}

fn click_priority(ctx: &Context, app: &mut App, label: &str) {
    let _ = priority_frame(ctx, app, 610., vec![]);
    let frame = priority_frame(ctx, app, 610., vec![]);
    let pos = frame
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing {label}"));
    for pressed in [true, false] {
        let _ = priority_frame(
            ctx,
            app,
            610.,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
}

fn assert_replay_target(ctx: &Context, app: &mut App, sid: &str, turn: usize) {
    assert_eq!(app.nav.page, Page::Replay);
    assert_eq!(app.nav.sid, sid);
    let _ = ctx.run(RawInput::default(), |ctx| {
        CentralPanel::default().show(ctx, |ui| {
            app.replay.show(ui, &app.data.sessions, sid, "");
        });
    });
    assert_eq!(app.replay.selected_turn(sid), Some(turn));
}

#[test]
fn empty_shortcuts_open_the_right_scope_and_keep_the_saved_settings() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = Store::new(tmp.path().to_owned(), tmp.path().join("state"))?;
    let saved = db.config()?;
    let ctx = Context::default();
    let ds = db.load()?;
    let mut app = App::new(&ctx, db, ds, false);
    for (action, roots) in [
        ("检查路径", json!({})),
        ("调整时间范围", json!({"logs|Codex":["root"]})),
    ] {
        let mut ds = app.db.load()?;
        ds.status = json!({"finished":123,"readable":roots});
        ds.config = json!({"days":7,"skills":true});
        app.load(ds);
        click_priority(&ctx, &mut app, tr(action));
        assert_eq!(app.nav.page, Page::Settings);
        assert_eq!(app.nav.tab, 0);
        app.prev();
        assert_eq!(app.nav.page, Page::Home);
    }
    let mut ds = app.db.load()?;
    ds.status = json!({"finished":123,"readable":{"skills|Cursor":["root"]}});
    ds.config = json!({"days":7,"skills":true});
    app.load(ds);
    click_priority(&ctx, &mut app, tr("查看支持范围"));
    assert!(app.home.show_support);
    assert_eq!(app.nav.page, Page::Home);
    let mut ds = app.db.load()?;
    ds.config = json!({"days":7});
    ds.sessions
        .push(json!({"id":"no-skills","agent":"Codex","turns":4,"time":123,"events":[]}));
    app.load(ds);
    click_priority(&ctx, &mut app, tr("全部会话"));
    assert_eq!(app.nav.page, Page::Replay);
    assert!(app.nav.filter.is_empty());
    app.prev();
    click_priority(&ctx, &mut app, tr("查看全部轮次"));
    assert_replay_target(&ctx, &mut app, "no-skills", 1);
    assert!(app.nav.filter.is_empty());
    assert_eq!(app.db.config()?, saved);
    Ok(())
}

#[test]
fn replay_shortcuts_fit_long_titles_and_open_the_actual_failed_turn() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = Store::new(tmp.path().to_owned(), tmp.path().join("state"))?;
    let mut ds = db.load()?;
    let now = myskills::store::now();
    ds.status["finished"] = json!(now);
    ds.config = json!({"days":7, "skills":true});
    ds.sessions = vec![
        json!({"id":"recent","agent":"Codex","project":"basket","turns":2,"time":now,
            "events":[{"skill":"load","kind":"loaded","turn":1,"time":now}]}),
        json!({"id":"failed","agent":"Codex","project":"checkout","turns":3,"time":now-30,
            "events":[{"skill":"cart","kind":"requested","turn":3,"failed":true,"time":now-30}]}),
    ];
    let ctx = Context::default();
    let mut app = App::new(&ctx, db, ds, false);
    app.set_titles([("failed".into(), "long-checkout-title-".repeat(45))].into());
    for language in Locale::ALL {
        app.shell.language = language;
        app.shell.activate(&ctx);
        for width in [760., 1100.] {
            let frame = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 760.))),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| app.dashboard(ui));
                },
            );
            let mut scan = None;
            let mut reason = None;
            for shape in &frame.shapes {
                if let Shape::Text(label) = &shape.shape {
                    let text = label.galley.text();
                    if scan.is_none() && text.contains(&shown(&app.data.status["finished"])) {
                        scan = Some(label.visual_bounding_rect());
                    }
                    if text == tr("有失败待核对") {
                        reason = Some(label.visual_bounding_rect());
                    }
                }
            }
            assert!(
                reason.unwrap().top() - scan.unwrap().bottom() >= 18.,
                "{language:?} {width} {scan:?} {reason:?}"
            );
        }
        for width in [380., 610., 1000.] {
            let _ = priority_frame(&ctx, &mut app, width, vec![]);
            let frame = priority_frame(&ctx, &mut app, width, vec![]);
            let mut ink = vec![];
            let mut reasons = 0;
            for shape in &frame.shapes {
                let Shape::Text(text) = &shape.shape else {
                    continue;
                };
                let bounds = text.visual_bounding_rect();
                assert!(
                    shape.clip_rect.expand(2.).contains_rect(bounds),
                    "{language:?} {width} {bounds:?}"
                );
                for &prior in &ink {
                    assert!(
                        !bounds.shrink(0.5).intersects(prior),
                        "{language:?} {width} {bounds:?} {prior:?}"
                    );
                }
                ink.push(bounds);
                if [tr("有失败待核对"), tr("最近任务")].contains(&text.galley.text()) {
                    reasons += 1;
                }
            }
            assert_eq!(reasons, 2);
        }
    }
    click_priority(&ctx, &mut app, tr("有失败待核对"));
    assert_replay_target(&ctx, &mut app, "failed", 3);
    app.prev();
    app.resume = Some(("recent".to_owned(), 2));
    click_priority(&ctx, &mut app, tr("继续上次复盘"));
    assert_replay_target(&ctx, &mut app, "recent", 2);
    Ok(())
}

#[test]
fn activity_detail_keeps_the_header_summary_and_list_separate() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = Store::new(tmp.path().to_owned(), tmp.path().join("data"))?;
    let mut ds = db.load()?;
    let time = myskills::store::now();
    ds.status["finished"] = json!(time);
    let skill = "checkout-audit-with-a-very-long-skill-name";
    let events: Vec<_> = (0..26)
        .map(|i| {
            json!({
                "time":time, "turn": i + 1, "line": i*3+1, "kind":"requested","failed":true,
                "skill": if i < 8 { skill.to_owned() } else { format!("sample-{i}") }
            })
        })
        .collect();
    ds.sessions
        .push(json!({"id":"shop", "agent":"Codex", "time":time,
        "project":"paper-kite", "events":events}));
    let ctx = Context::default();
    let mut app = App::new(&ctx, db, ds, false);
    let today = UNKNOWN - 1;
    for (size, compact, dark) in [
        (vec2(960., 660.), true, true),
        (vec2(1360., 868.), false, false),
        (vec2(1200., 1120.), false, true),
    ] {
        app.shell.compact = compact;
        if app.shell.dark(&ctx) != dark {
            app.switch_theme(&ctx);
        }
        for language in Locale::ALL {
            app.shell.language = language;
            app.shell.activate(&ctx);
            for (detail, metric) in [
                (Detail::Day(today), Metric::Events),
                (Detail::Day(today), Metric::Active),
                (Detail::Day(today), Metric::Skills),
                (Detail::Ranks, Metric::Events),
                (
                    Detail::Skill(skill.into(), app.home.skill_events(&app.data, skill)),
                    Metric::Events,
                ),
                (Detail::Failures, Metric::Events),
            ] {
                let is_skill = matches!(detail, Detail::Skill(..));
                app.home.metric = metric;
                app.home.detail = Some(detail);
                let screen = Rect::from_min_size(Pos2::ZERO, size);
                let mut draw = || {
                    ctx.run(
                        RawInput {
                            screen_rect: Some(screen),
                            ..Default::default()
                        },
                        |ctx| app.home_dialog(ctx),
                    )
                };
                // The area measures its contents before centering the popup.
                let _ = draw();
                let _ = draw();
                let frame = draw();
                let labels: Vec<_> = frame
                    .shapes
                    .iter()
                    .filter_map(|s| {
                        let Shape::Text(t) = &s.shape else {
                            return None;
                        };
                        let ink = t.visual_bounding_rect();
                        let clip = screen.intersect(s.clip_rect);
                        clip.intersects(ink).then_some((t.galley.text(), ink, clip))
                    })
                    .collect();
                let (title, header, _) = labels[0];
                let first = if is_skill { 4 } else { 2 };
                assert!(
                    labels.len() >= first + 2,
                    "{language:?} {title} missing list"
                );
                assert_eq!(labels[1].0, tr("关闭"));
                if is_skill {
                    assert_eq!(labels[2].0, tr("全部排行"));
                    assert!(labels[2].1.top() >= header.bottom() + 3.);
                    assert!(labels[3].1.top() >= header.bottom() + 3.);
                }
                let (_, summary, _) = labels[first];
                assert!(
                    summary.top() >= header.bottom() + 3.,
                    "{language:?} {size} {title}: header {header:?}, summary {summary:?}"
                );
                for (i, &(label, ink, clip)) in labels.iter().enumerate() {
                    // The scroll viewport can cut through its last row.
                    if i <= first + 1 {
                        assert!(
                            clip.expand(2.).contains_rect(ink),
                            "{language:?} {title}: clipped {label} at {ink:?} in {clip:?}"
                        );
                    }
                    for &(other, bounds, _) in &labels[..i] {
                        assert!(
                            !ink.shrink(0.5).intersects(bounds),
                            "{language:?} {title}: {label} intersects {other} at {ink:?} / {bounds:?}"
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn a_confirmed_retry_keeps_a_replay_shortcut_without_inflating_the_queue() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = Store::new(tmp.path().to_owned(), tmp.path().join("state"))?;
    let mut ds = db.load()?;
    ds.sessions = vec![
        json!({"id":"latest","agent":"Codex","turns":1,"events":[{"skill":"x","kind":"read","turn":1}]}),
        json!({"id":"retry","agent":"Codex","turns":3,"events":[
            {"skill":"check","kind":"requested","source":"native_tool","failed":true,"turn":2,"line":3,"resultLine":4,"recoveredByLine":6},
            {"skill":"check","kind":"loaded","turn":3,"line":5,"resultLine":6}
        ]}),
    ];
    let ctx = Context::default();
    let mut app = App::new(&ctx, db, ds, false);
    assert!(app.home.failed.is_empty());
    assert_eq!(app.home.health.count(Kind::Failure), 0);
    click_priority(&ctx, &mut app, tr("查看已恢复的请求"));
    assert_replay_target(&ctx, &mut app, "retry", 2);
    Ok(())
}
