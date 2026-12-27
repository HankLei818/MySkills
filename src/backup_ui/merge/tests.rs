use super::*;
use crate::{
    backup_ui::move_plan::tests::bounds,
    i18n::{Locale, in_locale},
};
use egui::{
    CentralPanel, Context, Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect,
};

fn sample() -> Value {
    let old = json!({"hash":"a".repeat(64),"executable":false});
    let left = json!({"hash":"b".repeat(64),"executable":false});
    let right = json!({"hash":"c".repeat(64),"executable":true});
    json!({"token":"single-use","slug":"audit","head":"d".repeat(40),"baseOid":"e".repeat(40),
    "complete":true,"permissionsKnown":true,"files":[
        {"path":"rules.md","local":left,"remote":old,"base":old,"state":"local","default":"local"},
        {"path":"scripts/check.sh","local":old,"remote":right,"base":old,"state":"remote","default":"remote"},
        {"path":"SKILL.md","local":left,"remote":right,"base":old,"state":"conflict","default":null}
    ]})
}

fn frame(
    ctx: &Context,
    review: &mut Review,
    request: &mut Option<(&'static str, Value)>,
    events: Vec<Event>,
) -> FullOutput {
    ctx.run(
        RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(450., 1060.))),
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                assert!(!review.show(ui, "local-fixture", request));
            });
        },
    )
}

fn click(
    ctx: &Context,
    review: &mut Review,
    request: &mut Option<(&'static str, Value)>,
    label: &str,
) {
    let pos = bounds(&frame(ctx, review, request, vec![]), label).center();
    let button = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(ctx, review, request, vec![Event::PointerMoved(pos)]);
    frame(ctx, review, request, vec![button(true)]);
    frame(ctx, review, request, vec![button(false)]);
}

#[test]
fn each_conflict_needs_an_explicit_side_and_only_creates_a_draft_request() {
    for locale in Locale::ALL {
        in_locale(locale, || {
            let ctx = Context::default();
            let mut state = Review::new(sample());
            let mut request = None;
            let out = frame(&ctx, &mut state, &mut request, vec![]);
            let first = bounds(&out, "SKILL.md");
            let second = bounds(&out, "rules.md");
            assert!(first.bottom() < second.top());
            click(&ctx, &mut state, &mut request, tr("确认另存合并草稿"));
            assert!(request.is_none());
            click(
                &ctx,
                &mut state,
                &mut request,
                &format!("{} · cccccccc · {}", tr("仓库"), tr("可执行")),
            );
            assert_eq!(state.pending, 0);
            assert!(request.is_none());
            click(&ctx, &mut state, &mut request, tr("确认另存合并草稿"));
            assert_eq!(
                request,
                Some((
                    "mergeDraft",
                    json!({"repo":"local-fixture","token":"single-use",
                "confirm":true,"choices":{"SKILL.md":"remote"}})
                ))
            );
        });
    }
}

#[test]
fn no_base_partial_package_or_missing_token_only_displays_the_diff() {
    for key in ["baseOid", "complete", "token"] {
        let mut info = sample();
        info[key] = Value::Null;
        let mut review = Review::new(info);
        review.choose(2, "remote");
        assert!(review.choices.is_empty());
        assert!(review.draft("x").is_none());
    }
}

#[test]
fn deleting_an_optional_file_is_explicit_and_the_entry_file_must_stay() {
    let mut info = sample();
    info["files"][0]["remote"] = Value::Null;
    info["files"][2]["remote"] = Value::Null;
    let mut review = Review::new(info);
    review.choose(2, "remote");
    assert_eq!(review.pending, 1);
    review.choose(2, "local");
    review.choose(0, "remote");
    assert_eq!((review.pending, review.omitted), (0, 1));
    assert_eq!(
        review.draft("x").unwrap()["choices"],
        json!({"SKILL.md":"local","rules.md":"remote"})
    );
    review.choose(0, "local");
    assert_eq!((review.pending, review.omitted), (0, 0));
    assert_eq!(
        review.draft("x").unwrap()["choices"],
        json!({"SKILL.md":"local"})
    );
}

#[test]
fn the_preview_only_binds_one_source_and_both_observed_versions() {
    let body = preview(
        "r",
        &json!({"head":"h","token":"push-token"}),
        &json!({
            "local":"x","remote":"y","id":"one","path":"not part of request","ready":true
        }),
    );
    assert_eq!(
        body,
        json!({"repo":"r","id":"one","local":"x","remote":"y","expectedHead":"h"})
    );
}

#[test]
fn a_conflict_on_another_page_still_blocks_a_large_package() {
    let mut info = sample();
    let rows = info["files"].as_array_mut().unwrap();
    for i in 3..2000 {
        let mut row = rows[if i < 20 { 2 } else { 0 }].clone();
        row["path"] = json!(format!("rules/{i}.md"));
        rows.push(row);
    }
    let mut review = Review::new(info);
    assert_eq!(review.pending, 18);
    review.page = 0;
    for i in 2..19 {
        review.choose(i, "local");
    }
    assert_eq!(review.pending, 1);
    assert!(review.draft("demo").is_none());
    review.choose(19, "remote");
    assert_eq!((review.pending, review.omitted), (0, 0));
    assert_eq!(
        review.draft("demo").unwrap()["choices"]["rules/19.md"],
        "remote"
    );
}
