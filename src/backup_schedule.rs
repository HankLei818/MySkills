//! An opt-in foreground schedule. A successful manual restore and an explicit
//! review of the file set are required before any unattended push. A claimed
//! run is persisted as stopped, so a crash never schedules a blind retry.
use crate::{
    access,
    catalog::text,
    repository,
    store::{Store, meta, now, write_meta},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};

const KEY: &str = "backup-schedule-v1";

fn hash(v: &V) -> String {
    format!("{:x}", Sha256::digest(v.to_string()))
}
fn machine(db: &Store) -> String {
    hash(&json!([db.home, db.data]))
}
fn list(v: &V) -> &[V] {
    v.as_array().map_or(&[], Vec::as_slice)
}

pub fn load(db: &Store) -> Result<V> {
    meta(&db.db()?, KEY, V::Null)
}
fn replace(db: &Store, old: &V, state: V) -> Result<V> {
    let mut cx = db.db()?;
    let tx = cx.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    ensure!(
        meta(&tx, KEY, V::Null)? == *old,
        "计划在另一窗口中有更改，请重新核对"
    );
    write_meta(&tx, KEY, &state)?;
    tx.commit()?;
    Ok(state)
}
pub fn turn_off(db: &Store, old: &V) -> Result<V> {
    replace(db, old, V::Null)
}
pub fn pause(db: &Store, old: &V) -> Result<V> {
    ensure!(old.is_object(), "尚未启用备份计划");
    let mut v = old.clone();
    v["paused"] = json!(true);
    v["message"] = json!("计划已暂停。重新核对范围后可开启。");
    replace(db, old, v)
}
pub fn due(s: &V, t: i64) -> bool {
    s["paused"] == false && s["next"].as_i64().is_some_and(|at| at > 0 && t >= at)
}
fn period(days: u64) -> Result<i64> {
    ensure!(matches!(days, 1 | 7 | 30), "请选择每天、每 7 天或每 30 天");
    Ok(days as i64 * 86_400)
}
pub fn postpone(db: &Store, old: &V) -> Result<V> {
    ensure!(
        old["automatic"] == false && due(old, now()),
        "当前没有到期提醒"
    );
    let mut v = old.clone();
    v["next"] = json!(now() + period(v["days"].as_u64().unwrap_or(0))?);
    replace(db, old, v)
}
pub fn connections(db: &Store) -> Result<Vec<V>> {
    let data = repository::handle("status", &json!({}), &db.data, &[])?;
    Ok(list(&data["repos"]).to_vec())
}

fn connection(db: &Store, id: &str) -> Result<V> {
    connections(db)?
        .into_iter()
        .find(|s| s["id"] == id)
        .context("仓库已断开，请重新连接")
}

fn check_sources(db: &Store, r: &V, skills: &[V]) -> Result<()> {
    ensure!(
        r["private"] == true
            && r["platformId"].is_u64()
            && r["mode"] != "pull"
            && r["metadata"] != true,
        "仅支持已核验的私库。请关闭分类同步，使用可备份模式。"
    );
    let sources = list(&r["scope"]);
    ensure!(!sources.is_empty(), "请先选择备份范围");
    let cfg = db.config()?;
    for src in sources {
        let skill = skills
            .iter()
            .find(|s| s["id"] == src["id"])
            .context("技能已移除或未授权")?;
        let loc = list(&skill["locations"])
            .iter()
            .find(|l| l["path"] == src["path"] && l["agent"] == src["agent"])
            .context("来源位置已变化")?;
        let agent = text(&src["agent"]);
        let path = Path::new(text(&src["path"]));
        let project = matches!(text(&loc["scope"]), "项目" | "源码")
            || path.starts_with(db.home.join("Projects"));
        let custom = agent == "自定义";
        ensure!(
            skill["archived"] != true
                && loc["link"] != true
                && loc["blocked"] != true
                && loc["broken"] != true
                && path.is_absolute()
                && access::enabled(&cfg, &format!("skills|{agent}"))
                && (!project || access::enabled(&cfg, "project"))
                && (!custom
                    || list(&cfg["roots"])
                        .iter()
                        .any(|root| path.starts_with(text(root))
                            && access::enabled(&cfg, &format!("folder|{}", text(root))))),
            "存在停用、归档、链接或受限来源，请改用手动备份"
        );
        ensure!(
            !crate::catalog::linked(path)?
                && path.canonicalize()? == path
                && src["target"] == src["path"],
            "来源路径或目标发生变化，请重新选择"
        );
    }
    Ok(())
}

