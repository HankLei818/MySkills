use anyhow::Result;
use myskills::{
    catalog::{fingerprint, text},
    manage::{self, Upgrade, adopt, discard_sandbox, preview_adoption, sandbox, sandboxes},
    store::Store,
};
use rusqlite::Connection;
use serde_json::{Value as V, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn fixture() -> Result<(tempfile::TempDir, Store, V, PathBuf)> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    let root = home.join(".codex/skills/report");
    fs::create_dir_all(root.join("scripts"))?;
    fs::create_dir_all(home.join(".agents/skills"))?;
    fs::write(root.join("SKILL.md"), "---\nname: report\n---\nBefore")?;
    fs::write(root.join("scripts/run"), "#!/bin/sh\nexit 1\n")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(root.join("scripts/run"), fs::Permissions::from_mode(0o750))?;
    }
    let db = Store::new(home, tmp.path().join("state"))?;
    db.inventory()?;
    let skill = db.load()?.skills.remove(0);
    Ok((tmp, db, skill, root.canonicalize()?))
}

#[test]
fn adoption_is_an_explicit_backup_not_an_install_or_uninstall() -> Result<()> {
    let (_tmp, db, current, root) = fixture()?;
    let preview = preview_adoption(&db, &current, "Codex")?;
    assert!(db.load()?.changes.is_empty());
    let op = adopt(&db, &preview)?;
    assert_eq!(op["action"], "接管快照");
    assert_eq!(op["assetId"], current["assetId"]);
    assert_eq!(op["instanceId"], current["instanceId"]);
    assert_eq!(fingerprint(&root), current["version"]);
    let copy = Path::new(text(&op["backup"]));
    assert!(copy.starts_with(&db.data));
    assert_eq!(fingerprint(copy), current["version"]);
    assert_eq!(
        fs::metadata(copy.join("scripts/run"))?.permissions(),
        fs::metadata(root.join("scripts/run"))?.permissions()
    );
    assert!(manage::undo(&db, &op).is_err());
    assert!(myskills::recovery::undo_install(&db, &op).is_err());
    assert!(adopt(&db, &preview).is_err());
    assert!(preview_adoption(&db, &current, "Codex").is_err());
    let draft_id = manage::draft(&db, "report", "After", Some(&current))?;
    db.inventory()?;
    let ds = db.load()?;
    let draft = ds.skills.iter().find(|r| r["id"] == draft_id).unwrap();
    let plan = Upgrade::preview(&ds.skills, &ds.changes, draft, "Codex").unwrap();
    let changed = manage::upgrade(&db, &plan)?;
    assert_eq!(changed["previous"], op["op"]);
    assert_eq!(fingerprint(&root), draft["version"]);
    let reopened = Store::new(db.home.clone(), db.data.clone())?;
    reopened.inventory()?;
    assert!(manage::interrupted(&reopened)?.is_empty());
    manage::undo(&reopened, &changed)?;
    assert_eq!(fingerprint(&root), current["version"]);
    assert_eq!(fingerprint(copy), current["version"]);
    assert_eq!(reopened.load()?.changes.len(), 2);
    Ok(())
}

#[test]
fn adoption_refuses_forged_stale_linked_and_disabled_targets() -> Result<()> {
    let (_tmp, db, s, root) = fixture()?;
    assert!(preview_adoption(&db, &s, "Claude Code").is_err());
    let mut foreign = s.clone();
    foreign["locations"][0]["scope"] = json!("插件");
    assert!(preview_adoption(&db, &foreign, "Codex").is_err());
    let preview = preview_adoption(&db, &s, "Codex")?;
    let mut forged = preview.clone();
    forged["path"] = json!(db.data);
    assert!(adopt(&db, &forged).is_err());
    let mut cfg = db.config()?;
    cfg["noDirs"] = json!(["Codex"]);
    db.configure(&cfg)?;
    assert!(adopt(&db, &preview).is_err());
    cfg["noDirs"] = json!([]);
    db.configure(&cfg)?;
    fs::write(root.join("SKILL.md"), "external edit")?;
    assert!(adopt(&db, &preview).is_err());
    assert_eq!(fs::read_to_string(root.join("SKILL.md"))?, "external edit");
    assert!(db.load()?.changes.is_empty());
    Ok(())
}

#[cfg(unix)]
#[test]
fn links_aliases_extra_files_and_changed_permissions_are_not_adopted() -> Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let (tmp, db, s, root) = fixture()?;
    let preview = preview_adoption(&db, &s, "Codex")?;
    let run = root.join("scripts/run");
    fs::set_permissions(&run, fs::Permissions::from_mode(0o700))?;
    assert_eq!(fingerprint(&root), s["version"]);
    assert!(adopt(&db, &preview).is_err());
    let extra = root.join(".DS_Store");
    fs::write(&extra, "hidden")?;
    assert!(preview_adoption(&db, &s, "Codex").is_err());
    fs::remove_file(extra)?;
    let shared = tmp.path().join("hardlink");
    fs::hard_link(&run, &shared)?;
    assert!(preview_adoption(&db, &s, "Codex").is_err());
    fs::remove_file(shared)?;
    let next = preview_adoption(&db, &s, "Codex")?;
    symlink(&root, db.home.join(".agents/skills/alias"))?;
    assert!(adopt(&db, &next).is_err());
    assert!(db.load()?.changes.is_empty());
    Ok(())
}

