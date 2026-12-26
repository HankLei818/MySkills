//! A batch records only intent. Each install keeps the ordinary atomic publication
//! and recovery protocol. Its reserved operation ID links the two after a crash.
use super::*;
use crate::{
    access,
    store::{Progress, meta, write_meta},
};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::Ordering,
};

pub struct DistributionPreview {
    id: String,
    retry: bool,
    ready: usize,
    rows: Vec<Value>,
}
impl DistributionPreview {
    pub fn rows(&self) -> &[Value] {
        &self.rows
    }
    pub fn ready(&self) -> usize {
        self.ready
    }
}

fn batch_key(id: &str) -> String {
    format!("distribution:{id}")
}

fn check_source(store: &Store, config: &Value, skill: &Value, row: &Value) -> Result<String> {
    let loc = &skill["locations"][0];
    ensure!(scoped(store, config, loc), "来源已停用，请检查读取范围");
    ensure!(
        ["id", "version", "slug"]
            .iter()
            .all(|k| skill[*k] == row[*k])
            && loc["path"] == row["source"]
            && !text(&row["version"]).is_empty(),
        "来源位置或版本已变化，请重新扫描并另行预览"
    );
    let root = source(skill)?;
    ensure!(
        fingerprint(&root) == row["version"],
        "原包内容或权限已变化，请重新扫描"
    );
    identity(&root)
}

fn check_target(
    store: &Store,
    config: &Value,
    skill: &Value,
    row: &Value,
    pending: &HashSet<String>,
) -> Result<(String, Option<String>)> {
    let agent = text(&row["agent"]);
    ensure!(
        access::enabled(config, &format!("skills|{agent}")),
        "目标来源已停用，请检查权限设置"
    );
    ensure!(
        !pending.contains(text(&row["path"])),
        "有待核对的安装或升级，请先到「变更与回退」处理"
    );
    let dest = plan(store, skill, agent)?;
    ensure!(
        dest == Path::new(text(&row["path"])),
        "目标已变化，请重新预览"
    );
    let root = dest.parent().context("目标目录不可用")?;
    let parent = identity(root.parent().context("目标上级目录不可用")?)?;
    let root = if root.try_exists()? {
        Some(identity(root)?)
    } else {
        None
    };
    Ok((parent, root))
}

fn pending_paths(store: &Store) -> Result<HashSet<String>> {
    Ok(interrupted(store)?
        .into_iter()
        .map(|v| text(&v["path"]).to_owned())
        .collect())
}

fn prepare(
    store: &Store,
    id: String,
    retry: bool,
    mut rows: Vec<Value>,
    expected: &[Value],
) -> Result<DistributionPreview> {
    let index = indexed_packages(store)?;
    let config = store.config()?;
    let pending = pending_paths(store)?;
    let nonce = unique();
    let mut names: HashMap<(String, String), usize> = HashMap::new();
    let name = |row: &Value| {
        (
            text(&row["slug"]).to_owned(),
            text(&row["agent"]).to_owned(),
        )
    };
    for row in &rows {
        *names.entry(name(row)).or_default() += 1;
    }
    let expected = expected
        .iter()
        .map(|s| (text(&s["id"]), s))
        .collect::<HashMap<_, _>>();
    let mut checked = HashMap::new();
    for (n, row) in rows.iter_mut().enumerate() {
        let attempt = (|| -> Result<()> {
            ensure!(
                names[&name(row)] == 1,
                "已选择多个同名包，请为此端只选一个来源"
            );
            let sid = text(&row["id"]);
            let skill = index.get(sid).context("找不到已扫描的来源，请重新扫描")?;
            if let Some(s) = expected.get(sid) {
                adoption::matches_index(s, skill)?;
            }
            let source_id = checked.entry(sid.to_owned()).or_insert_with(|| {
                check_source(store, &config, skill, row).map_err(|e| e.to_string())
            });
            let source_id = source_id.as_ref().map_err(|e| anyhow::anyhow!("{e}"))?;
            ensure!(
                !retry || row["sourceIdentity"] == *source_id,
                "原包目录已被替换，请另行预览"
            );
            let (parent, root) = check_target(store, &config, skill, row, &pending)?;
            row["sourceIdentity"] = json!(source_id);
            row["parentIdentity"] = json!(parent);
            row["rootIdentity"] = json!(root);
            row["op"] = json!(key(&format!("{nonce}:{id}:{n}")));
            row["status"] = json!("ready");
            row["reason"] = json!("");
            Ok(())
        })();
        if let Err(error) = attempt {
            row["status"] = json!("skipped");
            row["reason"] = json!(error.to_string());
        }
    }
    let ready = rows.iter().filter(|r| r["status"] == "ready").count();
    Ok(DistributionPreview {
        id,
        retry,
        ready,
        rows,
    })
}

