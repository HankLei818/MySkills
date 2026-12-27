//! A mixed workbench must retain the units and evidence of each action.
use anyhow::Result;
use myskills::{
    i18n::{Locale, in_locale},
    organize::workbench::{Item, Kind, cleanup_key, inspect, packages},
    recovery,
    store::{Dataset, Store},
    tasks::Index,
};
use rusqlite::Connection;
use serde_json::{Value as V, json};
use std::collections::BTreeSet;

fn package(id: &str, agent: &str, version: &str) -> V {
    json!({"id":id,"slug":"audit","version":version,"locations":[{
        "agent":agent,"scope":"个人","path":format!("/placeholder/{id}"),"target":id,
        "link":false,"broken":false,"blocked":false
    }]})
}

fn fixture() -> Result<Dataset> {
    let mut broken = package("lost", "Codex", "");
    broken["locations"][0]["broken"] = json!(true);
    broken["locations"][0]["link"] = json!(true);
    let sessions = vec![
        json!({"id":"main","agent":"Codex","turns":3,"events":[
            {"skill":"audit","turn":1,"kind":"read","time":110},
            {"skill":"audit","turn":2,"kind":"loaded","time":120},
            {"skill":"audit","turn":3,"kind":"requested","failed":true,"time":125,"line":22,"resultLine":23}
        ]}),
        json!({"id":"child","parent":"main","agent":"Pi","turns":1,"events":[
            {"skill":"audit","turn":1,"kind":"read","time":130}
        ]}),
        json!({"id":"other","agent":"FreeHand","turns":1,"events":[
            {"skill":"audit","turn":1,"kind":"loaded","time":140}
        ]}),
        json!({"id":"unrelated","agent":"Claude Code","turns":1,"events":[
            {"skill":"audit","turn":1,"kind":"read","time":155}
        ]}),
    ];
    let db = Connection::open_in_memory()?;
    Ok(Dataset {
        config: json!({"days":90}),
        tasks: Index::read(&db, &sessions)?,
        sessions,
        skills: vec![
            package("one", "Codex", "0123456789"),
            package("two", "Pi", "0123456789"),
            package("three", "FreeHand", "different"),
            broken,
        ],
        ..Default::default()
    })
}

fn row(items: &[Item], kind: Kind) -> &Item {
    items.iter().find(|r| r.kind == kind).unwrap()
}

#[test]
fn four_types_count_independent_events_locations_and_groups() -> Result<()> {
    let mut ds = fixture()?;
    let rows = inspect(&ds);
    assert_eq!(rows.len(), 4);
    let catalog = packages(&ds);
    assert_eq!(catalog.len(), 3);
    for item in &catalog {
        assert!(item.event.is_none() && item.tasks.is_empty());
        assert_eq!(item.id, row(&rows, item.kind).id);
    }
    assert_eq!(rows[0].kind, Kind::Divergent);
    assert_eq!(rows[0].skills, [0, 1, 2]);
    assert_eq!(rows[0].agents, ["Codex", "FreeHand", "Pi"]);
    assert_eq!(rows[0].tasks.len(), 2);
    assert_eq!(rows[0].event, Some((2, 0)));
    for item in &rows {
        assert_eq!(item.task_events.len(), item.tasks.len());
        for (task, &(session, event)) in item.tasks.iter().zip(&item.task_events) {
            let source = &ds.sessions[session];
            let turn = source["events"][event]["turn"].as_i64().unwrap();
            assert_eq!(
                ds.tasks.locate(source["id"].as_str().unwrap(), turn),
                Some(*task)
            );
        }
    }
    let copies = row(&rows, Kind::Identical);
    assert_eq!(copies.tasks.len(), 1, "parent and child are one task");
    assert_eq!(copies.event, Some((1, 0)));
    assert_eq!(copies.task_events, [(1, 0)]);
    assert_eq!(copies.skills, [0, 1]);
    assert_eq!(
        copies.id,
        cleanup_key(&ds, 1, &[0, 1], "2 份 · 2 个个人副本 · 01234567…")
    );
    assert_eq!(row(&rows, Kind::Failure).event, Some((0, 2)));
    let broken = row(&rows, Kind::Broken);
    assert_eq!(broken.location, Some((3, 0)));
    assert_eq!(
        broken.id,
        cleanup_key(&ds, 0, &[3], "Codex · 个人 · 有同名来源")
    );
    let unaffected = rows
        .iter()
        .filter(|r| r.kind != Kind::Broken)
        .map(|r| r.id.clone())
        .collect::<BTreeSet<_>>();
    ds.skills.pop();
    assert_eq!(
        inspect(&ds)
            .into_iter()
            .map(|r| r.id)
            .collect::<BTreeSet<_>>(),
        unaffected
    );
    Ok(())
}

