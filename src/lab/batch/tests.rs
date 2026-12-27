use super::*;
use crate::lab_agent::{ENVIRONMENT, MODEL};
use std::cell::Cell;

struct Fixture {
    root: tempfile::TempDir,
    skills: Vec<V>,
    uid: String,
}
impl Fixture {
    fn new(workflow: bool) -> Result<Self> {
        let (root, skills, _, _) = lab_agent::tests::fixture(SWITCH)?;
        let mut f = Self {
            root,
            skills,
            uid: String::new(),
        };
        let mut cases = vec![];
        for task in ["verify", "draft", "denied"] {
            let c = f.call(
                "save",
                json!({"task":task,"name":task,"rule":"KEEP_THIS_RUBRIC_PRIVATE"}),
            )?;
            let uid = &c["case"]["uid"];
            f.call("freeze", json!({"uid":uid,"rev":1,"reviewed":true}))?;
            cases.push(uid.clone());
        }
        let agents = if workflow {
            json!(["FreeHand"])
        } else {
            json!(["Codex", "Pi"])
        };
        let p = f.call(
            "plan",
            json!({"name":"matrix","model":MODEL,"environment":ENVIRONMENT,
            "agents":agents,"workflow":workflow,"cases":cases,"repeat":2,"timeout":60,
            "version":f.skills[0]["version"]}),
        )?;
        f.uid = value(&p["plan"]["uid"]).to_owned();
        Ok(f)
    }
    fn call(&self, action: &str, mut body: V) -> Result<V> {
        body["id"] = json!("old");
        if !matches!(action, "freeze" | "save") {
            body["uid"] = json!(self.uid);
        }
        super::super::handle(action, &body, self.root.path(), &self.skills)
    }
    fn open(&self) -> Result<Batch> {
        prepare(self.root.path(), &self.skills, "old", &self.uid, &[])
    }

    fn version_pair() -> Result<Self> {
        let mut f = Self::new(false)?;
        let status = f.call("status", json!({}))?;
        let ids = list(&status["cases"])
            .iter()
            .filter(|c| matches!(value(&c["name"]), "verify" | "draft"))
            .map(|c| value(&c["uid"]))
            .collect::<Vec<_>>();
        assert_eq!(ids.len(), 2);
        let mut plan = json!({
            "name":"Version check", "model":MODEL, "environment":ENVIRONMENT,
            "comparison":VERSION, "agents":["Codex"], "cases":ids, "repeat":2, "timeout":60,
            "caseRoles":{(ids[0]):"fix",(ids[1]):"guard"},
            "version":f.skills[0]["version"], "candidateId":"draft",
            "candidateVersion":f.skills[1]["version"]
        });
        for invalid in [json!(0), json!(9), json!(-1), json!("3")] {
            plan["batchLimit"] = invalid;
            assert!(f.call("plan", plan.clone()).is_err());
        }
        plan["batchLimit"] = json!(3);
        f.uid = value(&f.call("plan", plan)?["plan"]["uid"]).to_owned();
        Ok(f)
    }
}

#[test]
fn a_cancelled_preview_then_three_and_five_requests_never_resend() -> Result<()> {
    let f = Fixture::version_pair()?;
    let stop = AtomicBool::new(true);
    let queue = f.open()?;
    assert_eq!(queue.plan["batchLimit"], 3);
    let first = queue.approval(3)?;
    assert_eq!(first.order(), [0, 1, 2]);
    assert_eq!(first.budget(), budget(2, 1, 2, 3));
    assert_eq!((first.budget().now, first.budget().remaining), (3, 5));
    assert!(queue.approval(0).is_err());
    assert!(queue.approval(9).is_err());
    assert!(queue.simulate(0, &stop, "not sent").is_err());
    assert_eq!(f.open()?.budget(0).processed, 0);
    stop.store(false, Ordering::Release);
    assert_eq!(first, f.open()?.approval(3)?);
    for &index in first.order() {
        queue.simulate(index, &stop, "answer")?;
    }
    let resumed = f.open()?;
    let state = resumed.budget(3);
    assert_eq!((state.processed, state.sent, state.pending), (3, 3, 5));
    assert_eq!(
        resumed.budget(3usize.saturating_sub(state.processed)).now,
        0
    );
    assert_ne!(resumed.approval(3)?, first);
    assert!(resumed.simulate(0, &stop, "retry").is_err());
    let last = resumed.approval(5)?;
    assert_eq!(last.order(), [3, 4, 5, 6, 7]);
    for &index in last.order() {
        resumed.simulate(index, &stop, "answer")?;
    }
    let finished = f.open()?;
    let state = finished.budget(8);
    assert_eq!(
        (
            state.processed,
            state.sent,
            state.pending,
            state.now,
            state.remaining
        ),
        (8, 8, 0, 0, 0)
    );
    assert!(finished.approval(1).is_err());
    Ok(())
}

