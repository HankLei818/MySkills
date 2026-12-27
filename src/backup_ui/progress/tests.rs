use super::*;
use crate::{
    backup_ui::move_plan::tests::{View, bounds},
    i18n::{Locale, in_locale},
};

fn receipt_fixture(locked: bool) -> Value {
    json!({
        "restricted":locked,"reviews":7,"notes":2,"taskReviews":5,"experiments":3,"plans":5,
        "workspace":{"digest":"0".repeat(64),"reviews":4,"experiments":1,"verified":true},
        "receipts":[
            {"stage":"historical","slug":"old-machine","op":"before-copy","undoOp":"stale-operation","agent":"Codex"},
            {"stage":"retrieved","slug":"pending","op":"retrieved-1","draftId":"draft","agent":"","item":{
                "id":"draft","slug":"pending","key":"pending","path":"NOT DISPLAYED"
            }},
            {"stage":"deployed","slug":"installed-demo-row","op":"deployed-1","agent":"Pi","undoOp":"active-1"},
            {"stage":"reverted","slug":"rolled-back","op":"deployed-1","agent":"Codex","undoOp":"already-undone"},
            {"stage":"changed","slug":"modified","op":"stale-1","agent":"Claude Code","undoOp":"not-current"}
        ]
    })
}

fn prepare(locked: bool) -> View {
    let mut v = View::new();
    let path = v.root.path().canonicalize().unwrap();
    v.backup.bind_store(&Store {
        home: path.join("never-open"),
        data: path.join("no-index"),
    });
    v.backup.set_restricted(locked);
    let (tx, rx) = mpsc::channel();
    tx.send(Ok(receipt_fixture(locked))).unwrap();
    v.backup.progress = Some(Board {
        reading: Some(rx),
        ..Default::default()
    });
    v
}

fn visible(out: &egui::FullOutput, label: &str) -> bool {
    out.shapes
        .iter()
        .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text().contains(label)))
}

#[test]
fn resume_starts_with_unfinished_records_and_undo_is_bound_to_one_target() {
    for locale in Locale::ALL {
        in_locale(locale, || {
            let mut view = prepare(false);
            let first = view.show();
            bounds(&first, tr("继续核对目标"));
            bounds(
                &first,
                tr("恢复时与快照数量一致。后续新增的记录单独计入本机。"),
            );
            assert!(!visible(&first, "installed-demo-row") && !visible(&first, tr("预览回退")));
            assert!(view.backup.take_migration_action().is_none());
            view.click(tr("继续核对目标"));
            let pending = view.show();
            bounds(&pending, tr("核对目标位置"));
            assert!(!visible(&pending, tr("预览部署到此位置")));
            assert!(view.backup.take_migration_action().is_none());
            view.click(tr("仅看未完成"));
            let all = view.show();
            bounds(&all, tr("预览回退"));
            assert!(!visible(&all, "NOT DISPLAYED"));
            view.click(tr("预览回退"));
            assert_eq!(
                view.backup.take_migration_action(),
                Some(MigrationAction::Undo {
                    receipt: "deployed-1".into(),
                    op: "active-1".into(),
                })
            );
            assert!(view.backup.take_migration_action().is_none());
            assert!(!visible(&view.show(), tr("预览回退")));
            assert_eq!(std::fs::read_dir(view.root.path()).unwrap().count(), 0);
        });
    }
}

#[test]
fn restricted_copy_never_uses_a_git_connection_target_or_old_undo_receipt() {
    let mut view = prepare(true);
    assert!(view.backup.repos.is_empty());
    assert!(!view.backup.loaded);
    let output = view.show();
    for label in [
        "预览回退",
        "继续核对目标",
        "确认上传",
        "返回备份同步",
        "备份计划",
        "核对目标位置",
    ] {
        assert!(!visible(&output, tr(label)));
    }
    assert!(view.backup.take_migration_action().is_none());
    view.click(tr("前往读取范围"));
    assert_eq!(
        view.backup.take_migration_action(),
        Some(MigrationAction::Sources)
    );
    assert!(view.backup.take_migration_action().is_none());
    assert!(view.backup.inbox.is_none());
    assert_eq!(std::fs::read_dir(view.root.path()).unwrap().count(), 0);
}

#[test]
fn a_later_restriction_or_workspace_switch_drops_pending_checkpoint_actions() {
    let mut view = prepare(false);
    view.click(tr("仅看未完成"));
    view.click(tr("预览回退"));
    view.backup.set_restricted(true);
    assert!(view.backup.take_migration_action().is_none());
    let output = view.show();
    bounds(&output, tr("前往读取范围"));
    assert!(!visible(&output, tr("预览回退")));
    let root = view.root.path().canonicalize().unwrap();
    view.backup.bind_store(&Store {
        home: root.join("other"),
        data: root.join("second"),
    });
    assert!(view.backup.progress.is_none());
    assert!(view.backup.restricted);
    assert!(view.backup.inbox.is_none());
}