#[test]
fn checking_keep_decisions_does_not_initialize_recovery() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let db = Store::new(temp.path().into(), temp.path().join("data"))?;
    let conn = Connection::open(db.data.join("index.sqlite3"))?;
    let version = || conn.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0));
    let before = version()?;
    assert!(recovery::kept(&db)?.is_empty());
    assert_eq!(version()?, before);
    recovery::keep(&db, &["kept".to_owned()])?;
    let after = version()?;
    assert!(recovery::kept(&db)?.contains("kept"));
    assert_eq!(version()?, after);
    Ok(())
}

#[test]
fn keep_decisions_survive_language_changes_and_do_not_hide_other_actions() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let db = Store::new(temp.path().into(), temp.path().join("data"))?;
    let ds = fixture()?;
    let rows = inspect(&ds);
    let selected = &row(&rows, Kind::Identical).id;
    recovery::keep(&db, std::slice::from_ref(selected))?;
    let reopened = Store::new(db.home.clone(), db.data.clone())?;
    let kept = recovery::kept(&reopened)?;
    for locale in Locale::ALL {
        let translated = in_locale(locale, || inspect(&ds));
        assert_eq!(translated, rows);
        assert_eq!(
            translated.iter().filter(|r| !kept.contains(&r.id)).count(),
            3
        );
    }
    recovery::unkeep(&db, selected)?;
    assert!(recovery::kept(&db)?.is_empty());
    Ok(())
}

#[test]
fn exact_receipts_reviews_and_manual_task_splits_are_respected() -> Result<()> {
    let events = json!([
        {"skill":"audit","turn":1,"kind":"requested","source":"entry_read","failed":true,"line":1,"resultLine":2,"recoveredByLine":5},
        {"skill":"audit","turn":1,"kind":"read","line":4,"resultLine":5},
        {"skill":"audit","turn":2,"kind":"requested","failed":true,"line":6,"resultLine":7,"recoveredByLine":12},
        {"skill":"audit","turn":3,"kind":"loaded","line":11,"resultLine":12},
        {"skill":"reviewed","turn":3,"kind":"requested","failed":true,"time":50},
        {"skill":"reviewed","turn":4,"kind":"requested","failed":true,"time":120},
        {"skill":"other","turn":4,"kind":"requested","failed":true,"time":40},
        {"skill":"scoped","turn":4,"kind":"requested","failed":true},
        {"skill":"scoped","turn":4,"kind":"requested","failed":true},
        {"skill":"manual","turn":4,"kind":"requested","failed":true,"manual":true}
    ]);
    let sessions = vec![
        json!({"id":"main","agent":"Codex","turns":4,"events":events,
            "reviews":{"reviewed":{"result":"pass","at":90},"scoped":{"result":"fail","eventIndex":7}}
        }),
    ];
    let db = Connection::open_in_memory()?;
    let mut ds = Dataset {
        tasks: Index::read(&db, &sessions)?,
        sessions,
        config: json!({"days":90}),
        ..Default::default()
    };
    let pending = |ds: &Dataset| {
        inspect(ds)
            .iter()
            .map(|r| r.event.unwrap().1)
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(pending(&ds), BTreeSet::from([5, 6, 8]));
    ds.sessions[0]["reviews"]["scoped"]["eventIndex"] = json!("invalid");
    assert_eq!(pending(&ds), BTreeSet::from([5, 6, 7, 8]));
    ds.sessions[0]["reviews"]["scoped"]["eventIndex"] = json!(7);
    db.execute("INSERT INTO task_splits VALUES ('main', 3)", [])?;
    ds.tasks = Index::read(&db, &ds.sessions)?;
    assert_eq!(pending(&ds), BTreeSet::from([2, 5, 6, 8]));
    ds.sessions[0]["events"][0]["recoveredByLine"] = json!(999);
    assert!(
        pending(&ds).contains(&0),
        "an unrelated receipt is not a retry"
    );
    ds.retained.insert("main".into());
    assert!(inspect(&ds).is_empty());
    ds.retained.clear();
    ds.config["noLogs"] = json!(["Codex"]);
    assert!(inspect(&ds).is_empty());
    Ok(())
}

#[test]
fn native_load_failure_remains_open_after_a_file_read_until_a_load_succeeds() -> Result<()> {
    use std::{fs, io::Write};
    let root = tempfile::tempdir()?;
    let home = root.path().join("home");
    let logs = home.join(".codex/sessions");
    fs::create_dir_all(&logs)?;
    let db = Store::new(home, root.path().join("data"))?;
    let mut log = fs::File::create(logs.join("load.jsonl"))?;
    for record in [
        json!({"type":"session_meta","payload":{"id":"retry"}}),
        json!({"type":"event_msg","payload":{"type":"task_started"}}),
        json!({"type":"response_item","payload":{"type":"function_call","name":"skill",
            "call_id":"a","arguments":{"name":"audit"}}}),
        json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"a",
            "output":"Process exited with code 1"}}),
        json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command",
            "call_id":"b","arguments":{"cmd":"cat ~/.codex/skills/audit/SKILL.md"}}}),
        json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"b",
            "output":"Process exited with code 0"}}),
    ] {
        writeln!(log, "{record}")?;
    }
    db.scan(Default::default())?;
    let first = db.load()?;
    let events = &first.sessions[0]["events"];
    assert_eq!(events[0]["source"], "native_tool");
    assert_eq!(events[1]["source"], "entry_read");
    assert_eq!(events[1]["kind"], "read");
    assert_eq!(events[0]["recoveredByLine"], events[1]["resultLine"]);
    assert_eq!(row(&inspect(&first), Kind::Failure).event, Some((0, 0)));
    for record in [
        json!({"type":"response_item","payload":{"type":"function_call","name":"skill",
            "call_id":"c","arguments":{"name":"audit"}}}),
        json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"c",
            "output":"Process exited with code 0"}}),
    ] {
        writeln!(log, "{record}")?;
    }
    db.scan(Default::default())?;
    let retried = db.load()?;
    assert_eq!(retried.sessions[0]["events"][2]["kind"], "loaded");
    assert!(inspect(&retried).is_empty());
    Ok(())
}

