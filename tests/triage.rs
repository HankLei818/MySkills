//! Routing is scoped to an event in a task, never an automatic verdict.
use anyhow::Result;
use myskills::{
    changes::{Reason, Route, Triage, triage},
    store::Dataset,
    tasks::Index,
};
use rusqlite::Connection;
use serde_json::{Value as V, json};

fn fixture(events: V) -> Result<Dataset> {
    let sessions = vec![json!({"id":"s","agent":"Codex","turns":3,"events":events})];
    let db = Connection::open_in_memory()?;
    Ok(Dataset {
        tasks: Index::read(&db, &sessions)?,
        config: json!({"days":30}),
        sessions,
        ..Default::default()
    })
}

fn review(reason: &str) -> V {
    json!({"first":"fail","final":"fail","reason":reason,"evidence":"Fictional acceptance only"})
}

fn check(ds: &Dataset, event: usize, route: Route, reason: Reason) {
    assert_eq!(triage(ds, "s", event), Some(Triage { route, reason }));
    assert!(!reason.label().is_empty());
    assert!(!reason.label().contains("Fictional"));
}

#[test]
fn native_failure_keeps_both_events_and_needs_an_actual_load() -> Result<()> {
    let mut ds = fixture(json!([
        {"skill":"audit","turn":1,"source":"native_tool","kind":"requested","failed":true,
            "line":2,"resultLine":3,"recoveredByLine":7},
        {"skill":"audit","turn":2,"source":"entry_read","kind":"read","line":6,"resultLine":7},
        {"skill":"other","turn":2,"source":"native_tool","kind":"loaded","line":8,"resultLine":9}
    ]))?;
    ds.tasks.items[0].review = review("遗漏任务步骤");
    let saved = ds.sessions.clone();
    check(&ds, 0, Route::Install, Reason::LoadFailed);
    check(&ds, 1, Route::Verify, Reason::ReadOnly);
    assert_eq!(ds.sessions, saved);
    ds.sessions[0]["events"][2]["skill"] = json!("audit");
    check(&ds, 0, Route::Verify, Reason::Recovered);
    ds.sessions[0]["events"][0]["recoveredByLine"] = json!(999);
    check(&ds, 0, Route::Install, Reason::LoadFailed);
    Ok(())
}

#[test]
fn a_read_failure_checks_only_a_usable_entry_for_that_client() -> Result<()> {
    let mut ds = fixture(json!([
        {"skill":"audit","turn":1,"kind":"requested","source":"entry_read","failed":true,
            "line":1,"resultLine":2,"recoveredByLine":null}
    ]))?;
    check(&ds, 0, Route::Install, Reason::MissingEntry);
    ds.skills.push(json!({"slug":"audit","locations":[
        {"agent":"Pi","entryName":"SKILL.md"},
        {"agent":"Codex","entryName":"SKILL.md","broken":true}
    ]}));
    check(&ds, 0, Route::Install, Reason::MissingEntry);
    ds.skills[0]["locations"][1]["broken"] = json!(false);
    check(&ds, 0, Route::Verify, Reason::Unconfirmed);
    ds.skills[0]["locations"][1]["entryName"] = json!("Skill.md");
    check(&ds, 0, Route::Verify, Reason::Unconfirmed);
    ds.skills.clear();
    ds.config["noDirs"] = json!(["Codex"]);
    check(&ds, 0, Route::Verify, Reason::Unconfirmed);
    Ok(())
}

#[test]
fn an_entry_retry_cannot_resolve_a_failure_across_a_task_split() -> Result<()> {
    let mut ds = fixture(json!([
        {"skill":"audit","turn":1,"kind":"requested","source":"entry_read","failed":true,
            "line":1,"resultLine":2,"recoveredByLine":8},
        {"skill":"audit","turn":2,"kind":"read","source":"entry_read","line":7,"resultLine":8}
    ]))?;
    check(&ds, 0, Route::Verify, Reason::Recovered);
    let conn = Connection::open_in_memory()?;
    Index::read(&conn, &ds.sessions)?;
    conn.execute("INSERT INTO task_splits VALUES ('s', 2)", [])?;
    ds.tasks = Index::read(&conn, &ds.sessions)?;
    check(&ds, 0, Route::Install, Reason::MissingEntry);
    let second = ds.tasks.locate("s", 2).unwrap();
    ds.tasks.items[second].review = review("输出格式与验收规则不一致");
    check(&ds, 1, Route::Verify, Reason::ReadOnly);
    Ok(())
}

