use super::*;
use crate::i18n::{Locale, in_locale};
use egui::{
    CentralPanel, Context, Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect,
};
use std::{
    fs,
    time::{Duration, Instant},
};

pub(in crate::backup_ui) struct View {
    pub(in crate::backup_ui) backup: BackupUi,
    pub(in crate::backup_ui) root: tempfile::TempDir,
    ctx: Context,
    pub(in crate::backup_ui) width: f32,
}

impl View {
    pub(in crate::backup_ui) fn new() -> Self {
        let mut backup = BackupUi {
            loaded: true,
            repo: "demo".into(),
            repos: vec![json!({"id":"demo","name":"local","scope":[
                {"id":"one","key":"audit","agent":"Codex"},
                {"id":"two","key":"draft","agent":"Pi"}
            ]})],
            ..Default::default()
        };
        backup.reset();
        Self {
            backup,
            root: tempfile::tempdir().unwrap(),
            ctx: Context::default(),
            width: 480.,
        }
    }

    pub(in crate::backup_ui) fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let out = self.ctx.run(
            RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.width, 1300.))),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    self.backup
                        .show(ui, &self.root.path().canonicalize().unwrap(), &[], None);
                });
            },
        );
        assert!(self.backup.inbox.is_none(), "unexpected Git request");
        out
    }

    pub(in crate::backup_ui) fn show(&mut self) -> FullOutput {
        self.frame(vec![]);
        self.frame(vec![])
    }

    pub(in crate::backup_ui) fn click(&mut self, label: &str) -> FullOutput {
        let pos = bounds(&self.show(), label).center();
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)])
    }

    fn inspect(&mut self) -> FullOutput {
        self.click(tr("核对换机清单"));
        let start = Instant::now();
        while self.backup.planner.as_ref().unwrap().reading.is_some() {
            assert!(start.elapsed() < Duration::from_secs(5));
            self.frame(vec![]);
            std::thread::yield_now();
        }
        assert!(self.report().is_object());
        self.show()
    }

    fn report(&self) -> &Value {
        self.backup
            .planner
            .as_ref()
            .unwrap()
            .result
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap()
    }
}

pub(in crate::backup_ui) fn bounds(output: &FullOutput, name: &str) -> Rect {
    for shape in &output.shapes {
        if let Shape::Text(t) = &shape.shape
            && t.galley.text() == name
        {
            let rect = t.visual_bounding_rect();
            assert!(
                !t.galley.elided && shape.clip_rect.expand(2.).contains_rect(rect),
                "{name}: {rect:?} {:?}",
                shape.clip_rect
            );
            return rect;
        }
    }
    panic!("missing {name}");
}

#[test]
fn git_is_independent_of_private_records_and_snapshot_is_a_navigation_only() {
    for locale in Locale::ALL {
        in_locale(locale, || {
            let mut v = View::new();
            fs::write(v.root.path().join("index.sqlite3"), b"not read").unwrap();
            fs::write(v.root.path().join("lab.sqlite3"), b"not read").unwrap();
            v.click(tr("换机清单"));
            let git = v.inspect();
            assert_eq!(v.report()["git"]["unknown"], 2);
            assert_eq!(v.report()["snapshot"]["required"], false);
            bounds(&git, tr("本次无需工作区快照。"));
            v.click(tr("任务复核"));
            assert!(v.backup.planner.as_ref().unwrap().result.is_none());
            v.click(tr("实验和用例"));
            let both = v.inspect();
            assert_eq!(v.report()["git"]["count"], 2);
            assert_eq!(v.report()["snapshot"]["required"], true);
            let a = bounds(&both, tr("预览 Git 变更"));
            let b = bounds(&both, tr("前往工作区快照"));
            assert!(a.bottom() < b.top());
            v.width = 920.;
            let wide = v.show();
            assert!(
                bounds(&wide, tr("预览 Git 变更")).right()
                    < bounds(&wide, tr("前往工作区快照")).left()
            );
            v.click(tr("前往工作区快照"));
            assert_eq!(
                v.backup.take_migration_action(),
                Some(MigrationAction::Snapshot)
            );
            assert_eq!(v.backup.take_migration_action(), None);
            assert_eq!(fs::read_dir(v.root.path()).unwrap().count(), 2);
        });
    }
}

