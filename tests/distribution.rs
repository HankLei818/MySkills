use anyhow::Result;
use myskills::{
    catalog::{fingerprint, text},
    manage,
    store::{Progress, Store},
};
use rusqlite::Connection;
use serde_json::{Value as V, json};
use std::{fs, path::PathBuf, sync::atomic::Ordering};

fn fixture() -> Result<(tempfile::TempDir, Store, V, PathBuf)> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    let source = home.join(".agents/skills/统计");
    fs::create_dir_all(source.join("scripts"))?;
    fs::create_dir_all(source.join("assets"))?;
    fs::write(source.join("SKILL.md"), "说明\n计数\n运行\n")?;
    fs::write(source.join("scripts/run.sh"), "#!/bin/sh\necho 1\n")?;
    fs::write(source.join("assets/logo.bin"), [0, 1, 2])?;
    for agent in [".codex", ".claude", ".pi/agent"] {
        fs::create_dir_all(home.join(agent))?;
    }
    let store = Store::new(home, tmp.path().join("data"))?;
    let skill = store.inventory()?.remove(0);
    Ok((tmp, store, skill, source))
}

fn row<'a>(receipt: &'a V, agent: &str) -> &'a V {
    receipt["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["agent"] == agent)
        .unwrap()
}

#[test]
fn selected_endpoints_retry_only_failures_and_keep_undo_independent() -> Result<()> {
    let (_tmp, store, skill, _) = fixture()?;
    let pi = manage::plan(&store, &skill, "Pi")?;
    fs::create_dir_all(&pi)?;
    fs::write(pi.join("keep"), "保留已有文件")?;
    let claude = manage::plan(&store, &skill, "Claude Code")?;
    let codex = manage::plan(&store, &skill, "Codex")?;
    let preview = manage::preview_distribution(
        &store,
        std::slice::from_ref(&skill),
        &["Codex".into(), "Claude Code".into(), "Pi".into()],
    )?;
    assert_eq!(preview.ready(), 2);
    assert!(manage::distribution_history(&store)?.is_empty());
    assert!(!codex.exists());
    // An unrelated directory appears after preview. Never silently overwrite it.
    fs::create_dir_all(&claude)?;
    fs::write(claude.join("keep"), "外部写入")?;
    let receipt = manage::distribute(&store, &preview, &Progress::default())?;
    assert_eq!(row(&receipt, "Codex")["status"], "installed");
    assert_eq!(row(&receipt, "Claude Code")["status"], "failed");
    assert_eq!(row(&receipt, "Pi")["status"], "skipped");
    assert_eq!(fingerprint(&codex), skill["version"]);
    assert_eq!(fs::read_to_string(claude.join("keep"))?, "外部写入");
    assert!(manage::distribute(&store, &preview, &Progress::default()).is_err());
    let store = Store::new(store.home, store.data)?;
    assert_eq!(
        manage::distribution_history(&store)?,
        std::slice::from_ref(&receipt)
    );
    let id = text(&receipt["id"]);
    let blocked = manage::retry_distribution(&store, id)?;
    assert_eq!(blocked.rows().len(), 1);
    assert_eq!(blocked.ready(), 0);
    fs::rename(&claude, claude.with_file_name("原始文件"))?;
    let retry = manage::retry_distribution(&store, id)?;
    assert_eq!(retry.ready(), 1);
    assert_eq!(retry.rows()[0]["agent"], "Claude Code");
    let done = manage::distribute(&store, &retry, &Progress::default())?;
    assert_eq!(row(&done, "Claude Code")["status"], "installed");
    assert_eq!(row(&done, "Codex")["op"], row(&receipt, "Codex")["op"]);
    assert!(manage::distribute(&store, &retry, &Progress::default()).is_err());
    assert_eq!(store.load()?.changes.len(), 2);
    let op = store
        .load()?
        .changes
        .into_iter()
        .find(|op| op["agent"] == "Codex")
        .unwrap();
    manage::undo(&store, &op)?;
    assert!(!codex.exists());
    assert_eq!(fingerprint(&claude), skill["version"]);
    assert_eq!(fs::read_to_string(pi.join("keep"))?, "保留已有文件");
    let last = manage::distribution_history(&store)?.remove(0);
    assert_eq!(row(&last, "Codex")["status"], "undone");
    assert!(manage::retry_distribution(&store, id).is_err());
    Ok(())
}

