use myskills::share::{self, Counts, Outcome, Problem, Review, Status};
use serde_json::{Value, json};

fn sample() -> Value {
    serde_json::from_str(share::sample()).unwrap()
}

fn check(v: &Value) -> Review {
    share::inspect(v.to_string().as_bytes())
}

fn complete() -> Value {
    let mut data = sample();
    data["results"]
        .as_array_mut()
        .unwrap()
        .push(json!({"number":3,"client":1,"repeat":1,"side":"candidate","outcome":"pass"}));
    data
}

#[test]
fn fictional_review_preserves_identifiers_and_marks_the_missing_side() {
    let sample = share::inspect(share::sample().as_bytes());
    assert_eq!(
        sample.counts,
        Counts {
            cases: 3,
            pairs: 3,
            improved: 1,
            regressions: 1,
            incomplete: 1,
            missing: 1,
            ..Counts::default()
        }
    );
    assert_eq!(sample.rows[0].status, Status::Improved);
    assert_eq!(sample.rows[1].status, Status::Regression);
    assert_eq!(sample.rows[2].candidate, Outcome::Missing);
    assert_eq!(sample.issues.len(), 1);
    assert_eq!(sample.issues[0].problem, Problem::Missing);
    assert_eq!(sample.issues[0].number, Some(3));
    assert_eq!(sample.issues[0].side, Some("candidate"));
    assert_eq!(sample.exit_code(), 2);

    let mut changed = self::sample();
    changed["cases"][0]["number"] = json!(9999);
    for r in &mut changed["results"].as_array_mut().unwrap()[..2] {
        r["number"] = json!(9999);
    }
    changed["results"].as_array_mut().unwrap().reverse();
    let result = check(&changed);
    assert_eq!(
        result.cases.iter().map(|c| c.number).collect::<Vec<_>>(),
        [9999, 2, 3]
    );
    assert_eq!(result.rows[0].number, 9999);
    assert_eq!(result.counts, sample.counts);
}

#[test]
fn every_issue_is_reported_without_using_the_last_duplicate_as_the_answer() {
    let mut data = sample();
    let duplicate = data["results"][0].clone();
    let results = data["results"].as_array_mut().unwrap();
    results.push(duplicate);
    results.push(json!({"number":5,"client":1,"repeat":1,"side":"candidate","outcome":"fail"}));
    results.push(json!({"number":2,"client":2,"repeat":1,"side":"baseline","outcome":"pass"}));
    results.push(json!({"number":2,"client":1,"repeat":2,"side":"baseline","outcome":"pass"}));
    let review = check(&data);
    assert_eq!(review.exit_code(), 3);
    assert_eq!(review.rows[0].baseline, Outcome::Conflict);
    assert_eq!(review.counts.invalid, 1);
    assert_eq!(review.counts.regressions, 1);
    assert_eq!(review.counts.missing, 1);
    assert_eq!(
        review
            .issues
            .iter()
            .filter(|i| i.problem == Problem::OutOfPlan)
            .count(),
        3
    );
    assert!(
        review
            .issues
            .iter()
            .any(|i| i.problem == Problem::DuplicateResult)
    );
    let mut data = complete();
    data["cases"][1]["number"] = json!(1);
    let review = check(&data);
    assert_eq!(review.exit_code(), 3);
    assert!(
        review
            .issues
            .iter()
            .any(|i| i.problem == Problem::DuplicateCase)
    );
    assert!(review.cases[0].body.is_none());
    assert_eq!(review.rows[0].status, Status::Invalid);
}

