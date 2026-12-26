//! Scope tests use only isolated, disposable home directories and file ACLs.
use anyhow::Result;
use myskills::{
    access::{self, State},
    catalog, logreaders,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    time::{Duration, SystemTime},
};

fn write(base: &Path, relative: &str) -> Result<()> {
    let path = base.join(relative);
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(path, "selected")?;
    Ok(())
}

#[test]
fn independent_metadata_scope_and_actual_discovery_agree() -> Result<()> {
    let fixture = tempfile::tempdir()?;
    let home = fixture.path();
    let data = home.join("data");
    for skill in [
        ".codex/skills/same",
        ".codex/plugins/cache/local/book/v1/skills/plugin",
        ".agents/skills/same",
        ".dsh/profiles/default/node_modules/pkg/lib/tools/skills/harness",
        ".trae/builtin/a/skills/editor",
        ".hanako/recipes/recipe",
        "Projects/abc/.codex/skills/team",
        "Projects/abc/skills/project",
        "data/drafts/mine",
        "selected/custom",
    ] {
        write(home, &format!("{skill}/SKILL.md"))?;
    }
    for log in [
        ".codex/sessions/first.jsonl",
        ".freehand/sessions/first/log/journal.jsonl",
        ".codex/archived_sessions/old.jsonl",
    ] {
        write(home, log)?;
    }
    fs::File::options()
        .write(true)
        .open(home.join(".codex/archived_sessions/old.jsonl"))?
        .set_modified(SystemTime::now() - Duration::from_secs(45 * 86400))?;
    let custom = home.join("selected");
    let mut cfg = json!({"roots":[custom],"days":-1});
    let (skills, issues, logs, report) = access::discover(home, &data, &cfg, &Value::Null);
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(skills.len(), 10);
    assert_eq!(report.skills, 9);
    assert_eq!(logs.len(), 3);
    assert_eq!(report.sessions, 3);
    let old = report.readable();
    assert!(!old.to_string().contains("first.jsonl"));
    cfg["days"] = json!(30);
    cfg["project"] = json!(false);
    cfg["noDirs"] = json!(["Codex", "Hanako", "TRAE", "DeepSeek Harness"]);
    cfg["noLogs"] = json!(["FreeHand"]);
    cfg["disabledRoots"] = json!([custom]);
    let partial = access::inspect(home, &data, &cfg, &old);
    assert!(!partial.stale());
    assert_eq!((partial.skills, partial.sessions), (2, 1));
    assert_eq!(partial.find("skills|Codex").unwrap().state, State::Off);
    assert_eq!(partial.find("logs|Codex").unwrap().state, State::Ready);
    assert_eq!(partial.find("project").unwrap().state, State::Off);
    assert_eq!(partial.find("skills|源码库").unwrap().state, State::Off);
    assert_eq!(
        partial
            .find(&format!("folder|{}", custom.display()))
            .unwrap()
            .state,
        State::Off
    );
    assert_eq!(catalog::scan(home, &data, &cfg).0.len(), 2);
    assert_eq!(logreaders::discover_scoped(home, &cfg).len(), 1);
    cfg["skills"] = json!(false);
    cfg["project"] = json!(true);
    cfg["days"] = json!(0);
    let skipped = access::inspect(home, &data, &cfg, &old);
    assert!(skipped.sources.iter().all(|s| s.state == State::Off));
    assert!(!skipped.stale());
    assert_eq!((skipped.skills, skipped.sessions), (0, 0));
    Ok(())
}

#[test]
fn missing_moved_restored_and_disabled_sources_are_distinct() -> Result<()> {
    let fixture = tempfile::tempdir()?;
    let home = fixture.path();
    let data = home.join("data");
    let cfg = json!({"days":-1});
    let src = home.join(".codex/sessions");
    let moved = home.join("backup");
    let initial = access::inspect(home, &data, &cfg, &Value::Null);
    assert_eq!(initial.find("logs|Codex").unwrap().state, State::Missing);
    assert!(initial.issues().next().is_none());
    write(home, ".codex/sessions/a.jsonl")?;
    write(home, ".codex/archived_sessions/b.jsonl")?;
    let old = access::inspect(home, &data, &cfg, &Value::Null).readable();
    fs::rename(&src, &moved)?;
    let partial = access::inspect(home, &data, &cfg, &old);
    let restricted = partial.issues().next().unwrap();
    assert_eq!(restricted.state, State::Moved);
    assert_eq!(restricted.path, src);
    assert!(partial.stale());
    assert_eq!(partial.sessions, 1);
    fs::rename(&moved, &src)?;
    let ready = access::inspect(home, &data, &cfg, &old);
    assert!(ready.issues().next().is_none());
    assert!(!ready.stale());
    assert_eq!(ready.sessions, 2);
    fs::rename(&src, &moved)?;
    let disabled = access::inspect(home, &data, &json!({"noLogs":["Codex"]}), &old);
    assert_eq!(disabled.find("logs|Codex").unwrap().state, State::Off);
    assert!(!disabled.stale());
    assert_eq!(disabled.sessions, 0);
    Ok(())
}

