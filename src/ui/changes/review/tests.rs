use super::*;
use myskills::{
    changes::BlockKind,
    i18n::{Locale, in_locale},
};

fn board() -> Board {
    let mut rows = Vec::new();
    let mut cases = Vec::new();
    for (case, role, old, new) in [
        ("total", "fix", "fail", "pass"),
        ("empty", "guard", "pass", "fail"),
        ("zero", "guard", "pass", "unknown"),
    ] {
        cases.push(json!({"uid":case,"name":case,"task":format!("task {case}"),"rule":format!("rule {case}"),"role":role}));
        for (mode, version, outcome) in [("baseline", "old", old), ("candidate", "new", new)] {
            rows.push(
                json!({"agent":"Codex","case":case,"repeat":1,"mode":mode,"version":version,
                "model":"test","environment":"isolated","loaded":true,"isolated":true,
                "evidence":format!("{case} {mode} evidence"),"outcome":outcome}),
            );
        }
    }
    let plan = json!({"uid":"report-one","name":"one","comparison":"version","skill":"demo","version":"old",
        "candidateId":"draft","candidateVersion":"new","cases":cases,"agents":["Codex"],
        "repeat":1,"model":"test","environment":"isolated","timeout":60});
    let mut report = lab::report(&plan, &rows);
    report["pairs"].as_array_mut().unwrap().reverse();
    Board {
        agent: "Codex".into(),
        plans: HashSet::from(["report-one".into()]),
        item: json!({"stage":"draft"}),
        reports: vec![report],
        ..Default::default()
    }
}
struct View {
    board: Board,
    screen: Context,
    width: f32,
}
impl View {
    fn new() -> Self {
        Self {
            board: board(),
            screen: Context::default(),
            width: 720.,
        }
    }
    fn frame(&mut self, events: Vec<Event>) -> (Vec<(String, Rect)>, Option<Command>) {
        let mut cmd = None;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.width, 1120.))),
            events,
            ..Default::default()
        };
        let output = self.screen.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                self.board.review_selection(ui, &mut cmd);
            });
        });
        let labels = output
            .shapes
            .into_iter()
            .filter_map(|s| {
                let Shape::Text(t) = s.shape else { return None };
                let r = t.visual_bounding_rect();
                assert!(
                    !t.galley.elided && s.clip_rect.expand(2.).contains_rect(r),
                    "{:?} {r:?} {}",
                    s.clip_rect,
                    t.galley.text()
                );
                Some((t.galley.text().to_string(), r))
            })
            .collect();
        (labels, cmd)
    }
    fn show(&mut self) -> Vec<String> {
        self.frame(vec![])
            .0
            .into_iter()
            .map(|(label, _)| label)
            .collect()
    }
    fn click(&mut self, name: &str) -> Option<Command> {
        let pos = self
            .frame(vec![])
            .0
            .into_iter()
            .find(|(s, _)| s == name)
            .unwrap_or_else(|| panic!("missing {name}"))
            .1
            .center();
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos), button(true)]);
        self.frame(vec![button(false)]).1
    }
}
#[test]
fn zero_delta_still_names_the_fix_and_opens_the_regression_on_its_actual_pair() {
    let mut view = View::new();
    let labels = view.show();
    assert!(labels.contains(&msg!("由失败转为通过的用例 · {}", "#1 total")));
    for title in [
        "empty",
        "zero",
        BlockKind::Regression.message(),
        BlockKind::Missing.message(),
    ] {
        assert!(labels.iter().any(|t| t == title), "{title}");
    }
    assert!(
        !labels
            .iter()
            .any(|t| t.contains("evidence") || t.contains("task "))
    );
    assert!(!view.board.review.ready());
    view.click("查看证据");
    let labels = view.show();
    for evidence in [
        "task empty",
        "rule empty",
        "empty baseline evidence",
        "empty candidate evidence",
    ] {
        assert!(labels.iter().any(|s| s == evidence), "{evidence}");
    }
    assert!(!labels.iter().any(|s| s == "zero candidate evidence"));
    assert!(matches!(view.click("打开报告"),Some(Command::Report(id)) if id=="report-one"));
    view.board.agent = "Pi".into();
    let labels = view.show();
    assert!(!labels.iter().any(|s| s.contains("evidence")));
    assert!(view.board.review.result.problem.is_some() && !view.board.review.ready());
    view.board.agent = "Codex".into();
    view.show();
    assert!(view.board.review.open.is_none());
    view.board.plans.clear();
    assert!(view.show().is_empty());
    assert!(!view.board.review.ready());
}

#[test]
fn missing_and_ambiguous_pairs_only_open_the_frozen_case() {
    for duplicate in [true, false] {
        let mut view = View::new();
        let pairs = view.board.reports[0]["pairs"].as_array_mut().unwrap();
        let index = pairs.iter().position(|p| p["case"] == "empty").unwrap();
        if duplicate {
            pairs.push(pairs[index].clone());
        } else {
            pairs.remove(index);
        }
        view.click("查看冻结题目");
        let labels = view.show();
        assert!(labels.iter().any(|s| s == "task empty"));
        assert!(labels.iter().any(|s| s == "rule empty"));
        assert!(!labels.iter().any(|s| s.contains("evidence")));
        assert!(!view.board.review.ready());
    }
}

