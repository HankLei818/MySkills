use super::*;
use myskills::{
    i18n::{Locale, in_locale},
    tasks::{Part, Task as Delivery},
};

#[derive(Default)]
enum Mode {
    #[default]
    Board,
    Tasks,
    History,
}

struct View {
    ctx: Context,
    board: Board,
    ds: Dataset,
    mode: Mode,
    names: HashMap<String, String>,
    size: Vec2,
}

impl View {
    fn new() -> Self {
        let ctx = Context::default();
        crate::ui::style::setup(&ctx);
        let mut ds = Dataset::default();
        ds.changes
            .push(json!({"op":"receipt-01","action":"升级快照","undone":false}));
        let mut ids = vec![];
        for i in 0..17 {
            let id = format!("task-{i:03}");
            ids.push(id.clone());
            let agent = if i == 15 { "Pi" } else { "Codex" };
            ds.sessions.push(json!({"id":format!("session-{i}"),"project":format!("project-{i:03}"),"agent":agent}));
            ds.tasks.items.push(Delivery {
                id,
                parts: vec![Part {
                    session: i,
                    start: 2,
                    end: 4,
                }],
                latest: 1_700_000_000. + i as f64,
                review: json!({"first":"fail","final":"pass","evidence":"evidence"}),
                ..Default::default()
            });
        }
        let board = Board {
            item: json!({"id":"test","stage":"trial","slug":"demo","op":"receipt-01","baseline":"old-12345","agent":"Codex",
                "summary":"Verify the total and retain empty columns","trialAt":1_699_999_999,"candidateVersion":"new-12345",
                "created":1_650_000_000,"planUids":["report-1234"]}),
            agent: "Codex".into(),
            observed: json!({
                "after":{"tasks":13,"taskIds":&ids[..13],"finalKnown":12,"finalPass":11,"reviewed":12},
                "before":{"tasks":1,"taskIds":[ids[13]]},
                "unknown":1,"unknownIds":[ids[14]],"otherAgentIds":[ids[15]],"excluded":2,"excludedIds":[ids[16]],
                "message":"仅描述同类任务的观察结果，不证明改动带来提升。"
            }),
            ..Default::default()
        };
        Self {
            ctx,
            board,
            ds,
            mode: Mode::Board,
            names: Default::default(),
            size: vec2(480., 760.),
        }
    }
    fn frame(&mut self, events: Vec<Event>) -> (FullOutput, Option<Command>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        let mut cmd = None;
        let items = [self.board.item.clone()];
        let widths = HashMap::new();
        let labels = SessionLabels {
            titles: &self.names,
            widths: &widths,
            skill: None,
        };
        let out = self.ctx.run(input, |ctx| match self.mode {
            Mode::Board => cmd = self.board.show(ctx, &self.ds, &items, false, labels),
            Mode::Tasks => {
                CentralPanel::default().show(ctx, |ui| {
                    self.board.related_tasks.show(
                        ui,
                        &self.ds,
                        &self.board.observed,
                        labels,
                        &mut cmd,
                    );
                });
            }
            Mode::History => {
                CentralPanel::default().show(ctx, |ui| {
                    history(ui, &self.board.item, &self.board.reports, &mut cmd);
                });
            }
        });
        (out, cmd)
    }
    fn show(&mut self) -> FullOutput {
        self.frame(vec![]);
        self.frame(vec![]);
        self.frame(vec![]).0
    }
    fn click(&mut self, label: &str) -> Option<Command> {
        let pos = bounds(&self.show(), label).center();
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]).1
    }
}

fn bounds(output: &FullOutput, label: &str) -> Rect {
    for shape in &output.shapes {
        if let Shape::Text(t) = &shape.shape
            && t.galley.text() == label
        {
            let rect = t.visual_bounding_rect();
            assert!(
                !t.galley.elided && shape.clip_rect.expand(2.).contains_rect(rect),
                "{label} {rect:?} {:?}",
                shape.clip_rect
            );
            return rect;
        }
    }
    panic!("missing {label}");
}

fn has(output: &FullOutput, s: &str) -> bool {
    output
        .shapes
        .iter()
        .any(|shape| matches!(&shape.shape,Shape::Text(t) if t.galley.text().contains(s)))
}

#[test]
fn trial_and_confirmation_actions_fit_in_all_languages_at_480_pixels() {
    let mut view = View::new();
    for language in Locale::ALL {
        in_locale(language, || {
            let output = view.show();
            let keep = bounds(&output, tr("保留当前版本"));
            let revert = bounds(&output, tr("预览回退"));
            let pause = bounds(&output, tr("搁置"));
            assert!(
                !keep.intersects(revert) && !pause.intersects(keep) && !pause.intersects(revert)
            );
            assert!(view.click(tr("保留当前版本")).is_none());
            let output = view.show();
            let confirm = bounds(&output, tr("确认保留"));
            let cancel = bounds(&output, tr("取消"));
            assert!(!confirm.intersects(cancel));
            assert!(view.click(tr("取消")).is_none());
            assert!(view.board.decision.is_none());
        });
    }
}