#[test]
fn configured_folder_absent_or_not_a_directory_never_silently_disappears() -> Result<()> {
    let fixture = tempfile::tempdir()?;
    let home = fixture.path();
    let data = home.join("data");
    let custom = home.join("My Folder");
    let cfg = json!({"roots":[custom]});
    let report = access::inspect(home, &data, &cfg, &Value::Null);
    let first = report.issues().next().unwrap();
    assert_eq!(first.path, custom);
    assert_eq!(first.state, State::Moved);
    assert!(!report.stale());
    fs::write(&custom, "not a directory")?;
    assert!(access::probe(&custom).issue());
    let disabled = access::inspect(
        home,
        &data,
        &json!({"roots":[custom],"disabledRoots":[custom]}),
        &Value::Null,
    );
    assert!(disabled.issues().next().is_none());
    Ok(())
}

#[test]
fn legacy_inventory_protects_previously_seen_sources() -> Result<()> {
    let fixture = tempfile::tempdir()?;
    let home = fixture.path();
    let old = access::legacy(
        &[json!({"locations":[{"agent":"TRAE","scope":"项目"}]})],
        &[json!({"agent":"Claude Code"})],
    );
    let report = access::inspect(home, &home.join("data"), &json!({"days":-1}), &old);
    assert!(report.stale());
    assert_eq!(report.find("logs|Claude Code").unwrap().state, State::Moved);
    assert_eq!(report.find("project").unwrap().state, State::Moved);
    assert_eq!(report.find("skills|TRAE").unwrap().state, State::Missing);
    let disabled = access::inspect(
        home,
        &home.join("data"),
        &json!({"days":0,"project":false}),
        &old,
    );
    assert!(!disabled.stale());
    let registered = home.join("custom");
    let old = access::legacy(
        &[json!({"locations":[{"agent":"自定义","scope":"登记","path":registered.join("alpha")}]})],
        &[],
    );
    let moved = access::inspect(
        home,
        &home.join("data"),
        &json!({"roots":[registered]}),
        &old,
    );
    assert!(moved.stale());
    Ok(())
}

#[cfg(unix)]
#[test]
fn denied_then_revoked_and_restored_without_losing_other_agents() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let fixture = tempfile::tempdir()?;
    let home = fixture.path();
    let data = home.join("data");
    write(home, ".codex/sessions/private/session.jsonl")?;
    write(home, ".freehand/sessions/demo/log/journal.jsonl")?;
    let denied_dir = home.join(".codex/sessions/private");
    let cfg = json!({"days":-1});
    let old = access::inspect(home, &data, &cfg, &Value::Null).readable();
    fs::set_permissions(&denied_dir, fs::Permissions::from_mode(0o000))?;
    let first = access::inspect(home, &data, &cfg, &Value::Null);
    let revoked = access::inspect(home, &data, &cfg, &old);
    let accepted = access::inspect(home, &data, &cfg, &revoked.readable());
    fs::set_permissions(&denied_dir, fs::Permissions::from_mode(0o700))?;
    if first.sessions == 2 {
        return Ok(());
    } // Elevated test runners may ignore mode bits.
    assert_eq!(first.find("logs|Codex").unwrap().state, State::Denied);
    assert_eq!(revoked.find("logs|Codex").unwrap().state, State::Lost);
    assert!(revoked.stale());
    assert_eq!(revoked.sessions, 1);
    assert!(!accepted.stale());
    assert_eq!(accepted.find("logs|Codex").unwrap().state, State::Denied);
    let restored = access::inspect(home, &data, &cfg, &old);
    assert!(!restored.stale());
    assert_eq!(restored.sessions, 2);
    Ok(())
}

