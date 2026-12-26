use super::*;

fn state() -> V {
    json!({"automatic":true,"next":123,"paused":false,"days":7,"head":"old"})
}

#[test]
fn no_implicit_network_or_unconfirmed_retry() -> Result<()> {
    let d = tempfile::tempdir()?;
    let db = Store::new(d.path().into(), d.path().join("store"))?;
    let empty = load(&db)?;
    assert_eq!(empty, V::Null);
    let unreachable = |_: &Store, _: &V| -> Result<String> { panic!("network must not run") };
    assert!(run(&db, &empty, 123, unreachable).is_err());
    let mut schedule = state();
    schedule["automatic"] = json!(false);
    replace(&db, &empty, schedule.clone())?;
    assert!(run(&db, &schedule, 123, unreachable).is_err());
    let postponed = postpone(&db, &schedule)?;
    assert!(postponed["next"].as_i64().unwrap() > now());
    let plan = replace(&db, &postponed, state())?;
    assert!(run(&db, &plan, 120, unreachable).is_err());
    let held = run(&db, &plan, 123, |db, current| {
        assert_eq!(&load(db)?, current);
        assert_eq!(current["paused"], true);
        assert!(run(db, &plan, 123, unreachable).is_err());
        anyhow::bail!("模拟网络中断")
    })?;
    assert!(!due(&held, i64::MAX));
    let reopened = Store::new(db.home.clone(), db.data.clone())?;
    assert!(run(&reopened, &load(&reopened)?, 99999, unreachable).is_err());
    let reenabled = replace(&reopened, &held, state())?;
    let success = run(&db, &reenabled, 123, |_, _| Ok("new".into()))?;
    assert_eq!(success["head"], "new");
    assert_eq!(success["next"], 123 + 7 * 86400);
    assert!(run(&db, &reenabled, 123, unreachable).is_err());
    let manual = pause(&db, &success)?;
    assert!(!due(&manual, i64::MAX));
    turn_off(&db, &manual)?;
    assert_eq!(load(&db)?, V::Null);
    Ok(())
}

#[test]
fn automatic_policy_only_follows_complete_known_files_and_modes() -> Result<()> {
    let r =
        json!({"head":"git-1","base":{"k":"v1"},"scope":[{"id":"a","key":"k","agent":"Codex"}]});
    let mut report = json!({"head":"git-1","scopeDigest":hash(&r["scope"]),"rows":[{
        "id":"a","key":"k","local":"v1","remote":"v1","state":"已一致","skipped":[],"removed":[],
        "files":["SKILL.md","a.sh"],"executable":["a.sh"],
        "coverage":{"status":"complete"},"remoteCoverage":{"status":"complete"}
    }]});
    let files = checked_files(&r, &report, true)?;
    for state in ["文件一致，待更新清单", "双方差异", "旧版名称待核对"] {
        report["rows"][0]["state"] = json!(state);
        assert!(checked_files(&r, &report, false).is_err());
    }
    report["rows"][0]["state"] = json!("待更新");
    report["rows"][0]["local"] = json!("v2");
    report["rows"][0]["ready"] = json!(true);
    assert!(checked_files(&r, &report, true).is_err());
    assert_eq!(checked_files(&r, &report, false)?, files);
    for (field, value) in [
        ("remote", json!("other")),
        ("skipped", json!([".env"])),
        ("removed", json!(["a.sh"])),
        ("remoteCoverage", json!({"status":"unknown"})),
        ("coverage", json!({"status":"partial"})),
        ("id", json!("b")),
        ("key", json!("b")),
    ] {
        let mut changed = report.clone();
        changed["rows"][0][field] = value;
        assert!(checked_files(&r, &changed, false).is_err(), "{field}");
    }
    for (field, value) in [
        ("files", json!(["SKILL.md", "a.sh", "b"])),
        ("executable", json!([])),
    ] {
        let mut changed = report.clone();
        changed["rows"][0][field] = value;
        assert_ne!(hash(&files), hash(&checked_files(&r, &changed, false)?));
    }
    report["head"] = json!("git-2");
    assert!(checked_files(&r, &report, false).is_err());
    Ok(())
}

