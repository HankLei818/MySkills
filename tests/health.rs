use myskills::{
    catalog::text,
    health::{report, supplement},
    store::Dataset,
    tasks::{Part, Task},
};
use serde_json::{Value as V, json};

fn make() -> Dataset {
    Dataset {
        skills:["sheet","verify"].into_iter().map(|slug|json!({"id":slug,"slug":slug,"version":"CURRENT_MUST_NOT_LEAK","locations":[{"agent":"Codex","scope":"个人"}]})).collect(),
        ..Default::default()
    }
}
fn add(ds: &mut Dataset, agent: &str, tag: &str, outcome: &str, events: V) -> usize {
    let i = ds.sessions.len();
    ds.sessions.push(json!({"id":format!("s{i}"),"agent":agent,"turns":3,"events":events,
        "text":"PRIVATE_INPUT","project":"PRIVATE_PROJECT","intent":"PRIVATE_INTENT","title":"PRIVATE_TITLE"}));
    ds.tasks.items.push(Task {
        id:format!("t{i}"),parts:vec![Part{session:i,start:1,end:3}],latest:1000.+i as f64,
        review:json!({"tags":if tag.is_empty(){json!([])}else{json!([tag])},"first":outcome,"final":outcome,
        "evidence":"NEVER_COPY_EVIDENCE","reason":"DO_NOT_COPY_REASON"}),
        ..Default::default()
    });
    ds.tasks.items.len() - 1
}

#[test]
fn strata_balance_outcomes_version_and_agent_without_inventing_success() {
    let mut ds = make();
    for _ in 0..12 {
        add(
            &mut ds,
            "Codex",
            "汇总",
            "pass",
            json!([{"turn":2,"skill":"sheet","kind":"loaded","version":"old"}]),
        );
    }
    add(
        &mut ds,
        "Codex",
        "汇总",
        "fail",
        json!([{"turn":1,"skill":"sheet","kind":"read","version":"v2"}]),
    );
    add(
        &mut ds,
        "Pi",
        "",
        "",
        json!([{"turn":1,"skill":"sheet","kind":"requested","failed":true}]),
    );
    let a = report(&ds, &[], 3);
    assert_eq!(a["total"], 14);
    assert_eq!(a["eligible"], 14);
    assert_eq!(a["sampled"], 3);
    assert_eq!(a["omitted"], 11);
    assert_eq!(a["outcomes"], json!({"pass":12,"fail":1,"unknown":1}));
    let strata = a["strata"].as_array().unwrap();
    assert_eq!(strata.len(), 3);
    assert!(strata.iter().all(|s| s["sampled"] == 1));
    assert_eq!(a, report(&ds, &[], 3));
    let id = strata.iter().find(|s| s["outcome"] == "pass").unwrap()["id"]
        .as_u64()
        .unwrap() as usize;
    let b = supplement(&ds, &[], 3, Some(id));
    assert_eq!(b["sampled"], 14);
    assert_eq!(b["omitted"], 0);
    assert_eq!(b["outcomes"], a["outcomes"]);
    assert_eq!(report(&ds, &[], 0)["sampled"], 0);
    let serialized = b.to_string();
    for raw in [
        "CURRENT_MUST_NOT_LEAK",
        "PRIVATE_",
        "NEVER_COPY_EVIDENCE",
        "DO_NOT_COPY_REASON",
    ] {
        assert!(!serialized.contains(raw), "{raw}");
    }
}

#[test]
fn excludes_whole_retained_or_uncertain_tasks_and_respects_split_boundaries() {
    let mut ds = make();
    let first = add(
        &mut ds,
        "Codex",
        "对账",
        "fail",
        json!([{"skill":"sheet","kind":"read","version":"first","turn":1},{"skill":"sheet","kind":"loaded","version":"outside","turn":3}]),
    );
    ds.tasks.items[first].parts[0].end = 1;
    let retained = add(&mut ds, "Codex", "过期标签", "fail", json!([]));
    let child = add(&mut ds, "Pi", "", "", json!([]));
    ds.tasks.items.pop();
    ds.tasks.items[retained].parts.push(Part {
        session: child,
        start: 1,
        end: 1,
    });
    ds.retained.insert(format!("s{child}"));
    let uncertain = add(&mut ds, "Codex", "归属待定", "fail", json!([]));
    ds.tasks.items[uncertain].uncertain = true;
    let partial = add(&mut ds, "Codex", "对账", "fail", json!([]));
    ds.tasks.items[partial].review["evidence"] = json!("");
    let report = report(&ds, &[], 100);
    assert_eq!(report["total"], 4);
    assert_eq!(report["retained"], 1);
    assert_eq!(report["uncertain"], 1);
    assert_eq!(report["eligible"], 2);
    assert_eq!(report["outcomes"]["fail"], 1);
    assert_eq!(report["outcomes"]["unknown"], 1);
    assert!(report["next"].is_null());
    let result = report.to_string();
    assert!(result.contains("first"));
    for raw in ["过期标签", "归属待定", "outside"] {
        assert!(!result.contains(raw));
    }
}

