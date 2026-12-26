//! The catalog key identifies a path. A portable asset may have many installation
//! instances; equality of names or content alone never assigns a shared asset.
use crate::{
    access,
    catalog::{fingerprint, key, text},
    store::{Dataset, Store, meta, now, write_meta},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::{Value as V, json};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

fn ready(db: &Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='skill_identity')",
        [],
        |r| r.get(0),
    )?)
}

fn init(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS skill_identity (
             legacy TEXT PRIMARY KEY, asset TEXT NOT NULL, instance TEXT NOT NULL UNIQUE,
             first_scan INTEGER NOT NULL, last_scan INTEGER NOT NULL, observed TEXT NOT NULL,
             independent INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS skill_moves (
             instance TEXT NOT NULL, asset TEXT NOT NULL, previous TEXT NOT NULL,
             current TEXT NOT NULL, prior_instance TEXT NOT NULL, prior_asset TEXT NOT NULL,
             version TEXT NOT NULL, moved INTEGER NOT NULL);",
    )?;
    Ok(())
}

fn physical(s: &V) -> &V {
    s["locations"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|l| l["link"] == false && l["broken"] != true && l["blocked"] != true)
        .unwrap_or(&V::Null)
}

fn register(db: &Connection, skills: &[V], verify_receipts: bool) -> Result<()> {
    let scan: i64 = db.query_row(
        "SELECT coalesce(max(last_scan),0)+1 FROM skill_identity",
        [],
        |r| r.get(0),
    )?;
    let mut upsert = db.prepare(
        "INSERT INTO skill_identity(legacy,asset,instance,first_scan,last_scan,observed)
        VALUES (?1, lower(hex(randomblob(16))), lower(hex(randomblob(16))), ?2,?2,?3)
        ON CONFLICT(legacy) DO UPDATE SET last_scan=excluded.last_scan, observed=excluded.observed
        RETURNING independent",
    )?;
    let mut paths = HashMap::new();
    for s in skills {
        let l = physical(s);
        let state = json!({"path":l["path"],"scope":l["scope"],"agent":l["agent"],"slug":s["slug"],"version":s["version"]});
        let settled: bool = upsert
            .query_row(params![text(&s["id"]), scan, state.to_string()], |r| {
                r.get(0)
            })?;
        if verify_receipts && !settled && l["scope"] == "个人" {
            paths.insert(text(&l["path"]), s);
        }
    }
    // Only the exact installation we published can inherit its source asset.
    // A copied folder with the same bytes is a separate instance by default.
    if !paths.is_empty() {
        let mut ops = db.prepare(
            "SELECT data FROM ops WHERE json_extract(data,'$.action')='安装快照'
            AND json_extract(data,'$.undone')=0 ORDER BY rowid DESC",
        )?;
        let mut installs = Vec::new();
        for row in ops.query_map([], |r| r.get::<_, String>(0))? {
            let op: V = serde_json::from_str(&row?)?;
            let path = text(&op["path"]);
            let Some(s) = paths.remove(path) else {
                continue;
            };
            if !text(&s["version"]).is_empty()
                && s["version"] == op["version"]
                && s["slug"] == op["slug"]
                && physical(s)["agent"] == op["agent"]
                && Path::new(path).parent().is_some_and(|root| {
                    crate::manage::identity(root).is_ok_and(|id| op["parentIdentity"] == id)
                })
                && crate::manage::identity(Path::new(path)).is_ok_and(|id| op["identity"] == id)
            {
                installs.push((op, s));
            }
        }
        // Replay the latest receipt per destination, oldest first. A deployment
        // may itself have been the source of a later one before this upgrade.
        for (op, s) in installs.into_iter().rev() {
            db.execute(
                "UPDATE skill_identity AS target SET asset=src.asset, independent=1
                FROM skill_identity AS src WHERE src.legacy=?1 AND target.legacy=?2
                AND src.legacy!=target.legacy AND src.last_scan=?3
                AND src.first_scan<=target.first_scan
                AND json_extract(src.observed,'$.version')=?4",
                params![text(&op["id"]), text(&s["id"]), scan, text(&op["version"])],
            )?;
        }
    }
    Ok(())
}

/// Must run in the same transaction as catalog replacement. Seed the previous
/// catalog first so a move before the first post-upgrade rescan remains visible.
pub(crate) fn record(db: &Connection, skills: &[V]) -> Result<()> {
    if !ready(db)? {
        init(db)?;
        let old = meta(db, "catalog", json!([]))?;
        register(db, old.as_array().context("已有目录索引无效")?, false)?;
    }
    register(db, skills, true)
}

