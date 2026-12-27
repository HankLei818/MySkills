use crate::{
    catalog::*,
    store::{Store, now},
};
use anyhow::{Context, Result, ensure};
use chrono::Utc;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

mod adoption;
mod diff;
mod distribution;
mod installation;
mod sandbox;
mod upgrade;
#[cfg(windows)]
pub(crate) use adoption::owned as owned_windows_entry;
pub(crate) use adoption::stamp as package_stamp;
pub use adoption::{adopt, preview_adoption};
pub(crate) use diff::compare_metadata;
pub use diff::{ChangedLine, FileChange, FileSignature, PackageDiff, compare_packages};
pub(crate) use distribution::archive_distributions;
pub use distribution::{
    DistributionPreview, distribute, distribution_history, preview_distribution, retry_distribution,
};
pub use installation::{dismiss_install, install, pending_installs};
pub(crate) use sandbox::scoped;
pub use sandbox::{discard_sandbox, sandbox, sandboxes};
pub use upgrade::{TrialImpact, Upgrade, trial_impact, upgrade, upgrade_with_progress};

pub(crate) fn indexed_packages(store: &Store) -> Result<std::collections::HashMap<String, Value>> {
    let Value::Array(skills) = crate::store::meta(&store.db()?, "catalog", json!([]))? else {
        anyhow::bail!("技能索引无效，请重新扫描")
    };
    Ok(skills
        .into_iter()
        .map(|s| (text(&s["id"]).to_owned(), s))
        .collect())
}

fn unique() -> String {
    key(&format!(
        "{}-{}",
        std::process::id(),
        Utc::now().timestamp_nanos_opt().unwrap_or_default()
    ))
}
fn safe_slug(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 160
        && name.chars().next().is_some_and(char::is_alphanumeric)
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "_-.".contains(c))
}
pub fn draft(store: &Store, slug: &str, body: &str, copy: Option<&Value>) -> Result<String> {
    ensure!(
        safe_slug(slug) && !body.trim().is_empty() && body.len() < 1_000_000,
        "请检查技能名和正文"
    );
    ensure!(
        redact(body) == body && !body.contains("[已遮蔽]"),
        "请先移除敏感字段或遮蔽标记"
    );
    let parent = store.data.join("drafts");
    ensure!(!linked_if_present(&parent)?, "草稿区不可为软链");
    fs::create_dir_all(&parent)?;
    let tmp = tempfile::tempdir_in(&store.data)?;
    let dir = tmp.path().join(slug);
    if let Some(s) = copy {
        copy_verified(&source(s)?, &dir, text(&s["version"]))?;
    } else {
        fs::create_dir(&dir)?
    }
    let file = dir.join("SKILL.md");
    fs::write(file, body)?;
    let batch = parent.join(unique());
    fs::rename(tmp.path(), &batch)?;
    Ok(key(&batch.join(slug).canonicalize()?.to_string_lossy()))
}
pub fn destinations(store: &Store) -> Vec<&'static str> {
    store
        .config()
        .map(|c| destinations_for(store, &c))
        .unwrap_or_default()
}
/// The deployment dialog already has the settings snapshot. Do not reopen SQLite every frame.
pub fn destinations_for(store: &Store, config: &Value) -> Vec<&'static str> {
    ROOTS
        .iter()
        .filter(|(agent, root)| {
            !matches!(*agent, "Dia" | "DeepSeek Harness")
                && crate::access::enabled(config, &format!("skills|{agent}"))
                && store.home.join(root).parent().is_some_and(Path::is_dir)
        })
        .map(|i| i.0)
        .collect()
}
pub(crate) fn location(store: &Store, agent: &str, slug: &str) -> Result<PathBuf> {
    ensure!(safe_slug(slug), "此名称不能作为安装目录");
    ensure!(
        !matches!(agent, "Dia" | "DeepSeek Harness"),
        "此 Agent 不支持直接部署"
    );
    let root = store
        .home
        .join(ROOTS.iter().find(|x| x.0 == agent).context("目标未知")?.1);
    let parent = root.parent().unwrap();
    ensure!(
        parent.is_dir(),
        "未找到目标 Agent 目录，请检查安装与读取范围"
    );
    ensure!(
        parent.canonicalize()? == parent && !linked_if_present(&root)?,
        "不向链接目录写入"
    );
    Ok(root.join(slug))
}
pub fn plan(store: &Store, s: &Value, agent: &str) -> Result<PathBuf> {
    let target = location(store, agent, text(&s["slug"]))?;
    ensure!(
        !target.try_exists()? && !linked_if_present(&target)?,
        "同名位置已占用，保留原有文件"
    );
    ensure!(!text(&s["version"]).is_empty(), "缺少完整的包指纹");
    ensure!(!target.starts_with(source(s)?), "来源与目标重叠");
    Ok(target)
}
pub(crate) fn identity(path: &Path) -> Result<String> {
    let meta = path.symlink_metadata()?;
    ensure!(meta.is_dir() && !linked_meta(&meta), "安装位置已替换");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!("{}:{}", meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        Ok(format!("{:?}", meta.created()?))
    }
}
// Persisted install receipts use identity(). New scan records can also
// distinguish two Windows directories created at the same time.
#[cfg(not(windows))]
pub(crate) use identity as package_identity;
#[cfg(windows)]
pub(crate) fn package_identity(path: &Path) -> Result<String> {
    let meta = path.symlink_metadata()?;
    ensure!(meta.is_dir() && !linked_meta(&meta), "安装位置已替换");
    let [volume, id] = owned_windows_entry(path, &meta)?;
    Ok(format!("{volume}:{id}"))
}

/// Explicitly preview pending installs and upgrades without moving any files.
pub fn interrupted(store: &Store) -> Result<Vec<Value>> {
    let mut items = installation::interrupted(store)?;
    items.extend(upgrade::interrupted(store)?);
    Ok(items)
}

pub fn recover_interrupted(store: &Store, item: &Value) -> Result<()> {
    if item["installation"] == true {
        installation::recover(store, item)
    } else {
        upgrade::recover_interrupted(store, item)
    }
}
pub fn undo(store: &Store, op: &Value) -> Result<()> {
    ensure!(
        op["action"] != "接管快照",
        "接管只建立初始备份，不能用它卸载原有技能"
    );
    if op["action"] == "升级快照" {
        upgrade::restore(store, op)
    } else {
        let _guard = op
            .get("migration")
            .map(|_| upgrade::writer(store))
            .transpose()?;
        crate::recovery::undo_install(store, op)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deployment_respects_existing_files() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path().join("home");
        let root = home.join(".agents/skills/count");
        fs::create_dir_all(&root)?;
        fs::create_dir_all(home.join(".codex"))?;
        fs::write(
            root.join("SKILL.md"),
            "---\nname: count\ndescription: Check counts\n---\nVerify",
        )?;
        let store = Store::new(home, tmp.path().join("state"))?;
        let s = store.inventory()?.remove(0);
        let op = install(&store, &s, "Codex")?;
        assert!(install(&store, &s, "Codex").is_err());
        let copy = Path::new(text(&op["path"])).join("SKILL.md");
        fs::write(&copy, "changed")?;
        assert!(undo(&store, &op).is_err());
        fs::copy(root.join("SKILL.md"), &copy)?;
        undo(&store, &op)?;
        assert!(!copy.exists() && root.join("SKILL.md").exists());
        let id = draft(&store, "count", "revised", Some(&s))?;
        assert!(store.inventory()?.iter().any(|x| x["id"] == id));
        Ok(())
    }
}
