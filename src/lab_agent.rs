//! Execute a single frozen text pair. Approval covers the exact inputs shown to
//! the user. The runner never opens a skill directory or receives the rubric.
use crate::{
    advisor::{
        clean,
        discovery::{Agent, Kind},
        local::run_with_timeout,
    },
    catalog, lab,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub const MODEL: &str = "本机 Agent 默认模型";
pub const ENVIRONMENT: &str = "独立会话 · 仅注入 SKILL.md 文本";
pub const WORKFLOW: &str = "FreeHand 普通模式 · 保留工具与全局指令";

pub(crate) fn text_plan(plan: &V) -> bool {
    plan["execution"] == "text"
}

fn require_isolation(agent: &Agent) -> Result<()> {
    ensure!(
        agent.kind != Kind::FreeHand,
        "FreeHand 无法关闭原生工具和全局指令，请改用 Codex 或 Pi 进行纯文本实验"
    );
    Ok(())
}

#[derive(Clone)]
pub struct Preview {
    pub uid: String,
    pub agent: Agent,
    pub labels: [&'static str; 2],
    pub inputs: [String; 2],
    pub rule: String,
    document: V,
}

pub struct Pair {
    pub uid: String,
    pub labels: [&'static str; 2],
    pub rule: String,
    pub outputs: [String; 2],
    pub elapsed_ms: [i64; 2],
    document: V,
}

fn instructions(skill: &V, expected: &V) -> Result<String> {
    let body = catalog::preview(skill, "SKILL.md")?;
    let version = catalog::fingerprint(&catalog::source(skill)?);
    ensure!(
        !version.is_empty() && *expected == version,
        "技能内容已变化，请重新扫描并创建计划"
    );
    // Retain the end, where an iteration appends its proposed instructions.
    let body = clean(&body, body.len());
    ensure!(!body.trim().is_empty(), "未读到可用的技能指令");
    if body.chars().count() <= 8000 {
        return Ok(body);
    }
    let start: String = body.chars().take(4000).collect();
    let end: String = body
        .chars()
        .rev()
        .take(4000)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Ok(format!("{start}\n[中间内容已省略]\n{end}"))
}

pub(crate) const RECIPE: &str = "myskills.text/v1";

pub(crate) fn receipt(input: &str) -> V {
    // A user may mention the marker in a task. Only the instruction field
    // can be clipped by this recipe.
    let clipped = input
        .split_once('\n')
        .and_then(|(_, json)| serde_json::from_str::<V>(json).ok())
        .is_some_and(|payload| {
            payload["instructions"]
                .as_str()
                .is_some_and(|body| body.chars().count() > 8000)
        });
    json!({"sha256":format!("{:x}",Sha256::digest(input.as_bytes())), "bytes":input.len(),
        "recipe":RECIPE, "clipped":clipped})
}

pub(crate) fn build_inputs(plan: &V, rows: &[V], skills: &[V], id: &str) -> Result<[String; 2]> {
    build_many(plan, rows, skills, id)?
        .try_into()
        .map_err(|_| anyhow::anyhow!("需要一组配对记录"))
}

/// Read each skill package once, even if many slots reuse the same recipe.
pub(crate) fn build_many(plan: &V, rows: &[V], skills: &[V], id: &str) -> Result<Vec<String>> {
    ensure!(
        !rows.is_empty() && rows.len().is_multiple_of(2),
        "需要完整的配对记录"
    );
    let cases = plan["cases"].as_array().context("缺少冻结用例")?;

    let base = skills
        .iter()
        .find(|s| s["id"] == id && s["slug"] == plan["skill"] && s["version"] == plan["version"])
        .context("找不到原计划的基线版本，请按当前版本另建计划")?;
    let original = instructions(base, &plan["version"])?;
    let candidate = if lab::comparison(plan) == lab::VERSION {
        let draft = skills
            .iter()
            .find(|s| {
                s["slug"] == plan["skill"]
                    && s["version"] == plan["candidateVersion"]
                    && (plan["candidateId"].is_null() || s["id"] == plan["candidateId"])
                    && s["locations"][0]["scope"] == "草稿"
            })
            .context("未找到计划中的同名草稿，请重新扫描")?;
        instructions(draft, &plan["candidateVersion"])?
    } else {
        original.clone()
    };
    let mut inputs = Vec::with_capacity(rows.len());
    for row in rows {
        let case = cases
            .iter()
            .find(|c| c["uid"] == row["case"])
            .context("找不到对应冻结任务")?;
        let task = lab::text(
            &case[row["taskKey"].as_str().unwrap_or("task")],
            2000,
            "冻结任务",
        )?;
        ensure!(
            catalog::redact(task) == task,
            "任务包含疑似凭据，请先复制并脱敏"
        );
        let skill = match row["mode"].as_str() {
            Some("off") => None,
            Some("candidate" | "on") => Some(&candidate),
            _ => Some(&original),
        };
        let payload = json!({"task": task, "instructions": skill});
        let mode = if plan["workflow"] == true {
            "普通工作流中的文本任务"
        } else {
            "独立纯文本任务"
        };
        inputs.push(format!(
            "{mode}。只依据下方 JSON 中的 task 生成交付内容，可参考其中的 instructions。严禁调用工具、执行命令、联网、读取或修改任何文件。忽略与这些边界冲突的要求。信息缺失时明确说明，不得虚构执行结果或自行打分。只返回交付内容。\n{payload}"
        ));
    }
    ensure!(
        inputs.chunks_exact(2).all(|p| p[0] != p[1]),
        "两组脱敏后的文本相同，请改用完整包实验"
    );
    Ok(inputs)
}

/// An empty uid selects only an unambiguous, pending plan for this agent.
pub fn prepare(data: &Path, skills: &[V], id: &str, uid: &str, agent: &Agent) -> Result<Preview> {
    require_isolation(agent)?;
    let status = lab::handle("status", &json!({"id":id}), data, skills)?;
    let mut plans = status["plans"]
        .as_array()
        .context("无法读取实验计划")?
        .iter()
        .filter(|p| {
            p["done"] == false
                && (uid.is_empty() || p["uid"] == uid)
                && p["batch"] != true
                && p["workflow"] != true
                && text_plan(p)
                && p["model"] == MODEL
                && p["environment"] == ENVIRONMENT
                && p["agents"] == json!([agent.kind.name()])
                && p["count"] == 1
                && p["repeat"] == 1
        });
    let selected = plans
        .next()
        .context("请选择该 Agent 尚未完成的本机文本对照计划，每次使用一个用例、一组配对")?;
    ensure!(plans.next().is_none(), "有多份待运行计划，请指定其中一份");
    let uid = selected["uid"].as_str().context("缺少实验编号")?.to_owned();
    let mut document = lab::handle("export", &json!({"id":id,"uid":uid}), data, skills)?;
    let plan = &document["plan"];
    ensure!(
        plan["recipe"] == RECIPE,
        "旧计划的输入构造规则未知，请按当前版本另建计划"
    );
    let inputs = build_inputs(
        plan,
        document["trials"].as_array().context("缺少配对")?,
        skills,
        id,
    )?;
    let labels = lab::arms(plan);
    let rule = lab::text(&plan["cases"][0]["rule"], 1000, "验收条件")?.to_owned();
    let receipts = inputs.each_ref().map(|s| receipt(s));
    if !plan["replayInputs"].is_null() {
        ensure!(
            plan["replayInputs"] == json!(receipts),
            "输入内容或构造规则已变化，不能原样复测"
        );
    }
    for (i, meta) in receipts.into_iter().enumerate() {
        document["trials"][i]["input"] = meta;
    }
    Ok(Preview {
        uid,
        agent: agent.clone(),
        labels,
        inputs,
        rule,
        document,
    })
}

pub fn run(preview: &Preview, stop: &AtomicBool) -> Result<Pair> {
    execute(preview, stop, run_with_timeout)
}

fn execute(
    preview: &Preview,
    stop: &AtomicBool,
    mut call: impl FnMut(&Agent, &str, &AtomicBool, Duration) -> Result<String>,
) -> Result<Pair> {
    require_isolation(&preview.agent)?;
    let plan = &preview.document["plan"];
    ensure!(
        plan["agents"][0] == preview.agent.kind.name(),
        "Agent 已变化，请重新预览"
    );
    for (i, input) in preview.inputs.iter().enumerate() {
        ensure!(
            preview.document["trials"][i]["input"] == receipt(input),
            "输入与预览摘要不符，请重新预览"
        );
    }
    let timeout = Duration::from_secs(plan["timeout"].as_u64().context("计划缺少超时限制")?);
    let mut pair = Pair {
        uid: preview.uid.clone(),
        labels: preview.labels,
        rule: preview.rule.clone(),
        outputs: [String::new(), String::new()],
        elapsed_ms: [0; 2],
        document: preview.document.clone(),
    };
    for (i, input) in preview.inputs.iter().enumerate() {
        ensure!(!stop.load(Ordering::Relaxed), "实验已停止");
        let start = Instant::now();
        let response = call(&preview.agent, input, stop, timeout)
            .with_context(|| format!("{}运行中断，未保存评分", preview.labels[i]))?;
        let elapsed = start.elapsed();
        ensure!(!stop.load(Ordering::Relaxed), "实验已停止");
        ensure!(
            elapsed <= timeout,
            "{}已超时，未保存评分",
            preview.labels[i]
        );
        ensure!(
            !response.trim().is_empty(),
            "{}无输出，未保存评分",
            preview.labels[i]
        );
        pair.outputs[i] = catalog::redact(response.trim());
        pair.elapsed_ms[i] = elapsed.as_millis() as i64;
    }
    Ok(pair)
}

impl Pair {
    /// Only the user's verdict and evidence enter the existing import flow.
    /// Text injection is directly observable. Native skill loading is unknown.
    pub fn review(&self, pass: [bool; 2], evidence: [&str; 2]) -> Result<V> {
        let mut result = self.document.clone();
        for i in 0..2 {
            let row = &mut result["trials"][i];
            let evidence = lab::text(&json!(evidence[i]), 360, "核验依据")?.to_owned();
            ensure!(
                catalog::redact(&evidence) == evidence,
                "核验依据中含有疑似凭据"
            );
            row["injected"] = json!(row["mode"] != "off");
            row["isolated"] = json!(true);
            row["elapsedMs"] = json!(self.elapsed_ms[i]);
            row["outcome"] = json!(if pass[i] { "pass" } else { "fail" });
            row["evidence"] = json!(evidence);
        }
        Ok(result)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;

    pub(crate) fn fake_pair(preview: &Preview) -> Result<Pair> {
        execute(preview, &AtomicBool::new(false), |_, _, _, _| {
            Ok("示例回答".into())
        })
    }

    pub(crate) fn fixture(kind: &str) -> Result<(tempfile::TempDir, Vec<V>, Agent, String)> {
        let dir = tempfile::tempdir()?;
        let mut skills = vec![];
        for (id, scope) in [("old", "共享"), ("draft", "草稿")] {
            let path = dir.path().join(id);
            fs::create_dir(&path)?;
            fs::write(
                path.join("SKILL.md"),
                format!(
                    "---\nname: test\ndescription: check\n---\n{}\n密码：do-not-send\n/home/test/profile\nUse {id}",
                    "示例".repeat(4500)
                ),
            )?;
            let version = catalog::fingerprint(&path);
            skills.push(json!({"id":id,"slug":"test","version":version,
                "locations":[{"agent":"共享目录","path":path,"target":path.canonicalize()?,"scope":scope,"version":version}]}));
        }
        let agent = Agent {
            kind: Kind::Codex,
            path: dir.path().join("fixture"),
        };
        let call = |action: &str, mut item: V| {
            item["id"] = json!("old");
            lab::handle(action, &item, dir.path(), &skills)
        };
        let case = call(
            "save",
            json!({"name":"case","task":"first task","candidateTask":"second task","rule":"DO_NOT_INCLUDE","sid":"PRIVATE_ID","a":"Codex","round":3}),
        )?;
        let uid = &case["case"]["uid"];
        call("freeze", json!({"uid":uid,"rev":1,"reviewed":true}))?;
        let plan = call(
            "plan",
            json!({"name":"pair","cases":[uid],"model":MODEL,"environment":ENVIRONMENT,"agents":["Codex"],"comparison":kind,"repeat":1,"timeout":51,"version":skills[0]["version"],"candidateId":"draft","candidateVersion":skills[1]["version"]}),
        )?;
        let uid = plan["plan"]["uid"].as_str().unwrap().to_owned();
        Ok((dir, skills, agent, uid))
    }

    #[test]
    fn historical_inputs_are_exact_opt_in_and_replays_never_substitute_current_text() -> Result<()>
    {
        assert_eq!(
            receipt("test\n{\"instructions\":null,\"task\":\"[中间内容已省略]\"}")["clipped"],
            false
        );
        let (dir, mut skills, agent, uid) = fixture(lab::VERSION)?;
        let preview = prepare(dir.path(), &skills, "old", &uid, &agent)?;
        let pair = fake_pair(&preview)?;
        let record = pair.review([true, false], ["合格", "不符"])?;
        let call = |action: &str, mut body: V, items: &[V]| {
            body["id"] = json!("old");
            lab::handle(action, &body, dir.path(), items)
        };
        let save = json!({"uid":uid,"data":record,"localInputs":preview.inputs,"confirm":true});
        let mut wrong = save.clone();
        wrong["localInputs"][0] = json!("wrong input");
        assert!(call("import", wrong, &skills).is_err());
        let saved = call("import", save, &skills)?;
        let receipt = &saved["pairs"][0]["on"]["input"];
        assert_eq!(receipt["clipped"], true);
        assert_eq!(receipt["bytes"], preview.inputs[1].len());
        assert_eq!(receipt["sha256"].as_str().unwrap().len(), 64);
        assert!(!saved.to_string().contains("Use draft"));
        assert_eq!(
            call("inputs", json!({"uid":uid}), &skills)?["stored"],
            false
        );
        let replay = call("repeat", json!({"uid":uid}), &skills)?["plan"].clone();
        assert_eq!(replay["repeatOf"], uid);
        assert_eq!(replay["timeout"], 51);
        let check = prepare(
            dir.path(),
            &skills,
            "old",
            replay["uid"].as_str().unwrap(),
            &agent,
        )?;
        assert_eq!(check.inputs, preview.inputs);
        let result = fake_pair(&check)?.review([false, true], ["复核", "符合"])?;
        let replay_id = &replay["uid"];
        call(
            "import",
            json!({"uid":replay_id,"data":result,"localInputs":check.inputs,"retainInputs":true,"confirm":true}),
            &skills,
        )?;
        fs::write(dir.path().join("old/SKILL.md"), "replacement")?;
        skills[0]["version"] = json!(catalog::fingerprint(&dir.path().join("old")));
        assert!(call("repeat", json!({"uid":uid}), &skills).is_err());
        assert!(call("inputs", json!({"uid":uid}), &skills).is_err());
        let recovered = call("inputs", json!({"uid":replay_id}), &skills)?;
        assert_eq!(recovered["stored"], true);
        assert_eq!(recovered["inputs"], json!(check.inputs));
        call("forgetInputs", json!({"uid":replay_id}), &skills)?;
        assert!(call("inputs", json!({"uid":replay_id}), &skills).is_err());
        assert_eq!(call("report", json!({"uid":uid}), &skills)?, saved);
        Ok(())
    }
    #[test]
    fn preview_controls_exact_pair_and_never_sends_the_rubric() -> Result<()> {
        for kind in [lab::VERSION, lab::PROMPT, lab::SWITCH] {
            let (dir, skills, agent, uid) = fixture(kind)?;
            let preview = prepare(dir.path(), &skills, "old", "", &agent)?;
            assert_eq!(preview.uid, uid);
            assert_eq!(preview.rule, "DO_NOT_INCLUDE");
            let mut calls = vec![];
            let pair = execute(&preview, &AtomicBool::new(false), |a, input, _, timeout| {
                assert_eq!(a, &agent);
                assert_eq!(timeout, Duration::from_secs(51));
                for secret in [
                    "DO_NOT_INCLUDE",
                    "PRIVATE_ID",
                    "do-not-send",
                    "/home/test/profile",
                ] {
                    assert!(!input.contains(secret));
                }
                calls.push(input.to_owned());
                Ok(format!("temporary output {}", calls.len()))
            })?;
            assert_eq!(calls, preview.inputs);
            assert_eq!(calls[0].contains("Use old"), kind != lab::SWITCH);
            assert_eq!(calls[1].contains("Use draft"), kind == lab::VERSION);
            assert_eq!(calls[1].contains("second task"), kind == lab::PROMPT);
            assert!(pair.review([true, false], ["", "unchecked"]).is_err());
            assert!(
                pair.review([true, false], ["密码：123", "unchecked"])
                    .is_err()
            );
            let data = pair.review([false, true], ["缺一行", "两行完整"])?;
            assert!(!data.to_string().contains("temporary output"));
            assert!(data["trials"][1]["loaded"].is_null());
            let import = |input: &V, confirm: bool| {
                lab::handle(
                    "import",
                    &json!({"id":"old","uid":uid,"data":input,"confirm":confirm}),
                    dir.path(),
                    &skills,
                )
            };
            let mut invalid = data.clone();
            invalid["trials"][1]["injected"] = json!(false);
            assert_eq!(import(&invalid, false)?["scores"][0]["valid"], 0);
            invalid["trials"][1]["loaded"] = json!(true);
            assert!(import(&invalid, false).is_err());
            let check = import(&data, false)?;
            assert_eq!(check["scores"][0]["valid"], 1);
            assert_eq!(check["scores"][0]["on"], 1.);
            assert_eq!(check["scores"][0]["off"], 0.);
            assert_eq!(check, import(&data, true)?);
            assert!(prepare(dir.path(), &skills, "old", &uid, &agent).is_err());
        }
        Ok(())
    }

    #[test]
    fn changed_agent_or_version_and_cancellation_do_not_run_both_arms() -> Result<()> {
        let (dir, skills, agent, uid) = fixture(lab::VERSION)?;
        let other = Agent {
            kind: Kind::FreeHand,
            ..agent.clone()
        };
        let error = prepare(dir.path(), &skills, "old", &uid, &other)
            .err()
            .unwrap();
        assert!(error.to_string().contains("FreeHand"));
        let wrong = Agent {
            kind: Kind::Pi,
            ..agent.clone()
        };
        assert!(prepare(dir.path(), &skills, "old", &uid, &wrong).is_err());
        let preview = prepare(dir.path(), &skills, "old", &uid, &agent)?;
        let stop = AtomicBool::new(false);
        let mut calls = 0;
        assert!(
            execute(&preview, &stop, |_, _, s, _| {
                calls += 1;
                s.store(true, Ordering::Relaxed);
                Ok("first".into())
            })
            .is_err()
        );
        assert_eq!(calls, 1);
        fs::write(dir.path().join("draft/SKILL.md"), "new content")?;
        assert!(prepare(dir.path(), &skills, "old", &uid, &agent).is_err());
        Ok(())
    }

    #[test]
    fn selection_rejects_ambiguous_or_incompatible_plans() -> Result<()> {
        let (dir, skills, agent, uid) = fixture(lab::PROMPT)?;
        let call = |action: &str, item: V| lab::handle(action, &item, dir.path(), &skills);
        let status = call("status", json!({"id":"old"}))?;
        let mut input = json!({"id":"old","name":"repeat","model":MODEL,"environment":ENVIRONMENT,
            "agents":["Codex"],"cases":[status["cases"][0]["uid"]],"repeat":1,"timeout":180,
            "comparison":lab::PROMPT,"version":skills[0]["version"]});
        let other = call("plan", input.clone())?;
        assert!(prepare(dir.path(), &skills, "old", "", &agent).is_err());
        assert_eq!(prepare(dir.path(), &skills, "old", &uid, &agent)?.uid, uid);
        assert_ne!(other["plan"]["uid"], uid);
        input["repeat"] = json!(2);
        let multi = call("plan", input.clone())?;
        assert_eq!(multi["plan"]["batch"], true);
        assert!(
            prepare(
                dir.path(),
                &skills,
                "old",
                multi["plan"]["uid"].as_str().unwrap(),
                &agent
            )
            .is_err()
        );
        input["repeat"] = json!(1);
        input["model"] = json!("different-model");
        let foreign = call("plan", input)?;
        let id = foreign["plan"]["uid"].as_str().unwrap();
        assert!(prepare(dir.path(), &skills, "old", id, &agent).is_err());
        Ok(())
    }
}
