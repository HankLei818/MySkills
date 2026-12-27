//! Selected-agent review, keyed by frozen trial position. No prompts, answers,
//! evidence or application paths are copied into the navigation state.
use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Regression,
    Missing,
    Cancelled,
    NotFixed,
    RoleMismatch,
    VersionMismatch,
    Mismatch,
    Invalid,
}

impl BlockKind {
    pub fn message(self) -> &'static str {
        match self {
            Self::Regression => "存在退步，请先改进并复测",
            Self::Missing => "缺少结果，配对无效，请补测",
            Self::Cancelled => "请求已取消，请补测",
            Self::NotFixed => "候选仍有未通过项，请先改进",
            Self::RoleMismatch => "结果与修复题或保护题的要求不符",
            Self::VersionMismatch => "实测版本与计划不符，请核对后复测",
            Self::Mismatch => "配对位置重复或与计划不符",
            Self::Invalid => "存在无效配对，请核对环境后复测",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocker {
    pub plan_uid: String,
    pub case_uid: String,
    pub agent: String,
    pub repeat: u64,
    pub kind: BlockKind,
    pub before: String,
    pub after: String,
    /// A unique pair can be opened. Missing and ambiguous positions cannot.
    pub present: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Review {
    /// Distinct frozen task/rule combinations, not repeat counts.
    pub fixed: usize,
    /// First (plan UID, case UID) proving each distinct fix, in review order.
    pub fixed_cases: Vec<(String, String)>,
    pub guards: usize,
    pub blockers: Vec<Blocker>,
    /// A problem with the overall selection rather than a single result.
    pub problem: Option<String>,
}

impl Review {
    pub fn ready(&self) -> bool {
        self.problem.is_none() && self.blockers.is_empty() && self.fixed > 0 && self.guards > 0
    }
}

/// Inspect every expected position, including those with neither arm present.
/// Scores and the order in which the two arms ran do not affect this gate.
pub fn review(reports: &[V], agent: &str) -> Review {
    let mut result = Review::default();
    if let Err(error) = collect(reports, agent, &mut result) {
        result.problem = Some(error.to_string());
    }
    result
}

fn collect(reports: &[V], agent: &str, result: &mut Review) -> Result<()> {
    let reference = &reports.first().context("请选择已保存的版本对照报告")?["plan"];
    let mut plans = HashSet::new();
    let mut guards = HashSet::new();
    let mut fixes = HashSet::new();
    for report in reports {
        let plan = &report["plan"];
        let uid = text(&plan["uid"]);
        ensure!(!uid.is_empty() && plans.insert(uid), "计划编号缺失或重复");
        ensure!(
            lab::comparison(plan) == lab::VERSION
                && !text(&plan["candidateId"]).is_empty()
                && !text(&plan["version"]).is_empty()
                && !text(&plan["candidateVersion"]).is_empty()
                && plan["candidateVersion"] != plan["version"],
            "请选择包含旧版及候选草稿的版本对照报告"
        );
        ensure!(
            ["skill", "version", "candidateId", "candidateVersion"]
                .iter()
                .all(|&k| plan[k] == reference[k]),
            "所选报告的技能、旧版或候选不一致"
        );
        ensure!(
            ["model", "environment", "execution", "recipe", "timeout"]
                .iter()
                .all(|&k| plan[k] == reference[k]),
            "所选报告的模型、环境、执行方式或超时设置不一致，不能合并"
        );
        let cases = array(&plan["cases"]);
        lab::cases::validate(cases)?;
        let repeat = plan["repeat"]
            .as_u64()
            .filter(|n| (1..=5).contains(n))
            .context("计划重复次数无效")?;
        ensure!(
            !cases.is_empty()
                && !agent.is_empty()
                && array(&plan["agents"]).iter().any(|a| a == agent),
            "所选 Agent 未参与全部对照，请先补测"
        );
        let ids = cases
            .iter()
            .map(|c| text(&c["uid"]))
            .collect::<HashSet<_>>();
        ensure!(
            ids.len() == cases.len() && !ids.contains(""),
            "用例编号缺失或重复"
        );
        let mut positions = HashMap::new();
        for pair in array(&report["pairs"])
            .iter()
            .filter(|p| p["agent"] == agent)
        {
            let id = text(&pair["case"]);
            ensure!(ids.contains(id), "报告含计划外用例");
            let n = pair["repeat"]
                .as_u64()
                .filter(|n| (1..=repeat).contains(n))
                .context("报告的重复序号不符")?;
            positions
                .entry((id, n))
                .and_modify(|p| *p = None)
                .or_insert(Some(pair));
        }
        for case in cases {
            let id = text(&case["uid"]);
            let key = lab::cases::key(case).context("缺少冻结任务或验收规则")?;
            for n in 1..=repeat {
                let found = positions.get(&(id, n));
                let pair = found.copied().flatten();
                let kind = match pair {
                    None if found.is_some() => BlockKind::Mismatch,
                    None => BlockKind::Missing,
                    Some(p) => match verdict(plan, case, p) {
                        Ok(Outcome::Fixed) => {
                            if fixes.insert(key.clone()) {
                                result.fixed_cases.push((uid.to_owned(), id.to_owned()));
                                result.fixed = fixes.len();
                            }
                            continue;
                        }
                        Ok(Outcome::Guarded) => {
                            guards.insert(key.clone());
                            result.guards = guards.len();
                            continue;
                        }
                        Ok(Outcome::Inconclusive) => continue,
                        Err(reason) => reason,
                    },
                };
                let p = pair.unwrap_or(&V::Null);
                result.blockers.push(Blocker {
                    plan_uid: uid.to_owned(),
                    case_uid: id.to_owned(),
                    agent: agent.to_owned(),
                    repeat: n,
                    kind,
                    before: text(&p["off"]["outcome"]).to_owned(),
                    after: text(&p["on"]["outcome"]).to_owned(),
                    present: pair.is_some(),
                });
            }
        }
    }
    if result.blockers.is_empty() {
        ensure!(!fixes.is_empty(), "缺少旧版失败且候选通过的目标用例");
        ensure!(!guards.is_empty(), "缺少旧版与候选均通过的保护用例");
        ensure!(
            fixes.iter().any(|f| guards.iter().any(|g| f != g)),
            "目标失败和原先通过的保护场景需要两条不同用例，重复运行同一用例不能代替"
        );
    }
    Ok(())
}

enum Outcome {
    Fixed,
    Guarded,
    // A timeout followed by a pass in a legacy plan proves neither case.
    Inconclusive,
}

// A verified candidate pass is classified by its baseline, never by its label.
fn verdict(plan: &V, case: &V, pair: &V) -> Result<Outcome, BlockKind> {
    use BlockKind::*;
    let (old, new) = (&pair["off"], &pair["on"]);
    let arms = [old, new];
    if arms.iter().any(|r| r.is_null()) {
        return Err(Missing);
    }
    if old["mode"] != "baseline"
        || new["mode"] != "candidate"
        || arms
            .iter()
            .any(|r| ["agent", "case", "repeat"].iter().any(|&k| r[k] != pair[k]))
        || old["taskHash"] != new["taskHash"]
        || old["ruleHash"] != new["ruleHash"]
    {
        return Err(Mismatch);
    }
    if old["version"] != plan["version"] || new["version"] != plan["candidateVersion"] {
        return Err(VersionMismatch);
    }
    let before = text(&old["outcome"]);
    let after = text(&new["outcome"]);
    if [before, after].contains(&"cancelled") {
        return Err(Cancelled);
    }
    if [before, after].iter().any(|s| matches!(*s, "" | "unknown")) {
        return Err(Missing);
    }
    if pair["issue"] != ""
        || old["modelActual"] != new["modelActual"]
        || arms.iter().any(|r| {
            r["model"] != plan["model"]
                || r["environment"] != plan["environment"]
                || text(&r["evidence"]).trim().is_empty()
        })
    {
        return Err(Invalid);
    }
    match (before, after) {
        ("pass", "pass") if case["role"] == "fix" => Err(RoleMismatch),
        ("fail", "pass") if case["role"] == "guard" => Err(RoleMismatch),
        ("fail", "pass") => Ok(Outcome::Fixed),
        ("pass", "pass") => Ok(Outcome::Guarded),
        ("timeout", "pass") if case["role"].is_null() => Ok(Outcome::Inconclusive),
        ("timeout", "pass") => Err(RoleMismatch),
        ("pass", "fail" | "timeout") => Err(Regression),
        ("fail" | "timeout", "fail" | "timeout") => Err(NotFixed),
        _ => Err(Invalid),
    }
}