#[test]
fn approval_binds_model_draft_mode_outgoing_fields_execution_order_and_limit() -> Result<()> {
    let f = Fixture::version_pair()?;
    let queue = f.open()?;
    let first = queue.approval(3)?;
    assert_ne!(first, queue.approval(2)?);
    for key in [
        "model",
        "candidateId",
        "candidateVersion",
        "execution",
        "recipe",
        "environment",
    ] {
        let mut changed = queue.clone();
        changed.plan[key] = json!("new value");
        assert!(changed.approval(3).is_err(), "{key}");
    }
    let mut changed = queue.clone();
    changed.inputs[2].push_str(" UNAPPROVED");
    assert!(changed.approval(3).is_err());
    let mut changed = queue.clone();
    changed.slots.swap(1, 2);
    assert!(changed.approval(3).is_err());
    let mut changed = queue.clone();
    changed.runners.insert(
        "Codex".into(),
        (
            Agent {
                kind: Kind::Codex,
                path: PathBuf::from("fake-cli"),
            },
            "new-identity".into(),
        ),
    );
    assert_ne!(first, changed.approval(3)?);
    assert!(!format!("{first:?}").contains("KEEP_THIS_RUBRIC_PRIVATE"));
    Ok(())
}

#[test]
fn matrix_records_exact_inputs_and_restarts_without_repeating_or_storing_answers() -> Result<()> {
    let f = Fixture::new(false)?;
    let queue = f.open()?;
    let stop = AtomicBool::new(false);
    assert_eq!(queue.inputs.len(), 24);
    assert_eq!(queue.plan["slotCount"], 24);
    assert_eq!(queue.slots[0]["mode"], "off");
    assert_eq!(queue.slots[4]["mode"], "on");
    assert_eq!(queue.inputs[0], queue.inputs[2]);
    assert_eq!(queue.inputs[1], queue.inputs[3]);
    assert_ne!(queue.inputs[0], queue.inputs[8]);
    assert!(!f.root.path().join("lab-run.lock").exists());
    let sent = Cell::new(0);
    for (i, slot) in queue.slots.iter().enumerate() {
        assert_eq!(slot["index"], i);
        let answer=queue.execute(i,&stop,"test-cli",|input,timeout,workflow|{
            assert!(!workflow);
            assert_eq!(timeout,Duration::from_secs(60));
            assert_eq!(input,queue.inputs[i]);
            for hidden in ["KEEP_THIS_RUBRIC_PRIVATE","do-not-send","/home/test","PRIVATE_ID"]{assert!(!input.contains(hidden));}
            sent.set(sent.get()+1);
            Ok(("LOCAL_REPLY_DO_NOT_RETAIN".into(),json!({"tokens":40,"inputTokens":22,"outputTokens":18,"cached":5,
                "costUsd":0.01,"modelActual":slot["agent"],"configDigest":"test","environmentId":"same",
                "cliVersion":"1.2.0","elapsedMs":40,"toolsObserved":false,"private":"REJECT_ARBITRARY_FIELDS"})))
        })?;
        assert_eq!(answer, "LOCAL_REPLY_DO_NOT_RETAIN");
        let latest = f.open()?;
        assert_eq!(latest.slots[i]["status"], "answered");
        assert_eq!(
            latest.slots[i]["input"]["sha256"],
            latest.slots[i]["previewHash"]
        );
        assert_eq!(latest.slots[i]["loaded"], V::Null);
        assert_eq!(latest.slots[i]["origin"], "local");
        assert_eq!(latest.slots[i]["input"]["clipped"], slot["mode"] == "on");
        assert!(latest.simulate(i, &stop, "duplicate").is_err());
        assert!(latest.grade(i, "pass", "").is_err());
        latest.grade(
            i,
            if slot["mode"] == "on" { "pass" } else { "fail" },
            "核对样例",
        )?;
        assert!(queue.grade(i, "pass", "stale").is_err());
    }
    assert_eq!(sent.get(), 24);
    let report = f.open()?.finish()?;
    assert_eq!(report["source"], "本机实测");
    assert_eq!(report["pairs"].as_array().unwrap().len(), 12);
    for score in list(&report["scores"]) {
        assert_eq!(score["valid"], 6);
        assert_eq!(score["usage"]["tokens"]["total"], 480);
    }
    assert_eq!(report, f.call("report", json!({}))?);
    assert!(f.open().is_err());
    assert!(queue.simulate(0, &stop, "duplicate").is_err());
    assert_eq!(f.call("inputs", json!({}))?["inputs"], json!(queue.inputs));
    let repeat = f.call("repeat", json!({}))?;
    let next = prepare(
        f.root.path(),
        &f.skills,
        "old",
        value(&repeat["plan"]["uid"]),
        &[],
    )?;
    assert_eq!(next.inputs, queue.inputs);
    assert!(next.slots.iter().all(|r| r["status"] == "pending"));
    let file = fs::read(f.root.path().join("lab.sqlite3"))?;
    for secret in [
        b"LOCAL_REPLY_DO_NOT_RETAIN".as_slice(),
        b"REJECT_ARBITRARY_FIELDS",
    ] {
        assert!(!file.windows(secret.len()).any(|v| v == secret));
    }
    Ok(())
}

