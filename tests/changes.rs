//! No network, model, real directories or application settings are used here.
use anyhow::Result;
use myskills::{
    catalog::{fingerprint, text},
    changes, lab, lab_agent,
    manage::{self, Upgrade},
    store::{Dataset, Store},
    tasks::{Part, Task},
};
use serde_json::{Value as V, json};
use std::{fs, path::Path};

const ORIGINAL: &str = "---\nname: demo\ndescription: Test\n---\nWrite a document.";
const DRAFT: &str =
    "---\nname: demo\ndescription: Test\n---\nWrite and verify the requested document.";

struct Library {
    _dir: tempfile::TempDir,
    db: Store,
    ds: Dataset,
    source: V,
    draft: V,
}
impl Library {
    fn new() -> Result<Self> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path().join("home");
        let base = home.join(".codex/skills/demo");
        fs::create_dir_all(base.join("scripts"))?;
        fs::write(base.join("SKILL.md"), ORIGINAL)?;
        fs::write(base.join("scripts/check"), "do not run")?;
        let db = Store::new(home, tmp.path().join("state"))?;
        db.inventory()?;
        let source = db.load()?.skills.remove(0);
        let id = manage::draft(&db, "demo", DRAFT, Some(&source))?;
        db.inventory()?;
        let ds = db.load()?;
        let draft = ds.skills.iter().find(|s| s["id"] == id).unwrap().clone();
        Ok(Self {
            _dir: tmp,
            db,
            ds,
            source,
            draft,
        })
    }
    fn start(&self) -> Result<V> {
        changes::start(&self.db, &self.ds, "", text(&self.source["id"]), "检查回读")
    }
    fn draft(&self) -> Result<V> {
        update(
            &self.db,
            &self.start()?,
            "draft",
            json!({"candidateId":self.draft["id"]}),
        )
    }
    fn lab(&self, action: &str, mut body: V) -> Result<V> {
        body["id"] = self.source["id"].clone();
        lab::handle(action, &body, &self.db.data, &self.ds.skills)
    }
    fn case(&self, task: &str) -> Result<V> {
        let saved = self.lab("save", json!({"task":task,"name":task,"rule":"核对产物"}))?;
        let uid = &saved["case"]["uid"];
        self.lab("freeze", json!({"uid":uid,"rev":1,"reviewed":true}))?;
        Ok(uid.clone())
    }
    fn report(&self, cases: &[(V, &str, &str)], local_text: bool) -> Result<V> {
        self.report_with_roles(cases, local_text, None)
    }
    fn report_with_roles(
        &self,
        cases: &[(V, &str, &str)],
        local_text: bool,
        roles: Option<V>,
    ) -> Result<V> {
        let ids = cases.iter().map(|(c, _, _)| c).collect::<Vec<_>>();
        let (model, environment) = if local_text {
            (lab_agent::MODEL, lab_agent::ENVIRONMENT)
        } else {
            ("test-model", "local-copy")
        };
        let mut body = json!({"name":"Pair","version":self.source["version"],"comparison":"version",
            "candidateId":self.draft["id"],"candidateVersion":self.draft["version"],"cases":ids,
            "model":model,"environment":environment,"agents":["Codex"],"repeat":1,"timeout":90});
        if let Some(roles) = roles {
            body["caseRoles"] = roles;
        }
        let plan = self.lab("plan", body)?;
        let uid = &plan["plan"]["uid"];
        let mut data = self.lab("export", json!({"uid":uid}))?;
        for row in data["trials"].as_array_mut().unwrap() {
            row["isolated"] = json!(true);
            if local_text {
                row["injected"] = json!(true);
            } else {
                row["loaded"] = json!(true);
            }
            let (_, old, new) = cases.iter().find(|(c, _, _)| *c == row["case"]).unwrap();
            row["outcome"] = json!(if row["mode"] == "baseline" {
                *old
            } else {
                *new
            });
            row["evidence"] = json!("checked result");
        }
        self.lab("import", json!({"data":data,"uid":uid,"confirm":true}))
    }
}
fn update(db: &Store, item: &V, action: &str, body: V) -> Result<V> {
    changes::update(
        db,
        text(&item["id"]),
        item["rev"].as_i64().unwrap(),
        action,
        &body,
    )
}

