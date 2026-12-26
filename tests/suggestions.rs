use anyhow::Result;
use myskills::{
    store::{Dataset, Store},
    suggestions::{self, group, rank},
    tasks::{Part, Task},
};
use serde_json::{Value as V, json};

fn skill(name: &str, desc: &str, agent: &str, scope: &str) -> V {
    json!({"id":format!("{agent}-{name}"),"slug":name,"name":name,"desc":desc,"version":"v1","locations":[{"scope":scope,"agent":agent}]})
}
fn catalog() -> Dataset {
    Dataset {
        skills: vec![
            skill("ledger", "Summarize invoices", "Codex", "个人"),
            skill("spending", "Summarize invoices", "Codex", "个人"),
            skill("sheet", "Combine ledger sheets", "Claude Code", "个人"),
            skill(
                "invoice-archive",
                "Archive monthly receipts",
                "草稿",
                "草稿",
            ),
        ],
        ..Default::default()
    }
}
fn observed(ds: &mut Dataset, name: &str, stamp: i64, at: i64, result: &str) {
    let i = ds.sessions.len();
    ds.sessions.push(json!({"id":format!("s{i}"),"agent":"Codex","events":[{"turn":1,"kind":"loaded","time":stamp,"skill":name,"version":"v1"}]}));
    ds.tasks.items.push(Task{id:format!("t{i}"),latest:stamp as f64,parts:vec![Part{session:i,start:1,end:1}],review:json!({"tags":["invoices","对账"],"at":at,"final":result,"evidence":"人工核对","corrections":1}),..Default::default()});
}

#[test]
fn only_proven_current_locations_are_ready() {
    for (scope, kind) in [
        ("个人", "ready"),
        ("内置", "ready"),
        ("系统", "ready"),
        ("项目", "install"),
        ("插件缓存", "install"),
        ("共享", "install"),
        ("草稿", "draft"),
    ] {
        let mut s = skill("a", "", "Codex", scope);
        assert_eq!(group(&s, "Codex"), Some(kind));
        assert_ne!(group(&s, "Claude Code"), Some("ready"));
        assert_ne!(group(&s, ""), Some("ready"));
        s["locations"][0]["link"] = json!(true);
        assert_eq!(group(&s, "Codex"), Some(kind));
        s["locations"][0]["blocked"] = json!(true);
        assert_eq!(group(&s, "Codex"), None);
        s["locations"] = json!([{"agent":"Codex","scope":"个人","broken":true},{"agent":"Codex","scope":"草稿"}]);
        assert_eq!(group(&s, "Codex"), Some("draft"));
        s["archived"] = json!(true);
        assert_eq!(group(&s, "Codex"), None);
    }
}

#[test]
fn tagged_feedback_changes_ranking_without_peeking_into_the_future() {
    let mut ds = catalog();
    let original = rank(&ds, "summarize invoices", "Codex", Some(100));
    assert_eq!(original[0]["slug"], "ledger");
    observed(&mut ds, "spending", 30, 35, "pass");
    observed(&mut ds, "ledger", 40, 45, "fail");
    let before = rank(&ds, "summarize invoices", "Codex", Some(100));
    assert_eq!(before[0]["slug"], "spending");
    assert_eq!(before[0]["passed"], 1);
    assert_eq!(before[1]["failed"], 1);
    assert_eq!(rank(&ds, "对账", "Codex", Some(100))[0]["slug"], "spending");
    for (time, review) in [(100, 50), (20, 100), (0, 20), (20, 0), (120, 150)] {
        observed(&mut ds, "ledger", time, review, "pass");
    }
    assert_eq!(rank(&ds, "summarize invoices", "Codex", Some(100)), before);
    ds.retained.insert("s0".into());
    ds.retained.insert("s1".into());
    assert_eq!(
        rank(&ds, "summarize invoices", "Codex", Some(100)),
        original
    );
}