fn eligible(s: &V, config: &V) -> bool {
    let scope = text(&s["scope"]);
    let path = Path::new(text(&s["path"]));
    if !path.is_absolute() || text(&s["version"]).is_empty() {
        return false;
    }
    if scope == "登记" {
        return config["roots"].as_array().into_iter().flatten().any(|r| {
            path.starts_with(text(r)) && access::enabled(config, &format!("folder|{}", text(r)))
        });
    }
    let agent = text(&s["agent"]);
    (matches!(scope, "个人" | "共享")
        || matches!(scope, "项目" | "源码") && access::enabled(config, "project"))
        && access::enabled(config, &format!("skills|{agent}"))
}

fn enrich(db: &Connection, skills: &mut [V], config: &V) -> Result<()> {
    let mut rows = db.prepare(
        "SELECT legacy,asset,instance,first_scan,last_scan,observed,independent,m.data
        FROM skill_identity LEFT JOIN meta m ON m.key='upstream/' || legacy",
    )?;
    let mut records = HashMap::new();
    let mut entries = rows.query([])?;
    while let Some(row) = entries.next()? {
        let id: String = row.get(0)?;
        let mut value: V = serde_json::from_str(&row.get::<_, String>(5)?)?;
        ensure!(value.is_object(), "技能身份记录损坏，请检查快照");
        value["id"] = json!(id);
        value["assetId"] = json!(row.get::<_, String>(1)?);
        value["instanceId"] = json!(row.get::<_, String>(2)?);
        value["firstScan"] = json!(row.get::<_, i64>(3)?);
        value["lastScan"] = json!(row.get::<_, i64>(4)?);
        value["independent"] = json!(row.get::<_, bool>(6)?);
        if let Some(raw) = row.get::<_, Option<String>>(7)? {
            let upstream: V = serde_json::from_str(&raw)?;
            if upstream.is_object() {
                value["origin"] = json!({"host":upstream["host"],"name":upstream["name"],"branch":upstream["branch"],"path":upstream["path"]});
            }
        }
        records.insert(id, value);
    }
    let mut previous = HashMap::<String, Vec<String>>::new();
    let mut moves = db.prepare("SELECT instance,previous FROM skill_moves ORDER BY rowid")?;
    for row in moves.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))? {
        let (instance, legacy) = row?;
        previous.entry(instance).or_default().push(legacy);
    }
    let active = skills
        .iter()
        .map(|s| text(&s["id"]).to_owned())
        .collect::<HashSet<_>>();
    let mut missing = HashMap::<&str, Vec<&V>>::new();
    for (id, row) in &records {
        if !active.contains(id) && eligible(row, config) {
            missing.entry(text(&row["version"])).or_default().push(row);
        }
    }
    let labels = meta(db, "labels", json!({}))?;
    for s in skills {
        ensure!(s.is_object(), "技能索引损坏，请检查快照");
        let id = text(&s["id"]).to_owned();
        let Some(current) = records.get(&id) else {
            continue;
        };
        for field in ["assetId", "instanceId", "origin"] {
            s[field] = current[field].clone();
        }
        let instance = text(&current["instanceId"]);
        s["legacyIds"] = json!(
            previous
                .get(instance)
                .map(Vec::as_slice)
                .unwrap_or_default()
        );
        if current["independent"] == true || !eligible(current, config) {
            continue;
        }
        let mut choices = vec![];
        for &old in missing.get(text(&s["version"])).into_iter().flatten() {
            // If the paths were seen together, one cannot be a move of the other.
            if old["lastScan"].as_i64() >= current["firstScan"].as_i64() {
                continue;
            }
            let mut candidate = old.clone();
            let prior = &labels[text(&old["id"])];
            candidate["current"] = json!(id);
            candidate["currentPath"] = current["path"].clone();
            candidate["currentInstance"] = current["instanceId"].clone();
            candidate["group"] = prior["group"].clone();
            candidate["alias"] = prior["alias"].clone();
            candidate["starred"] = prior["starred"].clone();
            candidate["pinned"] = prior["pinned"].clone();
            candidate["archived"] = prior["archived"].clone();
            candidate["metadata"] = json!(key(
                &json!([prior, labels[&id], current["origin"]]).to_string()
            ));
            choices.push(candidate);
        }
        if !choices.is_empty() {
            choices.sort_by(|a, b| text(&a["path"]).cmp(text(&b["path"])));
            s["moveCandidates"] = V::Array(choices);
        }
    }
    Ok(())
}

pub(crate) fn attach(db: &Connection, data: &mut Dataset) -> Result<()> {
    if data.skills.is_empty() {
        return Ok(());
    }
    if !ready(db)? {
        let tx = db.unchecked_transaction()?;
        init(&tx)?;
        register(&tx, &data.skills, false)?;
        tx.commit()?;
    }
    enrich(db, &mut data.skills, &data.config)
}