#[test]
fn changed_draft_and_stale_revision_require_reconfirmation() -> Result<()> {
    let f = Library::new()?;
    let start = f.start()?;
    assert_eq!(start["stage"], "pending");
    let paused = update(&f.db, &start, "pause", V::Null)?;
    assert!(update(&f.db, &start, "draft", json!({"candidateId":f.draft["id"]})).is_err());
    assert!(
        update(
            &f.db,
            &paused,
            "draft",
            json!({"candidateId":f.draft["id"]})
        )
        .is_err()
    );
    let pending = update(&f.db, &paused, "resume", V::Null)?;
    assert_eq!(pending["stage"], "pending");
    assert!(
        update(
            &f.db,
            &pending,
            "draft",
            json!({"candidateId":f.source["id"]})
        )
        .is_err()
    );
    let draft_path = Path::new(text(&f.draft["locations"][0]["path"])).join("SKILL.md");
    fs::write(&draft_path, "external edit")?;
    assert!(
        update(
            &f.db,
            &pending,
            "draft",
            json!({"candidateId":f.draft["id"]})
        )
        .is_err()
    );
    assert_eq!(fs::read_to_string(&draft_path)?, "external edit");
    assert_eq!(changes::list(&f.db)?, vec![pending]);
    fs::write(
        Path::new(text(&f.source["locations"][0]["path"])).join("SKILL.md"),
        "changed",
    )?;
    assert!(f.start().is_err());
    Ok(())
}

#[test]
fn coverage_checks_the_actual_question_and_rule_while_editing() {
    use lab::cases::{coverage, duplicate};
    use std::collections::BTreeMap;
    let pool = [
        json!({"uid":"a","name":"First","task":"Total\nRows","rule":"Keep headers","frozen":true}),
        json!({"uid":"b","name":"Renamed","task":" Total\r\nRows ","rule":"Keep headers ","frozen":true}),
        json!({"uid":"c","task":"Empty input","rule":"Keep headers","frozen":true}),
        json!({"uid":"d","task":"Total\nRows","rule":"Include totals","frozen":false}),
    ];
    assert_eq!(duplicate(&pool, "", "", "Keep headers"), None);
    assert_eq!(duplicate(&pool, "", "Total\nRows", " "), None);
    assert_eq!(duplicate(&pool, "", "Total\nRows", "Keep headers"), Some(0));
    assert_eq!(
        duplicate(&pool, "a", "Total\nRows", "Keep headers"),
        Some(1)
    );
    assert_eq!(duplicate(&pool, "b", "Total\nRows", "New rule"), None);
    let roles = BTreeMap::from([
        ("a".into(), "fix".into()),
        ("b".into(), "guard".into()),
        ("c".into(), "guard".into()),
    ]);
    let same = coverage(&pool, &["a".into(), "b".into()], &roles);
    assert_eq!(same.duplicates, [(0, 1)]);
    assert_eq!((same.fixes, same.guards), (1, 0));
    assert!(!same.ready());
    let incomplete = coverage(
        &pool,
        &["x".into(), "d".into(), "a".into()],
        &BTreeMap::new(),
    );
    assert_eq!((incomplete.missing, incomplete.unassigned), (2, 1));
    assert!(!incomplete.ready());
    assert!(coverage(&pool, &["c".into(), "a".into()], &roles).ready());
}