#[test]
fn cached_conversation_estimate_requires_an_exact_scope_and_current_stamps() -> Result<()> {
    use myskills::store::{Progress, Store};
    use std::sync::Arc;
    let root = tempfile::tempdir()?;
    let home = root.path().canonicalize()?;
    let data = home.join("data");
    let cfg = json!({"days":-1});
    let body = "{\"type\":\"session_meta\",\"payload\":{\"id\":\"same\"}}\n{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n";
    for path in [
        ".codex/sessions/a.jsonl",
        ".codex/archived_sessions/b.jsonl",
    ] {
        write(&home, path)?;
        fs::write(home.join(path), body)?;
    }
    let cold = access::inspect(&home, &data, &cfg, &Value::Null);
    assert_eq!(cold.sessions, 2);
    assert_eq!(cold.cached_sessions, None);
    assert!(!data.exists());
    let db = Store::new(home.clone(), data.clone())?;
    db.scan(Arc::new(Progress::default()))?;
    let exact = access::inspect(&home, &data, &cfg, &Value::Null);
    assert_eq!(exact.sessions, 2);
    let count = db.load()?.sessions.len();
    assert_eq!(count, 1);
    assert_eq!(exact.cached_sessions, Some(count));
    fs::write(home.join(".codex/sessions/a.jsonl"), format!("{body}\n"))?;
    assert_eq!(
        access::inspect(&home, &data, &cfg, &Value::Null).cached_sessions,
        None
    );
    Ok(())
}

#[test]
fn losing_one_log_directory_keeps_old_statistics_until_accepted() -> Result<()> {
    use myskills::store::{Progress, Store};
    use std::sync::Arc;
    let root = tempfile::tempdir()?;
    let home = root.path().canonicalize()?;
    let db = Store::new(home.clone(), home.join("data"))?;
    for (name, id) in [("sessions", "one"), ("archived_sessions", "two")] {
        let path = format!(".codex/{name}/session.jsonl");
        write(&home, &path)?;
        fs::write(
            home.join(path),
            format!(
                "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\"}}}}\n{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_started\"}}}}\n"
            ),
        )?;
    }
    let p = || Arc::new(Progress::default());
    db.scan(p())?;
    let before = db.load()?;
    assert_eq!(before.sessions.len(), 2);
    fs::rename(home.join(".codex/sessions"), home.join("moved"))?;
    let probe = access::inspect(&home, &db.data, &before.config, &before.status["readable"]);
    assert!(probe.stale());
    assert!(probe.partially_readable("logs|Codex"));
    assert_eq!(probe.cached_sessions, Some(1));
    assert!(db.scan(p()).is_err());
    let preserved = db.load()?;
    assert_eq!(preserved.status, before.status);
    assert_eq!(preserved.sessions.len(), 2);
    db.scan_scope(p(), &before.config, true)?;
    assert_eq!(db.load()?.sessions.len(), 1);
    db.scan(p())?;
    assert_eq!(db.load()?.sessions.len(), 1);
    fs::rename(home.join("moved"), home.join(".codex/sessions"))?;
    db.scan(p())?;
    assert_eq!(db.load()?.sessions.len(), 2);
    Ok(())
}

#[cfg(unix)]
#[test]
fn file_acl_and_hidden_project_scope_are_checked_before_replacement() -> Result<()> {
    use myskills::store::{Progress, Store};
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;
    let root = tempfile::tempdir()?;
    let home = root.path().canonicalize()?;
    let db = Store::new(home.clone(), home.join("data"))?;
    write(&home, "Projects/alpha/.codex/skills/edit/SKILL.md")?;
    write(&home, ".codex/skills/check/SKILL.md")?;
    let p = || Arc::new(Progress::default());
    db.scan(p())?;
    let before = db.load()?;
    assert_eq!(before.skills.len(), 2);
    let denied = home.join("Projects/alpha/.codex/skills/edit/SKILL.md");
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o000))?;
    let protected = access::inspect(&home, &db.data, &before.config, &before.status["readable"]);
    let hidden = access::inspect(
        &home,
        &db.data,
        &json!({"project":false}),
        &before.status["readable"],
    );
    let guarded = db.scan(p());
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o600))?;
    assert_eq!(hidden.skills, 1);
    assert!(!hidden.stale());
    assert!(hidden.issues().next().is_none());
    if protected.skills == 2 {
        return Ok(());
    }
    assert!(protected.stale());
    assert_eq!(protected.find("project").unwrap().state, State::Lost);
    assert!(guarded.is_err());
    assert_eq!(db.load()?.skills.len(), 2);
    db.scan(p())?;
    assert_eq!(db.load()?.skills.len(), 2);
    Ok(())
}