#[test]
fn evidence_stacks_at_phone_width_and_the_gate_requires_an_independent_pass() {
    let mut view = View::new();
    view.width = 420.;
    view.click("查看证据");
    for locale in Locale::ALL {
        in_locale(locale, || {
            let labels = view.frame(vec![]).0;
            let row = |key: &str| labels.iter().find(|(label, _)| label == key).unwrap().1;
            assert!(
                row("empty baseline evidence").bottom() < row("empty candidate evidence").top()
            );
        });
    }
    view.board.plans.clear();
    view.show();
    for pair in view.board.reports[0]["pairs"].as_array_mut().unwrap() {
        pair["on"]["outcome"] = json!("pass");
        pair["issue"] = json!("");
    }
    view.board.plans.insert("report-one".into());
    view.show();
    assert!(view.board.review.ready());
    assert_eq!(
        (
            view.board.review.result.fixed,
            view.board.review.result.guards
        ),
        (1, 2)
    );
}

#[test]
fn issue_navigation_opens_the_exact_frozen_evidence_and_wraps() {
    let mut view = View::new();
    view.show();
    assert_eq!(view.board.review.count(), 2);
    for (index, task) in [(0, "task empty"), (1, "task zero"), (0, "task empty")] {
        view.board.review.focus_next();
        assert!(view.show().iter().any(|label| label == task));
        assert_eq!(view.board.review.open, Some(index));
        assert!(!view.board.review.scroll_to_open);
    }
    view.board.plans.clear();
    view.show();
    view.board.review.focus_next();
    assert!(view.board.review.open.is_none());
}

#[test]
fn scaled_dialog_keeps_the_issue_button_visible_and_scrolls_to_its_evidence() {
    for locale in Locale::ALL {
        for dark in [false, true] {
            for size in [vec2(960., 660.), vec2(1360., 868.)] {
                for dpi in [1., 1.25, 1.5] {
                    in_locale(locale, || check_evidence_scroll(locale, size, dpi, dark));
                }
            }
        }
    }
}
fn check_evidence_scroll(locale: Locale, size: Vec2, dpi: f32, dark: bool) {
    let mut b = board();
    b.item = json!({"id":"track","slug":"demo","candidateId":"draft","candidateVersion":"new","stage":"draft","summary":"demo text","baseline":"old"});
    b.reports[0]["source"] = json!("本机实测");
    let mut data = Dataset::default();
    data.skills
        .push(json!({"id":"draft","slug":"demo","version":"new","locations":[{"scope":"草稿"}]}));
    let ctx = Context::default();
    crate::ui::style::setup(&ctx);
    crate::ui::style::apply(&ctx, dark, false);
    let rect = Rect::from_min_size(Pos2::ZERO, size);
    let labels = SessionLabels {
        titles: &Default::default(),
        widths: &Default::default(),
        skill: None,
    };
    let mut i = 0;
    let mut paint = |events| {
        i += 1;
        let mut input = RawInput {
            screen_rect: Some(rect),
            events,
            time: Some(i as f64 / 15.),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(dpi);
        ctx.run(input, |ctx| {
            assert_eq!(ctx.pixels_per_point(), dpi);
            assert!(b.show(ctx, &data, &[], false, labels).is_none());
        })
        .shapes
        .into_iter()
        .filter_map(|s| {
            if let Shape::Text(t) = s.shape {
                let bounds = t.visual_bounding_rect();
                if rect.intersect(s.clip_rect).expand(1.).contains_rect(bounds) {
                    return Some((t.galley.text().to_string(), bounds.center()));
                }
            }
            None
        })
        .collect::<Vec<_>>()
    };
    for _ in 0..4 {
        paint(vec![]);
    }
    let labels = paint(vec![]);
    let action = msg!("定位问题 · {}", 2);
    let point = labels
        .iter()
        .find(|(s, _)| s == &action)
        .unwrap_or_else(|| panic!("{locale:?} missing {action}"))
        .1;
    assert!(
        labels
            .iter()
            .any(|(s, _)| s == tr("试用前请先核对以下问题。")),
        "{locale:?} {labels:?}"
    );
    assert!(
        labels.iter().any(|(s, _)| s.contains(tr("本机实测"))),
        "{locale:?} {labels:?}"
    );
    for pressed in [true, false] {
        paint(vec![
            Event::PointerMoved(point),
            Event::PointerButton {
                pos: point,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    for _ in 0..12 {
        paint(vec![]);
    }
    let labels = paint(vec![]);
    for evidence in ["empty baseline evidence", "empty candidate evidence"] {
        assert!(
            labels.iter().any(|(s, _)| s == evidence),
            "{locale:?} {size:?} {dpi} {labels:?}"
        );
    }
}