fn checked_files(r: &V, report: &V, initial: bool) -> Result<V> {
    ensure!(
        report["head"] == r["head"] && !text(&r["head"]).is_empty(),
        "远端提交已变化，请先手动核对"
    );
    ensure!(
        report["scopeDigest"] == hash(&r["scope"]),
        "备份范围已变化，请重新确认"
    );
    let rows = list(&report["rows"]);
    let mut files = BTreeMap::new();
    for row in rows {
        let key = text(&row["key"]);
        let Some(source) = list(&r["scope"])
            .iter()
            .find(|s| s["key"] == key && s["id"] == row["id"])
        else {
            anyhow::bail!("来源映射已变化")
        };
        ensure!(
            row["coverage"]["status"] == "complete"
                && row["remoteCoverage"]["status"] == "complete"
                && row["remote"] == r["base"][key]
                && !text(&row["remote"]).is_empty()
                && row["removed"] == json!([])
                && row["skipped"] == json!([])
                && !list(&row["files"]).is_empty()
                && row["executable"].is_array(),
            "存在冲突、排除项或不完整备份，请先手动处理"
        );
        ensure!(
            if row["local"] == row["remote"] {
                row["state"] == "已一致" && row["ready"] != true
            } else {
                !initial && row["state"] == "待更新" && row["ready"] == true
            },
            "请先手动同步所选文件并核对结果"
        );
        ensure!(files.insert(key,json!({"agent":source["agent"],"files":row["files"],"executable":row["executable"]})).is_none(),"来源重复");
    }
    ensure!(
        !files.is_empty() && files.len() == list(&r["scope"]).len(),
        "有未核对的来源"
    );
    Ok(json!(files))
}

fn request(db: &Store, r: &V, skills: &[V]) -> Result<V> {
    check_sources(db, r, skills)?;
    repository::handle(
        "preview",
        &json!({"repo":r["id"],"expectedBinding":repository::binding(r)}),
        &db.data,
        skills,
    )
}
pub struct Review {
    state: V,
    prior: V,
    pub files: V,
}
impl Review {
    pub fn state(&self) -> &V {
        &self.state
    }
    pub fn confirm(self, db: &Store) -> Result<V> {
        ensure!(self.state["device"] == machine(db), "设备或数据路径已变化");
        replace(db, &self.prior, self.state)
    }
}
pub fn review(db: &Store, id: &str, days: u64, automatic: bool) -> Result<Review> {
    let delay = period(days)?;
    let prior = load(db)?;
    let r = connection(db, id)?;
    ensure!(
        repository::rehearsed(&r),
        "请先在这个仓库手动取回草稿并核对内容"
    );
    let files = if automatic {
        ensure!(r["restoredHead"] == r["head"], "请先取回并核对当前提交");
        let data = db.load()?;
        checked_files(&r, &request(db, &r, &data.skills)?, true)?
    } else {
        V::Null
    };
    let state = json!({"repo":id,"name":r["name"],"branch":r["branch"],"path":r["path"],
        "head":r["head"],"binding":repository::binding(&r),"scope":hash(&r["scope"]),
        "files":hash(&files),"packages":list(&r["scope"]).len(),"device":machine(db),
        "days":days,"next":now()+delay,"paused":false,"automatic":automatic,"message":"已确认，尚未到期"});
    Ok(Review {
        state,
        prior,
        files,
    })
}

// Recheck the same scope before both preview and apply. apply itself checks the
// preview token against the fresh remote head, local bytes and connection.
fn perform(db: &Store, active: &V) -> Result<String> {
    ensure!(active["device"] == machine(db), "本机数据路径已变化");
    let r = connection(db, text(&active["repo"]))?;
    ensure!(
        active["binding"] == repository::binding(&r)
            && repository::rehearsed(&r)
            && active["scope"] == hash(&r["scope"])
            && active["head"] == r["head"],
        "仓库、范围或提交已变化"
    );
    let data = db.load()?;
    let report = request(db, &r, &data.skills)?;
    let files = checked_files(&r, &report, false)?;
    ensure!(
        active["files"] == hash(&files),
        "文件或执行属性发生变化，请先手动核对"
    );
    if list(&report["rows"])
        .iter()
        .all(|row| row["local"] == row["remote"])
    {
        return Ok(text(&r["head"]).into());
    }
    check_sources(db, &r, &data.skills)?;
    ensure!(load(db)? == *active, "计划已停用");
    let result = repository::handle(
        "apply",
        &json!({"repo":r["id"],"token":report["token"]}),
        &db.data,
        &data.skills,
    )?;
    let head = text(&result["head"]);
    ensure!(
        head.len() == 40 && result["pushed"] == true && result["count"] == active["packages"],
        "未确认本次推送"
    );
    Ok(head.into())
}
fn run(
    db: &Store,
    old: &V,
    t: i64,
    perform: impl FnOnce(&Store, &V) -> Result<String>,
) -> Result<V> {
    ensure!(
        old["automatic"] == true && due(old, t),
        "当前没有到期的自动备份"
    );
    let interval = period(old["days"].as_u64().unwrap_or(0))?;
    let mut next = old.clone();
    next["paused"] = json!(true);
    next["lastAttempt"] = json!(t);
    next["message"] = json!("上次操作未确认，请手动预览远端后重新开启");
    let claimed = replace(db, old, next.clone())?;
    match perform(db, &claimed) {
        Ok(head) => {
            let skipped = claimed["head"] == head;
            next["head"] = json!(head);
            next["lastChecked"] = json!(t);
            next["paused"] = json!(false);
            next["next"] = json!(t + interval);
            next["message"] = json!(if skipped {
                "核对通过，文件无变化"
            } else {
                "已备份并回读远端提交"
            });
        }
        Err(e) => {
            let message = crate::catalog::redact(&e.to_string());
            next["message"] = json!(format!(
                "计划已暂停，请手动预览。{}",
                message.chars().take(120).collect::<String>()
            ));
        }
    }
    replace(db, &claimed, next)
}
pub fn run_due(db: &Store, state: &V) -> Result<V> {
    run(db, state, now(), perform)
}

#[cfg(test)]
mod tests;