fn move_metadata(db: &Connection, old: &str, new: &str) -> Result<()> {
    let mut labels = meta(db, "labels", json!({}))?;
    if let Some(prior) = labels.as_object_mut().context("分类记录无效")?.remove(old) {
        ensure!(
            labels[new].is_null() || labels[new].is_object(),
            "目标分类记录无效"
        );
        for (k, v) in prior.as_object().context("原分类记录无效")? {
            ensure!(
                labels[new][k].is_null() || labels[new][k] == *v,
                "新旧位置的标记冲突，请先核对，已保留两份记录"
            );
            labels[new][k] = v.clone();
        }
        write_meta(db, "labels", &labels)?;
    }
    let old_key = format!("upstream/{old}");
    let new_key = format!("upstream/{new}");
    let binding = meta(db, &old_key, V::Null)?;
    if !binding.is_null() {
        let current = meta(db, &new_key, V::Null)?;
        ensure!(
            current.is_null() || current == binding,
            "新旧来源仓库不一致，已保留两份记录"
        );
        write_meta(db, &new_key, &binding)?;
        db.execute("DELETE FROM meta WHERE key=?", [old_key])?;
    }
    db.execute("INSERT INTO versions(sid,version,created) SELECT ?1,version,created FROM versions WHERE sid=?2
        ON CONFLICT(sid,version) DO UPDATE SET created=min(created,excluded.created)",params![new,old])?;
    db.execute("DELETE FROM versions WHERE sid=?", [old])?;
    Ok(())
}

impl Store {
    /// A move changes local association only. Never retarget permissions,
    /// deployment receipts, backup scopes, or already frozen experiments.
    pub fn confirm_move(&self, choice: &V) -> Result<()> {
        let mut db = self.db()?;
        let has_lab =
            crate::lab::database::read(&self.data, std::time::Duration::from_secs(2))?.is_some();
        if has_lab {
            let lab = crate::store::check_database(&self.data, "lab.sqlite3")?;
            ensure!(lab.canonicalize()? == lab, "实验库位置已变化，请先核对");
            db.execute(
                "ATTACH DATABASE ? AS experiments",
                [lab.to_str().context("实验库路径无效")?],
            )?;
        }
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let config = crate::store::read_config(&tx)?;
        let mut skills: Vec<V> = serde_json::from_value(meta(&tx, "catalog", json!([]))?)?;
        enrich(&tx, &mut skills, &config)?;
        let old = text(&choice["id"]);
        let new = text(&choice["current"]);
        let s = skills
            .iter()
            .find(|s| s["id"] == new)
            .context("目标已变化，请先重新扫描")?;
        ensure!(
            s["moveCandidates"]
                .as_array()
                .is_some_and(|v| v.contains(choice)),
            "位置或标记已变化，请重新核对"
        );
        let original = Path::new(text(&choice["path"]));
        let dest = Path::new(text(&choice["currentPath"]));
        let parent = original.parent().context("旧位置无效")?;
        ensure!(
            parent.canonicalize()? == parent
                && parent.is_dir()
                && original
                    .symlink_metadata()
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
            "原位置仍存在或无法核实，已保留两份记录"
        );
        ensure!(
            dest.canonicalize()? == dest && fingerprint(dest) == choice["version"],
            "目标目录或内容已变化，请重新扫描"
        );
        move_metadata(&tx, old, new)?;
        if has_lab {
            // Only change the lookup key. The original signed/frozen payload,
            // evidence references, candidate and trial answers are immutable.
            tx.execute(
                "UPDATE experiments.lab SET skill=?1 WHERE skill=?2",
                params![new, old],
            )?;
        }
        tx.execute("INSERT INTO skill_moves(instance,asset,previous,current,prior_instance,prior_asset,version,moved)
            SELECT a.instance,a.asset,a.legacy,b.legacy,b.instance,b.asset,?3,?4 FROM skill_identity a,skill_identity b
            WHERE a.legacy=?1 AND b.legacy=?2",params![old,new,text(&choice["version"]),now()])?;
        tx.execute("DELETE FROM skill_identity WHERE legacy=?", [old])?;
        ensure!(
            tx.execute(
                "UPDATE skill_identity SET instance=?1,asset=?2,independent=1 WHERE legacy=?3",
                params![text(&choice["instanceId"]), text(&choice["assetId"]), new]
            )? == 1,
            "安装实例已变化"
        );
        tx.commit()?;
        Ok(())
    }

    pub fn keep_separate(&self, skill: &V) -> Result<()> {
        let db = self.db()?;
        ensure!(
            db.execute(
                "UPDATE skill_identity SET independent=1 WHERE legacy=?1 AND instance=?2
            AND json_extract(observed,'$.version')=?3 AND independent=0",
                params![
                    text(&skill["id"]),
                    text(&skill["instanceId"]),
                    text(&skill["version"])
                ]
            )? == 1,
            "此实例已处理或内容有变，请刷新后重试"
        );
        Ok(())
    }
}
