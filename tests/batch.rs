//! Exercise the public lab interface without discovering or invoking any CLI.
use anyhow::Result;
use myskills::{
    catalog::{fingerprint, text},
    lab::{self, batch},
    lab_agent,
};
use serde_json::{Value as V, json};
use std::{fs, sync::atomic::AtomicBool};

struct Lab {
    tmp: tempfile::TempDir,
    skills: Vec<V>,
    case: V,
}
impl Lab {
    fn new() -> Result<Self> {
        let tmp = tempfile::tempdir()?;
        let mut skills = Vec::new();
        for (id, scope) in [("base", "个人"), ("draft", "草稿")] {
            let dir = tmp.path().join(id);
            fs::create_dir(&dir)?;
            fs::write(
                dir.join("SKILL.md"),
                format!("---\nname: test\ndescription: verify\n---\n{id} instructions"),
            )?;
            let version = fingerprint(&dir);
            skills.push(json!({"id":id,"slug":"test","version":version,"locations":[{"scope":scope,"agent":"Codex",
                "path":dir,"target":dir.canonicalize()?,"version":version}]}));
        }
        let mut l = Self {
            tmp,
            skills,
            case: V::Null,
        };
        let saved = l.call(
            "save",
            json!({"name":"Check","task":"task A","candidateTask":"task B","rule":"验收条件"}),
        )?;
        l.case = saved["case"]["uid"].clone();
        l.call("freeze", json!({"uid":l.case,"rev":1,"reviewed":true}))?;
        Ok(l)
    }
    fn call(&self, action: &str, mut body: V) -> Result<V> {
        body["id"] = json!("base");
        lab::handle(action, &body, self.tmp.path(), &self.skills)
    }
    fn args(&self) -> V {
        json!({"name":"verify","agents":["Codex"],"model":lab_agent::MODEL,
            "environment":lab_agent::ENVIRONMENT,"version":self.skills[0]["version"],
            "cases":[self.case],"repeat":1,"timeout":45,"batch":true})
    }
}

#[test]
fn ordinary_workflow_requires_an_explicit_exclusive_selection() -> Result<()> {
    let f = Lab::new()?;
    let mut body = f.args();
    body["agents"] = json!(["FreeHand"]);
    assert!(f.call("plan", body.clone()).is_err());
    body["workflow"] = json!(true);
    body["question"] = json!("workflow");
    let plan = f.call("plan", body.clone())?;
    let uid = text(&plan["plan"]["uid"]);
    let q = batch::prepare(f.tmp.path(), &f.skills, "base", uid, &[])?;
    assert_eq!(q.slots.len(), 2);
    assert_eq!(q.plan["workflow"], true);
    assert_eq!(q.plan["environment"], lab_agent::WORKFLOW);
    assert!(q.run_one(0, &AtomicBool::new(false)).is_err());
    assert!(q.grade(0, "pass", "without answer").is_err());
    for a in [json!(["FreeHand", "Codex"]), json!(["Pi"])] {
        body["agents"] = a;
        assert!(f.call("plan", body.clone()).is_err());
    }
    let s = f.call("status", json!({}))?;
    assert_eq!(s["plans"][0]["batch"], true);
    assert_eq!(s["plans"][0]["workflow"], true);
    assert_eq!(s["plans"][0]["question"], "workflow");
    assert_eq!(s["plans"][0]["done"], false);
    let data = f.call("export", json!({"uid":uid}))?;
    assert!(
        f.call(
            "import",
            json!({"uid":uid,"data":data,"localInputs":q.inputs,"confirm":true})
        )
        .is_err()
    );
    q.grade(0, "unknown", "未执行")?;
    assert!(q.finish().is_err());
    q.grade(1, "unknown", "未执行")?;
    let final_report = q.finish()?;
    assert_eq!(final_report["scores"][0]["valid"], 0);
    assert_eq!(final_report, f.call("report", json!({"uid":uid}))?);
    assert!(q.finish().is_err());
    Ok(())
}

