use super::*;
use myskills::i18n::Locale;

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