#[test]
fn repeated_confirmed_misses_offer_description_and_honest_counterexample() {
    let mut ds = make();
    for loaded in ["no", "no", "yes", "unknown"] {
        let i = add(&mut ds, "Codex", "回读", "pass", json!([]));
        ds.tasks.items[i].review["expectations"] = json!({"sheet":{"expected":"yes","visibility":"yes","loaded":loaded,"trigger":"natural"}});
    }
    let result = report(&ds, &[], 12);
    let next = &result["next"];
    assert_eq!(next["kind"], "description", "{result}");
    assert_eq!(next["skills"], json!(["sheet"]));
    assert_eq!(next["support"], 2);
    assert_eq!(next["against"], 1);
    assert_eq!(next["counterexamples"].as_array().unwrap().len(), 1);
    ds.tasks.items[0].review["expectations"]["sheet"]["visibility"] = json!("no");
    assert_ne!(report(&ds, &[], 12)["next"]["kind"], "description");
}

#[test]
fn explicit_approved_material_only_and_distinct_examples_do_not_extend_task_denominators() {
    let mut ds = make();
    for _ in 0..4 {
        add(
            &mut ds,
            "Codex",
            "",
            "",
            json!([{"turn":1,"kind":"requested","skill":"sheet","description":"反复按主键去重","failed":true}]),
        );
    }
    assert!(report(&ds, &[], 8)["next"].is_null());
    let first = "在日报中按主键去重".to_owned();
    assert!(report(&ds, &[first.clone(), first.clone()], 8)["next"].is_null());
    let result = report(
        &ds,
        &[
            first,
            "周报先按主键去重再汇总".into(),
            "token=must-be-redacted".into(),
        ],
        8,
    );
    assert_eq!(result["extras"], 2);
    assert_eq!(result["total"], 4);
    assert_eq!(result["outcomes"]["unknown"], 4);
    assert_eq!(result["next"]["kind"], "prompt");
    assert_eq!(result["next"]["support"], 0);
    assert_eq!(result["next"]["extras"], 2);
    assert!(text(&result["next"]["topic"]).contains("去重"));
    let raw = result.to_string();
    assert!(
        !raw.contains("日报中") && !raw.contains("周报先") && !raw.contains("must-be-redacted")
    );
}

#[test]
fn repeated_rework_combination_and_manual_work_have_different_next_steps() {
    let mut ds = make();
    for _ in 0..2 {
        let i = add(&mut ds, "Codex", "报表对账", "pass", json!([]));
        ds.tasks.items[i].review["first"] = json!("fail");
        ds.tasks.items[i].review["corrections"] = json!(2);
    }
    let result = report(&ds, &[], 1);
    assert_eq!(result["next"]["kind"], "prompt");
    assert_eq!(result["next"]["support"], 2);
    assert_eq!(result["reworked"], 2);
    for task in &mut ds.tasks.items {
        task.review["first"] = json!("pass");
        task.review["corrections"] = json!(0);
    }
    assert_eq!(report(&ds, &[], 4)["next"]["kind"], "extract");
    for task in &mut ds.tasks.items {
        task.review["expectations"] = json!({"sheet":{"expected":"yes","visibility":"yes","loaded":"yes"},"verify":{"expected":"yes","visibility":"yes","loaded":"yes"}});
    }
    let result = report(&ds, &[], 4);
    assert_eq!(result["next"]["kind"], "combine");
    assert_eq!(result["next"]["skills"], json!(["sheet", "verify"]));
    ds.skills[0]["archived"] = json!(true);
    assert_ne!(report(&ds, &[], 4)["next"]["kind"], "combine");
}