#[test]
fn interrupted_publication_only_resumes_its_exact_receipt_after_restart() -> Result<()> {
    let (_tmp, store, skill, _) = fixture()?;
    let preview = manage::preview_distribution(&store, &[skill], &["Codex".into(), "Pi".into()])?;
    let db = Connection::open(store.data.join("index.sqlite3"))?;
    db.execute_batch("CREATE TRIGGER deny BEFORE INSERT ON ops WHEN json_extract(NEW.data, '$.agent')='Codex' BEGIN SELECT RAISE(ABORT,'模拟回执中断'); END;")?;
    let receipt = manage::distribute(&store, &preview, &Progress::default())?;
    db.execute_batch("DROP TRIGGER deny")?;
    let store = Store::new(store.home, store.data)?;
    let batch = manage::distribution_history(&store)?.remove(0);
    assert_eq!(batch, receipt);
    assert_eq!(row(&batch, "Codex")["status"], "interrupted");
    assert_eq!(row(&batch, "Pi")["status"], "installed");
    assert!(manage::retry_distribution(&store, text(&batch["id"])).is_err());
    let item = manage::interrupted(&store)?.remove(0);
    assert_eq!(item["op"], row(&batch, "Codex")["op"]);
    manage::recover_interrupted(&store, &item)?;
    assert_eq!(
        row(&manage::distribution_history(&store)?[0], "Codex")["status"],
        "installed"
    );
    assert_eq!(store.load()?.changes.len(), 2);
    Ok(())
}

#[test]
fn cancelled_batch_and_changed_sources_cannot_deploy_a_new_version() -> Result<()> {
    let (_tmp, store, skill, source) = fixture()?;
    let p = Progress::default();
    p.stop.store(true, Ordering::Release);
    let preview = manage::preview_distribution(
        &store,
        std::slice::from_ref(&skill),
        &["Codex".into(), "Pi".into()],
    )?;
    let receipt = manage::distribute(&store, &preview, &p)?;
    assert_eq!(row(&receipt, "Codex")["status"], "failed");
    let retry = manage::retry_distribution(&store, text(&receipt["id"]))?;
    assert_eq!(retry.ready(), 2);
    fs::write(source.join("scripts/run.sh"), "changed")?;
    let result = manage::distribute(&store, &retry, &Progress::default())?;
    assert_eq!(row(&result, "Pi")["status"], "failed");
    assert!(!store.home.join(".pi/agent/skills/统计").exists());
    assert_eq!(manage::pending_installs(&store)?, 0);
    store.inventory()?;
    let retry = manage::retry_distribution(&store, text(&receipt["id"]))?;
    assert_eq!(retry.ready(), 0);
    assert!(store.load()?.changes.is_empty());
    Ok(())
}

#[test]
fn occupied_duplicate_and_disabled_endpoints_are_never_implicit_winners() -> Result<()> {
    let (_tmp, store, skill, _) = fixture()?;
    let id = manage::draft(&store, "统计", "第二版本", Some(&skill))?;
    let skills = store.inventory()?;
    let preview = manage::preview_distribution(&store, &skills, &["Codex".into()])?;
    assert_eq!(preview.rows().len(), 2);
    assert_eq!(preview.ready(), 0);
    assert!(
        preview
            .rows()
            .iter()
            .all(|r| text(&r["reason"]).contains("同名"))
    );
    let candidate = skills.into_iter().find(|s| s["id"] == id).unwrap();
    let preview = manage::preview_distribution(&store, &[candidate], &["Pi".into()])?;
    let mut config = store.config()?;
    config["noDirs"] = json!(["Pi"]);
    store.configure(&config)?;
    let receipt = manage::distribute(&store, &preview, &Progress::default())?;
    assert_eq!(row(&receipt, "Pi")["status"], "failed");
    assert!(!store.home.join(".pi/agent/skills").exists());
    Ok(())
}