#[test]
fn crash_or_inflight_call_never_turns_into_pending_and_must_be_resolved() -> Result<()> {
    let f = Fixture::new(false)?;
    let q = f.open()?;
    let stop = AtomicBool::new(false);
    assert!(q.finish().is_err());
    let mut db = storage::open(&q.archive.data, false)?;
    {
        let _lease = Lease::take(&q.archive.data)?;
        q.archive.claim(&mut db, 0, "fixture", &stop)?;
        assert!(q.simulate(0, &stop, "race").is_err());
        assert!(q.grade(0, "unknown", "racing").is_err());
    }
    let reopened = f.open()?;
    assert_eq!(reopened.slots[0]["status"], "running");
    let budget = reopened.budget(3);
    assert_eq!((budget.uncertain, budget.pending, budget.now), (1, 23, 0));
    assert!(reopened.approval(3).is_err());
    assert!(reopened.simulate(0, &stop, "retry").is_err());
    assert!(reopened.simulate(1, &stop, "skip").is_err());
    assert!(reopened.grade(0, "pass", "invented answer").is_err());
    reopened.grade(0, "unknown", "运行时中断，结果不明")?;
    assert!(reopened.simulate(0, &stop, "retry").is_err());
    reopened.simulate(1, &stop, "response")?;
    let paused = f.open()?;
    assert_eq!(paused.slots[0]["errorKind"], "interrupted");
    assert_eq!(paused.slots[1]["status"], "answered");
    paused.grade(1, "unknown", "未保留回答")?;
    for i in 2..24 {
        paused.grade(i, "unknown", "主动跳过")?;
    }
    let recorded = f.open()?.budget(24);
    assert_eq!(
        (
            recorded.processed,
            recorded.sent,
            recorded.uncertain,
            recorded.cancelled,
            recorded.pending
        ),
        (24, 1, 1, 22, 0)
    );
    let report = paused.finish()?;
    assert_eq!(report["pairs"][1]["on"]["sent"], false);
    assert!(report["pairs"][1]["on"]["input"].is_null());
    assert_eq!(report["scores"][0]["valid"], 0);
    let partial = f.call("inputs", json!({}))?;
    assert!(partial["inputs"][0].is_null());
    assert_eq!(partial["inputs"][1], q.inputs[1]);
    assert!(partial["inputs"][2].is_null());
    assert!(f.call("repeat", json!({})).is_err());
    Ok(())
}

