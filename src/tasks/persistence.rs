//! All edits are local. Neither the source logs nor existing per-skill notes are rewritten.
use super::*;
use anyhow::Context;
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use std::collections::HashSet;

pub(super) fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS task_links(sid TEXT PRIMARY KEY,parent TEXT NOT NULL,turn INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS task_splits(sid TEXT NOT NULL,turn INTEGER NOT NULL,PRIMARY KEY(sid,turn));
        CREATE TABLE IF NOT EXISTS task_reviews(rev INTEGER PRIMARY KEY,task TEXT NOT NULL,previous INTEGER,payload TEXT NOT NULL);
        CREATE INDEX IF NOT EXISTS task_review_history ON task_reviews(task,rev)")?;
    Ok(())
}
pub(super) fn edits(db: &Connection) -> Result<Edits> {
    let mut edits = Edits::default();
    let mut q = db.prepare("SELECT sid,parent,turn FROM task_links")?;
    for row in q.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))? {
        let (sid, target) = row?;
        edits.parents.insert(sid, target);
    }
    let mut q = db.prepare("SELECT sid,turn FROM task_splits ORDER BY sid,turn")?;
    for row in q.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)?)))? {
        let (sid, turn) = row?;
        edits.splits.entry(sid).or_default().push(turn);
    }
    Ok(edits)
}
fn stored_review(raw: &str) -> Result<V> {
    let v: V = serde_json::from_str(raw)?;
    // The review editor updates these nested objects by key. A missing map
    // is valid for old and undone reviews, a scalar or array is not.
    ensure!(
        v.is_object()
            && (v["expectations"].is_null()
                || v["expectations"]
                    .as_object()
                    .is_some_and(|items| items.values().all(V::is_object))),
        "任务验收记录损坏，请检查快照"
    );
    Ok(v)
}

pub(super) fn attach_reviews(db: &Connection, index: &mut Index) -> Result<()> {
    let mut q = db.prepare(
        "SELECT task,rev,payload,previous IS NOT NULL FROM task_reviews
        WHERE rev IN (SELECT max(rev) FROM task_reviews GROUP BY task)",
    )?;
    let mut rows = q.query([])?;
    let mut saved = HashMap::new();
    while let Some(row) = rows.next()? {
        let mut v = stored_review(&row.get::<_, String>(2)?)?;
        v["rev"] = json!(row.get::<_, i64>(1)?);
        v["canUndo"] = json!(row.get::<_, bool>(3)?);
        saved.insert(row.get::<_, String>(0)?, v);
    }
    if !saved.is_empty() {
        for task in &mut index.items {
            if let Some(review) = saved.remove(&task.id) {
                task.review = review;
            }
        }
    }
    Ok(())
}