#[test]
fn compare_whole_package_redacts_text_distinguishes_binary_and_permissions() -> Result<()> {
    let (_tmp, store, original, source) = fixture()?;
    fs::write(source.join("删除.txt"), "旧文件")?;
    let original = store
        .inventory()?
        .into_iter()
        .find(|s| s["id"] == original["id"])
        .unwrap();
    let id = manage::draft(
        &store,
        "统计",
        "说明\n新增一行\n计数\n运行\n",
        Some(&original),
    )?;
    let candidate = store
        .inventory()?
        .into_iter()
        .find(|s| s["id"] == id)
        .unwrap();
    let target = PathBuf::from(text(&candidate["locations"][0]["path"]));
    fs::remove_file(target.join("删除.txt"))?;
    fs::write(target.join("新建.txt"), "token=不能显示的私密内容\n下一行")?;
    fs::write(target.join("assets/logo.bin"), [0, 4, 5])?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            target.join("scripts/run.sh"),
            fs::Permissions::from_mode(0o755),
        )?;
    }
    let candidate = store
        .inventory()?
        .into_iter()
        .find(|s| s["id"] == id)
        .unwrap();
    let diff = manage::compare_packages(&store, &original, &candidate)?;
    let file = |name: &str| diff.files.iter().find(|f| f.path == name).unwrap();
    assert!(file("删除.txt").after.is_none());
    assert!(file("新建.txt").before.is_none());
    assert!(!format!("{diff:?}").contains("不能显示的私密内容"));
    assert!(
        file("新建.txt")
            .lines
            .iter()
            .any(|l| l.text.contains("已遮蔽"))
    );
    assert_eq!(file("SKILL.md").lines.len(), 1);
    assert_eq!(file("SKILL.md").lines[0].text, "新增一行");
    assert!(file("assets/logo.bin").binary);
    assert!(file("assets/logo.bin").lines.is_empty());
    #[cfg(unix)]
    {
        assert!(file("scripts/run.sh").permission_changed());
        assert!(!file("scripts/run.sh").content_changed());
    }
    fs::write(target.join("SKILL.md"), "预览后被修改")?;
    assert!(manage::compare_packages(&store, &original, &candidate).is_err());
    Ok(())
}

#[test]
fn first_interrupted_receipt_does_not_block_another_package_on_the_same_end() -> Result<()> {
    let (_tmp, store, first, _) = fixture()?;
    let second_id = manage::draft(&store, "检验", "另外一个技能", None)?;
    let second = store
        .inventory()?
        .into_iter()
        .find(|s| s["id"] == second_id)
        .unwrap();
    let preview = manage::preview_distribution(&store, &[first, second], &["Pi".to_owned()])?;
    assert_eq!(preview.ready(), 2);
    let db = Connection::open(store.data.join("index.sqlite3"))?;
    db.execute_batch("CREATE TRIGGER deny BEFORE INSERT ON ops WHEN json_extract(NEW.data,'$.slug')='统计' BEGIN SELECT RAISE(ABORT,'模拟回执中断'); END;")?;
    let receipt = manage::distribute(&store, &preview, &Progress::default())?;
    db.execute_batch("DROP TRIGGER deny")?;
    assert_eq!(receipt["rows"][0]["status"], "interrupted");
    assert_eq!(receipt["rows"][1]["status"], "installed");
    let live = store.home.join(".pi/agent/skills/统计");
    fs::rename(&live, live.with_file_name("手工保留的副本"))?;
    let item = manage::interrupted(&store)?.remove(0);
    assert_eq!(item["recoverable"], false);
    manage::dismiss_install(&store, &item)?;
    let batch = manage::distribution_history(&store)?.remove(0);
    assert_eq!(batch["rows"][0]["status"], "failed");
    assert!(!text(&batch["rows"][0]["reason"]).contains("上方"));
    let retry = manage::retry_distribution(&store, text(&receipt["id"]))?;
    assert_eq!(retry.ready(), 1);
    assert_eq!(retry.rows().len(), 1);
    assert_eq!(retry.rows()[0]["slug"], "统计");
    let done = manage::distribute(&store, &retry, &Progress::default())?;
    assert_eq!(done["counts"]["installed"], 2);
    Ok(())
}