#[test]
fn unsupported_objects_cannot_trigger_sync_and_missing_records_do_not_look_ready() {
    let mut v = View::new();
    v.backup.repos[0]["head"] = json!("a".repeat(64));
    v.click(tr("换机清单"));
    v.inspect();
    assert_eq!(v.report()["git"]["oidSupported"], false);
    v.click(tr("预览 Git 变更"));
    assert!(v.backup.planner.is_some());
    v.click(tr("技能包"));
    v.click(tr("实验和用例"));
    v.inspect();
    assert_eq!(v.report()["git"]["count"], 0);
    assert_eq!(v.report()["snapshot"]["missing"], json!(["index", "lab"]));
    assert!(v.backup.take_migration_action().is_none());
    v.click(tr("返回备份同步"));
    assert_eq!(v.backup.scope.len(), 2);
    assert_eq!(fs::read_dir(v.root.path()).unwrap().count(), 0);
}

#[test]
fn a_workstation_without_a_repository_can_check_private_records_on_their_own() {
    let mut v = View::new();
    v.backup.repos.clear();
    v.backup.repo.clear();
    v.backup.reset();
    std::fs::write(v.root.path().join("index.sqlite3"), b"metadata only").unwrap();
    v.click(tr("换机清单"));
    v.click(tr("任务复核"));
    let out = v.inspect();
    assert_eq!(v.report()["git"]["count"], 0);
    assert_eq!(v.report()["snapshot"]["includes"], json!(["index"]));
    bounds(&out, tr("前往工作区快照"));
    assert!(v.backup.take_migration_action().is_none());
    assert!(!v.root.path().join("git").exists());
}

#[test]
fn refreshing_a_checklist_preview_never_adds_the_rest_of_the_connection() {
    for locale in Locale::ALL {
        in_locale(locale, || {
            let mut v = View::new();
            v.click(tr("换机清单"));
            let planner = v.backup.planner.as_mut().unwrap();
            planner.selected.remove("two");
            v.inspect();
            assert_eq!(v.report()["git"]["count"], 1);
            let ids = v.backup.planner.as_ref().unwrap().ids();
            let first = v.backup.plan_preview(ids);
            assert_eq!(first, json!({"repo":"demo","ids":["one"]}));
            let repo = v.backup.repos[0].clone();
            let full = list(&repo["scope"]).iter().collect::<Vec<_>>();
            let repeated = v.backup.preview_request(&full);
            assert_eq!(repeated, first);
            let result = v.show();
            bounds(&result, &msg!("本次换机选中 {} 项 · 连接范围 {} 项", 1, 2));
            v.click(tr("换机清单"));
            assert_eq!(v.backup.planner.as_ref().unwrap().ids(), vec!["one"]);
            v.click(tr("返回备份同步"));
            v.backup.preview = json!({"rows":[],"token":"old"});
            v.backup.confirm = true;
            v.click(tr("退出本次选择"));
            assert!(v.backup.preview.is_null() && !v.backup.confirm);
            assert_eq!(
                v.backup.preview_request(&full)["ids"],
                json!(["one", "two"])
            );
            assert_eq!(v.backup.scope.len(), 2);
            assert_eq!(fs::read_dir(v.root.path()).unwrap().count(), 0);
        });
    }
}

#[test]
fn a_late_preview_for_the_previous_skill_is_discarded() {
    for action in ["preview", "restorePreview"] {
        let mut v = View::new();
        v.backup.focused = Some("one".into());
        v.backup.plan_preview(vec!["one".into()]);
        let (tx, rx) = std::sync::mpsc::channel();
        v.backup.inbox = Some(rx);
        v.backup.pending = action;
        let _ = v.ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                v.backup.show(ui, v.root.path(), &[], Some("two"));
            });
        });
        assert!(v.backup.planned.is_none());
        tx.send(Ok(json!({"rows":[{"id":"one"}],"token":"stale"})))
            .unwrap();
        assert!(!v.backup.poll(Some("two")));
        assert!(v.backup.preview.is_null() && !v.backup.confirm);
        assert!(!v.backup.review.active());
        assert_eq!(fs::read_dir(v.root.path()).unwrap().count(), 0);
    }
}
