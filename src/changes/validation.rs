use super::*;
use crate::{access, manage, store::meta};
use std::path::Path;

pub(super) fn enabled(config: &V, loc: &V) -> bool {
    let agent = text(&loc["agent"]);
    if !access::enabled(config, &format!("skills|{agent}")) {
        return false;
    }
    if agent == "自定义" {
        let path = Path::new(text(&loc["path"]));
        return array(&config["roots"]).iter().any(|r| {
            path.starts_with(text(r)) && access::enabled(config, &format!("folder|{}", text(r)))
        });
    }
    true
}

pub(super) fn verify_skill(config: &V, skill: &V, version: &str) -> Result<std::path::PathBuf> {
    let loc = &skill["locations"][0];
    ensure!(enabled(config, loc), "此技能来源已停用，请检查扫描设置");
    ensure!(
        !version.is_empty() && skill["version"] == version,
        "技能版本已变化，请重新核对"
    );
    let root = catalog::source(skill).context("技能位置或权限已变化，请重新扫描")?;
    ensure!(
        catalog::fingerprint(&root) == version,
        "技能包内容或权限已变化，请重新扫描并核对差异"
    );
    Ok(root)
}

fn candidate(store: &Store, db: &Connection, item: &V, id: &str) -> Result<V> {
    let config = meta(db, "config", json!({}))?;
    let skills = meta(db, "catalog", json!([]))?;
    let old = array(&skills)
        .iter()
        .find(|s| s["id"] == item["skillId"] && s["slug"] == item["slug"])
        .context("原技能已移出范围，请重新诊断")?;
    verify_skill(&config, old, text(&item["baseline"]))?;
    let draft = array(&skills)
        .iter()
        .find(|s| s["id"] == id)
        .context("找不到候选草稿，请刷新后重新选择")?;
    let loc = &draft["locations"][0];
    ensure!(
        draft["slug"] == item["slug"]
            && draft["id"] != item["skillId"]
            && draft["version"] != item["baseline"]
            && loc["scope"] == "草稿"
            && loc["link"] == false,
        "请选择内容不同的同名独立草稿"
    );
    let source = verify_skill(&config, draft, text(&draft["version"]))?;
    ensure!(
        source.file_name().and_then(|s| s.to_str()) == Some(text(&item["slug"]))
            && source.parent().and_then(Path::parent) == Some(&store.data.join("drafts")),
        "候选位置不在工作台草稿区，请重新选择"
    );
    Ok(draft["version"].clone())
}

fn receipt(db: &Connection, id: &str) -> Result<V> {
    let raw: String = db
        .query_row("SELECT data FROM ops WHERE id=?", [id], |r| r.get(0))
        .context("没有找到对应的操作回执")?;
    let op: V = serde_json::from_str(&raw)?;
    ensure!(op["op"] == id, "操作回执编号不符");
    Ok(op)
}

fn deployment(store: &Store, db: &Connection, item: &V, id: &str, undone: bool) -> Result<V> {
    let op = receipt(db, id)?;
    ensure!(
        op["action"] == "升级快照"
            && op["slug"] == item["slug"]
            && op["agent"] == item["agent"]
            && op["id"] == item["candidateId"]
            && op["previousVersion"] == item["baseline"]
            && op["version"] == item["candidateVersion"],
        "升级回执与验证的 Agent、旧版或草稿不符，不能标记为已验证"
    );
    ensure!(
        op["undone"] == undone,
        "{}",
        if undone {
            "尚未恢复原版，请先完成实际回退"
        } else {
            "试用版本已撤回，请核对回执"
        }
    );
    ensure!(
        op["time"]
            .as_i64()
            .is_some_and(|t| t >= item["validatedAt"].as_i64().unwrap_or(0)),
        "这次升级早于验证，请核对回执"
    );
    let old = receipt(db, text(&op["previous"]))?;
    ensure!(
        matches!(text(&old["action"]), "安装快照" | "升级快照" | "接管快照")
            && old["version"] == op["previousVersion"]
            && old["identity"] == op["previousIdentity"]
            && old["undone"] == false
            && ["agent", "slug", "path"].iter().all(|&k| old[k] == op[k]),
        "升级前的归属或版本与历史回执不一致"
    );
    let agent = text(&op["agent"]);
    let root = catalog::ROOTS
        .iter()
        .find(|(a, _)| *a == agent)
        .context("此 Agent 没有独立技能目录")?
        .1;
    ensure!(
        access::enabled(&meta(db, "config", json!({}))?, &format!("skills|{agent}")),
        "目标扫描已停用，请先检查设置"
    );
    let parent = store.home.join(root);
    let path = parent.join(text(&op["slug"]));
    ensure!(
        path == Path::new(text(&op["path"]))
            && path.parent() == Some(&parent)
            && path.canonicalize().ok().as_ref() == Some(&path)
            && manage::identity(&parent)? == op["parentIdentity"],
        "部署目录或上级位置已变化，请先检查归属"
    );
    let expected = if undone { &old } else { &op };
    ensure!(
        manage::identity(&path)? == expected["identity"]
            && catalog::fingerprint(&path) == expected["version"],
        "目标版本或目录已变化，请重新扫描并核对差异"
    );
    Ok(op)
}

pub(super) fn advance(
    store: &Store,
    db: &Connection,
    item: &mut V,
    action: &str,
    body: &V,
) -> Result<()> {
    match (text(&item["stage"]), action) {
        ("pending" | "draft" | "validated", "draft") => {
            let id = text(&body["candidateId"]);
            let version = candidate(store, db, item, id)?;
            item["candidateId"] = json!(id);
            item["candidateVersion"] = version;
            for key in [
                "planUid",
                "agent",
                "textOnly",
                "fixed",
                "guards",
                "validatedAt",
            ] {
                item[key] = V::Null;
            }
            item["planUids"] = json!([]);
            item["stage"] = json!("draft");
        }
        ("draft" | "validated", "plan") => {
            ensure!(
                candidate(store, db, item, text(&item["candidateId"]))? == item["candidateVersion"],
                "草稿已有变化，请重新关联并复测"
            );
            let result = assessment::verify(store, item, body)?;
            for key in ["planUids", "textOnly", "fixed", "guards"] {
                item[key] = result[key].clone();
            }
            item["planUid"] = result["planUids"][0].clone();
            item["agent"] = body["agent"].clone();
            item["validatedAt"] = json!(now());
            item["stage"] = json!("validated");
        }
        ("validated", "trial") => {
            let op = deployment(store, db, item, text(&body["op"]), false)?;
            item["op"] = op["op"].clone();
            item["trialAt"] = op["time"].clone();
            item["stage"] = json!("trial");
        }
        ("trial", "keep") => {
            deployment(store, db, item, text(&item["op"]), false)?;
            item["stage"] = json!("kept");
        }
        ("trial" | "kept", "revert") => {
            let op = deployment(store, db, item, text(&item["op"]), true)?;
            item["revertedAt"] = op["time"].clone();
            item["stage"] = json!("reverted");
        }
        _ => bail!("当前进度不能执行此操作，请先完成上一步"),
    }
    Ok(())
}