#[test]
fn compare_large_text_is_bounded_and_excludes_private_key_material() -> Result<()> {
    let (_tmp, store, original, _) = fixture()?;
    let id = manage::draft(&store, "统计", "新文案", Some(&original))?;
    let candidate = store
        .inventory()?
        .into_iter()
        .find(|s| s["id"] == id)
        .unwrap();
    let target = PathBuf::from(text(&candidate["locations"][0]["path"]));
    fs::write(target.join("huge.log"), "大".repeat(400_000))?;
    fs::write(target.join("long-line.txt"), "文".repeat(8_000))?;
    fs::write(
        target.join("private.txt"),
        "-----BEGIN PRIVATE KEY-----\nDO_NOT_SHOW\n-----END PRIVATE KEY-----",
    )?;
    let candidate = store
        .inventory()?
        .into_iter()
        .find(|s| s["id"] == id)
        .unwrap();
    let diff = manage::compare_packages(&store, &original, &candidate)?;
    let file = |name: &str| diff.files.iter().find(|f| f.path == name).unwrap();
    assert!(!file("huge.log").binary);
    assert!(file("huge.log").lines.is_empty() && !file("huge.log").notice.is_empty());
    assert_eq!(file("long-line.txt").lines[0].text.chars().count(), 1001);
    assert!(!format!("{diff:?}").contains("DO_NOT_SHOW"));
    Ok(())
}

#[test]
fn a_new_destination_root_or_source_identity_invalidates_the_old_confirmation() -> Result<()> {
    let (_tmp, store, skill, source) = fixture()?;
    let codex = store.home.join(".codex/skills");
    fs::create_dir_all(&codex)?;
    let plan = manage::preview_distribution(&store, &[skill], &["Codex".to_owned()])?;
    fs::rename(&codex, codex.with_file_name("old-skills"))?;
    fs::create_dir_all(&codex)?;
    let result = manage::distribute(&store, &plan, &Progress::default())?;
    assert_eq!(row(&result, "Codex")["status"], "failed");
    assert!(!codex.join("统计").exists());
    fs::rename(&source, source.with_file_name("原始文件"))?;
    myskills::catalog::copy_verified(
        &source.with_file_name("原始文件"),
        &source,
        text(&row(&result, "Codex")["version"]),
    )?;
    let retry = manage::retry_distribution(&store, text(&result["id"]))?;
    assert_eq!(retry.ready(), 0);
    assert!(text(&retry.rows()[0]["reason"]).contains("替换"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn project_link_cannot_be_read_through_a_personal_agent_when_project_access_is_off() -> Result<()> {
    let (_tmp, store, _, _) = fixture()?;
    let pkg = store.home.join("Projects/demo/skills/project-only");
    fs::create_dir_all(&pkg)?;
    fs::write(pkg.join("SKILL.md"), "仅项目可读")?;
    let root = store.home.join(".codex/skills");
    fs::create_dir_all(&root)?;
    std::os::unix::fs::symlink(&pkg, root.join("project-only"))?;
    let candidate = store
        .inventory()?
        .into_iter()
        .find(|s| s["slug"] == "project-only")
        .unwrap();
    assert_eq!(candidate["locations"][0]["agent"], "Codex");
    assert_eq!(candidate["locations"][0]["link"], true);
    // Preserve an older catalog to exercise a permission change between scan and preview.
    let db = Connection::open(store.data.join("index.sqlite3"))?;
    let mut config = store.config()?;
    config["project"] = json!(false);
    db.execute(
        "INSERT OR REPLACE INTO meta(key,data) VALUES ('config',?)",
        [config.to_string()],
    )?;
    let plan =
        manage::preview_distribution(&store, std::slice::from_ref(&candidate), &["Pi".into()])?;
    assert_eq!(plan.ready(), 0);
    assert!(text(&plan.rows()[0]["reason"]).contains("停用"));
    assert!(manage::compare_packages(&store, &candidate, &candidate).is_err());
    assert!(manage::sandbox(&store, &candidate).is_err());
    Ok(())
}