#[test]
fn backup_failure_or_rejected_receipt_never_changes_the_live_directory() -> Result<()> {
    let (_tmp, db, s, root) = fixture()?;
    let p = preview_adoption(&db, &s, "Codex")?;
    let conn = Connection::open(db.data.join("index.sqlite3"))?;
    conn.execute_batch(
        "CREATE TRIGGER reject BEFORE INSERT ON ops BEGIN SELECT RAISE(ABORT,'full'); END;",
    )?;
    assert!(adopt(&db, &p).is_err());
    assert_eq!(fingerprint(&root), s["version"]);
    assert!(db.load()?.changes.is_empty());
    conn.execute_batch("DROP TRIGGER reject")?;
    let receipt = adopt(&db, &p)?;
    let id = manage::draft(&db, "report", "next", Some(&s))?;
    db.inventory()?;
    let ds = db.load()?;
    let draft = ds.skills.iter().find(|s| s["id"] == id).unwrap();
    let plan = Upgrade::preview(&ds.skills, &ds.changes, draft, "Codex").unwrap();
    fs::write(
        Path::new(text(&receipt["backup"])).join("SKILL.md"),
        "changed backup",
    )?;
    assert!(manage::upgrade(&db, &plan).is_err());
    assert_eq!(fingerprint(&root), s["version"]);
    Ok(())
}

#[test]
fn sandbox_is_private_restartable_and_never_deletes_changes() -> Result<()> {
    let (_tmp, db, s, live) = fixture()?;
    let p = sandbox(&db, &s)?;
    let path = Path::new(text(&p["path"]));
    assert!(path.starts_with(&db.data));
    assert_eq!(fingerprint(path), s["version"]);
    assert_eq!(db.inventory()?.len(), 1);
    let reopened = Store::new(db.home.clone(), db.data.clone())?;
    assert_eq!(sandboxes(&reopened)?, std::slice::from_ref(&p));
    let mut forged = p.clone();
    forged["path"] = json!(live);
    assert!(discard_sandbox(&reopened, &forged).is_err());
    discard_sandbox(&reopened, &p)?;
    assert!(!path.exists());
    assert!(sandboxes(&db)?.is_empty());
    assert_eq!(fingerprint(&live), s["version"]);
    assert!(discard_sandbox(&db, &p).is_err());
    for name in ["SKILL.md", ".DS_Store", "new.txt"] {
        let changed = sandbox(&db, &s)?;
        let file = Path::new(text(&changed["path"])).join(name);
        fs::write(&file, "do not delete")?;
        assert!(discard_sandbox(&db, &changed).is_err());
        assert_eq!(fs::read_to_string(file)?, "do not delete");
    }
    assert_eq!(sandboxes(&db)?.len(), 3);
    assert_eq!(fingerprint(&live), s["version"]);
    assert!(db.load()?.changes.is_empty());
    Ok(())
}

#[cfg(unix)]
#[test]
fn sandbox_never_follows_replaced_links_or_stale_index_entries() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (tmp, db, s, root) = fixture()?;
    let p = sandbox(&db, &s)?;
    let path = Path::new(text(&p["path"]));
    let other = tmp.path().join("kept");
    fs::rename(path, &other)?;
    symlink(&root, path)?;
    assert!(discard_sandbox(&db, &p).is_err());
    assert_eq!(fingerprint(&root), s["version"]);
    assert_eq!(fingerprint(&other), s["version"]);
    let mut fake = s.clone();
    fake["locations"][0]["path"] = json!(other);
    fake["locations"][0]["target"] = json!(other);
    assert!(sandbox(&db, &fake).is_err());
    let mut cfg = db.config()?;
    cfg["noDirs"] = json!(["Codex"]);
    db.configure(&cfg)?;
    assert!(sandbox(&db, &s).is_err());
    assert_eq!(sandboxes(&db)?, [p]);
    Ok(())
}

fn one_case(source: &V, draft: &V, case: &str, off: &str, on: &str) -> V {
    let plan = json!({"uid":format!("plan-{case}"),"skill":source["slug"],"version":source["version"],
        "comparison":"version","candidateId":draft["id"],"candidateVersion":draft["version"],
        "agents":["Codex"], "cases":[{"uid":case,"task":case,"rule":"verify"}],
        "repeat":1,"model":"fixed","environment":"isolated","timeout":90});
    let row = |mode: &str, version: &V, outcome: &str| {
        json!({"case":case,"agent":"Codex","repeat":1,
        "version":version,"mode":mode,"outcome":outcome,"evidence":"checked",
        "isolated":true,"loaded":true,"model":"fixed","environment":"isolated"})
    };
    myskills::lab::report(
        &plan,
        &[
            row("baseline", &source["version"], off),
            row("candidate", &draft["version"], on),
        ],
    )
}

