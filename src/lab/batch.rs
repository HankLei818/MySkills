//! Durable experiment positions. The database is updated before the CLI starts
//! and no transaction is held over a model call. A crashed caller therefore
//! leaves an uncertain position, never a second charge on resume.
use super::*;
use crate::{
    advisor::{
        discovery::{Agent, Kind},
        local::{self, ConnectionFailure},
    },
    catalog::{self, text as value},
};
use rusqlite::OpenFlags;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

mod requests;
pub(super) use requests::validate_limit;
pub use requests::{Approval, Budget, budget};
mod storage;
use storage::{Archive, Lease};

#[derive(Clone)]
pub struct Batch {
    pub uid: String,
    pub plan: V,
    pub slots: Vec<V>,
    pub inputs: Vec<String>,
    archive: Arc<Archive>,
    runners: HashMap<String, (Agent, String)>,
}

pub fn prepare(data: &Path, skills: &[V], id: &str, uid: &str, agents: &[Agent]) -> Result<Batch> {
    let data = data.canonicalize().context("实验目录不可用")?;
    let mut db = storage::open(&data, true)?;
    let plan = storage::read_plan(&db, id, uid)?;
    let workflow = plan["workflow"] == true;
    let names = list(&plan["agents"]);
    ensure!(
        plan["batch"] == true
            && lab_agent::text_plan(&plan)
            && plan["model"] == lab_agent::MODEL
            && plan["recipe"] == lab_agent::RECIPE
            && (1..=40).contains(&list(&plan["cases"]).len())
            && (1..=2).contains(&names.len())
            && (names.len() == 1 || names[0] != names[1]),
        "请选择有效的本机批量实验计划"
    );
    ensure!(
        if workflow {
            names == [json!("FreeHand")] && plan["environment"] == lab_agent::WORKFLOW
        } else {
            names.iter().all(|a| matches!(value(a), "Codex" | "Pi"))
                && plan["environment"] == lab_agent::ENVIRONMENT
        },
        "普通工作流与隔离文本不能混用，请重新核对 Agent"
    );
    integer(&plan["timeout"], 1, 3600, "单次超时")?;
    integer(&plan["repeat"], 1, 5, "重复次数")?;
    let selected = skills
        .iter()
        .filter(|s| s["id"] == id || s["id"] == plan["candidateId"])
        .cloned()
        .collect::<Vec<_>>();
    let spec = slots(&plan);
    ensure!(
        plan["slotCount"] == spec.len(),
        "计划执行位置已变化，请重新核对"
    );
    if let Some(limit) = plan.get("batchLimit") {
        validate_limit(limit, spec.len() as u64)?;
    }
    let inputs = lab_agent::build_many(&plan, &spec, &selected, id)?;
    let receipts = inputs
        .iter()
        .map(|s| lab_agent::receipt(s))
        .collect::<Vec<_>>();
    ensure!(
        plan["replayInputs"].is_null() || plan["replayInputs"] == json!(receipts),
        "实际输入与原报告不符，不能原样复测"
    );
    let archive = Archive {
        data,
        id: id.into(),
        uid: uid.into(),
        plan_hash: digest(&plan),
        spec,
        receipts,
        selected,
    };
    // Keep database locks out of the filesystem scan and CLI discovery.
    let tx = db.transaction()?;
    archive.check_plan(&tx)?;
    let slots = archive.restore(&tx)?;
    tx.commit()?;
    let mut runners = HashMap::new();
    for agent in agents {
        let name = agent.kind.name();
        if names.iter().any(|a| a == name)
            && agent.path.is_file()
            && let Ok(identity) = local::executable_id(agent)
        {
            ensure!(
                runners
                    .insert(name.to_owned(), (agent.clone(), identity))
                    .is_none(),
                "同一 Agent 存在多个安装，请重新确认"
            );
        }
    }
    Ok(Batch {
        uid: uid.into(),
        slots,
        plan,
        inputs,
        archive: Arc::new(archive),
        runners,
    })
}

impl Batch {
    pub fn same_runners(&self, other: &Self) -> bool {
        self.runners == other.runners
    }

    #[cfg(test)]
    pub(crate) fn simulate(&self, index: usize, stop: &AtomicBool, answer: &str) -> Result<String> {
        self.execute(index, stop, "fixture", |_, _, _| {
            Ok((answer.into(), json!({})))
        })
    }