#[test]
fn abstains_when_evidence_is_missing_and_does_not_treat_a_name_as_use() {
    let mut ds = catalog();
    observed(&mut ds, "spending", 30, 35, "pass");
    assert!(
        rank(&ds, "archive monthly", "Codex", None)
            .iter()
            .all(|v| v["slug"] != "ledger")
    );
    assert!(rank(&ds, "monthly", "Codex", None).is_empty());
    ds.config = json!({"noLogs":["Codex"]});
    assert!(rank(&ds, "对账", "Codex", None).is_empty());
    ds.config = json!({});
    ds.sessions[0]["events"][0]["kind"] = json!("read");
    assert_eq!(rank(&ds, "对账", "Codex", None).len(), 1);
    ds.sessions[0]["events"][0]["failed"] = json!(true);
    assert!(rank(&ds, "对账", "Codex", None).is_empty());
    ds.sessions[0]["events"][0]["failed"] = json!(false);
    assert_eq!(rank(&ds, "对账", "Codex", None).len(), 1);
    for kind in ["inferred", "requested", "manual"] {
        ds.sessions[0]["events"][0]["kind"] = json!(kind);
        assert!(rank(&ds, "对账", "Codex", None).is_empty());
    }
    ds.sessions[0]["events"][0]["kind"] = json!("loaded");
    ds.sessions[0]["events"][0]["version"] = json!("other");
    assert!(rank(&ds, "对账", "Codex", None).is_empty());
    ds.sessions[0]["events"][0]["version"] = json!("v1");
    assert!(rank(&ds, "对账", "Claude Code", None).is_empty());
    for query in [
        "",
        "   ",
        "unrelated content",
        "无需使用技能，直接回答 invoices 的含义",
        "no tools, just explain invoices",
    ] {
        assert!(rank(&ds, query, "Codex", None).is_empty(), "{query}");
    }
    ds.tasks.items[0].review["evidence"] = json!("");
    assert!(rank(&ds, "对账", "Codex", None).is_empty());
    ds.tasks.items[0].review["evidence"] = json!("invoices");
    ds.tasks.items[0].review["tags"] = json!([]);
    assert!(rank(&ds, "对账", "Codex", None).is_empty());
}

#[test]
fn baseline_still_uses_the_original_matcher_and_never_reads_history() {
    let mut ds = catalog();
    observed(&mut ds, "spending", 30, 35, "pass");
    let hits = myskills::advisor::recommend(&ds, "summarize invoices", "Codex", 3);
    let rows = suggestions::baseline(&ds, "summarize invoices", "Codex");
    assert!(
        rows.iter()
            .zip(&hits)
            .all(|(r, m)| r["id"] == m.id && r["terms"] == m.terms && r["examples"].is_null())
    );
    assert!(suggestions::baseline(&ds, "对账", "Codex").is_empty());
}

#[test]
fn feedback_storage_is_opt_in_and_distinguishes_clicks_from_later_verified_use() -> Result<()> {
    use suggestions::{Action, Feedback};
    let tmp = tempfile::tempdir()?;
    let db = Store::new(tmp.path().to_path_buf(), tmp.path().join("data"))?;
    let mut ds = catalog();
    let mut f = Feedback::read(&db)?;
    assert!(!f.personal() && !f.disabled() && f.rows().is_empty());
    let item = ds.skills[0].clone();
    f.record(&db, "run1", &item, "Codex", Action::Click)?;
    f.record(&db, "run1", &item, "Codex", Action::Click)?;
    assert_eq!(f.report(&ds)["interacted"], 1);
    assert_eq!(f.report(&ds)["clicked"], 1);
    assert_eq!(f.report(&ds)["adopted"], 0);
    f.record(&db, "run1", &item, "Codex", Action::Adopt)?;
    let at = f.rows()[0]["adopted"].as_i64().unwrap();
    observed(&mut ds, "ledger", at - 10, at + 1, "pass");
    observed(&mut ds, "ledger", at + 1, at + 2, "pass");
    ds.sessions[1]["events"][0]["version"] = json!(null);
    assert_eq!(f.report(&ds)["used"], 0);
    assert_eq!(f.report(&ds)["unknownVersion"], 1);
    observed(&mut ds, "ledger", at + 3, at + 4, "fail");
    ds.sessions[2]["agent"] = json!("Claude Code");
    observed(&mut ds, "ledger", at + 5, at + 6, "pass");
    observed(&mut ds, "ledger", at + 7, at + 8, "fail");
    ds.retained.insert("s4".into());
    ds.tasks.items[3].review["first"] = json!("fail");
    let report = suggestions::feedback_report(&db, &ds)?;
    for field in [
        "adopted",
        "used",
        "tasks",
        "accepted",
        "passed",
        "correctionsKnown",
        "corrections",
        "rework",
    ] {
        assert_eq!(report[field], 1, "{field}");
    }
    assert_eq!(report["unknownVersion"], 0);
    assert_eq!(report["firstKnown"], 1);
    assert_eq!(report["firstPassed"], 0);
    f.record(&db, "run2", &item, "Codex", Action::Later)?;
    assert!(f.hidden(&item, "Codex", at + 5));
    assert!(!f.hidden(&item, "Codex", at + 8 * 86400));
    assert!(!f.hidden(&item, "Claude Code", at + 5));
    f.record(&db, "run3", &item, "Codex", Action::Unfit("权限不足"))?;
    assert!(f.hidden(&item, "Codex", at + 8 * 86400));
    assert!(
        f.record(&db, "run3", &item, "Codex", Action::Unfit("任务原文"))
            .is_err()
    );
    f.settings(&db, true, false)?;
    let mut reopened = Feedback::read(&db)?;
    assert!(reopened.disabled() && !reopened.personal());
    reopened.clear(&db)?;
    assert!(Feedback::read(&db)?.rows().is_empty());
    assert!(Feedback::read(&db)?.disabled());
    Ok(())
}