/// The preview never writes a file or reserves an endpoint. Disabled, occupied
/// and ambiguous destinations stay visible with their own reason.
pub fn preview_distribution(
    store: &Store,
    skills: &[Value],
    agents: &[String],
) -> Result<DistributionPreview> {
    ensure!(
        !skills.is_empty() && !agents.is_empty(),
        "请选择技能和目标端"
    );
    let mut seen = HashSet::new();
    let mut rows = vec![];
    for agent in agents {
        for skill in skills {
            if !seen.insert((agent, text(&skill["id"]))) {
                continue;
            }
            let slug = text(&skill["slug"]);
            let path = ROOTS
                .iter()
                .find(|(name, _)| name == agent)
                .filter(|_| safe_slug(slug))
                .map(|(_, root)| store.home.join(root).join(slug));
            rows.push(
                json!({"id":skill["id"], "slug":slug, "version":skill["version"],
                "source":skill["locations"][0]["path"], "path":path, "agent":agent}),
            );
        }
    }
    prepare(store, unique(), false, rows, skills)
}

fn reconcile(db: &Connection, batch: &mut Value) -> Result<()> {
    if batch["historical"] == true {
        return Ok(());
    }
    let mut receipts = db.prepare_cached("SELECT data FROM ops WHERE id=?")?;
    for row in batch
        .get_mut("rows")
        .and_then(Value::as_array_mut)
        .context("批次记录无效")?
    {
        ensure!(row.is_object(), "分发条目无效，已保留原记录");
        if row["status"] == "skipped" {
            continue;
        }
        let op = text(&row["op"]);
        let raw = receipts
            .query_row([op], |r| r.get::<_, String>(0))
            .optional()?;
        if let Some(raw) = raw {
            let receipt: Value = serde_json::from_str(&raw)?;
            if receipt["action"] == "安装快照"
                && ["op", "id", "version", "slug", "path", "agent"]
                    .iter()
                    .all(|k| receipt[*k] == row[*k])
            {
                row["status"] = json!(if receipt["undone"] == true {
                    "undone"
                } else {
                    "installed"
                });
                row["reason"] = json!("");
            } else {
                row["status"] = json!("interrupted");
                row["reason"] = json!("回执与分发记录不同，请手动核对。");
            }
        } else {
            let pending = meta(
                db,
                &installation::journal(Path::new(text(&row["path"]))),
                Value::Null,
            )?;
            if pending["op"] == op {
                row["status"] = json!("interrupted");
                row["reason"] = json!("安装未完成，请先核对上方待处理记录。");
            } else {
                if row["status"] == "interrupted" || text(&row["reason"]).is_empty() {
                    row["reason"] = json!("执行中断或已关闭未完成记录，请重新预览。");
                }
                row["status"] = json!("failed");
            }
        }
    }
    let mut counts = HashMap::new();
    for row in batch["rows"].as_array().context("批次记录无效")? {
        *counts.entry(text(&row["status"])).or_insert(0usize) += 1;
    }
    batch["counts"] = json!(counts);
    Ok(())
}

