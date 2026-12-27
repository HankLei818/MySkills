//! Local, opt-in improvement records. This module only observes deployments and
//! never changes an installed skill or submits model requests.
use crate::{
    catalog::{self, text},
    store::{Dataset, Store, now},
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::{Value as V, json};

mod assessment;
pub use assessment::{BlockKind, Blocker, Review, assess, review};
mod decision;
pub use decision::decide;
mod evidence;
mod triage;
mod validation;
pub use evidence::{Origin, diagnose, diagnose_at, observe};
pub use triage::{Reason, Route, Triage, triage};

fn array(v: &V) -> &[V] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn database(store: &Store) -> Result<Connection> {
    let db = store.db()?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS improvements(
       id TEXT NOT NULL, rev INTEGER NOT NULL, data TEXT NOT NULL, PRIMARY KEY(id,rev))",
    )?;
    Ok(db)
}

pub fn list(store: &Store) -> Result<Vec<V>> {
    let db = database(store)?;
    let mut q=db.prepare("SELECT data FROM improvements WHERE rowid IN (SELECT max(rowid) FROM improvements GROUP BY id) ORDER BY rowid DESC")?;
    q.query_map([], |row| row.get::<_, String>(0))?
        .map(|r| Ok(serde_json::from_str(&r?)?))
        .collect()
}

pub fn start(
    store: &Store,
    ds: &Dataset,
    task_id: &str,
    skill_id: &str,
    summary: &str,
) -> Result<V> {
    start_at(store, ds, task_id, skill_id, summary, None)
}

pub fn start_at(
    store: &Store,
    ds: &Dataset,
    task_id: &str,
    skill_id: &str,
    summary: &str,
    origin: Option<&Origin>,
) -> Result<V> {
    if origin.is_some() {
        store.check_sources(ds)?;
    }
    let db = database(store)?;
    ensure!(
        !summary.trim().is_empty() && summary.chars().count() <= 800 && !summary.contains('\0'),
        "请填写脱敏改进摘要，限 800 字"
    );
    let s = ds
        .skills
        .iter()
        .find(|s| s["id"] == skill_id)
        .context("技能已移出范围，请重新选择")?;
    let config = store.config()?;
    ensure!(
        validation::enabled(&config, &s["locations"][0]),
        "技能来源已停用，请检查扫描设置"
    );
    let diag = diagnose_at(ds, task_id, skill_id, origin);
    if let Some(issue) = array(&diag["blockers"]).first() {
        bail!("{}", text(issue));
    }
    validation::verify_skill(&config, s, text(&s["version"]))?;
    let task_id = if task_id.is_empty() {
        text(&diag["signal"]["taskId"])
    } else {
        task_id
    };
    let id: String = db.query_row("SELECT lower(hex(randomblob(16)))", [], |r| r.get(0))?;
    let time = now();
    let item = json!({
        "id":id,"rev":1,"skillId":skill_id,"assetId":s["assetId"],"slug":s["slug"],"baseline":s["version"],
        "taskId":task_id,"summary":crate::advisor::clean(summary.trim(),800),"stage":"pending","created":time,"updated":time,
        "signal":diag["signal"],"counter":diag["counter"],"tags":diag["tags"],
        "candidateId":null,"candidateVersion":null,"planUid":null,"planUids":[],"agent":null,"op":null,
        "trialAt":null,"revertedAt":null,"resumeStage":null,"validatedAt":null,"textOnly":null,"fixed":null,"guards":null
    });
    db.execute(
        "INSERT INTO improvements(id,rev,data) VALUES(?,1,?)",
        params![id, item.to_string()],
    )?;
    Ok(item)
}

pub fn update(store: &Store, id: &str, rev: i64, action: &str, body: &V) -> Result<V> {
    let ds = matches!(action, "keep" | "revert")
        .then(|| store.load())
        .transpose()?;
    change(store, id, rev, action, body, ds.as_ref())
}
fn change(
    store: &Store,
    id: &str,
    rev: i64,
    action: &str,
    body: &V,
    ds: Option<&Dataset>,
) -> Result<V> {
    ensure!(
        id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()) && rev > 0,
        "无效的改进编号或版本"
    );
    let mut db = database(store)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let raw: String = tx
        .query_row(
            "SELECT data FROM improvements WHERE id=? ORDER BY rev DESC LIMIT 1",
            [id],
            |r| r.get(0),
        )
        .context("找不到这项改进")?;
    let mut item: V = serde_json::from_str(&raw)?;
    ensure!(item["rev"] == rev, "改进记录已变化，请刷新后重试");
    let stage = text(&item["stage"]);
    match action {
        "pause" if matches!(stage, "pending" | "draft" | "validated" | "trial") => {
            item["resumeStage"] = item["stage"].clone();
            item["stage"] = json!("paused");
        }
        "resume" if stage == "paused" => {
            item["stage"] = item["resumeStage"].clone();
            item["resumeStage"] = V::Null;
        }
        "draft" | "plan" | "trial" | "keep" | "revert" => {
            validation::advance(store, &tx, &mut item, action, body)?
        }
        _ => bail!("当前步骤不支持此操作"),
    }
    if let Some(ds) = ds {
        crate::store::check_scope(&tx, &ds.config, ds.scope_revision)?;
        decision::record(ds, &mut item, action, text(&body["reason"]))?;
    }
    item["rev"] = json!(rev + 1);
    item["updated"] = json!(now());
    tx.execute(
        "INSERT INTO improvements(id,rev,data) VALUES(?,?,?)",
        params![id, rev + 1, item.to_string()],
    )?;
    tx.commit()?;
    Ok(item)
}
