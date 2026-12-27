use super::*;
use crate::backup_ui::move_plan::tests::{View, bounds};
use crate::i18n::{Locale, in_locale};
use sha2::{Digest, Sha256};
use std::{
    fs,
    time::{Duration, Instant},
};

fn setup() -> (View, Store, Value) {
    let mut view = View::new();
    let root = view.root.path().canonicalize().unwrap();
    let home = root.join("home");
    fs::create_dir_all(home.join(".codex")).unwrap();
    let store = Store::new(home, root.join("workspace")).unwrap();
    let digest = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes));
    let files = json!({"SKILL.md":["100644",digest(b"# Audit")]});
    let row = json!({
        "key":"audit","slug":"audit","batch":"a".repeat(32),
        "files":files,"digest":digest(&serde_json::to_vec(&files).unwrap()),"missingScripts":0
    });
    view.backup.bind_store(&store);
    view.backup.target_inspection.agent = "Codex".into();
    (view, store, row)
}

fn inspect(view: &mut View) -> egui::FullOutput {
    view.click(tr("核对目标位置"));
    let start = Instant::now();
    while view.backup.target_inspection.reading.is_some() {
        assert!(start.elapsed() < Duration::from_secs(5));
        view.frame(vec![]);
        std::thread::yield_now();
    }
    assert!(
        view.backup
            .target_inspection
            .result
            .as_ref()
            .unwrap()
            .is_ok()
    );
    view.show()
}

#[test]
fn the_occupied_target_and_missing_script_are_both_visible_before_retrieval() {
    for locale in Locale::ALL {
        in_locale(locale, || {
            let (mut view, store, mut row) = setup();
            let target = store.home.join(".codex/skills/audit");
            fs::create_dir_all(&target).unwrap();
            fs::write(target.join("SKILL.md"), "original").unwrap();
            row["missingScripts"] = json!(1);
            view.backup.review = portable::Review::new(json!({"oid":"0123456789","rows":[row]}));
            let out = inspect(&mut view);
            let occupied = bounds(&out, tr("同名位置已占用，保留原有文件"));
            let missing = bounds(&out, &msg!("缺少 {} 个引用脚本", 1));
            assert!(!occupied.intersects(missing));
            assert!(view.backup.take_migration_action().is_none());
            assert_eq!(
                fs::read_to_string(target.join("SKILL.md")).unwrap(),
                "original"
            );
            assert!(!store.data.join("drafts").exists());
        });
    }
}

#[test]
fn a_verified_draft_only_opens_the_requested_deployment_preview_once() {
    let (mut view, store, mut row) = setup();
    let draft = store.data.join("drafts").join("a".repeat(32)).join("audit");
    fs::create_dir_all(&draft).unwrap();
    fs::write(draft.join("SKILL.md"), "# Audit").unwrap();
    let stored = store
        .inventory()
        .unwrap()
        .into_iter()
        .find(|s| s["slug"] == "audit")
        .unwrap();
    row["id"] = stored["id"].clone();
    row["targetIdentity"] = stored["locations"][0]["targetIdentity"].clone();
    row["path"] = stored["locations"][0]["path"].clone();
    view.backup.retrieved = Retrieved::new("demo".into(), json!({"items":[row]}));
    let out = inspect(&mut view);
    bounds(&out, tr("核对草稿，部署需另行确认"));
    assert!(view.backup.take_migration_action().is_none());
    // A different receipt with the same visible name cannot reuse this check.
    let original = view.backup.retrieved.as_ref().unwrap().rows[0].clone();
    for key in RECEIPT_FIELDS {
        view.backup.retrieved.as_mut().unwrap().rows[0][key] = json!("changed");
        view.show();
        assert!(view.backup.target_inspection.result.is_none(), "{key}");
        assert!(view.backup.take_migration_action().is_none());
        view.backup.retrieved.as_mut().unwrap().rows[0] = original.clone();
        inspect(&mut view);
    }
    view.click(tr("预览部署到此位置"));
    assert_eq!(
        view.backup.take_migration_action(),
        Some(MigrationAction::Deploy {
            draft_ids: vec![field(&stored, "id").to_owned()],
            agent: "Codex".into()
        })
    );
    assert!(view.backup.take_migration_action().is_none());
    assert!(view.backup.target_inspection.result.is_none());
    fs::write(draft.join("SKILL.md"), "edited").unwrap();
    let changed = inspect(&mut view);
    bounds(&changed, tr("草稿已变化，请重新取回并核对。"));
    assert!(!store.home.join(".codex/skills").exists());
}

#[test]
fn an_unknown_or_risky_check_cannot_open_the_installer() {
    let clear = json!({"state":"free","occupied":false,"scriptRisk":false,"missingScripts":0,"draft":"verified"});
    assert!(can_preview(&clear, "id"));
    assert!(!can_preview(&clear, ""));
    for (key, value) in [
        ("state", json!("blocked")),
        ("occupied", Value::Null),
        ("draft", json!("pending")),
        ("scriptRisk", json!(true)),
        ("missingScripts", json!(1)),
    ] {
        let mut bad = clear.clone();
        bad[key] = value;
        assert!(!can_preview(&bad, "id"));
    }
}

#[test]
fn dropping_the_temporary_scope_also_drops_an_open_restore_confirmation() {
    let (mut view, store, row) = setup();
    view.backup.plan_preview(vec!["one".into()]);
    view.backup.confirm = true;
    view.backup.preview = json!({"token":"previous-sync","rows":[{"id":"one","ready":true}]});
    view.backup.review = portable::Review::new(json!({
        "token":"previous-restore","oid":"0123456789","rows":[row]
    }));
    let out = inspect(&mut view);
    bounds(&out, tr("确认取回到独立草稿"));
    view.click(tr("退出本次选择"));
    assert!(view.backup.planned.is_none() && !view.backup.confirm);
    assert!(view.backup.preview.is_null() && !view.backup.review.active());
    assert!(view.backup.target_inspection.result.is_none());
    assert!(view.backup.take_migration_action().is_none());
    assert!(!store.data.join("drafts").exists());
    assert!(!store.home.join(".codex/skills").exists());
}
