//! Compare two Git-style inventories. The catalog's package fingerprint uses
//! a different format and must never be compared to a manifest digest.
use super::*;
use crate::{access, catalog, manage, store::Store};

pub(in crate::repository) fn missing_scripts(files: &Files) -> Result<usize> {
    let mut found = coverage::Exclusions::default();
    found.references(files)?;
    Ok(found.report("", true)["effects"]["script"]
        .as_u64()
        .unwrap_or(0) as usize)
}

fn compare(path: &Path, expected: &Entries) -> Result<(&'static str, &'static str)> {
    let before = manage::package_identity(path)?;
    ensure!(path.canonicalize()? == path, "文件路径已变化或经过链接");
    let (actual, skipped) = snapshot(path)?;
    ensure!(
        manage::package_identity(path)? == before && path.canonicalize()? == path,
        "文件路径已变化或经过链接"
    );
    if !skipped.paths.is_empty() {
        return Ok(("unknown", "unknown"));
    }
    if !actual.keys().eq(expected.keys()) {
        return Ok(("different", "unknown"));
    }
    let content = actual
        .iter()
        .all(|(name, (_, bytes))| sha(bytes) == expected[name].1);
    let permissions = if !cfg!(unix) {
        "unknown"
    } else if actual
        .iter()
        .all(|(name, (mode, _))| *mode == expected[name].0)
    {
        "same"
    } else {
        "different"
    };
    Ok((if content { "same" } else { "different" }, permissions))
}

fn draft(store: &Store, config: &Value, item: &Value, expected: &Entries) -> &'static str {
    if item.get("path").is_none() {
        return "pending";
    }
    let batch = field(item, "batch");
    if !access::enabled(config, "skills|草稿") || !portable::portable_id(batch) {
        return "unknown";
    }
    let drafts = store.data.join("drafts");
    let parent = drafts.join(batch);
    let path = parent.join(field(item, "slug"));
    if item["path"].as_str().map(Path::new) != Some(path.as_path())
        || item["id"] != catalog::key(&path.to_string_lossy())
        || linked(&drafts).unwrap_or(true)
        || linked(&parent).unwrap_or(true)
        || path.canonicalize().ok().as_deref() != Some(path.as_path())
    {
        return "changed";
    }
    let (Some(id), Ok(current)) = (
        item["targetIdentity"].as_str(),
        manage::package_identity(&path),
    ) else {
        return "unknown";
    };
    if current != id {
        return "changed";
    }
    match compare(&path, expected) {
        Ok(("same", "same")) => "verified",
        Ok(("same", "unknown")) if !cfg!(unix) => "verified",
        Ok(("different", _) | (_, "different")) => "changed",
        _ => "unknown",
    }
}

/// Inspect one explicit destination, independent of whether a draft has
/// already been retrieved. Neither path is created, installed or executed.
pub fn targets(store: &Store, row: &Value, agent: &str, slug: &str) -> Result<Value> {
    ensure!(
        portable::valid_slug(slug)
            && (row["slug"] == slug || (row["legacy"] == true && row.get("path").is_none())),
        "请确认每个旧版技能的安全目录名"
    );
    let entries: Entries = serde_json::from_value(row["files"].clone()).context("恢复内容缺失")?;
    let digest = sha(&serde_json::to_vec(&entries)?);
    ensure!(
        entries.len() <= 2000 && entries.contains_key("SKILL.md") && row["digest"] == digest,
        "目录被占用或清单不一致"
    );
    let coverage = coverage::verified(&row["coverage"], &digest);
    let missing = row["missingScripts"].as_u64().unwrap_or(0);
    let script_risk = missing > 0 || coverage["effects"]["script"].as_u64().unwrap_or(0) > 0;
    let executable = entries
        .values()
        .filter(|(mode, _)| mode == "100755")
        .count();
    let mut result = json!({"key":row["key"],"agent":agent,"slug":slug,"state":"unavailable","occupied":null,
        "content":"unknown","permissions":"unknown","missingScripts":missing,"scriptRisk":script_risk,
        "executable":executable,"draft":"unknown"});
    let config = store.config()?;
    if store.setup_state()? == "restored" {
        return Ok(result);
    }
    result["draft"] = json!(draft(store, &config, row, &entries));
    if !access::enabled(&config, &format!("skills|{agent}"))
        || matches!(agent, "Dia" | "DeepSeek Harness")
    {
        result["state"] = json!("blocked");
        return Ok(result);
    }
    let Some((_, subdir)) = catalog::ROOTS.iter().find(|(name, _)| *name == agent) else {
        return Ok(result);
    };
    let root = store.home.join(subdir);
    let Some(parent) = root.parent() else {
        return Ok(result);
    };
    if !parent.is_dir() {
        return Ok(result);
    }
    let Ok(target) = manage::location(store, agent, slug) else {
        result["state"] = json!("blocked");
        return Ok(result);
    };
    match target.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            result["occupied"] = json!(false);
            result["state"] = json!("free");
        }
        Ok(meta) => {
            result["occupied"] = json!(true);
            result["state"] = json!("occupied");
            if meta.is_dir()
                && !catalog::linked_meta(&meta)
                && let Ok((content, permissions)) = compare(&target, &entries)
            {
                result["content"] = json!(content);
                result["permissions"] = json!(permissions);
            }
        }
        Err(_) => result["state"] = json!("blocked"),
    }
    Ok(result)
}
