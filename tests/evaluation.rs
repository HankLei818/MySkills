use anyhow::Result;
use myskills::{
    evaluation::{compare, from_file, validate},
    store::Dataset,
};
use serde_json::{Value as V, json};
use std::fs;

fn sample() -> Dataset {
    Dataset {
        skills: vec![
            json!({"id":"local","slug":"daily-pdf","version":"one","desc":"Extract a PDF table","locations":[{"agent":"Codex","scope":"个人"}]}),
            json!({"id":"draft","slug":"sheet-data","version":"draft","desc":"sheet data","locations":[{"agent":"草稿","scope":"草稿"}]}),
            json!({"id":"off","slug":"secret-pdf","version":"old","archived":true,"locations":[{"agent":"Codex","scope":"个人"}]}),
        ],
        ..Default::default()
    }
}
fn cases() -> Vec<V> {
    vec![
        json!({"query":"extract daily-pdf","agent":"Codex","expected":["daily-pdf"],"available":{"daily-pdf":false},"before":10}),
        json!({"query":"qqzyxx","agent":"Codex","expected":[]}),
        json!({"query":"sheet","agent":"Pi","expected":null}),
    ]
}
#[test]
fn paired_denominators_exclude_unknowns_and_keep_unavailable_distinct() -> Result<()> {
    let ds = sample();
    let data = cases();
    let r = compare(&ds, &data)?;
    assert_eq!(
        (
            r["positive"].as_u64(),
            r["negative"].as_u64(),
            r["unknown"].as_u64()
        ),
        (Some(1), Some(1), Some(1))
    );
    assert_eq!(r["cutoffCases"], 1);
    assert_eq!(r["default"], "keyword");
    assert_eq!(r["modelRequests"], 0);
    assert_eq!(r["baseline"]["hit"], 1);
    assert_eq!(r["baseline"]["falsePositive"], 0);
    assert_eq!(r["baseline"]["availableKnown"], 1);
    assert_eq!(r["baseline"]["unavailable"], 1);
    assert_eq!(r["baseline"]["falseReady"], 1);
    assert_eq!(r["baseline"]["readyChecked"], 1);
    assert_eq!(r["baseline"]["availableUnknown"], 1);
    assert!(r["rows"][2]["oldCorrect"].is_null() && r["rows"][2]["newCorrect"].is_null());
    assert_eq!(
        ["improved", "regressed", "unchanged"]
            .iter()
            .map(|x| r[*x].as_u64().unwrap())
            .sum::<u64>(),
        2
    );
    let raw = r.to_string();
    for value in ["extract daily-pdf", "qqzyxx", "secret-pdf", "草稿"] {
        assert!(!raw.contains(value));
    }
    Ok(())
}

#[test]
fn independent_labels_cannot_change_predictions_or_train_next_queries() -> Result<()> {
    let ds = sample();
    let mut data = cases();
    let a = compare(&ds, &data)?;
    data[0]["expected"] = json!(["deliberately-unrelated"]);
    data[1]["expected"] = json!(["daily-pdf"]);
    data[0]["available"]["daily-pdf"] = json!(true);
    let b = compare(&ds, &data)?;
    for field in ["baseline", "candidate"] {
        for i in 0..3 {
            assert_eq!(a["rows"][i][field], b["rows"][i][field]);
        }
    }
    assert_eq!(b["baseline"]["hit"], 0);
    assert_eq!(b["baseline"]["falseReady"], 0);
    assert_eq!(b["negative"], 0);
    assert!(b["reason"].as_str().unwrap().contains("补充"));
    Ok(())
}

#[test]
fn heldout_file_rejects_duplicates_private_data_and_malformed_denominators() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("评测 任务.json");
    let input = cases();
    fs::write(&file, serde_json::to_vec(&input)?)?;
    assert_eq!(from_file(&file)?, input);
    assert!(validate(&[]).is_err());
    let mut duplicate = input.clone();
    duplicate.push(json!({"query":"EXTRACT  DAILY-PDF","agent":"codex","expected":[]}));
    assert!(validate(&duplicate).is_err());
    for (key, bad) in [
        ("query", json!("read /Users/tester/Documents/sensitive")),
        ("query", json!("cookie=private-data")),
        ("query", json!("a".repeat(2001))),
        ("agent", json!(" ")),
        ("before", json!(0)),
        ("before", json!(i64::MAX)),
        ("available", json!({"a":"no"})),
        ("expected", json!(false)),
        ("expected", json!([""])),
        ("answers", json!([])),
    ] {
        let mut data = input.clone();
        data[0][key] = bad;
        assert!(validate(&data).is_err(), "{key}");
    }
    let mut missing = input.clone();
    missing[0].as_object_mut().unwrap().remove("expected");
    assert!(validate(&missing).is_err());
    #[cfg(unix)]
    {
        let link = temp.path().join("link");
        std::os::unix::fs::symlink(&file, &link)?;
        assert!(from_file(&link).is_err());
    }
    fs::File::create(&file)?.set_len(1024 * 1024 + 1)?;
    assert!(from_file(&file).is_err());
    Ok(())
}