#[test]
fn copy_and_revoked_sources_never_use_old_consent() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Store::new(dir.path().into(), dir.path().join("data"))?;
    let other = Store::new(dir.path().into(), dir.path().join("copy"))?;
    assert_ne!(machine(&db), machine(&other));
    let mut plan = state();
    plan["device"] = json!(machine(&db));
    assert!(perform(&other, &plan).is_err());
    assert!(!other.data.join("git").exists());
    let path = db.home.join(".codex/skills/sample");
    std::fs::create_dir_all(&path)?;
    let r = json!({"platformId":7,"mode":"backup","private":true,"scope":[{"id":"a","agent":"Codex","path":path,"target":path}]});
    let skills = [json!({"id":"a","locations":[{"path":path,"agent":"Codex","scope":"个人"}]})];
    check_sources(&db, &r, &skills)?;
    for (key, value) in [
        ("mode", json!("pull")),
        ("private", json!(false)),
        ("platformId", V::Null),
        ("metadata", json!(true)),
    ] {
        let mut changed = r.clone();
        changed[key] = value;
        assert!(check_sources(&db, &changed, &skills).is_err());
    }
    db.configure(&json!({"days":30,"noDirs":["Codex"]}))?;
    assert!(check_sources(&db, &r, &skills).is_err());
    Ok(())
}

#[test]
fn restore_then_foreground_backup_uses_real_git_and_holds_on_new_files() -> Result<()> {
    use std::fs;
    let tmp = tempfile::tempdir()?;
    let h = tmp.path().join("home");
    let p = h.join(".codex/skills/my-demo");
    fs::create_dir_all(&p)?;
    fs::write(p.join("SKILL.md"), "first")?;
    let db = Store::new(h, tmp.path().join("state"))?;
    let skills = db.inventory()?;
    let _url = repository::fixtures::setup(tmp.path(), true)?;
    let call = |action: &str, b: V| repository::handle(action, &b, &db.data, &skills);
    let created = call(
        "create",
        json!({"provider":"GitHub","login":"tester","name":"skills","confirm":true,
        "scope":[{"id":skills[0]["id"]}]}),
    )?;
    let id = text(&created["repo"]["id"]);
    assert!(review(&db, id, 1, false).is_err());
    let upload = call("preview", json!({"repo":id}))?;
    let receipt = call("apply", json!({"repo":id,"token":upload["token"]}))?;
    assert!(review(&db, id, 7, true).is_err());
    let restore = call(
        "restorePreview",
        json!({"repo":id,"oid":receipt["head"],"keys":["my-demo"],"current":true}),
    )?;
    call(
        "restore",
        json!({"repo":id,"token":restore["token"],"confirm":true}),
    )?;
    db.inventory()?;
    let draft = review(&db, id, 1, true)?;
    assert_eq!(draft.files["my-demo"]["files"], json!(["SKILL.md"]));
    assert!(load(&db)?.is_null());
    let state = draft.confirm(&db)?;
    fs::write(p.join("SKILL.md"), "second")?;
    db.inventory()?;
    let due_time = state["next"].as_i64().unwrap();
    let done = run(&db, &state, due_time, perform)?;
    assert_eq!(done["paused"], false, "{}", done["message"]);
    assert_ne!(done["head"], receipt["head"]);
    let history = call("history", json!({"repo":id}))?;
    assert_eq!(history["history"][0]["oid"], done["head"]);
    fs::write(p.join("extra.txt"), "not agreed")?;
    db.inventory()?;
    let blocked = run(&db, &done, due_time + 86_400, perform)?;
    assert_eq!(blocked["paused"], true);
    assert_eq!(
        call("history", json!({"repo":id}))?["history"],
        history["history"]
    );
    Ok(())
}
