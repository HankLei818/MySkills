use anyhow::Result;
use myskills::{
    catalog, lab,
    share::{self, Outcome, Problem},
};
use serde_json::{Value as V, json};
use std::fs;

fn fixture(kind: &str) -> Result<V> {
    let dir = tempfile::tempdir()?;
    let mut skills = vec![];
    for (id, scope) in [("base", "个人"), ("draft", "草稿")] {
        let root = dir.path().join(id);
        fs::create_dir(&root)?;
        fs::write(
            root.join("SKILL.md"),
            format!("---\nname: cart\ndescription: compare costs\n---\nPRIVATE {id}"),
        )?;
        let version = catalog::fingerprint(&root);
        skills.push(json!({"id":id,"slug":"cart","version":version,"locations":[{"agent":scope,"scope":scope,"version":version,"path":root}]}));
    }
    let call = |action: &str, mut body: V| {
        body["id"] = json!("base");
        lab::handle(action, &body, dir.path(), &skills)
    };
    let mut ids = vec![];
    for i in [1, 2] {
        let id = call(
            "save",
            json!({"name":"PRIVATE task title","task":format!("Question {i}"),
            "candidateTask":format!("Alternate {i}"),"rule":format!("Rule {i}")}),
        )?["case"]["uid"]
            .clone();
        call("freeze", json!({"uid":id,"rev":1,"reviewed":true}))?;
        ids.push(id);
    }
    let mut args = json!({"name":"PRIVATE report title","model":"PRIVATE model","environment":"PRIVATE environment",
        "agents":["client A","client B"],"repeat":2,"timeout":45,"cases":ids,"version":skills[0]["version"],"comparison":kind});
    if kind == lab::VERSION {
        args["candidateId"] = json!("draft");
        args["candidateVersion"] = skills[1]["version"].clone();
    }
    let uid = call("plan", args)?["plan"]["uid"].clone();
    let mut data = call("export", json!({"uid":uid}))?;
    for row in data["trials"].as_array_mut().unwrap() {
        let candidate = matches!(catalog::text(&row["mode"]), "candidate" | "on");
        row["loaded"] = json!(row["mode"] != "off");
        row["isolated"] = json!(true);
        row["outcome"] = json!(if candidate == (row["case"] == ids[0]) {
            "pass"
        } else {
            "fail"
        });
        row["evidence"] = json!("PRIVATE manual evidence");
    }
    call("import", json!({"uid":uid,"data":data,"confirm":true}))?;
    call("report", json!({"uid":uid}))
}

#[test]
fn private_report_shares_only_selected_bodies_and_round_trips_in_plan_order() -> Result<()> {
    for kind in [lab::SWITCH, lab::VERSION, lab::PROMPT] {
        let mut report = fixture(kind)?;
        report["pairs"].as_array_mut().unwrap().reverse();
        let review = share::from_report(&report)?;
        assert_eq!(
            (
                review.counts.cases,
                review.counts.pairs,
                review.counts.improved,
                review.counts.regressions
            ),
            (2, 8, 4, 4)
        );
        assert_eq!(review.rows[0].number, 1);
        assert_eq!(review.rows[2].repeat, 2);
        assert_eq!(review.rows[1].client, 2);
        assert_eq!(review.exit_code(), 1);
        let summary = review.summary();
        assert_eq!(summary["regressions"], json!([2]));
        assert!(!summary.to_string().contains("PRIVATE"));
        assert!(!summary.to_string().contains("Question"));
        assert!(!summary.to_string().contains("Rule"));
        let bare = review.package(&[])?;
        assert_eq!(bare["cases"], json!([{"number":1},{"number":2}]));
        let public = share::inspect(bare.to_string().as_bytes());
        assert_eq!(public.rows, review.rows);
        assert_eq!(public.summary(), summary);
        assert!(public.package(&[1]).is_err());
        let package = review.package(&[2])?;
        assert!(package["cases"][0].get("body").is_none());
        assert_eq!(package["cases"][1]["body"]["task"], "Question 2");
        assert_eq!(package["cases"][1]["body"]["rule"], "Rule 2");
        assert_eq!(
            package["cases"][1]["body"]["candidateTask"].is_string(),
            kind == lab::PROMPT
        );
        assert!(!package.to_string().contains("PRIVATE"));
        assert!(!package.to_string().contains("Question 1"));
        assert_eq!(review.package(&[2, 2]), Err(Problem::Case));
        assert_eq!(review.package(&[3]), Err(Problem::Case));
        assert_eq!(
            share::inspect(package.to_string().as_bytes()).summary(),
            summary
        );
    }
    Ok(())
}

#[test]
fn annotations_paths_filenames_and_titles_cannot_affect_public_bytes() -> Result<()> {
    let mut report = fixture(lab::VERSION)?;
    let before = share::from_report(&report)?;
    let secret = "/home/PRIVATE/secret.md private@example.test [PRIVATE](file:///secret)";
    report["plan"]["name"] = json!(secret);
    report["plan"]["skill"] = json!(secret);
    report["plan"]["cases"][0]["name"] = json!(secret);
    report["pairs"][1]["on"]["evidence"] = json!(secret);
    report["pairs"][0]["off"]["attachment"] = json!({"filename":secret});
    report["notes"] = json!(secret);
    report["scores"][0]["declined"] = json!(0);
    let after = share::from_report(&report)?;
    assert_eq!(before.summary(), after.summary());
    assert_eq!(before.package(&[1])?, after.package(&[1])?);
    assert!(!format!("{after:?}").contains("PRIVATE"));
    let mut v = after.package(&[1])?;
    v["cases"][0]["body"]["task"] = json!(secret);
    let untrusted = share::inspect(v.to_string().as_bytes());
    assert_eq!(untrusted.summary(), before.summary());
    assert!(!untrusted.package(&[])?.to_string().contains("PRIVATE"));
    Ok(())
}

#[test]
fn recheck_model_case_rules_and_pair_positions_before_projecting_results() -> Result<()> {
    let report = fixture(lab::VERSION)?;
    for key in [
        "version",
        "mode",
        "case",
        "agent",
        "model",
        "environment",
        "taskHash",
        "ruleHash",
    ] {
        let mut altered = report.clone();
        altered["pairs"][0]["on"][key] = json!("changed");
        assert_eq!(share::from_report(&altered), Err(Problem::Result), "{key}");
    }
    let mut altered = report.clone();
    altered["plan"]["cases"][0]["task"] = json!("changed");
    assert_eq!(share::from_report(&altered), Err(Problem::Result));
    let mut altered = report.clone();
    altered["pairs"][0] = report["pairs"][1].clone();
    assert_eq!(share::from_report(&altered), Err(Problem::DuplicateResult));
    let mut altered = report.clone();
    altered["pairs"][0]["agent"] = json!("unknown agent");
    assert_eq!(share::from_report(&altered), Err(Problem::OutOfPlan));
    let mut altered = report.clone();
    altered["pairs"][0]["off"]["modelActual"] = json!("other");
    let review = share::from_report(&altered)?;
    assert_eq!(review.exit_code(), 2);
    assert_eq!(review.rows[0].baseline, Outcome::Invalid);
    let mut altered = report;
    altered["pairs"][0]["on"] = V::Null;
    altered["pairs"].as_array_mut().unwrap().pop();
    let review = share::from_report(&altered)?;
    assert_eq!(review.counts.missing, 3);
    let saved = review.package(&[])?;
    assert_eq!(saved["results"].as_array().unwrap().len(), 13);
    assert_eq!(
        review.rows,
        share::inspect(saved.to_string().as_bytes()).rows
    );
    Ok(())
}