#[test]
fn cancellation_drops_the_optional_local_reason_and_rollback_needs_an_undone_receipt() {
    let mut view = View::new();
    view.board.observed["after"] =
        json!({"tasks":0,"taskIds":[],"finalKnown":0,"finalPass":0,"reviewed":0});
    view.click("保留当前版本");
    assert!(view.board.decision_reason.is_empty());
    let before = view.show();
    assert!(has(&before, "待观察"));
    view.ctx
        .memory_mut(|m| m.request_focus(Id::new(("trial-reason", "test", false))));
    view.frame(vec![Event::Paste("甲".repeat(450))]);
    assert_eq!(view.board.decision_reason.chars().count(), 400);
    assert!(view.click("取消").is_none());
    assert!(view.board.decision_reason.is_empty());
    view.click("保留当前版本");
    assert!(matches!(view.click("确认保留"), Some(Command::Keep)));
    view.board.decision = None;
    view.board.item["stage"] = json!("kept");
    assert!(matches!(view.click("预览回退"), Some(Command::Undo)));
    assert!(view.board.decision.is_none());
    view.ds.changes[0]["undone"] = json!(true);
    assert!(view.click("核对撤回结果").is_none());
    view.board.decision_reason = "rechecked original package".into();
    view.ds.changes[0]["undone"] = json!(false);
    assert!(view.click("确认记录撤回").is_none());
    view.ds.changes[0]["undone"] = json!(true);
    assert!(matches!(
        view.click("确认记录撤回"),
        Some(Command::Reverted)
    ));
    assert_eq!(view.board.decision_reason, "rechecked original package");
}

#[test]
fn every_task_can_be_opened_without_mixing_unknowns_and_other_clients() {
    let mut view = View::new();
    view.mode = Mode::Tasks;
    view.size = vec2(480., 1440.);
    let first = view.show();
    assert!(has(&first, "project-000") && !has(&first, "project-012"));
    view.click("下一页");
    let second = view.show();
    let row = second
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().contains("project-012") => {
                Some(t.galley.text().to_owned())
            }
            _ => None,
        })
        .unwrap();
    assert!(matches!(view.click(&row),Some(Command::Task(id)) if id=="task-012"));
    for (group, index) in [
        ("改前", 13),
        ("版本或时间不明", 14),
        ("非试用端", 15),
        ("其他排除", 16),
    ] {
        view.click(&format!("{group}  1"));
        assert_eq!(view.board.related_tasks.page, 0);
        let output = view.show();
        assert!(has(&output, &format!("project-{index:03}")));
        assert!(!has(&output, "project-012"));
        assert_eq!(has(&output, "Pi"), index == 15);
    }
    view.ds.tasks.items.pop();
    assert!(has(&view.show(), "任务范围已变化"));
}

#[test]
fn keep_and_rollback_reasons_are_snapshots_not_todays_counts() {
    let mut view = View::new();
    view.mode = Mode::History;
    view.board.item["decisions"] = json!([
        {"action":"keep","time":1_700_000_100,"reason":"kept pending review","agent":"Codex","version":"new-12345","op":"receipt-01","planUids":["report-1234"],"after":{"tasks":0,"finalKnown":0,"finalPass":0},"unknown":1,"otherAgents":2,"excluded":3},
        {"action":"revert","time":1_700_000_200,"reason":"rolled back after review","agent":"Codex","version":"new-12345","op":"receipt-01","planUids":["report-1234"],"after":{"tasks":1,"finalKnown":1,"finalPass":0},"unknown":1,"otherAgents":2,"excluded":3}
    ]);
    let out = view.show();
    assert!(
        bounds(&out, "rolled back after review").bottom()
            < bounds(&out, "kept pending review").top()
    );
    assert!(has(&out, "待观察"));
    assert!(has(&out, "1 未通过"));
    assert!(has(&out, "排除 3 项，其中其他端 2 项"));
    assert!(!has(&out, "11 终验通过"));
    assert!(has(&out, "报告 report-1 不可用"));
    view.board
        .reports
        .push(json!({"plan":{"uid":"report-1234"}}));
    assert!(
        matches!(view.click("打开报告 · report-1"), Some(Command::Report(uid)) if uid=="report-1234")
    );
}

#[test]
fn task_names_follow_replay_access_without_copying_titles_into_decisions() {
    let mut view = View::new();
    view.mode = Mode::Tasks;
    view.names
        .insert("session-0".into(), "Check the empty shipping table".into());
    assert!(has(&view.show(), "Check the empty shipping table"));
    view.names.clear();
    let output = view.show();
    assert!(has(&output, "project-000"));
    assert!(!has(&output, "Check the empty shipping table"));
    assert!(
        !view
            .board
            .item
            .to_string()
            .contains("Check the empty shipping table")
    );
}