#[test]
fn draft_requires_confirmed_load_and_reviewed_output_or_step_failure() -> Result<()> {
    let mut ds = fixture(json!([
        {"skill":"audit","turn":1,"kind":"loaded","source":"native_tool"},
        {"skill":"audit","turn":2,"kind":"read","source":"entry_read"},
        {"skill":"audit","turn":3,"kind":"requested","source":"native_tool"}
    ]))?;
    check(&ds, 0, Route::Verify, Reason::Inconclusive);
    for reason in [
        "输出格式与验收规则不一致",
        "遗漏任务步骤",
        "Missing required step: wrong format",
    ] {
        ds.tasks.items[0].review = review(reason);
        check(&ds, 0, Route::Draft, Reason::Mismatch);
        check(&ds, 1, Route::Verify, Reason::ReadOnly);
        check(&ds, 2, Route::Verify, Reason::Unconfirmed);
    }
    ds.tasks.items[0].review = review("工具执行超时，缺少汇总步骤");
    check(&ds, 0, Route::Verify, Reason::External);
    ds.tasks.items[0].review = review("缺少证据");
    check(&ds, 0, Route::Verify, Reason::Inconclusive);
    ds.tasks.items[0].review = review("遗漏任务步骤");
    ds.tasks.items[0].review["final"] = json!("pass");
    check(&ds, 0, Route::Verify, Reason::Inconclusive);
    ds.tasks.items[0].review["final"] = json!("fail");
    ds.tasks.items[0].review["evidence"] = json!("");
    check(&ds, 0, Route::Verify, Reason::Inconclusive);
    ds.tasks.items[0].review = review("遗漏任务步骤");
    ds.tasks.items[0].uncertain = true;
    check(&ds, 0, Route::Verify, Reason::Inconclusive);
    Ok(())
}

#[test]
fn feedback_for_one_skill_never_indicts_the_other_loads() -> Result<()> {
    let mut ds = fixture(json!([
        {"skill":"audit","turn":1,"kind":"loaded","source":"injection"},
        {"skill":"report","turn":2,"kind":"loaded","source":"native_tool"},
        {"skill":"summary","turn":3,"kind":"requested","source":"native_tool"}
    ]))?;
    ds.tasks.items[0].review = review("遗漏合计步骤");
    check(&ds, 0, Route::Verify, Reason::Inconclusive);
    check(&ds, 1, Route::Verify, Reason::Inconclusive);
    ds.tasks.items[0].review = review("report 遗漏合计步骤");
    check(&ds, 0, Route::Verify, Reason::Inconclusive);
    check(&ds, 1, Route::Draft, Reason::Mismatch);
    ds.tasks.items[0].review["expectations"]["summary"]["visibility"] = json!("no");
    check(&ds, 2, Route::Install, Reason::Invisible);
    check(&ds, 1, Route::Draft, Reason::Mismatch);
    Ok(())
}

#[test]
fn invalid_or_out_of_scope_coordinates_do_not_offer_an_action() -> Result<()> {
    let mut ds = fixture(json!([
        {"skill":"audit","turn":1,"kind":"inferred","source":"entry_read"},
        {"skill":"audit","turn":1,"kind":"read","manual":true},
        {"skill":"audit","turn":4,"kind":"loaded","source":"native_tool"}
    ]))?;
    check(&ds, 0, Route::Verify, Reason::Unconfirmed);
    for (sid, index) in [("unknown", 0), ("s", 1), ("s", 2), ("s", 3)] {
        assert_eq!(triage(&ds, sid, index), None);
    }
    ds.retained.insert("s".into());
    assert_eq!(triage(&ds, "s", 0), None);
    ds.retained.clear();
    ds.config["noLogs"] = json!(["Codex"]);
    assert_eq!(triage(&ds, "s", 0), None);
    Ok(())
}