#[test]
fn timeout_login_cancellation_and_discovery_failures_are_separate_terminal_results() -> Result<()> {
    let f = Fixture::new(false)?;
    let q = f.open()?;
    let stop = AtomicBool::new(true);
    assert!(q.simulate(0, &stop, "not sent").is_err());
    assert_eq!(f.open()?.slots[0]["status"], "pending");
    stop.store(false, Ordering::Release);
    let failures = [
        (anyhow::anyhow!("服务超时"), "timeout"),
        (ConnectionFailure::Login.into(), "login"),
        (ConnectionFailure::Missing.into(), "discovery"),
        (ConnectionFailure::Transport.into(), "transport"),
        (anyhow::anyhow!("已取消"), "cancelled"),
        (anyhow::anyhow!("检测到工具调用"), "tool"),
        (anyhow::anyhow!("PRIVATE_CLI_MESSAGE"), "environment"),
    ];
    for (i, (err, kind)) in failures.into_iter().enumerate() {
        let error = q
            .execute(i, &stop, "fixture", |_, _, _| Err(err))
            .unwrap_err();
        assert!(!error.to_string().contains("PRIVATE_CLI_MESSAGE"));
        let latest = f.open()?;
        assert_eq!(latest.slots[i]["status"], "missing");
        assert_eq!(latest.slots[i]["errorKind"], kind);
        assert!(latest.simulate(i, &stop, "retry").is_err());
    }
    assert!(
        q.execute(7, &stop, "fixture", |_, _, _| {
            stop.store(true, Ordering::Release);
            Ok(("discard".into(), json!({})))
        })
        .is_err()
    );
    assert_eq!(f.open()?.slots[7]["errorKind"], "cancelled");
    let state = f.open()?.budget(24);
    assert_eq!(
        (state.processed, state.uncertain, state.sent, state.pending),
        (8, 7, 1, 16)
    );
    assert_eq!(
        f.open()?.budget(8usize.saturating_sub(state.processed)).now,
        0
    );
    Ok(())
}

#[test]
fn ordinary_workflow_stays_separate_and_unobserved_loading_stays_unknown() -> Result<()> {
    let f = Fixture::new(true)?;
    let q = f.open()?;
    assert_eq!(q.plan["workflow"], true);
    assert_eq!(q.inputs.len(), 12);
    let stop = AtomicBool::new(false);
    for i in 0..12 {
        q.execute(i, &stop, "freehand-fixture", |input, _, workflow| {
            assert!(workflow);
            assert!(input.starts_with("普通工作流"));
            Ok((
                "普通回答".into(),
                json!({"workflow":true,"isolated":false,"toolsObserved":true}),
            ))
        })?;
        q.grade(i, "pass", "符合")?;
    }
    let report = q.finish()?;
    assert_eq!(report["workflowPassed"], 12);
    assert_eq!(report["scores"][0]["valid"], 0);
    assert_eq!(report["pairs"][0]["on"]["isolated"], false);
    assert_eq!(report["pairs"][0]["on"]["loaded"], V::Null);
    assert_eq!(report["pairs"][0]["on"]["toolsObserved"], true);
    Ok(())
}

#[test]
fn stale_cli_mutated_inputs_or_file_changes_are_rejected_before_send() -> Result<()> {
    let f = Fixture::new(false)?;
    let q = f.open()?;
    let stop = AtomicBool::new(false);
    let mut tampered = q.clone();
    tampered.inputs[0].push('!');
    assert!(tampered.simulate(0, &stop, "wrong").is_err());
    tampered = q.clone();
    tampered.slots[0]["case"] = json!("other");
    assert!(tampered.simulate(0, &stop, "wrong").is_err());
    tampered = q.clone();
    tampered.plan["workflow"] = json!(true);
    assert!(tampered.simulate(0, &stop, "wrong").is_err());
    q.simulate(0, &stop, "answer")?;
    assert!(
        q.execute(1, &stop, "another-cli", |_, _, _| panic!("CLI changed"))
            .is_err()
    );
    assert_eq!(f.open()?.slots[1]["status"], "pending");
    fs::write(f.root.path().join("old/SKILL.md"), "changed")?;
    assert!(
        q.execute(1, &stop, "fixture", |_, _, _| panic!("baseline changed"))
            .is_err()
    );
    Ok(())
}
