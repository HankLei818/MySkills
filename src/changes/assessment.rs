use super::*;
use crate::{lab, lab_agent};
use std::collections::HashSet;
use std::time::Duration;

/// Apply the same release gate to a single batch and several one-case runs.
/// The UI may preview it on reports. Saving a decision reloads the original
/// reports from the lab database and verifies the frozen cases independently.
pub fn assess(reports: &[V], agent: &str) -> Result<V> {
    let reference = &reports.first().context("请选择已保存的版本对照报告")?["plan"];
    let mut plans = Vec::new();
    let mut guards = HashSet::new();
    let mut fixes = HashSet::new();
    for report in reports {
        let plan = &report["plan"];
        let uid = text(&plan["uid"]);
        ensure!(
            !uid.is_empty() && !plans.contains(&uid),
            "计划编号缺失或重复"
        );
        plans.push(uid);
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
        let mut seen = HashSet::new();
        for p in array(&report["pairs"])
            .iter()
            .filter(|p| p["agent"] == agent)
        {
            let c = cases
                .iter()
                .find(|c| c["uid"] == p["case"])
                .context("报告含计划外用例")?;
            let n = p["repeat"]
                .as_u64()
                .filter(|n| (1..=repeat).contains(n))
                .context("报告的重复序号不符")?;
            ensure!(seen.insert((&c["uid"], n)), "报告包含重复配对");
            ensure!(
                p["issue"] == "",
                "存在无效配对，请先核对环境并复测：{}",
                text(&p["issue"])
            );
            let (old, new) = (&p["off"], &p["on"]);
            ensure!(
                old["version"] == plan["version"]
                    && new["version"] == plan["candidateVersion"]
                    && old["mode"] == "baseline"
                    && new["mode"] == "candidate"
                    && [old, new].iter().all(|r| r["agent"] == agent
                        && r["case"] == c["uid"]
                        && r["repeat"] == n
                        && r["model"] == plan["model"]
                        && r["environment"] == plan["environment"]
                        && !text(&r["evidence"]).trim().is_empty()),
                "报告版本、目标、实验条件或验收依据不完整"
            );
            let case = lab::cases::key(c).context("缺少冻结任务或验收规则")?;
            match (text(&old["outcome"]), text(&new["outcome"])) {
                ("pass", "pass") => {
                    ensure!(c["role"] != "fix", "修复题需要旧版失败且候选通过");
                    guards.insert(case);
                }
                ("fail", "pass") => {
                    ensure!(c["role"] != "guard", "保护题需要旧版和候选都通过");
                    fixes.insert(case);
                }
                ("pass", "fail" | "timeout") => {
                    bail!("存在退步，原先通过的用例在候选上失败，请先修正再复测")
                }
                // A timeout is not a regression here, but by itself cannot
                // supply the required verified failure case.
                ("timeout", "pass") if c["role"].is_null() => (),
                _ => bail!("候选仍有未通过或缺测项，请先改进并复测"),
            }
        }
        ensure!(
            seen.len() == cases.len() * repeat as usize,
            "所选 Agent 存在未测用例或配对缺失，请补测"
        );
    }
    ensure!(!fixes.is_empty(), "缺少旧版失败且候选通过的目标用例");
    ensure!(!guards.is_empty(), "缺少旧版与候选均通过的保护用例");
    ensure!(
        fixes.iter().any(|f| guards.iter().any(|g| f != g)),
        "目标失败和原先通过的保护场景需要两条不同用例，重复运行同一用例不能代替"
    );
    Ok(
        json!({"fixed":fixes.len(),"guards":guards.len(),"textOnly":lab_agent::text_plan(reference),"planUids":plans}),
    )
}

pub(super) fn verify(store: &Store, item: &V, body: &V) -> Result<V> {
    let agent = text(&body["agent"]);
    let ids = if body["planUids"].is_null() {
        std::slice::from_ref(&body["planUid"])
    } else {
        array(&body["planUids"])
    };
    ensure!((1..=40).contains(&ids.len()), "请选择 1 至 40 份对照报告");
    let mut db = lab::database::read(&store.data, Duration::from_millis(80))?
        .context("未找到本机实验库，请先保存报告")?;
    let tx = db.transaction()?;
    let sid = text(&item["skillId"]);
    let mut reports = Vec::new();
    for id in ids {
        let uid = text(id);
        let (raw, results): (String, Option<String>) = tx
            .query_row(
                "SELECT value,trials FROM lab WHERE uid=? AND skill=? AND kind='plan'",
                params![uid, sid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .context("找不到对应原技能的对照计划")?;
        let plan = lab::database::record(&raw, uid, "plan")?;
        ensure!(
            plan["uid"] == uid
                && plan["skill"] == item["slug"]
                && plan["version"] == item["baseline"]
                && plan["candidateId"] == item["candidateId"]
                && plan["candidateVersion"] == item["candidateVersion"],
            "报告与改进记录中的技能、旧版或候选不符，请重新选择"
        );
        let rows =
            lab::database::trials(&results.context("这份报告尚未完成并保存，请补测")?, &plan)?;
        ensure!(rows.len().is_multiple_of(2), "报告配对不完整，请补测");
        for c in array(&plan["cases"]) {
            let raw: String = tx
                .query_row(
                    "SELECT value FROM lab WHERE uid=? AND skill=? AND kind='case'",
                    params![text(&c["uid"]), sid],
                    |r| r.get(0),
                )
                .context("找不到实验对应的冻结用例")?;
            let frozen = lab::database::record(&raw, text(&c["uid"]), "case")?;
            ensure!(
                frozen["frozen"] == true
                    && ["uid", "task", "rule", "group"]
                        .iter()
                        .all(|&k| c[k] == frozen[k]),
                "冻结用例与原计划不符，请重新核对任务和验收规则"
            );
        }
        reports.push(lab::report(&plan, &rows));
    }
    assess(&reports, agent)
}
