//! Trial eligibility follows frozen case positions, never the headline score.
use myskills::{
    changes::{self, BlockKind::*},
    lab,
};
use serde_json::{Value as V, json};

fn report(repeat: u64, outcomes: &[(&str, &str, &str)]) -> V {
    let mut cases = Vec::new();
    let mut rows = Vec::new();
    for (index, (role, before, after)) in outcomes.iter().enumerate() {
        let id = format!("case-{index}");
        let mut case = json!({"uid":id,"task":id,"rule":"match the requested output"});
        if !role.is_empty() {
            case["role"] = json!(role);
        }
        cases.push(case);
        for n in 1..=repeat {
            let row = |mode, version, outcome| {
                json!({"agent":"Codex","case":id,"repeat":n,"mode":mode,"version":version,
                    "model":"test","environment":"isolated","loaded":true,"isolated":true,
                    "evidence":format!("{mode} checked"),"outcome":outcome})
            };
            let mut pair = [
                row("baseline", "old", before),
                row("candidate", "new", after),
            ];
            if (index as u64 + n).is_multiple_of(2) {
                pair.reverse();
            }
            rows.extend(pair);
        }
    }
    let plan = json!({"uid":"one","comparison":"version","skill":"demo","version":"old",
        "candidateId":"draft","candidateVersion":"new","cases":cases,"agents":["Codex"],
        "repeat":repeat,"model":"test","environment":"isolated","timeout":60});
    lab::report(&plan, &rows)
}

fn check(reports: &[V]) -> changes::Review {
    let review = changes::review(reports, "Codex");
    assert_eq!(review.ready(), changes::assess(reports, "Codex").is_ok());
    assert_eq!(review.fixed_cases.len(), review.fixed);
    review
}

#[test]
fn unchanged_score_keeps_a_fix_a_regression_and_a_missing_result_separate() {
    let mut r = report(
        1,
        &[
            ("fix", "fail", "pass"),
            ("guard", "pass", "fail"),
            ("guard", "pass", "unknown"),
        ],
    );
    assert_eq!(r["scores"][0]["deltaPp"], 0.0);
    r["pairs"].as_array_mut().unwrap().reverse();
    let review = check(std::slice::from_ref(&r));
    assert!(!review.ready());
    assert_eq!(
        review.fixed_cases,
        [("one".to_owned(), "case-0".to_owned())]
    );
    assert_eq!((review.fixed, review.guards, review.problem), (1, 0, None));
    let [regression, missing] = &review.blockers[..] else {
        panic!("expected two blockers")
    };
    assert_eq!(regression.kind, Regression);
    assert_eq!(missing.kind, Missing);
    assert_eq!(
        (regression.before.as_str(), regression.after.as_str()),
        ("pass", "fail")
    );
    assert_eq!(missing.after, "unknown");
    for (b, id) in [(regression, "case-1"), (missing, "case-2")] {
        assert!(b.present && b.plan_uid == "one" && b.case_uid == id);
        assert_eq!(b.agent, "Codex");
        assert_eq!(b.repeat, 1);
        let p = r["pairs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["case"] == b.case_uid && p["agent"] == b.agent && p["repeat"] == b.repeat)
            .unwrap();
        assert_eq!(p["off"]["evidence"], "baseline checked");
        assert_eq!(p["on"]["evidence"], "candidate checked");
    }
}

const GOOD: [(&str, &str, &str); 2] = [("fix", "fail", "pass"), ("guard", "pass", "pass")];

#[test]
fn a_duplicate_cannot_take_the_place_of_an_absent_repeat() {
    let mut r = report(2, &GOOD);
    let good = check(std::slice::from_ref(&r));
    assert!(good.ready());
    assert_eq!((good.fixed, good.guards), (1, 1));
    r["pairs"][3] = r["pairs"][0].clone();
    let result = check(&[r]);
    let [duplicate, absent] = &result.blockers[..] else {
        panic!("expected two blockers")
    };
    assert_eq!(duplicate.kind, Mismatch);
    assert_eq!(duplicate.case_uid, "case-0");
    assert_eq!(duplicate.repeat, 1);
    assert_eq!(absent.kind, Missing);
    assert_eq!(absent.case_uid, "case-1");
    assert_eq!(absent.repeat, 2);
    assert!(!duplicate.present && !absent.present);
    assert!(absent.before.is_empty() && absent.after.is_empty());
}

#[test]
fn error_categories_point_to_the_exact_failed_repeat() {
    let original = report(2, &GOOD);
    for (key, value, expected) in [
        ("outcome", json!("fail"), NotFixed),
        ("outcome", json!("cancelled"), Cancelled),
        ("outcome", json!("environment_error"), Invalid),
        ("outcome", json!("unknown"), Missing),
        ("version", json!("other"), VersionMismatch),
        ("case", json!("case-1"), Mismatch),
        ("agent", json!("Pi"), Mismatch),
        ("repeat", json!(1), Mismatch),
        ("mode", json!("baseline"), Mismatch),
        ("taskHash", json!("changed"), Mismatch),
        ("ruleHash", json!("changed"), Mismatch),
        ("model", json!("other"), Invalid),
        ("modelActual", json!("other"), Invalid),
        ("environment", json!("other"), Invalid),
        ("evidence", json!("  "), Invalid),
    ] {
        let mut r = original.clone();
        r["pairs"][1]["on"][key] = value;
        let result = check(&[r]);
        let [b] = &result.blockers[..] else {
            panic!("expected one blocker for {key}")
        };
        assert_eq!(b.kind, expected, "{key}");
        assert!(b.present && b.case_uid == "case-0" && b.repeat == 2);
    }
    let mut actual = original.clone();
    actual["pairs"][1]["off"]["modelActual"] = json!("v1");
    actual["pairs"][1]["on"]["modelActual"] = json!("v2");
    assert_eq!(check(&[actual]).blockers[0].kind, Invalid);
    let mut partial = original.clone();
    partial["pairs"][1]["off"] = V::Null;
    let result = check(&[partial]);
    assert_eq!(result.blockers[0].kind, Missing);
    assert!(result.blockers[0].present);
    let mut invalid = original;
    invalid["pairs"][1]["issue"] = json!("unverified execution");
    assert_eq!(check(&[invalid]).blockers[0].kind, Invalid);
}

#[test]
fn roles_cannot_override_observed_results_and_legacy_reports_keep_their_meaning() {
    let mixed = report(
        1,
        &[
            ("fix", "pass", "pass"),
            ("guard", "fail", "pass"),
            ("guard", "pass", "timeout"),
        ],
    );
    let result = check(&[mixed]);
    assert_eq!(
        result.blockers.iter().map(|b| b.kind).collect::<Vec<_>>(),
        [RoleMismatch, RoleMismatch, Regression]
    );
    let old = report(
        1,
        &[
            ("", "fail", "pass"),
            ("", "pass", "pass"),
            ("", "timeout", "pass"),
        ],
    );
    assert!(check(std::slice::from_ref(&old)).ready());
    let mut other = old.clone();
    other["plan"]["uid"] = json!("two");
    other["pairs"][1]["on"]["outcome"] = json!("fail");
    let merged = check(&[old.clone(), other.clone()]);
    assert_eq!(merged.blockers[0].plan_uid, "two");
    assert_eq!(merged.blockers[0].kind, Regression);
    other["plan"]["candidateVersion"] = json!("third");
    assert!(check(&[old.clone(), other]).problem.is_some());
    assert!(check(&[old.clone(), old]).problem.is_some());
    assert!(check(&[]).problem.is_some());
    assert!(!changes::review(&[report(1, &GOOD)], "Pi").ready());
}