    pub fn run_one(&self, index: usize, stop: &AtomicBool) -> Result<String> {
        ensure!(!stop.load(Ordering::Acquire), "实验已停止，尚未发送");
        let spec = self.archive.spec.get(index).context("找不到执行位置")?;
        let name = value(&spec["agent"]);
        let (runner, identity) = self
            .runners
            .get(name)
            .with_context(|| format!("未检测到 {name}，请检查本机安装与连接后再预览，尚未发送"))?;
        ensure!(
            (runner.kind == Kind::FreeHand) == (self.plan["workflow"] == true)
                && *identity == local::executable_id(runner)?,
            "CLI 或实验模式已变化，请重新核对，尚未发送"
        );
        self.execute(index, stop, identity, |input, timeout, workflow| {
            local::measure(runner, input, stop, timeout, workflow)
        })
    }

    fn execute(
        &self,
        index: usize,
        stop: &AtomicBool,
        identity: &str,
        send: impl FnOnce(&str, Duration, bool) -> Result<(String, V)>,
    ) -> Result<String> {
        let _lease = Lease::take(&self.archive.data)?;
        self.verify(index)?;
        let a = &self.archive;
        let pair = index / 2 * 2;
        let latest =
            lab_agent::build_many(&self.plan, &a.spec[pair..pair + 2], &a.selected, &a.id)?;
        ensure!(
            latest == self.inputs[pair..pair + 2],
            "技能包或输入已变化，请重新预览，尚未发送"
        );
        let workflow = self.plan["workflow"] == true;
        let timeout =
            Duration::from_secs(self.plan["timeout"].as_u64().context("计划缺少超时设置")?);
        let mut db = storage::open(&a.data, false)?;
        let mut row = a.claim(&mut db, index, identity, stop)?;
        let start = Instant::now();
        let reply = send(&self.inputs[index], timeout, workflow);
        let elapsed = start.elapsed();
        row["elapsedMs"] = json!(elapsed.as_millis());
        let answer = reply.and_then(|(answer, metadata)| {
            row["sent"] = json!(true);
            ensure!(!stop.load(Ordering::Acquire), "实验已停止");
            ensure!(elapsed <= timeout, "请求超时");
            ensure!(!answer.trim().is_empty(), "没有可用回答");
            ensure!(
                metadata["workflow"].as_bool().is_none_or(|v| v == workflow)
                    && metadata["isolated"].as_bool().is_none_or(|v| v != workflow),
                "执行模式不符"
            );
            let mut measured = json!({});
            measurement(&mut measured, &metadata)?;
            for (key, v) in measured.as_object().unwrap() {
                row[key] = v.clone();
            }
            ensure!(
                row["elapsedMs"]
                    .as_u64()
                    .is_some_and(|n| n <= timeout.as_secs() * 1000),
                "请求超时"
            );
            ensure!(workflow || row["toolsObserved"] != true, "检测到工具调用");
            Ok(catalog::redact(answer.trim()))
        });
        let result = match answer {
            Ok(answer) => {
                row["status"] = json!("answered");
                row["answerHash"] = json!(format!("{:x}", Sha256::digest(answer.as_bytes())));
                Ok(answer)
            }
            Err(error) => {
                let (reason, outcome, message) = failure(&error, stop);
                row["status"] = json!("missing");
                row["outcome"] = json!(outcome);
                row["evidence"] = json!(message);
                row["errorKind"] = json!(reason);
                Err(anyhow::anyhow!(
                    "{} · {message}。已保留此位置，不会自动重发",
                    value(&row["agent"])
                ))
            }
        };
        a.record(&mut db, index, &row, Some("running"))
            .context("发送后回执未能保存，请重新打开队列核对，不要重复发送")?;
        result
    }

    fn verify(&self, index: usize) -> Result<()> {
        let a = &self.archive;
        ensure!(
            self.uid == a.uid
                && digest(&self.plan) == a.plan_hash
                && self.inputs.len() == a.spec.len()
                && self.slots.len() == a.spec.len()
                && index < a.spec.len(),
            "实验计划或位置已变化，请重新预览"
        );
        ensure!(
            a.receipts[index] == lab_agent::receipt(&self.inputs[index])
                && a.matches(index, &self.slots[index]),
            "输入或位置与预览摘要不符，请重新核对"
        );
        Ok(())
    }