#[test]
fn planned_roles_cannot_turn_a_second_fix_into_a_protection_check() -> Result<()> {
    let f = Library::new()?;
    let draft = f.draft()?;
    let fix = f.case("Sum rows")?;
    let duplicate = f.case("Sum rows")?;
    let guard = f.case("Empty table")?;
    let roles = |second: &V| json!({(text(&fix)):"fix",(text(second)):"guard"});
    let run = |second: &V, a: &str, b: &str, labels| {
        f.report_with_roles(
            &[(fix.clone(), a, "pass"), (second.clone(), b, "pass")],
            false,
            Some(labels),
        )
    };
    assert!(run(&duplicate, "fail", "pass", roles(&duplicate)).is_err());
    assert!(run(&guard, "fail", "pass", roles(&duplicate)).is_err());
    assert!(run(&guard, "fail", "pass", json!({})).is_err());
    let mut invalid = roles(&guard);
    invalid[text(&guard)] = json!("fix");
    assert!(run(&guard, "fail", "pass", invalid).is_err());
    assert_eq!(f.lab("status", json!({}))?["plans"], json!([]));
    for (a, b) in [("pass", "fail"), ("fail", "fail"), ("pass", "pass")] {
        let report = run(&guard, a, b, roles(&guard))?;
        assert!(changes::assess(&[report], "Codex").is_err());
    }
    let good = run(&guard, "fail", "pass", roles(&guard))?;
    assert_eq!(good["plan"]["cases"][0]["role"], "fix");
    assert_eq!(good["plan"]["cases"][1]["role"], "guard");
    let result = update(
        &f.db,
        &draft,
        "plan",
        json!({"agent":"Codex","planUid":good["plan"]["uid"]}),
    )?;
    assert_eq!(result["fixed"], 1);
    assert_eq!(result["guards"], 1);
    assert!(
        f.lab("status", json!({}))?["cases"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["role"].is_null())
    );
    let mut bad = good["plan"].clone();
    bad["cases"][1]["role"] = json!("other");
    assert!(lab::database::record(&bad.to_string(), text(&bad["uid"]), "plan").is_err());
    Ok(())
}

#[test]
fn only_distinct_frozen_fix_and_guard_qualify_and_history_remains() -> Result<()> {
    let f = Library::new()?;
    let draft = f.draft()?;
    let fix = f.case("写入并回读")?;
    let guard = f.case("只生成草稿")?;
    let duplicate = f.case("写入并回读")?;
    for (c, first, second, reason) in [
        (guard.clone(), "pass", "fail", "退步"),
        (guard.clone(), "pass", "unknown", "无效"),
        (duplicate, "pass", "pass", "不同用例"),
        (guard.clone(), "fail", "pass", "保护"),
    ] {
        let r = f.report(&[(fix.clone(), "fail", "pass"), (c, first, second)], false)?;
        let id = &r["plan"]["uid"];
        let err = update(&f.db, &draft, "plan", json!({"agent":"Codex","planUid":id})).unwrap_err();
        assert!(err.to_string().contains(reason), "{err}");
        assert_eq!(r, f.lab("report", json!({"uid":id}))?);
    }
    let r = f.report(&[(fix, "fail", "pass"), (guard, "pass", "pass")], false)?;
    let id = &r["plan"]["uid"];
    assert!(update(&f.db, &draft, "plan", json!({"agent":"Pi","planUid":id})).is_err());
    assert!(
        update(
            &f.db,
            &draft,
            "plan",
            json!({"agent":"Codex","planUid":"missing"})
        )
        .is_err()
    );
    let validated = update(&f.db, &draft, "plan", json!({"agent":"Codex","planUid":id}))?;
    assert_eq!(validated["stage"], "validated");
    assert_eq!(validated["fixed"], 1);
    assert_eq!(validated["guards"], 1);
    assert_eq!(validated["textOnly"], false);
    let changed = manage::draft(
        &f.db,
        "demo",
        &format!("{DRAFT} Carefully."),
        Some(&f.source),
    )?;
    f.db.inventory()?;
    let replaced = update(&f.db, &validated, "draft", json!({"candidateId":changed}))?;
    assert_eq!(replaced["planUids"], json!([]));
    assert_eq!(replaced["stage"], "draft");
    assert!(
        update(
            &f.db,
            &replaced,
            "plan",
            json!({"agent":"Codex","planUid":id})
        )
        .is_err()
    );
    assert_eq!(r, f.lab("report", json!({"uid":id}))?);
    Ok(())
}

