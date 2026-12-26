//! Only deliberate interactions are stored. No search text, task form, message,
//! source path or inferred task identity is written by a recommendation.
use super::observations;
use crate::{
    catalog::{key, redact, text},
    store::{Dataset, Store, meta, now, write_meta},
};
use anyhow::{Context, Result, ensure};
use rusqlite::TransactionBehavior;
use serde_json::{Value as V, json};
use std::collections::{HashMap, HashSet};

const KEY: &str = "suggestion_feedback";
pub const REASONS: &[&str] = &[
    "任务无关",
    "目标端不可用",
    "权限不足",
    "已有替代",
    "结果不达标",
    "无需技能",
];
pub enum Action<'a> {
    Click,
    Adopt,
    UndoAdopt,
    Ignore,
    Later,
    Unfit(&'a str),
}

#[derive(Clone, Default)]
pub struct Feedback(V);

pub fn active(row: &V, at: i64) -> bool {
    match text(&row["dismissed"]) {
        "ignore" | "unfit" => true,
        "later" => row["until"].as_i64().is_some_and(|t| t > at),
        _ => false,
    }
}
impl Feedback {
    pub fn read(db: &Store) -> Result<Self> {
        let feedback = meta(&db.db()?, KEY, json!({}))?;
        ensure!(
            feedback.is_object() && (feedback["items"].is_null() || feedback["items"].is_array()),
            "推荐反馈格式异常"
        );
        Ok(Self(feedback))
    }
    pub fn disabled(&self) -> bool {
        self.0["disabled"] == true
    }
    pub fn personal(&self) -> bool {
        self.0["personal"] == true
    }
    pub fn rows(&self) -> &[V] {
        self.0["items"].as_array().map_or(&[], Vec::as_slice)
    }
    pub fn hidden(&self, skill: &V, agent: &str, at: i64) -> bool {
        self.rows().iter().any(|r| {
            active(r, at)
                && r["agent"] == agent
                && r["slug"] == skill["slug"]
                && r["version"] == skill["version"]
        })
    }
    pub fn run_key(run: &str, skill: &V, agent: &str) -> String {
        key(&format!(
            "{run}\0{}\0{}\0{agent}",
            text(&skill["id"]),
            text(&skill["version"])
        ))
    }
    fn edit(&mut self, db: &Store, change: impl FnOnce(&mut V) -> Result<()>) -> Result<()> {
        let mut conn = db.db()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut data = meta(&tx, KEY, json!({}))?;
        if self.0 != data && !(self.0.is_null() && data == json!({})) {
            self.0 = data;
            anyhow::bail!("推荐反馈已更新，请核对后重试")
        }
        change(&mut data)?;
        write_meta(&tx, KEY, &data)?;
        tx.commit()?;
        self.0 = data;
        Ok(())
    }
    pub fn settings(&mut self, db: &Store, disabled: bool, personal: bool) -> Result<()> {
        self.edit(db, |data| {
            data["disabled"] = json!(disabled);
            data["personal"] = json!(personal);
            Ok(())
        })
    }
    pub fn clear(&mut self, db: &Store) -> Result<()> {
        self.edit(db, |data| {
            data["items"] = json!([]);
            Ok(())
        })
    }
    pub fn restore(&mut self, db: &Store, id: &str) -> Result<()> {
        self.edit(db, |data| {
            let row = data["items"]
                .as_array_mut()
                .into_iter()
                .flatten()
                .find(|r| r["key"] == id)
                .context("记录已变化")?;
            row["dismissed"] = V::Null;
            row["until"] = V::Null;
            row["reason"] = V::Null;
            Ok(())
        })
    }
    pub fn record(
        &mut self,
        db: &Store,
        run: &str,
        skill: &V,
        agent: &str,
        action: Action<'_>,
    ) -> Result<()> {
        let id = Self::run_key(run, skill, agent);
        let version = text(&skill["version"]);
        let name = text(&skill["slug"]);
        ensure!(
            !run.is_empty()
                && !name.is_empty()
                && !version.is_empty()
                && [version, name, agent]
                    .iter()
                    .all(|s| s.chars().count() <= 255
                        && !s.chars().any(char::is_control)
                        && !s.contains(['/', '\\'])
                        && redact(s) == *s),
            "来源标识缺失或不适合保存"
        );
        let at = now();
        self.edit(db, |data| {
            if data["items"].is_null() {
                data["items"] = json!([]);
            }
            let rows = data["items"].as_array_mut().context("推荐反馈格式异常")?;
            let i = rows.iter().position(|r| r["key"] == id).unwrap_or_else(|| {
                rows.push(json!({"key":id,"agent":agent,"slug":name,"version":version}));
                rows.len() - 1
            });
            let row = &mut rows[i];
            match action {
                Action::Click => row["clicked"] = json!(at),
                Action::Adopt => {
                    if row["adopted"].is_null() {
                        row["adopted"] = json!(at);
                    }
                }
                Action::UndoAdopt => row["adopted"] = V::Null,
                Action::Later | Action::Ignore | Action::Unfit(_) => {
                    let mode = match action {
                        Action::Later => {
                            row["until"] = json!(at + 7 * 86400);
                            "later"
                        }
                        Action::Unfit(reason) => {
                            ensure!(REASONS.contains(&reason), "请选择不适用原因");
                            row["reason"] = json!(reason);
                            "unfit"
                        }
                        _ => "ignore",
                    };
                    row["dismissed"] = json!(mode);
                }
            }
            if row["clicked"].is_null() && row["adopted"].is_null() && row["dismissed"].is_null() {
                rows.remove(i);
            }
            Ok(())
        })
    }

