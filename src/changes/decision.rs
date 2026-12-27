//! A human decision freezes the observed evidence at confirmation. Future
//! rescans can change the live comparison, never the basis of a past decision.
use super::*;

/// Use the indexed snapshot shown in the dialog. The transaction validates
/// its source permissions and reloads the original record and receipt.
pub fn decide(store: &Store, ds: &Dataset, item: &V, action: &str, reason: &str) -> Result<V> {
    ensure!(matches!(action, "keep" | "revert"), "当前步骤不支持此操作");
    change(
        store,
        text(&item["id"]),
        item["rev"].as_i64().unwrap_or(0),
        action,
        &json!({"reason":reason}),
        Some(ds),
    )
}

pub(super) fn record(ds: &Dataset, item: &mut V, action: &str, reason: &str) -> Result<()> {
    ensure!(
        reason.chars().count() <= 400 && !reason.contains('\0'),
        "决定理由不能超过 400 字或包含空字符"
    );
    let stats = observe(ds, item);
    let after = &stats["after"];
    let record = json!({
        "action": action, "time": now(), "reason":crate::advisor::clean(reason.trim(),400),
        "op":item["op"], "agent":item["agent"], "version":item["candidateVersion"],
        "planUids":item["planUids"], "trialAt":item["trialAt"], "taskId":item["taskId"],
        "after": {"taskIds":after["taskIds"],"tasks":after["tasks"],"reviewed":after["reviewed"],
            "finalKnown":after["finalKnown"], "finalPass":after["finalPass"]},
        "unknown":stats["unknown"], "otherAgents":array(&stats["otherAgentIds"]).len(),
        "excluded":stats["excluded"]
    });
    if item["decisions"].is_null() {
        item["decisions"] = json!([]);
    }
    item["decisions"]
        .as_array_mut()
        .context("无法读取历史决定，请核对改进记录")?
        .push(record);
    Ok(())
}