#[test]
fn two_text_reports_follow_one_confirmed_upgrade_across_restart_and_undo() -> Result<()> {
    let f = Library::new()?;
    let draft = f.draft()?;
    let r1 = f.report(&[(f.case("写入并回读")?, "fail", "pass")], true)?;
    let r2 = f.report(&[(f.case("保留草稿")?, "pass", "pass")], true)?;
    let plans = json!([r1["plan"]["uid"], r2["plan"]["uid"]]);
    assert!(
        update(
            &f.db,
            &draft,
            "plan",
            json!({"agent":"Codex","planUid":plans[0]})
        )
        .is_err()
    );
    let mut mismatch = r2.clone();
    mismatch["plan"]["environment"] = json!("elsewhere");
    assert!(changes::assess(&[r1.clone(), mismatch], "Codex").is_err());
    let v = update(
        &f.db,
        &draft,
        "plan",
        json!({"agent":"Codex","planUids":plans}),
    )?;
    assert_eq!(v["textOnly"], true);
    assert_eq!(v["planUids"], plans);
    let preview = manage::preview_adoption(&f.db, &f.source, "Codex")?;
    let adoption = manage::adopt(&f.db, &preview)?;
    assert!(update(&f.db, &v, "trial", json!({"op":adoption["op"]})).is_err());
    let ds = f.db.load()?;
    let upgrade = Upgrade::preview(&ds.skills, &ds.changes, &f.draft, "Codex").unwrap();
    let op = manage::upgrade(&f.db, &upgrade)?;
    let trial = update(&f.db, &v, "trial", json!({"op":op["op"]}))?;
    assert_eq!(trial["trialAt"], op["time"]);
    let reopened = Store::new(f.db.home.clone(), f.db.data.clone())?;
    reopened.inventory()?;
    assert_eq!(changes::list(&reopened)?, vec![trial.clone()]);
    assert!(update(&reopened, &trial, "revert", V::Null).is_err());
    let root = Path::new(text(&op["path"]));
    fs::write(root.join("SKILL.md"), "external edit")?;
    assert!(update(&reopened, &trial, "keep", V::Null).is_err());
    fs::write(root.join("SKILL.md"), DRAFT)?;
    let mut live = reopened.load()?;
    let mut fresh = event(
        trial["trialAt"].as_i64().unwrap(),
        text(&trial["candidateVersion"]),
    );
    fresh["skill"] = trial["slug"].clone();
    sample(
        &mut live,
        "new",
        "Codex",
        json!([fresh.clone(), fresh]),
        json!({"tags":trial["tags"],"first":"pass","final":"pass","evidence":"PRIVATE-EVIDENCE"}),
    );
    assert!(changes::decide(&reopened, &live, &trial, "keep", &"x".repeat(401)).is_err());
    assert!(changes::decide(&reopened, &live, &trial, "pause", "").is_err());
    let kept = changes::decide(
        &reopened,
        &live,
        &trial,
        "keep",
        "Result confirmed by test@example.org",
    )?;
    let decision = &kept["decisions"][0];
    assert_eq!(decision["action"], "keep");
    assert_eq!(decision["planUids"], plans);
    assert_eq!(decision["version"], op["version"]);
    assert_eq!(decision["op"], op["op"]);
    assert_eq!(decision["after"]["finalPass"], 1);
    assert_eq!(decision["after"]["taskIds"], json!(["new"]));
    for secret in ["test@example.org", "PRIVATE-EVIDENCE", "private transcript"] {
        assert!(!decision.to_string().contains(secret));
    }
    assert_eq!(kept["stage"], "kept");
    manage::undo(&reopened, &op)?;
    let reverted = update(&reopened, &kept, "revert", V::Null)?;
    assert_eq!(reverted["stage"], "reverted");
    assert_eq!(&reverted["decisions"][0], decision);
    assert_eq!(reverted["decisions"][1]["action"], "revert");
    assert_eq!(reverted["decisions"][1]["after"]["tasks"], 0);
    let restart = Store::new(f.db.home.clone(), f.db.data.clone())?;
    assert_eq!(
        changes::list(&restart)?[0]["decisions"],
        reverted["decisions"]
    );
    assert_eq!(reverted["planUids"], plans);
    assert_eq!(fingerprint(root), f.source["version"]);
    assert_eq!(fs::read_to_string(root.join("SKILL.md"))?, ORIGINAL);
    assert_eq!(
        fs::read_to_string(root.join("scripts/check"))?,
        "do not run"
    );
    assert_eq!(r1, f.lab("report", json!({"uid":plans[0]}))?);
    assert_eq!(r2, f.lab("report", json!({"uid":plans[1]}))?);
    Ok(())
}

