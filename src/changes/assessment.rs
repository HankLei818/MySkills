use super::*;
use crate::{lab, lab_agent};
use std::time::Duration;

mod review;
pub use review::{BlockKind, Blocker, Review, review};

/// Use the same per-question checks for a trial preview and a saved decision.
/// Saving still reloads the original reports and verifies the frozen cases.
pub fn assess(reports: &[V], agent: &str) -> Result<V> {
    let result = review(reports, agent);
    if let Some(problem) = result.problem {
        bail!("{problem}");
    }
    if let Some(blocker) = result.blockers.first() {
        bail!("{}", blocker.kind.message());
    }
    let plans = reports
        .iter()
        .map(|r| &r["plan"]["uid"])
        .collect::<Vec<_>>();
    Ok(json!({"fixed":result.fixed,"guards":result.guards,
        "textOnly":lab_agent::text_plan(&reports[0]["plan"]),"planUids":plans}))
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
