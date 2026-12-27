use super::*;
use crate::i18n::{Locale, in_locale};
use egui::{
    CentralPanel, Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2,
};

struct Preview {
    screen: Context,
    ui: TrialUi,
    ds: Dataset,
    store: Store,
    width: f32,
    ready: bool,
}

impl Preview {
    fn new() -> Self {
        let location = |agent: &str, path: &str, id: &str| {
            json!({
                "agent":agent,"scope":"个人","path":path,"target":path,"targetIdentity":id,
                "link":false,"broken":false,"blocked":false
            })
        };
        let target = "fixture-home/.codex/skills/summary";
        let other = "fixture-home/.pi/agent/skills/summary";
        let ds = Dataset {
            skills: vec![
                json!({"id":"draft","slug":"summary","version":"draft-001","locations":[{
                    "agent":"draft","scope":"草稿","path":"fixture-home/drafts/summary",
                    "target":"fixture-home/drafts/summary","targetIdentity":"draft-identity","link":false}]}),
                json!({"id":"a","slug":"summary","version":"original-001","locations":[location("Codex",target,"id-a")]}),
                json!({"id":"b","slug":"summary","version":"original-001","locations":[location("Pi",other,"id-b")]}),
            ],
            changes: vec![
                json!({"op":"abc","agent":"Codex","slug":"summary","action":"安装快照","undone":false,"path":target,"version":"original-001"}),
            ],
            ..Default::default()
        };
        Self {
            ds,
            store: Store {
                home: "fixture-home".into(),
                data: "fixture-home/data".into(),
            },
            screen: Context::default(),
            ui: TrialUi::default(),
            width: 560.,
            ready: true,
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> (Vec<(String, Rect)>, Option<Upgrade>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.width, 900.))),
            events,
            ..Default::default()
        };
        let mut upgrade = None;
        let output = self.screen.run(input, |screen| {
            CentralPanel::default().show(screen, |ui| {
                upgrade = self.ui.show(
                    ui,
                    &self.store,
                    &self.ds,
                    &HashSet::from(["draft".into()]),
                    "Codex",
                    self.ready,
                );
            });
        });
        let labels = output
            .shapes
            .into_iter()
            .filter_map(|shape| {
                let Shape::Text(t) = shape.shape else {
                    return None;
                };
                let r = t.visual_bounding_rect();
                assert!(
                    !t.galley.elided && shape.clip_rect.expand(2.).contains_rect(r),
                    "{:?} {r:?} {}",
                    shape.clip_rect,
                    t.galley.text()
                );
                Some((t.galley.text().to_string(), r))
            })
            .collect();
        (labels, upgrade)
    }

    fn show(&mut self) -> Vec<String> {
        self.frame(vec![]).0.into_iter().map(|(l, _)| l).collect()
    }

    fn click(&mut self, label: &str) -> Option<Upgrade> {
        let pos = self
            .frame(vec![])
            .0
            .into_iter()
            .find(|(name, _)| name == label)
            .unwrap_or_else(|| panic!("missing {label}"))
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

const CHECK: &str = "已核对草稿来源与改动，同意替换此端副本";
const SUBMIT: &str = "保存旧版并升级";

#[test]
fn same_version_elsewhere_is_not_shared_and_rollback_location_is_stable() {
    let mut view = Preview::new();
    let labels = view.show();
    let expected = view.ui.upgrade.as_ref().unwrap().rollback_path(&view.store);
    assert!(labels.contains(&msg!("受影响的 Agent · {}", "Codex")));
    assert!(!labels.iter().any(|l| l.contains("Pi")));
    let shown = expected
        .strip_prefix(&view.store.home)
        .unwrap()
        .display()
        .to_string();
    assert!(labels.iter().any(|l| l.contains(&shown)));
    view.width = 405.;
    for language in Locale::ALL {
        in_locale(language, || {
            let labels = view.show();
            assert!(labels.iter().any(|l| l.contains(&shown)));
        });
    }
    assert!(view.click(SUBMIT).is_none());
    assert!(view.click(CHECK).is_none());
    let selected = view.click(SUBMIT).unwrap();
    assert_eq!(selected.rollback_path(&view.store), expected);
    assert!(!view.ui.checked);
    assert!(view.ui.upgrade.is_none());
}

#[test]
fn a_new_shared_reference_withdraws_both_upgrade_and_adoption() {
    let mut view = Preview::new();
    view.click(CHECK);
    assert!(view.ui.checked);
    let mut location = view.ds.skills.pop().unwrap()["locations"][0].clone();
    location["link"] = json!(true);
    location["target"] = view.ds.skills[1]["locations"][0]["path"].clone();
    location["targetIdentity"] = json!("id-a");
    view.ds.skills[1]["locations"]
        .as_array_mut()
        .unwrap()
        .push(location);
    let labels = view.show();
    assert!(labels.contains(&msg!("受影响的 Agent · {}", "Codex / Pi")));
    assert!(labels.iter().any(|l| l.contains("独立副本")));
    assert!(
        !labels
            .iter()
            .any(|l| matches!(l.as_str(), SUBMIT | CHECK | "检查独立副本"))
    );
    assert!(view.ui.available() && !view.ui.checked && view.ui.upgrade.is_none());
    assert!(view.ui.take_adoption().is_none());
    view.ds.skills[1]["locations"].as_array_mut().unwrap().pop();
    assert!(view.click(SUBMIT).is_none());
    assert!(!view.ui.checked);
}

#[test]
fn a_changed_target_draft_receipt_or_incomplete_diff_revokes_consent() {
    let mut view = Preview::new();
    for index in [0, 1] {
        view.click(CHECK);
        assert!(view.ui.checked);
        view.ds.skills[index]["locations"][0]["targetIdentity"] = json!("replacement");
        assert!(view.click(SUBMIT).is_none());
        assert!(!view.ui.checked);
    }
    view.click(CHECK);
    view.ds.changes[0]["op"] = json!("new receipt");
    assert!(view.click(SUBMIT).is_none());
    assert!(!view.ui.checked);
    view.click(CHECK);
    view.ready = false;
    assert!(view.click(SUBMIT).is_none());
    assert!(!view.ui.checked);
    view.ready = true;
    view.ds.skills[1]["locations"][0]["targetIdentity"] = V::Null;
    let labels = view.show();
    assert!(labels.iter().any(|l| l.contains("重新扫描")));
    assert!(!labels.iter().any(|l| l == SUBMIT));
}