/// Freeze each batch against the old ledger before its live intents are retired.
pub(crate) fn archive_distributions(db: &Connection) -> Result<()> {
    let mut query = db.prepare("SELECT key,data FROM meta WHERE key GLOB 'distribution:*'")?;
    let batches = query
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (key, raw) in batches {
        let mut batch: Value = serde_json::from_str(&raw)?;
        if batch["historical"] != true {
            reconcile(db, &mut batch)?;
            batch["historical"] = json!(true);
            db.execute(
                "UPDATE meta SET data=? WHERE key=?",
                [batch.to_string(), key],
            )?;
        }
    }
    Ok(())
}

/// History derives the current state from exact install receipts, including a
/// recovery or per-end undo that took place after distribution completed.
pub fn distribution_history(store: &Store) -> Result<Vec<Value>> {
    let db = store.db()?;
    let mut query =
        db.prepare("SELECT data FROM meta WHERE key GLOB 'distribution:*' ORDER BY rowid DESC")?;
    let mut results = vec![];
    for raw in query.query_map([], |r| r.get::<_, String>(0))? {
        let mut batch: Value = serde_json::from_str(&raw?)?;
        reconcile(&db, &mut batch)?;
        results.push(batch);
    }
    Ok(results)
}

fn previous(db: &Connection, id: &str) -> Result<Value> {
    let mut batch = meta(db, &batch_key(id), Value::Null)?;
    ensure!(batch["id"] == id, "未找到对应的分发批次");
    ensure!(
        batch["historical"] != true,
        "迁入的分发记录只供查阅，请新建分发计划"
    );
    reconcile(db, &mut batch)?;
    Ok(batch)
}

pub fn retry_distribution(store: &Store, id: &str) -> Result<DistributionPreview> {
    let mut batch = previous(&store.db()?, id)?;
    let mut rows = Vec::new();
    for mut row in batch["rows"]
        .take()
        .as_array_mut()
        .context("批次记录无效")?
        .drain(..)
    {
        if row["status"] == "failed" {
            row["prior"] = row["op"].take();
            rows.push(row);
        }
    }
    ensure!(!rows.is_empty(), "没有可重试的失败项");
    prepare(store, id.to_owned(), true, rows, &[])
}

fn reserve(db: &Connection, preview: &DistributionPreview) -> Result<Value> {
    let id = &preview.id;
    let key = batch_key(id);
    if !preview.retry {
        let batch = json!({"id":id, "time":now(), "rows":preview.rows});
        ensure!(
            db.execute(
                "INSERT OR IGNORE INTO meta(key,data) VALUES(?,?)",
                params![key, batch.to_string()]
            )? == 1,
            "此批次已经提交，请到「变更与回退」核对"
        );
        return Ok(batch);
    }
    let mut batch = previous(db, id)?;
    let time = batch["time"].clone();
    let rows = batch["rows"].as_array_mut().context("批次记录无效")?;
    let mut failed = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r["status"] == "failed")
        .map(|(i, r)| (text(&r["op"]).to_owned(), i))
        .collect::<HashMap<_, _>>();
    for row in preview.rows.iter().filter(|r| r["status"] == "ready") {
        let i = failed
            .remove(text(&row["prior"]))
            .context("失败项已处理，请重新预览")?;
        let old = &mut rows[i];
        let mut attempts = old["attempts"].take();
        if attempts.is_null() {
            attempts = json!([]);
        }
        attempts
            .as_array_mut()
            .context("批次记录无效")?
            .push(json!({"op":old["op"],"reason":old["reason"],"time":time}));
        *old = row.clone();
        old["attempts"] = attempts;
    }
    batch["time"] = json!(now());
    write_meta(db, &key, &batch)?;
    Ok(batch)
}