fn sample(ds: &mut Dataset, id: &str, agent: &str, events: V, review: V) {
    let index = ds.sessions.len();
    ds.sessions.push(
        json!({"id":id,"agent":agent,"turns":1,"events":events,"model":"last-thread-model",
        "time":400,"elapsedMs":30,"tokens":95,"raw":"private transcript"}),
    );
    ds.tasks.items.push(Task {
        id: id.into(),
        review,
        latest: index as f64,
        parts: vec![Part {
            session: index,
            start: 1,
            end: 1,
        }],
        ..Default::default()
    });
}
fn event(time: i64, version: &str) -> V {
    json!({"turn":1,"time":time,"kind":"loaded","skill":"demo","model":"fixed","version":version,"versionSource":"injection"})
}

#[test]
fn diagnostic_pointers_are_exact_and_not_synthetic_verdicts() -> Result<()> {
    let mut f = Library::new()?;
    let ds = &mut f.ds;
    let sid = text(&f.source["id"]);
    let failure = json!({"turn":1,"skill":"demo","kind":"requested","failed":true,"model":"fixed"});
    sample(
        ds,
        "problem",
        "Codex",
        json!([{"turn":1,"skill":"other"},failure]),
        json!({"reason":"工具超时","tags":["文档"]}),
    );
    sample(
        ds,
        "reviewed",
        "Pi",
        json!([event(10, "base")]),
        json!({"final":"pass","evidence":"private acceptance","tags":["文档"]}),
    );
    sample(
        ds,
        "access",
        "Codex",
        json!([event(15, "base")]),
        json!({"final":"pass","tags":["文档"]}),
    );
    let d = changes::diagnose(ds, "problem", sid);
    assert_eq!(d["signal"]["event"], 1);
    assert_eq!(d["signal"]["sid"], "problem");
    assert_eq!(d["counter"]["sid"], "reviewed");
    assert_eq!(d["counter"]["formal"], true);
    assert!(d["cautions"].to_string().contains("环境"));
    let item = changes::start(&f.db, ds, "problem", sid, "请核对 user@example.com")?;
    assert_eq!(
        changes::start(&f.db, ds, "", sid, "从全部记录定位")?["taskId"],
        "problem"
    );
    for private in [
        "private transcript",
        "private acceptance",
        "user@example.com",
        "工具超时",
    ] {
        assert!(!item.to_string().contains(private));
    }
    ds.tasks.items[1].review = V::Null;
    let d = changes::diagnose(ds, "problem", sid);
    assert_eq!(d["counter"]["sid"], "access");
    assert_eq!(d["counter"]["formal"], false);
    assert!(text(&d["counter"]["label"]).contains("未验收"));
    sample(
        ds,
        "missing",
        "Codex",
        json!([]),
        json!({"expectations":{"demo":{"expected":"yes"}}}),
    );
    let d = changes::diagnose(ds, "missing", sid);
    assert!(d["signal"].is_null());
    assert_eq!(d["blockers"], json!([]));
    assert!(changes::start(&f.db, ds, "fake", sid, "invalid").is_err());
    Ok(())
}

