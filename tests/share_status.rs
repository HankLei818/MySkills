use myskills::share::{self, Problem, Status};
use serde_json::{Value, json};

fn check(data: &Value, expected: u8) -> share::Review {
    let compact = serde_json::to_vec(data).unwrap();
    let pretty = serde_json::to_vec_pretty(data).unwrap();
    let a = share::inspect(&compact);
    let b = share::inspect(&pretty);
    assert_eq!(a, b);
    assert_eq!(a.summary(), b.summary());
    assert_eq!(a.exit_code(), expected);
    assert_eq!(a.summary()["exitCode"], expected);
    a
}

#[test]
fn format_error_takes_priority_without_hiding_missing_rows_or_regressions() {
    let mut data: Value = serde_json::from_str(share::sample()).unwrap();
    let incomplete = check(&data, 2);
    assert_eq!(incomplete.summary()["regressions"], json!([2]));
    assert_eq!(incomplete.summary()["incomplete"], json!([3]));
    let duplicate = data["results"][0].clone();
    data["results"].as_array_mut().unwrap().push(duplicate);
    let invalid = check(&data, 3);
    let summary = invalid.summary();
    assert_eq!(summary["counts"]["missing"], 1);
    assert_eq!(summary["counts"]["regressions"], 1);
    assert_eq!(summary["counts"]["invalid"], 1);
    assert!(invalid.issues.iter().any(|i| i.problem == Problem::Missing));
    assert!(
        invalid
            .issues
            .iter()
            .any(|i| i.problem == Problem::DuplicateResult)
    );
    data["results"][5] =
        json!({"number":3,"repeat":1,"client":1,"side":"candidate","outcome":"pass"});
    let regression = check(&data, 1);
    assert_eq!(regression.numbers(Status::Regression), [2]);
    data["results"][3]["outcome"] = json!("pass");
    let clean = check(&data, 0);
    assert!(clean.issues.is_empty());
    assert_eq!(clean.counts.improved, 1);
    assert_eq!(clean.counts.same, 2);
    assert_eq!(clean.summary()["regressions"], json!([]));
}

#[test]
fn maximum_plan_counts_each_pair_without_listing_a_case_more_than_once() {
    let cases = (1..=40)
        .rev()
        .map(|n| json!({"number":n*13}))
        .collect::<Vec<_>>();
    let mut results = vec![];
    for c in &cases {
        for client in 1..=2 {
            for repeat in 1..=5 {
                for (side, outcome) in [("candidate", "timeout"), ("baseline", "pass")] {
                    results.push(json!({"number":c["number"],"client":client,"repeat":repeat,"side":side,"outcome":outcome}));
                }
            }
        }
    }
    let data = json!({"format":share::FORMAT,"comparison":"version","clients":2,"repeats":5,"cases":cases,"results":results});
    let review = check(&data, 1);
    assert_eq!(review.counts.pairs, 400);
    assert_eq!(review.counts.regressions, 400);
    assert_eq!(
        review.summary()["regressions"].as_array().unwrap().len(),
        40
    );
    assert_eq!(review.numbers(Status::Regression)[0], 520);
    assert_eq!(review.numbers(Status::Regression)[39], 13);
    assert_eq!(review.rows, check(&review.package(&[]).unwrap(), 1).rows);
}