pub fn distribute(
    store: &Store,
    preview: &DistributionPreview,
    progress: &Progress,
) -> Result<Value> {
    let _guard = upgrade::writer(store)?;
    let ready = preview.ready();
    ensure!(ready > 0, "没有可分发的目标");
    let db = store.db()?;
    let index = indexed_packages(store)?;
    let pending = pending_paths(store)?;
    let mut batch = reserve(&db, preview)?;
    progress.total.store(ready, Ordering::Release);
    let mut created = HashMap::new();
    for row in batch["rows"]
        .as_array_mut()
        .context("批次记录无效")?
        .iter_mut()
        .filter(|r| r["status"] == "ready")
    {
        let result = (|| -> Result<()> {
            ensure!(progress.running(), "本项尚未执行，已按要求停止");
            let config = store.config()?;
            let agent = text(&row["agent"]);
            ensure!(
                access::enabled(&config, &format!("skills|{agent}")),
                "目标已停用，请核对权限设置"
            );
            let skill = index
                .get(text(&row["id"]))
                .context("找不到原包，请重新扫描")?;
            ensure!(
                check_source(store, &config, skill, row)? == row["sourceIdentity"],
                "来源目录已被替换"
            );
            let (parent, root) = check_target(store, &config, skill, row, &pending)?;
            let expected = row["rootIdentity"]
                .as_str()
                .or_else(|| created.get(agent).map(String::as_str));
            ensure!(
                row["parentIdentity"] == parent && root.as_deref() == expected,
                "目标目录已变化，请重新预览"
            );
            let op = installation::install_locked(store, skill, agent, Some(text(&row["op"])));
            // A first install may have created this root before the receipt
            // was interrupted. Carry its identity forward only from our intent.
            if root.is_none() {
                let pending;
                let record = match &op {
                    Ok(value) => value,
                    Err(_) => {
                        pending = meta(
                            &db,
                            &installation::journal(Path::new(text(&row["path"]))),
                            Value::Null,
                        )?;
                        &pending
                    }
                };
                if record["op"] == row["op"]
                    && let Some(identity) = record["parentIdentity"].as_str()
                {
                    created.insert(agent.to_owned(), identity.to_owned());
                }
            }
            op?;
            Ok(())
        })();
        if let Err(e) = result {
            row["reason"] = json!(redact(&e.to_string()));
        }
        progress.done.fetch_add(1, Ordering::Release);
    }
    reconcile(&db, &mut batch)?;
    write_meta(&db, &batch_key(&preview.id), &batch)?;
    Ok(batch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_between_two_installs_recovers_the_committed_receipt_and_the_unstarted_item()
    -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path().join("home");
        let dir = home.join(".agents/skills/sample");
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("SKILL.md"), "sample")?;
        fs::create_dir_all(home.join(".codex"))?;
        fs::create_dir_all(home.join(".pi/agent"))?;
        let store = Store::new(home, tmp.path().join("data"))?;
        let skills = store.inventory()?;
        let plan = preview_distribution(&store, &skills, &["Codex".into(), "Pi".into()])?;
        {
            let _guard = upgrade::writer(&store)?;
            let batch = reserve(&store.db()?, &plan)?;
            installation::install_locked(
                &store,
                &skills[0],
                "Codex",
                Some(text(&batch["rows"][0]["op"])),
            )?;
            // Simulate process exit after committing ops and before updating the batch.
        }
        let store = Store::new(store.home, store.data)?;
        let history = distribution_history(&store)?;
        assert_eq!(history[0]["rows"][0]["status"], "installed");
        assert_eq!(history[0]["rows"][1]["status"], "failed");
        let retry = retry_distribution(&store, text(&history[0]["id"]))?;
        assert_eq!(retry.rows().len(), 1);
        assert_eq!(retry.rows()[0]["agent"], "Pi");
        assert!(!store.home.join(".pi/agent/skills/sample").exists());
        let done = distribute(&store, &retry, &Progress::default())?;
        assert_eq!(done["counts"]["installed"], 2);
        assert_eq!(store.load()?.changes.len(), 2);
        Ok(())
    }
}