#[test]
fn observations_never_backfill_versions_or_double_count_tasks() {
    let mut ds = Dataset::default();
    let item = json!({"slug":"demo","agent":"Codex","baseline":"v1","candidateVersion":"v2","trialAt":100,"revertedAt":200,"tags":["文档"]});
    let review = json!({"first":"fail","final":"pass","evidence":"verified","corrections":1,"tags":["文档"]});
    sample(
        &mut ds,
        "before",
        "Codex",
        json!([event(50, "v1"), event(51, "v1")]),
        review.clone(),
    );
    sample(
        &mut ds,
        "after",
        "Codex",
        json!([event(110, "v2")]),
        review.clone(),
    );
    sample(
        &mut ds,
        "impression",
        "Codex",
        json!([event(115, "v2")]),
        json!({"first":"pass","tags":["文档"]}),
    );
    sample(
        &mut ds,
        "old",
        "Codex",
        json!([event(130, "v1")]),
        review.clone(),
    );
    sample(
        &mut ds,
        "wrong-agent",
        "Pi",
        json!([event(110, "v2")]),
        review.clone(),
    );
    sample(
        &mut ds,
        "other-tag",
        "Codex",
        json!([event(110, "v2")]),
        json!({"tags":["查询"]}),
    );
    sample(
        &mut ds,
        "mixed",
        "Codex",
        json!([event(99, "v1"), event(110, "v2")]),
        review.clone(),
    );
    sample(
        &mut ds,
        "after-undo",
        "Codex",
        json!([event(200, "v2")]),
        review.clone(),
    );
    sample(
        &mut ds,
        "unknown",
        "Codex",
        json!([event(105, "")]),
        review.clone(),
    );
    sample(
        &mut ds,
        "missing-date",
        "Codex",
        json!([event(0, "v1")]),
        review.clone(),
    );
    let mut inferred = event(120, "v2");
    inferred["versionSource"] = json!("installed");
    sample(&mut ds, "unverified", "Codex", json!([inferred]), review);
    ds.sessions[2]["elapsedMs"] = json!(50);
    let o = changes::observe(&ds, &item);
    assert_eq!(o["before"]["tasks"], 1);
    assert_eq!(o["before"]["taskIds"], json!(["before"]));
    assert_eq!(o["before"]["tokens"]["total"], 95);
    assert_eq!(o["after"]["tasks"], 2);
    assert_eq!(o["after"]["reviewed"], 1);
    assert_eq!(o["after"]["firstPass"], 0);
    assert_eq!(o["after"]["finalPass"], 1);
    assert_eq!(o["after"]["correctionsKnown"], 1);
    assert_eq!(o["after"]["rework"], 1);
    assert_eq!(o["after"]["elapsedMs"]["median"], 40);
    assert_eq!(o["excluded"], 5);
    assert_eq!(o["otherAgentIds"], json!(["wrong-agent"]));
    assert_eq!(o["excludedIds"].as_array().unwrap().len(), 4);
    assert_eq!(
        o["unknownIds"],
        json!(["unknown", "missing-date", "unverified"])
    );
    assert_eq!(o["unknown"], 3);
    assert_eq!(o["comparable"], true);
    let mut broad = item.clone();
    broad["tags"] = json!(["文档", "编辑"]);
    ds.tasks.items[0].review["tags"] = json!(["编辑"]);
    let o = changes::observe(&ds, &broad);
    assert_eq!(o["comparable"], false);
    assert!(text(&o["message"]).contains("标签不同"));
    ds.tasks.items[0].review["tags"] = json!(["文档"]);
    ds.sessions[1]["events"][0]["model"] = json!("new-model");
    let o = changes::observe(&ds, &item);
    assert_eq!(o["modelChanged"], true);
    assert_eq!(o["comparable"], false);
    let empty = changes::observe(&Dataset::default(), &item);
    assert_eq!(empty["comparable"], false);
    assert!(empty["after"]["tokens"]["total"].is_null());
}