#[test]
fn reviewed_native_trial_separates_adoption_and_upgrade_and_rejects_regression() -> Result<()> {
    use eframe::egui::*;
    use myskills::lab_ui::TrialUi;
    use std::{
        collections::HashSet,
        time::{Duration, Instant},
    };
    let (_tmp, db, source, live) = fixture()?;
    let id = manage::draft(&db, "report", "After", Some(&source))?;
    db.inventory()?;
    let mut ds = db.load()?;
    let selected = HashSet::from([id.clone()]);
    let draft = ds.skills.iter().find(|s| s["id"] == id).unwrap().clone();
    let fixed = one_case(&source, &draft, "target", "fail", "pass");
    let guard = one_case(&source, &draft, "guard", "pass", "pass");
    let bad = one_case(&source, &draft, "broken", "pass", "fail");
    let ctx = Context::default();
    let mut panel = TrialUi::default();
    let mut time = 0.;
    let mut frame = |panel: &mut TrialUi, ds: &myskills::store::Dataset, events: Vec<Event>| {
        let mut plan = None;
        time += 0.08;
        let out = ctx.run(
            RawInput {
                events,
                time: Some(time),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(540., 700.))),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    panel.context(ui);
                    plan = panel.show(ui, &db, ds, &selected, "Codex", true);
                });
            },
        );
        let labels = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((t.galley.job.text.clone(), t.pos + t.galley.size() * 0.5)),
                _ => None,
            })
            .collect::<Vec<_>>();
        (labels, plan)
    };
    for (reports, reason) in [
        (vec![fixed.clone()], "保护"),
        (vec![fixed.clone(), fixed.clone()], "重复"),
        (vec![fixed.clone(), guard.clone(), bad], "退步"),
    ] {
        panel.bind_reviewed(&reports, "Codex", &draft);
        let (labels, plan) = frame(&mut panel, &ds, vec![]);
        assert!(plan.is_none() && panel.take_adoption().is_none());
        assert!(labels.iter().any(|(s, _)| s.contains(reason)), "{labels:?}");
        assert!(labels.iter().all(|(s, _)| s != "检查独立副本"));
    }
    panel.bind_reviewed(&[fixed, guard], "Codex", &draft);
    let mut click = |panel: &mut TrialUi, ds: &myskills::store::Dataset, label: &str| {
        let start = Instant::now();
        let pos = loop {
            let (labels, _) = frame(panel, ds, vec![]);
            if let Some((_, pos)) = labels.iter().find(|(s, _)| s == label) {
                break *pos;
            }
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "missing {label}: {labels:?}"
            );
            std::thread::sleep(Duration::from_millis(8));
        };
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(panel, ds, vec![Event::PointerMoved(pos)]);
        frame(panel, ds, vec![button(true)]);
        frame(panel, ds, vec![button(false)]).1
    };
    click(&mut panel, &ds, "检查独立副本");
    click(&mut panel, &ds, "备份并接管");
    assert!(panel.take_adoption().is_none());
    click(
        &mut panel,
        &ds,
        "已确认这是我的独立个人副本，同意备份并接管",
    );
    click(&mut panel, &ds, "备份并接管");
    let preview = panel.take_adoption().unwrap();
    assert!(panel.take_adoption().is_none());
    adopt(&db, &preview)?;
    db.inventory()?;
    ds = db.load()?;
    assert!(click(&mut panel, &ds, "保存旧版并升级").is_none());
    assert_eq!(fingerprint(&live), source["version"]);
    click(&mut panel, &ds, "已核对草稿来源与改动，同意替换此端副本");
    let plan = click(&mut panel, &ds, "保存旧版并升级").unwrap();
    let op = manage::upgrade(&db, &plan)?;
    assert_eq!(fingerprint(&live), draft["version"]);
    manage::undo(&db, &op)?;
    assert_eq!(fingerprint(&live), source["version"]);
    Ok(())
}

#[test]
fn interrupted_first_upgrade_recognizes_the_adopted_original() -> Result<()> {
    let (_tmp, db, s, live) = fixture()?;
    let original = adopt(&db, &preview_adoption(&db, &s, "Codex")?)?;
    let id = manage::draft(&db, "report", "After", Some(&s))?;
    db.inventory()?;
    let ds = db.load()?;
    let draft = ds.skills.iter().find(|s| s["id"] == id).unwrap();
    let plan = Upgrade::preview(&ds.skills, &ds.changes, draft, "Codex").unwrap();
    let upgrade = manage::upgrade(&db, &plan)?;
    // Reproduce loss of the process between the second rename and receipt commit.
    Connection::open(db.data.join("index.sqlite3"))?
        .execute("DELETE FROM ops WHERE id=?", [text(&upgrade["op"])])?;
    let reopened = Store::new(db.home.clone(), db.data.clone())?;
    let pending = manage::interrupted(&reopened)?;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0]["recoverable"], true);
    assert_eq!(fingerprint(&live), draft["version"]);
    manage::recover_interrupted(&reopened, &pending[0])?;
    assert_eq!(fingerprint(&live), s["version"]);
    assert_eq!(reopened.load()?.changes, [original]);
    assert!(manage::interrupted(&reopened)?.is_empty());
    Ok(())
}