#[test]
fn only_explicit_repeated_labels_can_suggest_a_template_without_verdicts() {
    let mut ds = make();
    for _ in 0..3 {
        add(
            &mut ds,
            "Codex",
            "逐项回读",
            "",
            json!([{"kind":"read","skill":"sheet","manual":true,"version":"manual_version"}]),
        );
    }
    let r = report(&ds, &[], 8);
    assert_eq!(r["next"]["kind"], "prompt");
    assert_eq!(r["next"]["tagged"], 3);
    assert_eq!(r["next"]["support"], 0);
    assert_eq!(r["reviewed"], 0);
    assert_eq!(r["outcomes"]["unknown"], 3);
    assert!(!r.to_string().contains("manual_version"));
    for task in &mut ds.tasks.items {
        task.review["tags"] = json!([]);
    }
    assert!(report(&ds, &[], 8)["next"].is_null());
}

#[test]
fn manual_or_inferred_access_does_not_create_a_combination_or_fake_a_version() {
    let mut ds = make();
    for _ in 0..3 {
        let i = add(
            &mut ds,
            "Codex",
            "核对",
            "pass",
            json!([
                {"kind":"loaded","failed":null,"skill":"sheet","version":"from-log"},
                {"kind":"read","failed":true,"skill":"verify","version":"failed-only"},
                {"kind":"loaded","manual":true,"skill":"verify","version":"manual-only"},
                {"kind":"inferred","skill":"verify","version":"hypothesis"}
            ]),
        );
        ds.tasks.items[i].review["expectations"] = json!({
            "sheet":{"expected":"yes","visibility":"yes"},
            "verify":{"expected":"yes","visibility":"yes"}
        });
    }
    let before = report(&ds, &[], 10);
    assert!(before["next"].is_null());
    let fields = before.to_string();
    assert!(fields.contains("from-log"));
    for version in ["manual-only", "failed-only", "hypothesis"] {
        assert!(!fields.contains(version));
    }
    // A successful entry read confirms access, even with an unset failure
    // flag. This is enough to inspect a combination, not to claim a load.
    for row in &mut ds.sessions {
        row["events"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"read","failed":null,"skill":"verify","version":"entry-read"}));
    }
    let after = report(&ds, &[], 10);
    assert_eq!(after["next"]["kind"], "combine");
    assert_eq!(after["next"]["support"], 3);
    assert!(after.to_string().contains("entry-read"));
    assert!(!text(&after["next"]["reason"]).contains("确认加载了"));
}

#[test]
fn ten_thousand_deliveries_keep_full_counts_but_only_serialize_selected_examples() {
    let mut ds = make();
    for i in 0..10_000 {
        add(
            &mut ds,
            if i % 2 == 0 { "Codex" } else { "Pi" },
            "报表检查",
            if i % 7 == 0 { "fail" } else { "pass" },
            json!([{"skill":"sheet","kind":"loaded","version":format!("v{}",i%16)}]),
        );
    }
    let start = std::time::Instant::now();
    let r = report(&ds, &[], 24);
    eprintln!(
        "10k local tasks health in {:?}, {} bytes",
        start.elapsed(),
        r.to_string().len()
    );
    assert_eq!(r["sampled"], 24);
    assert_eq!(r["omitted"], 9976);
    assert_eq!(r["strata"].as_array().unwrap().len(), 32);
    assert_eq!(r["samples"].as_array().unwrap().len(), 24);
    assert!(r.to_string().len() < 100_000);
}

#[test]
fn disabled_history_and_hidden_locations_cannot_supply_recommendations() {
    let mut ds = make();
    for _ in 0..2 {
        let i = add(&mut ds, "Codex", "停用的任务标签", "pass", json!([]));
        ds.tasks.items[i].review["expectations"] = json!({"sheet":{"expected":"yes","visibility":"yes","loaded":"no","trigger":"natural"}});
    }
    assert_eq!(report(&ds, &[], 8)["next"]["kind"], "description");
    ds.skills[0]["locations"][0]["visible"] = json!(false);
    assert!(report(&ds, &[], 8)["next"].is_null());
    ds.skills[0]["locations"][0]["visible"] = json!(true);
    let audit = myskills::health::coverage(&ds, 8, None);
    assert_eq!(audit["sampled"], 2);
    assert!(audit["gaps"].as_array().unwrap().is_empty() && audit["next"].is_null());
    for config in [json!({"noLogs":["Codex"]}), json!({"days":0})] {
        ds.config = config;
        let r = report(&ds, &[], 8);
        assert_eq!(r["disabled"], 2);
        assert_eq!(r["sampled"], 0);
        assert_eq!(r["omitted"], 2);
        assert!(r["next"].is_null());
        assert!(!r.to_string().contains("停用的任务标签"));
    }
}
