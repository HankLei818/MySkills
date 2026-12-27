use myskills::share::{self, Status};
use serde_json::{Value, json};

#[test]
fn safe_markdown_uses_the_same_case_numbers_and_counts_as_the_offline_check() {
    let review = share::inspect(share::sample().as_bytes());
    let summary = review.summary();
    let md = review.markdown();
    assert_eq!(review.numbers(Status::Regression), [2]);
    assert_eq!(summary["counts"]["missing"], 1);
    assert!(md.contains("**Incomplete records**"));
    assert!(md.contains("| 3 | 3 | 1 | 0 | 0 | 1 | 1 | 0 | 1 |"));
    assert!(md.contains("| `#2` | 1 | 1 | Pass | Fail | Regression |"));
    assert!(md.contains("| `#3` | 1 | 1 | Pass | Missing | Incomplete |"));
    assert!(md.contains("candidate `missing`"));
    let mut tainted = review.clone();
    for c in &mut tainted.cases {
        let body = c.body.as_mut().unwrap();
        body.task = "[link](file:///private/SECRET) ![x](https://example.test)".to_owned();
        body.rule = "@someone | #39 <img src=x>\n # SECRET".to_owned();
    }
    assert_eq!(tainted.markdown(), md);
    let approved = tainted.package(&[1, 2, 3]).unwrap();
    assert_eq!(
        share::inspect(approved.to_string().as_bytes()).markdown(),
        md
    );
    for token in [
        "shipping", "$50", "SECRET", "@", "<", "!", "[", "file:", "http", "#39",
    ] {
        assert!(!md.contains(token), "{token}");
    }
}

#[test]
fn malicious_case_numbers_and_unknown_keys_do_not_reach_markdown_or_issue_labels() {
    let mut v: Value = serde_json::from_str(share::sample()).unwrap();
    v["cases"][0]["number"] = json!("[not-a-number](https://example.test)");
    v["results"][0]["side"] = json!("@someone");
    v["secret issue title"] = json!("<script>");
    let review = share::inspect(v.to_string().as_bytes());
    assert_eq!(review.exit_code(), 3);
    let md = review.markdown();
    assert!(md.contains("Invalid report"));
    assert!(md.contains("| `#2` |"));
    for token in [
        "not-a-number",
        "example.test",
        "@someone",
        "secret issue title",
        "<script>",
    ] {
        assert!(!md.contains(token));
        assert!(!review.summary().to_string().contains(token));
    }
}

#[test]
fn opening_lists_deduplicate_within_each_status_without_sorting_case_numbers() {
    let numbers = [47, 3, 19, 8];
    let cases: Vec<_> = numbers.iter().map(|n| json!({"number":n})).collect();
    let mut results = vec![];
    for number in numbers {
        for client in 1..=2 {
            for side in ["baseline", "candidate"] {
                let outcome = match (number, side) {
                    (47 | 3, "candidate") => "fail",
                    (19, "candidate") => "unknown",
                    _ => "pass",
                };
                results.push(json!({"number":number,"client":client,"repeat":1,
                    "side":side,"outcome":outcome}));
                if number == 8 && side == "candidate" {
                    results.push(results.last().unwrap().clone());
                }
            }
        }
    }
    let data = json!({"format":share::FORMAT,"comparison":"version","clients":2,
        "repeats":1,"cases":cases,"results":results});
    let review = share::inspect(data.to_string().as_bytes());
    let md = review.markdown();
    let (opening, detail) = md.split_once("| Cases |").unwrap();
    assert_eq!(
        opening,
        "## MySkills review\n\n**Invalid report**\n\n- **Regressions** `#47` `#3`\n- **Missing or not comparable** `#19`\n- **Invalid records** `#8`\n\n"
    );
    assert_eq!(detail.matches("| `#47` |").count(), 2);
    assert!(detail.find("| `#47` |").unwrap() < detail.find("| `#3` |").unwrap());
    let sample = share::inspect(share::sample().as_bytes()).markdown();
    assert!(sample.starts_with("## MySkills review\n\n**Incomplete records**\n\n- **Regressions** `#2`\n- **Missing or not comparable** `#3`\n\n| Cases |"));
}