#[test]
fn only_measured_results_are_compared_and_no_regression_can_still_mean_two_failures() {
    let mut data = complete();
    assert_eq!(check(&data).exit_code(), 1);
    data["results"][3]["outcome"] = json!("timeout");
    assert_eq!(check(&data).rows[1].status, Status::Regression);
    data["results"][2]["outcome"] = json!("fail");
    let review = check(&data);
    assert_eq!(review.exit_code(), 0);
    assert_eq!(review.counts.both_failed, 1);
    assert_eq!(review.counts.same, 2);
    for outcome in ["unknown", "invalid"] {
        data["results"][3]["outcome"] = json!(outcome);
        let review = check(&data);
        assert_eq!(review.exit_code(), 2);
        assert_eq!(review.counts.incomplete, 1);
        assert_eq!(review.counts.missing, 0);
    }
    data["results"] = json!([]);
    data["clients"] = json!(2);
    data["repeats"] = json!(5);
    let review = check(&data);
    assert_eq!(review.counts.pairs, 30);
    assert_eq!(review.counts.missing, 60);
    assert_eq!(review.counts.incomplete, 30);
    assert_eq!(review.rows.last().unwrap().repeat, 5);
}

#[test]
fn unknown_schemas_sides_commands_and_unbounded_inputs_are_rejected_without_echoing_data() {
    for (field, poison) in [
        ("format", json!("myskills.review/v99")),
        ("comparison", json!("PRIVATE")),
        ("clients", json!(3)),
        ("repeats", json!(0)),
        ("cases", json!([])),
        ("results", json!(null)),
        ("run", json!("PRIVATE")),
    ] {
        let mut data = complete();
        data[field] = poison;
        let review = check(&data);
        assert_eq!(review.exit_code(), 3);
        assert!(!format!("{review:?}").contains("PRIVATE"));
    }
    for (field, poison) in [
        ("number", json!(0)),
        ("number", json!("1")),
        ("number", json!(1.5)),
        ("number", json!(10000)),
        ("repeat", json!(0)),
        ("side", json!("off")),
        ("outcome", json!("accepted")),
        ("command", json!("PRIVATE")),
    ] {
        let mut data = complete();
        data["results"][0][field] = poison;
        assert_eq!(check(&data).exit_code(), 3, "{field}");
    }
    let mut data = complete();
    data["cases"][0]["body"]["task"] = json!("PRIVATE : , {} \n \"\\");
    assert_eq!(check(&data).exit_code(), 1);
    assert!(!format!("{:?}", check(&data)).contains("PRIVATE"));
    data["cases"][0]["body"]["task"] = json!("bad\u{202e}control");
    assert_eq!(check(&data).exit_code(), 3);

    let duplicate = br#"{"format":"PRIVATE","fo\u0072mat":"myskills.review/v1"}"#;
    assert_eq!(
        share::inspect(duplicate).issues[0].problem,
        Problem::DuplicateKey
    );
    let mut overflow = sample();
    overflow["results"] = Value::Array(vec![Value::Null; 801]);
    assert_eq!(check(&overflow).issues[0].problem, Problem::TooLarge);
    for raw in [&b"not json PRIVATE"[..], &b"[[]]"[..], &b"\xff"[..]] {
        let review = share::inspect(raw);
        assert_eq!(review.exit_code(), 3);
        assert!(review.rows.is_empty());
        assert!(!format!("{review:?}").contains("PRIVATE"));
    }
    assert_eq!(
        share::inspect(&vec![b' '; share::MAX_BYTES + 1]).issues[0].problem,
        Problem::TooLarge
    );
    assert_eq!(
        share::inspect(b"[[[[[[[[[0]]]]]]]]]").issues[0].problem,
        Problem::TooLarge
    );
}

#[test]
fn a_plan_can_omit_every_body_but_prompt_bodies_must_include_both_sides() {
    let mut data = complete();
    data["comparison"] = json!("prompt");
    assert_eq!(check(&data).exit_code(), 3);
    for case in data["cases"].as_array_mut().unwrap() {
        case["body"]["candidateTask"] = json!("Another instruction.");
    }
    assert_eq!(check(&data).exit_code(), 1);
    for case in data["cases"].as_array_mut().unwrap() {
        case.as_object_mut().unwrap().remove("body");
    }
    let review = check(&data);
    assert!(review.cases.iter().all(|c| c.body.is_none()));
    assert_eq!(review.exit_code(), 1);
}