#[test]
fn no_new_record_for_disabled_sources_and_unrelated_drafts() -> Result<()> {
    let f = Library::new()?;
    assert!(changes::start(&f.db, &f.ds, "", text(&f.draft["id"]), "draft").is_err());
    let mut cfg = f.db.config()?;
    cfg["noDirs"] = json!(["Codex"]);
    f.db.configure(&cfg)?;
    assert!(f.start().unwrap_err().to_string().contains("停用"));
    assert!(changes::list(&f.db)?.is_empty());
    Ok(())
}

#[test]
fn selected_call_survives_another_failure_in_the_same_turn_and_rejects_replacement() -> Result<()> {
    let mut f = Library::new()?;
    let skill = text(&f.source["id"]);
    sample(
        &mut f.ds,
        "same-turn",
        "Codex",
        json!([
            {"skill":"demo","turn":1,"line":3,"kind":"requested","failed":true},
            {"skill":"demo","turn":1,"line":7,"kind":"loaded","source":"native_tool"}
        ]),
        json!({"first":"fail","final":"fail","reason":"缺步骤","evidence":"Private evidence"}),
    );
    let origin = changes::Origin::from_event(&f.ds.sessions[0], 1).unwrap();
    let diag = changes::diagnose_at(&f.ds, "same-turn", skill, Some(&origin));
    assert_eq!(diag["signal"]["event"], 1);
    let save = |ds: &Dataset| {
        changes::start_at(
            &f.db,
            ds,
            "same-turn",
            skill,
            "Check the result",
            Some(&origin),
        )
    };
    let item = save(&f.ds)?;
    assert_eq!(item["signal"], diag["signal"]);
    assert_eq!(
        changes::Origin::from_pointer(&item["signal"]),
        Some(origin.clone())
    );
    let persisted = changes::list(&f.db)?;
    assert!(!json!(persisted).to_string().contains("Private evidence"));
    assert!(!json!(persisted).to_string().contains("private transcript"));
    f.ds.retained.insert("same-turn".to_owned());
    assert!(save(&f.ds).is_err());
    f.ds.retained.clear();
    f.ds.sessions[0]["events"][1]["line"] = json!(8);
    assert!(save(&f.ds).is_err());
    assert_eq!(changes::list(&f.db)?, persisted);
    Ok(())
}

#[test]
fn only_a_new_task_with_a_confirmed_load_counts_as_trial_use() {
    let mut ds = Dataset::default();
    let item = json!({"taskId":"source","slug":"demo","agent":"Codex","baseline":"v1","candidateVersion":"v2","trialAt":100});
    for id in ["source", "continued", "read", "joined", "new"] {
        sample(&mut ds, id, "Codex", json!([event(120, "v2")]), V::Null);
    }
    ds.sessions[1]["created"] = json!(90);
    ds.sessions[2]["events"][0]["kind"] = json!("read");
    ds.sessions[3]["events"] = json!([event(120, "v2"), event(130, "v2")]);
    ds.tasks.items[3].uncertain = true;
    let o = changes::observe(&ds, &item);
    assert_eq!(o["after"]["taskIds"], json!(["new"]));
    assert_eq!(o["excludedIds"], json!(["source", "continued", "joined"]));
    assert_eq!(o["after"]["finalKnown"], 0);
    assert_eq!(o["comparable"], false);
}