#[test]
fn alias_targets_do_not_multiply_groups_and_broken_entries_remain_separate() -> Result<()> {
    let mut ds = fixture()?;
    ds.skills[3]["locations"]
        .as_array_mut()
        .unwrap()
        .push(json!({"agent":"Pi","path":"second","broken":true,"link":true}));
    ds.skills[0]["locations"]
        .as_array_mut()
        .unwrap()
        .push(json!({"agent":"Codex","path":"alias","target":"one","link":true}));
    ds.skills[1]["version"] = json!("");
    let rows = inspect(&ds);
    assert!(!rows.iter().any(|r| r.kind == Kind::Identical));
    let broken = rows
        .iter()
        .filter(|r| r.kind == Kind::Broken)
        .collect::<Vec<_>>();
    assert_eq!(broken.len(), 2);
    assert_ne!(broken[0].id, broken[1].id);
    assert_ne!(broken[0].location, broken[1].location);
    ds.config["noDirs"] = json!(["Pi", "FreeHand"]);
    let reduced = inspect(&ds);
    assert!(!reduced.iter().any(|r| r.kind == Kind::Divergent));
    assert_eq!(reduced.iter().filter(|r| r.kind == Kind::Broken).count(), 1);
    Ok(())
}

#[cfg(unix)]
#[test]
fn rechecking_one_real_link_preserves_all_other_suggestions_after_restart() -> Result<()> {
    use myskills::{recovery::recheck, store::Progress};
    use std::{fs, os::unix::fs::symlink};

    let root = tempfile::tempdir()?;
    let home = root.path().join("home");
    for (agent, script) in [("codex", "a"), ("freehand", "a"), ("pi/agent", "b")] {
        let path = home.join(format!(".{agent}/skills/audit"));
        fs::create_dir_all(&path)?;
        fs::write(
            path.join("SKILL.md"),
            "---\nname: audit\n---\nRun the check",
        )?;
        fs::write(path.join("check.py"), script)?;
    }
    let target = home.join(".agents/skills/missing");
    symlink(&target, home.join(".codex/skills/missing"))?;
    let logs = home.join(".codex/sessions");
    fs::create_dir_all(&logs)?;
    let calls = [
        json!({"type":"session_meta","payload":{"id":"workspace"}}),
        json!({"type":"event_msg","payload":{"type":"task_started"}}),
        json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command",
            "call_id":"read","arguments":{"cmd":"cat ~/.codex/skills/audit/SKILL.md"}}}),
        json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"read",
            "output":"Process exited with code 1"}}),
    ];
    fs::write(
        logs.join("workspace.jsonl"),
        calls.iter().map(|r| format!("{r}\n")).collect::<String>(),
    )?;
    let db = Store::new(home, root.path().join("data"))?;
    db.scan(Default::default())?;
    let before = db.load()?;
    let suggestions = inspect(&before);
    assert_eq!(suggestions.len(), 4);
    let (i, j) = row(&suggestions, Kind::Broken).location.unwrap();
    let unaffected = [Kind::Failure, Kind::Identical, Kind::Divergent]
        .map(|kind| row(&suggestions, kind).id.clone());
    let pending = recheck::remember(&db, &before, i, j, 0)?;
    fs::create_dir_all(&target)?;
    fs::write(target.join("SKILL.md"), "---\nname: missing\n---\nRestored")?;
    assert_eq!(inspect(&db.load()?), suggestions);
    let result = recheck::run(&db, &pending, &Progress::default())?;
    assert_eq!(result["check"]["state"], "resolved");
    let reopened = Store::new(db.home.clone(), db.data.clone())?;
    let rows = inspect(&reopened.load()?);
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|item| unaffected.contains(&item.id)));
    Ok(())
}