    /// A pass/fail decision requires a completed response. Interrupted calls
    /// and unsent positions can only be marked missing.
    pub fn grade(&self, index: usize, outcome: &str, evidence: &str) -> Result<()> {
        self.verify(index)?;
        let _lease = Lease::take(&self.archive.data)?;
        let a = &self.archive;
        let mut db = storage::open(&a.data, false)?;
        let prior = a.get(&db, index)?;
        let mut row = prior.clone().unwrap_or_else(|| a.pending(index));
        ensure!(a.matches(index, &row), "已存结果与输入摘要不符");
        let original = prior.as_ref().map(|r| value(&r["status"]));
        let evidence = text(&json!(evidence), 360, "验收依据或缺测原因")?.to_owned();
        ensure!(
            catalog::redact(&evidence) == evidence,
            "核验依据含疑似凭据，请先脱敏"
        );
        match (original, outcome) {
            (Some("answered"), "pass" | "fail")
                if row["sent"] == true && row["answerHash"].is_string() =>
            {
                row["status"] = json!("graded");
            }
            (None | Some("running" | "answered"), "unknown") => {
                row["errorKind"] = json!(match original {
                    None => "skipped",
                    Some("running") => "interrupted",
                    _ => "ungraded",
                });
                row["status"] = json!("missing");
            }
            (Some("graded" | "missing"), _) => bail!("此位置已核验，不能重复评分或重发"),
            _ => bail!("没有完成的回答，请选择缺测并写明原因"),
        }
        row["outcome"] = json!(outcome);
        row["evidence"] = json!(evidence);
        a.record(&mut db, index, &row, original)
    }

    pub fn finish(&self) -> Result<V> {
        self.verify(0)?;
        let a = &self.archive;
        let _lease = Lease::take(&a.data)?;
        let mut db = storage::open(&a.data, false)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        a.check_plan(&tx)?;
        let mut rows = a.restore(&tx)?;
        for row in &mut rows {
            let graded = row["status"] == "graded"
                && row["sent"] == true
                && row["answerHash"].is_string()
                && matches!(value(&row["outcome"]), "pass" | "fail");
            let missing = row["status"] == "missing"
                && matches!(
                    value(&row["outcome"]),
                    "unknown" | "timeout" | "cancelled" | "environment_error"
                );
            ensure!(
                graded || missing,
                "第 {} 项尚未核验，请完成评分或明确标记缺测",
                row["index"].as_u64().unwrap_or(0) + 1
            );
            text(&row["evidence"], 360, "验收依据或缺测原因")?;
            for k in ["planHash", "cliIdentity"] {
                row.as_object_mut().unwrap().remove(k);
            }
        }
        ensure!(tx.execute("UPDATE lab SET trials=? WHERE uid=? AND skill=? AND kind='plan' AND trials IS NULL",
            params![serde_json::to_string(&rows)?,a.uid,a.id])?==1,"报告已保存，请重新打开");
        tx.execute("DELETE FROM lab_batch WHERE uid=?", [&a.uid])?;
        tx.commit()?;
        Ok(report(&self.plan, &rows))
    }
}

fn failure(err: &anyhow::Error, stop: &AtomicBool) -> (&'static str, &'static str, &'static str) {
    let s = err.to_string();
    if stop.load(Ordering::Acquire) || s.contains("取消") || s.contains("停止") {
        ("cancelled", "cancelled", "请求已停止，无法确认实际消耗")
    } else if s.contains("超时") {
        ("timeout", "timeout", "请求超时，请核对服务状态和超时设置")
    } else if s.contains("工具调用") {
        (
            "tool",
            "environment_error",
            "检测到工具调用，隔离条件不成立",
        )
    } else {
        match err.downcast_ref::<ConnectionFailure>() {
            Some(ConnectionFailure::Login) => (
                "login",
                "environment_error",
                "登录已失效，请在该 Agent 重新登录并测试连接",
            ),
            Some(ConnectionFailure::Missing) => (
                "discovery",
                "environment_error",
                "本机 CLI 已变化，请重新检测",
            ),
            Some(ConnectionFailure::Transport) => (
                "transport",
                "environment_error",
                "连接失败，请检查网络与服务状态",
            ),
            None => (
                "environment",
                "environment_error",
                "未能得到符合条件的回答，请检查运行环境",
            ),
        }
    }
}

#[cfg(test)]
mod tests;
