//! Exercise the full two-engine × three-case × two-repeat × two-arm matrix.
use myskills::lab;
use serde_json::{Value as V, json};
fn fixture() -> (V, Vec<V>) {
    let plan = json!({"agents":["Codex","Pi"],"repeat":2,"question":"selection",
      "cases":[{"uid":"verify"},{"uid":"draft"},{"uid":"denied"}]});
    let mut rows = vec![];
    for task in ["verify", "draft", "denied"] {
        for repeat in [1, 2] {
            for agent in ["Codex", "Pi"] {
                for arm in if repeat == 1 {
                    ["off", "on"]
                } else {
                    ["on", "off"]
                } {
                    let status = match task {
                        "verify" => arm == "on",
                        "denied" => arm == "off",
                        _ => true,
                    };
                    rows.push(json!({"agent":agent,"case":task,"repeat":repeat,"mode":arm,
                        "outcome":if status{"pass"}else{"fail"},"loaded":arm=="on","isolated":true,
                        "modelActual":agent,"environmentId":"same","configDigest":agent,"elapsedMs":500,
                        "costUsd":0.75,"tokens":20,"origin":"external"}));
                }
            }
        }
    }
    (plan, rows)
}
#[test]
fn common_denominator_drops_pollution_absence_and_drift() {
    let (plan, mut rows) = fixture();
    let perfect = lab::report(&plan, &rows);
    assert_eq!(perfect["positions"], 24);
    assert_eq!(perfect["modelAligned"], false);
    assert!(perfect["conclusion"].as_str().unwrap().contains("组合"));
    for score in perfect["scores"].as_array().unwrap() {
        assert_eq!(score["valid"], 6);
        assert_eq!(score["improved"], 2);
        assert_eq!(score["declined"], 2);
        assert_eq!(score["same"], 2);
        assert_eq!(score["observedLoads"]["yes"], 6);
    }
    rows[0]["loaded"] = json!(true);
    rows[7]["outcome"] = json!("unknown");
    rows[10]["environmentId"] = json!("mismatch");
    rows[12]["costUsd"] = V::Null;
    let report = lab::report(&plan, &rows);
    for score in report["scores"].as_array().unwrap() {
        assert_eq!(score["valid"], 3);
        assert_eq!(score["cases"], 2);
        assert_eq!(score["matched"]["tokens"]["pairs"], 3);
        assert_eq!(score["deltaPp"], -50.);
        assert_eq!(score["improved"], 0);
        assert_eq!(score["declined"], 2);
        assert_eq!(score["same"], 1);
    }
    assert_eq!(report["scores"][1]["missing"], 1);
    assert_eq!(report["scores"][0]["matched"]["costUsd"]["pairs"], 2);
    assert_eq!(report["scores"][0]["matched"]["costUsd"]["on"], 1.5);
    assert_eq!(report["scores"][0]["usage"]["costUsd"]["covered"], 5);
    assert!(
        report["pairs"][0]["issue"]
            .as_str()
            .unwrap()
            .contains("污染")
    );
    assert!(
        report["pairs"][3]["issue"]
            .as_str()
            .unwrap()
            .contains("缺测")
    );
    assert!(
        report["pairs"][5]["issue"]
            .as_str()
            .unwrap()
            .contains("环境")
    );
}
#[test]
fn actual_text_and_runtime_differences_cannot_support_a_paired_claim() {
    let (mut plan, mut rows) = fixture();
    plan["execution"] = json!("text");
    plan["batch"] = json!(true);
    for row in &mut rows {
        row["origin"] = json!("local");
        row["modelActual"] = json!("same-model");
        row["loaded"] = V::Null;
        row["injected"] = json!(row["mode"] == "on");
        row["input"] = json!({"sha256":row["mode"]});
    }
    let r = lab::report(&plan, &rows);
    assert_eq!(r["modelAligned"], true);
    assert_eq!(r["scores"][1]["valid"], 6);
    rows[2]["input"]["sha256"] = json!("different");
    rows[5]["configDigest"] = json!("other");
    rows[9]["toolsObserved"] = json!(true);
    rows[14]["origin"] = json!("external");
    rows[18]["modelActual"] = json!("other");
    rows[20]["input"] = V::Null;
    let r = lab::report(&plan, &rows);
    assert_eq!(r["scores"][0]["valid"], 0);
    assert!(r["scores"][1]["off"].is_null());
    assert!(r["scores"][0]["matched"]["tokens"]["on"].is_null());
    assert!(r["scores"][1]["deltaPp"].is_null());
    assert_eq!(r["conclusion"], "暂无共同有效配对");
}
#[test]
fn ordinary_workflows_keep_their_own_samples_but_never_enter_controlled_scores() {
    let (mut plan, mut rows) = fixture();
    plan["workflow"] = json!(true);
    plan["agents"] = json!(["FreeHand"]);
    rows.retain(|r| r["agent"] == "Codex");
    for r in &mut rows {
        r["agent"] = json!("FreeHand");
        r["isolated"] = json!(false);
    }
    let r = lab::report(&plan, &rows);
    assert_eq!(r["workflowPassed"], 8);
    assert_eq!(r["positions"], 12);
    assert_eq!(r["judged"], 12);
    assert_eq!(r["scores"][0]["valid"], 0);
    assert!(r["scores"][0]["on"].is_null());
}