// Recheck membership in the transaction that writes the change. Only pull the
// topology, resolving duplicate log files by the same ordering as Store::load.
fn topology(db: &Connection) -> Result<HashMap<String, V>> {
    let mut q = db.prepare(
        "SELECT json_extract(info,'$.id','$.parent','$.turns','$.parentTurn'),
        coalesce(json_array_length(info,'$.events'),0),coalesce(error,'')='' FROM logs WHERE info!=''",
    )?;
    let mut rows = q.query([])?;
    let mut by_id = HashMap::<String, V>::new();
    while let Some(row) = rows.next()? {
        let fields: V = serde_json::from_str(&row.get::<_, String>(0)?)?;
        let sid = fields[0].as_str().context("会话编号无效，请重新扫描")?;
        let n = fields[2].as_i64().unwrap_or_default();
        let count = row.get::<_, i64>(1)?;
        let fresh = row.get::<_, bool>(2)?;
        if by_id.get(sid).is_some_and(|old| {
            (
                old["fresh"] == true,
                old["turns"].as_i64().unwrap_or_default(),
                old["eventCount"].as_i64().unwrap_or_default(),
            ) >= (fresh, n, count)
        }) {
            continue;
        }
        by_id.insert(sid.into(),json!({"id":sid,"parent":fields[1],"turns":n,"parentTurn":fields[3],"eventCount":count,"fresh":fresh}));
    }
    Ok(by_id)
}
fn checked(v: &V, max: usize, label: &str) -> Result<String> {
    let s = if v.is_null() {
        ""
    } else {
        v.as_str().with_context(|| format!("{label}需要文本"))?
    };
    ensure!(
        s.chars().count() <= max
            && !s
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')),
        "{label}含不可见字符或超过 {max} 字"
    );
    Ok(crate::catalog::redact(s.trim()))
}
fn validate(review: &V) -> Result<V> {
    ensure!(review.is_object(), "请核对任务记录");
    let mut out = json!({"at":crate::store::now(),"reason":checked(&review["reason"],500,"原因")?,
        "evidence":checked(&review["evidence"],2000,"验收依据")?});
    for field in ["first", "final"] {
        let status = checked(&review[field], 8, "验收结果")?;
        ensure!(
            matches!(status.as_str(), "pass" | "fail" | ""),
            "未知验收结果"
        );
        out[field] = json!(status);
    }
    for field in ["corrections", "additions"] {
        let n = &review[field];
        ensure!(
            n.is_null() || n.as_u64().is_some_and(|n| n <= 999),
            "人工纠正与需求追加次数需为 0 至 999 的整数"
        );
        out[field] = n.clone();
    }
    let mut labels = Vec::new();
    if !review["tags"].is_null() {
        let tags = review["tags"].as_array().context("请核对任务标签")?;
        ensure!(tags.len() <= 32, "最多保存 32 个标签");
        for tag in tags {
            let label = checked(tag, 64, "标签")?;
            ensure!(
                !label.is_empty() && !label.chars().any(char::is_control),
                "请移除空白或多行标签"
            );
            if !labels.contains(&label) {
                labels.push(label);
            }
        }
    }
    out["tags"] = json!(labels);
    out["expectations"] = json!({});
    if !review["expectations"].is_null() {
        let ex = review["expectations"]
            .as_object()
            .context("请核对技能职责")?;
        ensure!(ex.len() <= 256, "单个任务最多登记 256 项职责");
        for (slug, item) in ex {
            ensure!(
                item.is_object()
                    && !slug.trim().is_empty()
                    && slug == slug.trim()
                    && slug.chars().count() <= 160
                    && !slug.contains(['/', '\\'])
                    && !slug.chars().any(char::is_control)
                    && crate::catalog::redact(slug) == *slug,
                "技能名为空、超长或包含路径或敏感字段"
            );
            let mut saved = json!({});
            for field in ["expected", "visibility", "loaded", "trigger", "origin"] {
                let v = if item[field].is_null() {
                    if field == "origin" {
                        "after"
                    } else {
                        "unknown"
                    }
                } else {
                    item[field].as_str().context("请核对职责字段")?
                };
                let valid = match field {
                    "origin" => matches!(v, "prior" | "after"),
                    "trigger" => matches!(v, "named" | "natural" | "unknown"),
                    _ => matches!(v, "yes" | "no" | "unknown"),
                };
                ensure!(valid, "技能职责取值无效");
                saved[field] = json!(v);
            }
            out["expectations"][slug] = saved;
        }
    }
    Ok(out)
}
impl Store {
    fn change_tasks(
        &self,
        apply: impl FnOnce(&Connection, HashMap<String, V>) -> Result<()>,
    ) -> Result<()> {
        let mut db = self.db()?;
        initialize(&db)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        apply(&tx, topology(&tx)?)?;
        tx.commit()?;
        Ok(())
    }
    pub fn split_task(&self, sid: &str, turn: i64, split: bool) -> Result<()> {
        self.change_tasks(|tx, rows| {
            let row = rows.get(sid).context("会话已移出范围，请刷新")?;
            ensure!(
                turn > 1 && turn <= turns(row),
                "请选择会话中第 2 轮起的有效分界"
            );
            if split {
                tx.execute(
                    "INSERT OR IGNORE INTO task_splits VALUES(?,?)",
                    params![sid, turn],
                )?;
            } else {
                tx.execute(
                    "DELETE FROM task_splits WHERE sid=? AND turn=?",
                    params![sid, turn],
                )?;
            }
            Ok(())
        })
    }
    pub fn assign_task(&self, sid: &str, parent: Option<&str>) -> Result<()> {
        self.set_parent(sid, parent, 0)
    }
    pub fn assign_task_at(&self, sid: &str, parent: &str, turn: i64) -> Result<()> {
        ensure!(turn > 0 && !parent.is_empty(), "请选择目标线程和回合");
        self.set_parent(sid, Some(parent), turn)
    }
    fn set_parent(&self, sid: &str, parent: Option<&str>, at: i64) -> Result<()> {
        self.change_tasks(|tx, rows| {
            ensure!(rows.contains_key(sid), "会话已移出范围，请刷新");
            let Some(parent) = parent else {
                tx.execute("DELETE FROM task_links WHERE sid=?", [sid])?;
                return Ok(());
            };
            if !parent.is_empty() {
                let target = rows.get(parent).context("目标线程不存在或已移出范围")?;
                ensure!(at <= turns(target), "请选择目标线程中的有效回合");
                let changes = edits(tx)?;
                if at == 0 {
                    ensure!(
                        !changes
                            .splits
                            .get(parent)
                            .is_some_and(|v| v.iter().any(|n| *n <= turns(target))),
                        "目标线程已经拆分，请明确选择回合"
                    );
                }
                let mut seen = HashSet::from([sid]);
                let mut cursor = parent;
                while !cursor.is_empty() {
                    ensure!(
                        seen.insert(cursor),
                        "任务归属会形成循环，请选择其他线程或设为独立任务"
                    );
                    let Some(row) = rows.get(cursor) else {
                        break;
                    };
                    cursor = changes
                        .parents
                        .get(cursor)
                        .map_or_else(|| text(&row["parent"]), |(id, _)| id);
                }
            }
            tx.execute(
                "INSERT OR REPLACE INTO task_links VALUES(?,?,?)",
                params![sid, parent, at],
            )?;
            Ok(())
        })
    }
    pub fn review_task(&self, task_id: &str, rev: i64, review: V) -> Result<()> {
        self.save_task(task_id, rev, Some(validate(&review)?))
    }
    pub fn undo_task_review(&self, task_id: &str, rev: i64) -> Result<()> {
        self.save_task(task_id, rev, None)
    }
    fn save_task(&self, task_id: &str, rev: i64, value: Option<V>) -> Result<()> {
        ensure!(
            task_id.len() == 64 && task_id.bytes().all(|c| c.is_ascii_hexdigit()) && rev >= 0,
            "无效的任务编号或版本"
        );
        self.change_tasks(|tx, rows| {
            let sessions = rows.into_values().collect::<Vec<_>>();
            let index = Index::group(&sessions, &edits(tx)?)?;
            ensure!(
                index.items.iter().any(|t| t.id == task_id),
                "任务范围已变化，请重新选择"
            );
            let (head, prior) = tx
                .query_row(
                    "SELECT rev,previous FROM task_reviews WHERE task=? ORDER BY rev DESC LIMIT 1",
                    [task_id],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?)),
                )
                .optional()?
                .unwrap_or_default();
            ensure!(head == rev, "任务已由其他窗口更新，请刷新后重试");
            let (previous, payload) = if let Some(v) = value {
                (Some(head), v.to_string())
            } else {
                let prior = prior.context("没有可撤销的任务记录")?;
                if prior == 0 {
                    (None, "{}".to_owned())
                } else {
                    let saved: (Option<i64>, String) = tx.query_row(
                        "SELECT previous,payload FROM task_reviews WHERE task=? AND rev=?",
                        params![task_id, prior],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )?;
                    stored_review(&saved.1).context("历史任务验收记录损坏，未撤销")?;
                    saved
                }
            };
            tx.execute(
                "INSERT INTO task_reviews(task,previous,payload) VALUES(?,?,?)",
                params![task_id, previous, payload],
            )?;
            Ok(())
        })
    }
}