#[test]
fn local_questions_build_their_own_inputs_and_cannot_claim_natural_selection() -> Result<()> {
    let f = Lab::new()?;
    for question in ["package", "selection", "workflow", "other"] {
        let mut body = f.args();
        body["question"] = json!(question);
        assert!(f.call("plan", body).is_err());
    }
    for question in ["version", "prompt", "instruction"] {
        let mut body = f.args();
        body["question"] = json!(question);
        body["candidateId"] = f.skills[1]["id"].clone();
        body["candidateVersion"] = f.skills[1]["version"].clone();
        let p = f.call("plan", body)?;
        let q = batch::prepare(
            f.tmp.path(),
            &f.skills,
            "base",
            text(&p["plan"]["uid"]),
            &[],
        )?;
        assert_eq!(q.plan["question"], question);
        assert!(q.inputs.iter().all(|s| !s.contains("验收条件")));
        assert!(q.inputs[0].contains("task A"));
        assert_eq!(
            q.inputs[0].contains("base instructions"),
            question != "instruction"
        );
        assert_eq!(
            q.inputs[1].contains("draft instructions"),
            question == "version"
        );
        assert_eq!(q.inputs[1].contains("task B"), question == "prompt");
        assert_ne!(q.inputs[0], q.inputs[1]);
    }
    Ok(())
}

#[test]
fn external_measurements_are_bounded_and_cannot_assert_native_origin() -> Result<()> {
    let f = Lab::new()?;
    let mut body = f.args();
    body["batch"] = json!(false);
    body["model"] = json!("external-model");
    body["environment"] = json!("independent copies");
    body["question"] = json!("selection");
    let p = f.call("plan", body)?;
    let uid = &p["plan"]["uid"];
    let mut file = f.call("export", json!({"uid":uid}))?;
    for row in file["trials"].as_array_mut().unwrap() {
        row["isolated"] = json!(true);
        row["loaded"] = json!(row["mode"] == "on");
        row["outcome"] = json!("pass");
        row["evidence"] = json!("artifacts checked");
        row["cliVersion"] = json!("1.2.3");
        row["modelActual"] = json!("test-model");
        row["environmentId"] = json!("sandbox");
        row["configDigest"] = json!("frozen");
        row["inputHash"] = json!("test-input");
        row["skillSet"] = json!("test");
        row["tokens"] = json!(500);
        row["costUsd"] = json!(0.25);
        row["started"] = json!(1800000000);
        row["origin"] = json!("local");
        row["input"] = json!({"sha256":"FORGED_INPUT"});
        row["response"] = json!("DO_NOT_RETAIN");
    }
    for (key, bad) in [
        ("modelActual", json!("/Users/private/settings")),
        ("configDigest", json!("token=private")),
        ("cliVersion", json!("x".repeat(2048))),
        ("costUsd", json!(-0.1)),
        ("tokens", json!(1.2)),
    ] {
        let mut altered = file.clone();
        altered["trials"][0][key] = bad;
        assert!(
            f.call("import", json!({"uid":uid,"data":altered})).is_err(),
            "{key}"
        );
    }
    let mut ordinary = file.clone();
    ordinary["trials"][0]["workflow"] = json!(true);
    let preview = f.call("import", json!({"uid":uid,"data":ordinary}))?;
    assert_eq!(preview["scores"][0]["valid"], 0);
    let r = f.call("import", json!({"uid":uid,"data":file,"confirm":true}))?;
    let on = &r["pairs"][0]["on"];
    assert_eq!(on["origin"], "external");
    assert_eq!(on["tokens"], 500);
    assert_eq!(on["costUsd"], 0.25);
    assert_eq!(on["modelActual"], "test-model");
    assert_eq!(on["inputHash"], "test-input");
    assert!(on["input"].is_null());
    assert!(!r.to_string().contains("DO_NOT_RETAIN"));
    assert_eq!(f.call("report", json!({"uid":uid}))?, r);
    Ok(())
}
