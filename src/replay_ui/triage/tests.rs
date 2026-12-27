//! Exercise the same event panel and evidence drawer used by the desktop.
//! The fixtures contain indexed metadata only, never a transcript or a skill.
use super::*;
use crate::{
    i18n::{Locale, in_locale},
    tasks::Index,
};
use egui::{Context, Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Shape};
use serde_json::json;

fn fixture(events: Value, reviewed: bool) -> Arc<Dataset> {
    let sessions =
        vec![json!({"id":"s","agent":"Codex","turns":3,"project":"synthetic","events":events})];
    let sqlite = rusqlite::Connection::open_in_memory().unwrap();
    let mut tasks = Index::read(&sqlite, &sessions).unwrap();
    if reviewed {
        tasks.items[0].review = json!({"first":"fail","final":"fail","reason":"遗漏任务步骤","evidence":"应有合计行，实际没有"});
    }
    Arc::new(Dataset {
        sessions,
        tasks,
        config: json!({"days":90}),
        ..Default::default()
    })
}

fn native_failure() -> Value {
    json!({"skill":"audit","kind":"requested","source":"native_tool","turn":1,"line":3,"resultLine":4,"failed":true})
}

struct Panel {
    ctx: Context,
    ds: Arc<Dataset>,
    replay: ReplayUi,
    width: f32,
}

impl Panel {
    fn new(ds: Arc<Dataset>) -> Self {
        Self {
            ctx: Context::default(),
            ds,
            replay: ReplayUi::default(),
            width: 760.,
        }
    }
    fn frame(&mut self, events: Vec<Event>) -> (FullOutput, Option<Action>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.width, 720.))),
            events,
            ..Default::default()
        };
        let row = &self.ds.sessions[0];
        let map = TurnMap::new(row);
        let mut action = None;
        let output = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let slug = s(&map.logs[self.replay.cursor]["skill"]);
                self.replay
                    .details(ui, row, &map, slug, Some(&self.ds), &mut action);
            });
        });
        (output, action)
    }
    fn show(&mut self) -> FullOutput {
        self.frame(vec![]);
        self.frame(vec![]).0
    }
    fn click(&mut self, label: &str) -> Option<Action> {
        let pos = bounds(&self.show(), label)
            .unwrap_or_else(|| panic!("missing {label}"))
            .center();
        let click = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![Event::PointerMoved(pos), click(true)]);
        self.frame(vec![click(false)]).1
    }
}

fn bounds(frame: &FullOutput, label: &str) -> Option<Rect> {
    frame.shapes.iter().rev().find_map(|s| match &s.shape {
        Shape::Text(t) if t.galley.text() == label => {
            // For right-aligned fields pos is the right edge of the text.
            let area = t.visual_bounding_rect();
            assert!(
                !t.galley.elided && s.clip_rect.expand(2.).contains_rect(area),
                "{label} {area:?} {:?}",
                s.clip_rect
            );
            Some(area)
        }
        _ => None,
    })
}

#[test]
fn a_later_entry_read_is_accessible_without_claiming_the_native_load_succeeded() {
    let mut panel = Panel::new(fixture(
        json!([native_failure(),
            {"skill":"audit","kind":"read","source":"entry_read","turn":2,"line":7,"resultLine":8}
        ]),
        false,
    ));
    assert_eq!(
        panel.click("检查安装"),
        Some(Action::InspectInstall("audit".into(), 0))
    );
    assert_eq!(panel.click("第 2 轮已读取入口"), None);
    assert_eq!(panel.replay.cursor, 1);
    let frame = panel.show();
    assert!(bounds(&frame, "修改草稿").is_none());
    assert!(bounds(&frame, "检查安装").is_none());
    assert_eq!(panel.click("验证工具"), None);
    let frame = panel.show();
    for label in [
        "事件证据",
        "日志第 7 行",
        "日志第 8 行",
        "按调用和回执行号，回到客户端核对工具输出与权限。",
    ] {
        assert!(bounds(&frame, label).is_some(), "{label}");
    }
    panel.click("查看原轮次");
    assert!(!panel.replay.evidence);
    assert_eq!(panel.replay.read_request.as_deref(), Some("s"));
    assert!(matches!(panel.replay.pending, Some(Focus::Event(_, 1))));
    panel.click("查看第 1 轮失败");
    assert_eq!(panel.replay.cursor, 0);
}

#[test]
fn one_reviewed_load_can_open_the_correct_draft_without_reusing_the_prior_proposal() {
    let mut panel = Panel::new(fixture(
        json!([native_failure(),
            {"skill":"audit","kind":"loaded","source":"native_tool","turn":1,"line":8,"resultLine":9}
        ]),
        true,
    ));
    let frame = panel.show();
    assert!(bounds(&frame, "第 1 轮已加载技能").is_some());
    assert!(bounds(&frame, "验证工具").is_some());
    assert!(bounds(&frame, "修改草稿").is_none());
    panel.click("第 1 轮已加载技能");
    assert_eq!(panel.replay.cursor, 1);
    assert_eq!(
        panel.click("修改草稿"),
        Some(Action::Improve("audit".into(), 1, Some(1)))
    );
    panel.ds = fixture(
        json!([native_failure(),
            {"skill":"audit","kind":"loaded","source":"native_tool","turn":1,"line":8,"resultLine":9}
        ]),
        false,
    );
    let refreshed = panel.show();
    assert!(bounds(&refreshed, "修改草稿").is_none());
    assert!(bounds(&refreshed, "验证工具").is_some());
}

#[test]
fn deferring_is_local_to_the_event_and_does_not_create_a_verdict_or_open_answers() {
    let ds = fixture(json!([native_failure(), native_failure()]), false);
    let mut panel = Panel::new(ds.clone());
    assert_eq!(panel.click("暂不判断"), None);
    let frame = panel.show();
    assert!(bounds(&frame, "查看建议").is_some());
    assert!(bounds(&frame, "检查安装").is_none());
    assert_eq!(panel.replay.cursor, 0);
    assert!(!panel.replay.answers_open());
    assert!(ds.tasks.items[0].review["final"].is_null());
    assert_eq!(panel.click("查看建议"), None);
    assert!(bounds(&panel.show(), "检查安装").is_some());
    panel.click("暂不判断");
    panel.replay.jump(1);
    assert_eq!(
        panel.click("检查安装"),
        Some(Action::InspectInstall("audit".into(), 1))
    );
    panel.replay.set_read_only(true);
    let frame = panel.show();
    assert!(bounds(&frame, "检查安装").is_none());
    assert!(bounds(&frame, "暂不判断").is_none());
}

#[test]
fn recommendation_and_defer_fit_side_by_side_or_wrap_in_a_narrow_panel() {
    let mut panel = Panel::new(fixture(json!([native_failure()]), false));
    panel.width = 405.;
    for locale in Locale::ALL {
        in_locale(locale, || {
            let frame = panel.show();
            let check = bounds(&frame, tr("检查安装")).unwrap();
            let wait = bounds(&frame, tr("暂不判断")).unwrap();
            assert!(!check.intersects(wait), "{locale:?}: {check:?} {wait:?}");
        });
    }
}