    /// Follow-up is temporal, not causal. Credit each event to at most one
    /// prior adoption and a task's result/corrections once across all skills.
    pub fn report(&self, ds: &Dataset) -> V {
        let rows = self.rows();
        let count = |field: &str| rows.iter().filter(|r| r[field].is_i64()).count();
        let mut adoptions = HashMap::<&str, Vec<(usize, i64)>>::new();
        for (i, row) in rows.iter().enumerate() {
            if let Some(at) = row["adopted"].as_i64() {
                adoptions
                    .entry(text(&row["slug"]))
                    .or_default()
                    .push((i, at));
            }
        }
        let mut used = HashSet::new();
        let mut unknown = HashSet::new();
        let (
            mut tasks,
            mut accepted,
            mut passed,
            mut corrections_known,
            mut corrections,
            mut rework,
        ) = (0, 0, 0, 0, 0u64, 0);
        let (mut first_known, mut first_passed) = (0, 0);
        if !adoptions.is_empty() {
            for task in &ds.tasks.items {
                let mut first = None;
                for (_, r, e) in observations(ds, task) {
                    let Some(time) = e["time"].as_f64().filter(|t| t.is_finite() && *t > 0.) else {
                        continue;
                    };
                    let Some(records) = adoptions.get(text(&e["skill"])) else {
                        continue;
                    };
                    let version = text(&e["version"]);
                    let found = records
                        .iter()
                        .filter(|&&(i, at)| {
                            let row = &rows[i];
                            time > at as f64
                                && (row["agent"] == "" || row["agent"] == r["agent"])
                                && (version.is_empty() || row["version"] == version)
                        })
                        .max_by_key(|&&(i, at)| (at, i));
                    if let Some(&(i, _)) = found {
                        if version.is_empty() {
                            unknown.insert(i);
                            continue;
                        }
                        used.insert(i);
                        first = Some(first.map_or(time, |s: f64| s.min(time)));
                    }
                }
                let Some(time) = first else { continue };
                tasks += 1;
                if !task.formal() || !task.review["at"].as_f64().is_some_and(|at| at >= time) {
                    continue;
                }
                if matches!(text(&task.review["first"]), "pass" | "fail") {
                    first_known += 1;
                    first_passed += usize::from(task.review["first"] == "pass");
                }
                if matches!(text(&task.review["final"]), "pass" | "fail") {
                    accepted += 1;
                    passed += usize::from(task.review["final"] == "pass");
                }
                if let Some(n) = task.review["corrections"].as_u64() {
                    corrections_known += 1;
                    corrections += n;
                    rework += usize::from(n > 0);
                }
            }
        }
        json!({
            "interacted":rows.len(),"clicked":count("clicked"),"adopted":count("adopted"),
            "used":used.len(),"unknownVersion":unknown.difference(&used).count(),
            "tasks":tasks,"firstKnown":first_known,"firstPassed":first_passed,"accepted":accepted,"passed":passed,"unjudged":tasks-accepted,
            "correctionsKnown":corrections_known,"corrections":corrections,"rework":rework
        })
    }
}

pub fn feedback_report(db: &Store, ds: &Dataset) -> Result<V> {
    Ok(Feedback::read(db)?.report(ds))
}
