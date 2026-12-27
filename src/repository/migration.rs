//! The Git selection is separate from the all-or-nothing private snapshot.
//! This preview reads neither database contents nor skill instructions.
use super::*;
mod targets;
use crate::migration::{SNAPSHOT_DIRS, is_snapshot, snapshot_root};
pub(super) use targets::missing_scripts;
pub use targets::targets;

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