#[test]
fn post_adoption_counts_each_task_once_and_keeps_first_final_and_rework_separate() -> Result<()> {
    use suggestions::{Action, Feedback};
    let tmp = tempfile::tempdir()?;
    let db = Store::new(tmp.path().to_path_buf(), tmp.path().join("local"))?;
    let mut ds = catalog();
    let mut f = Feedback::read(&db)?;
    let mut stale = Feedback::read(&db)?;
    for skill in &ds.skills[..2] {
        f.record(&db, "same-run", skill, "Codex", Action::Adopt)?;
    }
    assert!(
        stale.clear(&db).is_err(),
        "stale clear must not discard a newer decision"
    );
    let now = f.rows()[1]["adopted"].as_i64().unwrap();
    observed(&mut ds, "ledger", now + 1, now + 4, "pass");
    ds.sessions[0]["events"]
        .as_array_mut()
        .unwrap()
        .push(json!({"turn":1,"time":now+2,"kind":"read","skill":"spending","version":"v1"}));
    ds.tasks.items[0].review["first"] = json!("fail");
    observed(&mut ds, "ledger", now + 5, now + 6, "");
    ds.tasks.items[1].review["first"] = json!("pass");
    ds.tasks.items[1].review["corrections"] = V::Null;
    observed(&mut ds, "ledger", now + 7, now + 8, "pass");
    ds.tasks.items[2].uncertain = true;
    let report = f.report(&ds);
    assert_eq!(report["used"], 2);
    assert_eq!(report["tasks"], 3);
    assert_eq!(report["firstKnown"], 2);
    assert_eq!(report["firstPassed"], 1);
    assert_eq!(report["accepted"], 1);
    assert_eq!(report["passed"], 1);
    assert_eq!(report["unjudged"], 2);
    assert_eq!(report["correctionsKnown"], 1);
    assert_eq!(report["corrections"], 1);
    assert_eq!(report["rework"], 1);
    ds.config = json!({"days":0});
    assert_eq!(f.report(&ds)["used"], 0);
    Ok(())
}

#[test]
fn example_replay_points_at_real_turn_and_combinations_need_shared_evidence() {
    let mut ds = catalog();
    observed(&mut ds, "ledger", 15, 20, "pass");
    ds.sessions[0]["events"] = json!([
        {"turn":1,"time":12,"kind":"requested","skill":"ledger","version":"v1"},
        {"turn":1,"time":13,"kind":"loaded","skill":"ledger","version":"v1"},
        {"turn":1,"time":14,"kind":"read","skill":"spending","version":"v1"},
        {"turn":2,"time":15,"kind":"read","skill":"sheet","version":"v1"},
        {"turn":1,"time":15,"kind":"read","skill":"spending","version":"v1"}
    ]);
    let rows = rank(&ds, "对账", "Codex", Some(21));
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["slug"], "ledger");
    assert_eq!(rows[0]["combo"], json!(["spending"]));
    assert_eq!(rows[0]["examples"][0]["event"], 1);
    assert_eq!(rows[1]["examples"][0]["event"], 2);
    assert_eq!(rows[1]["passed"], 1);
    ds.tasks.items[0].review["expectations"] = json!({"spending":{"expected":"no"}});
    let only = rank(&ds, "对账", "Codex", Some(21));
    assert_eq!(only.len(), 1);
    assert!(only[0]["combo"].as_array().unwrap().is_empty());
}
