//! The Git selection is separate from the all-or-nothing private snapshot.
//! A bound connection checks current permissions without opening skill files.
use super::*;
mod progress;
mod targets;
use crate::migration::{SNAPSHOT_DIRS, is_snapshot, snapshot_root};
pub(crate) use progress::{check_binding, install_link, verify_live};
pub(super) use progress::{index, publish, restricted};
pub use progress::{progress, rollback};
pub(super) use targets::missing_scripts;
pub use targets::targets;

const DISABLED: &str = "来源已停用，保留原位置";

pub(super) fn check_source(config: &Value, location: &Value) -> Result<()> {
    let agent = field(location, "agent");
    let allowed = if agent == "草稿" {
        crate::access::enabled(config, "skills|草稿")
    } else {
        crate::capabilities::directory_allowed(config, agent, location)
    };
    ensure!(allowed, DISABLED);
    Ok(())
}

/// Another app window can change the binding or revoke a source while Git
/// is fetching objects. Check only the selected sources against live settings.
pub(super) fn check_selection(
    data: &Path,
    repo: &Value,
    skills: &[Value],
    ids: &[String],
) -> Result<()> {
    let Some(db) = index(data, false)? else {
        // A standalone checklist may describe the destination before its
        // workspace and Git connection have been created.
        return Ok(());
    };
    let root = data.join("git");
    let file = root.join("connections.json");
    ensure!(
        !linked(&root)?
            && !linked(&file)?
            && serde_json::from_slice::<Vec<Value>>(&fs::read(file)?)?.contains(repo),
        "连接、提交或清单已变化，请重新预览"
    );
    ensure!(!restricted(data)?, DISABLED);
    let config = crate::store::read_config(&db)?;
    let ids: HashSet<_> = ids.iter().map(String::as_str).collect();
    let selected: HashMap<_, _> = skills
        .iter()
        .filter(|s| ids.contains(field(s, "id")))
        .map(|s| (field(s, "id"), s))
        .collect();
    for source in list(&repo["scope"])
        .iter()
        .filter(|s| ids.contains(field(s, "id")))
    {
        let loc = selected
            .get(field(source, "id"))
            .and_then(|s| {
                list(&s["locations"])
                    .iter()
                    .find(|l| l["path"] == source["path"] && l["agent"] == source["agent"])
            })
            .unwrap_or(source);
        check_source(&config, loc)?;
    }
    Ok(())
}

fn available(path: &Path, directory: bool) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(meta) => {
            ensure!(
                !crate::catalog::linked_meta(&meta)
                    && if directory {
                        meta.is_dir()
                    } else {
                        meta.is_file()
                    },
                "文件路径已变化或经过链接"
            );
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => bail!("源目录或目标的上级目录不存在、不可读"),
    }
}

fn private(data: &Path, reviews: bool, experiments: bool) -> Result<Value> {
    let required = reviews || experiments;
    let mut includes = vec![];
    let mut missing = vec![];
    if required {
        let root = snapshot_root(data)?;
        ensure!(
            !is_snapshot(&root),
            "请选择原工作台的数据目录，快照只能校验或恢复"
        );
        for (name, file) in [("index", "index.sqlite3"), ("lab", "lab.sqlite3")] {
            if available(&root.join(file), false)? {
                includes.push(name);
            } else if name == "index" || experiments {
                missing.push(name);
            }
        }
        for &name in SNAPSHOT_DIRS {
            if available(&root.join(name), true)? {
                includes.push(name);
            }
        }
    }
    Ok(
        json!({"required":required,"reviews":reviews,"experiments":experiments,
        "index":includes.contains(&"index"),"lab":includes.contains(&"lab"),"includes":includes,"missing":missing}),
    )
}

/// Only a fresh repository preview can certify the currently selected bytes.
/// Previous exclusions are useful context but never count as current coverage.
pub fn scope(
    data: &Path,
    repo: &Value,
    ids: &[String],
    reviews: bool,
    experiments: bool,
) -> Result<Value> {
    let mut selected = HashSet::new();
    let mut rows = vec![];
    let mut excluded_count = 0;
    if !ids.is_empty() {
        // Standalone metadata-only lists have no bound installation.
        if list(&repo["scope"]).iter().any(|s| s["target"].is_string()) {
            check_selection(data, repo, &[], ids)?;
        }
        let mut sources = HashMap::new();
        for source in list(&repo["scope"]) {
            let id = field(source, "id");
            ensure!(
                !id.is_empty() && sources.insert(id, source).is_none(),
                "连接范围异常，请重新绑定"
            );
        }
        for id in ids {
            if !selected.insert(id) {
                continue;
            }
            let source = sources.get(id.as_str()).context("技能未在此连接的范围内")?;
            let key = field(source, "key");
            ensure!(
                valid_segment(key) && !excluded(key),
                "连接范围异常，请重新绑定"
            );
            let digest = field(&repo["base"], key);
            let last = if digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()) {
                coverage::verified(&repo["lastCoverage"][key], digest)
            } else {
                json!({"status":"unknown"})
            };
            excluded_count += last["excluded"].as_u64().unwrap_or(0);
            rows.push(json!({"id":id,"key":key,"agent":field(source,"agent"),
                "lastStatus":last["status"],"lastExcluded":last["excluded"]}));
        }
    }
    let oid_supported = if ids.is_empty() {
        None
    } else {
        ["head", "restoredHead"]
            .into_iter()
            .filter_map(|k| repo[k].as_str())
            .filter(|s| !s.is_empty())
            .map(|oid| oid.len() == 40 && oid.bytes().all(|b| b.is_ascii_hexdigit()))
            .reduce(|a, b| a && b)
    };
    Ok(
        json!({"git":{"count":rows.len(),"labels":!rows.is_empty() && repo["metadata"]==true,
        "excluded":excluded_count,"unknown":rows.len(),"oidSupported":oid_supported,"rows":rows},
        "snapshot":private(data,reviews,experiments)?}),
    )
}
