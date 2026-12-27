//! Compare indexed physical packages. Discovery and disk must still agree.
//! Reports contain relative file names and signatures, never file contents.
use super::*;
use crate::{catalog, manage};
use anyhow::anyhow;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    SameTarget,
    Identical,
    Different,
}

#[derive(Debug)]
pub struct Report {
    pub relation: Relation,
    pub diff: manage::PackageDiff,
    pub left_locations: usize,
    pub right_locations: usize,
}

const CHANGED: &str = "包指纹不完整或已变化，请重新扫描";
const MOVED: &str = "安装位置已改变或链接不可用";
const STALE: &str = "读取范围已变化，请重新核对";
const MISSING: &str = "未找到索引，请重新扫描";

fn check_scope(store: &Store, ds: &Dataset) -> Result<()> {
    ensure!(
        store.setup_state().is_ok_and(|state| state == "ready") && store.check_sources(ds).is_ok(),
        STALE
    );
    Ok(())
}

fn selection<'a>(store: &Store, ds: &'a Dataset, id: &str) -> Result<(&'a V, &'a [V])> {
    let skill = ds.skills.iter().find(|s| s["id"] == id).context(MISSING)?;
    let locations = skill["locations"]
        .as_array()
        .filter(|v| !v.is_empty())
        .context(MOVED)?;
    let target = text(&locations[0]["target"]);
    ensure!(
        key(target) == id
            && locations.iter().all(|loc| {
                loc["target"] == target && loc["broken"] == false && loc["blocked"] == false
            }),
        MOVED
    );
    ensure!(
        locations
            .iter()
            .all(|loc| manage::scoped(store, &ds.config, loc)),
        "来源已停用，请检查读取范围"
    );
    ensure!(
        !text(&skill["version"]).is_empty()
            && locations
                .iter()
                .all(|loc| !text(&loc["targetIdentity"]).is_empty()),
        CHANGED
    );
    Ok((skill, locations))
}

/// IDs may be equal when the user picked two links to one installation.
pub fn compare(store: &Store, ds: &Dataset, left_id: &str, right_id: &str) -> Result<Report> {
    check_scope(store, ds)?;
    let (left, a) = selection(store, ds, left_id)?;
    let (right, b) = selection(store, ds, right_id)?;
    ensure!(
        !text(&left["slug"]).is_empty() && left["slug"] == right["slug"],
        MISSING
    );
    ensure!(
        catalog::scanned_locations(&store.home, &store.data, &ds.config, a.iter().chain(b)),
        MOVED
    );
    check_scope(store, ds)?;
    let diff = manage::compare_metadata(store, left, right).map_err(|_| anyhow!(CHANGED))?;

    // A source or an alias can move while the other package is being read.
    // Recheck just this pair, without another discovery walk or content read.
    for loc in a.iter().chain(b) {
        let root = Path::new(text(&loc["target"]));
        ensure!(
            Path::new(text(&loc["path"]))
                .canonicalize()
                .is_ok_and(|p| p == root)
                && manage::package_identity(root).is_ok_and(|id| loc["targetIdentity"] == id),
            MOVED
        );
    }
    let latest = manage::indexed_packages(store).map_err(|_| anyhow!(MISSING))?;
    for skill in [left, right] {
        let current = latest.get(text(&skill["id"])).context(MISSING)?;
        ensure!(
            ["slug", "version", "locations"]
                .iter()
                .all(|k| current[*k] == skill[*k]),
            CHANGED
        );
    }
    check_scope(store, ds)?;
    let count = |locations: &[V]| {
        locations
            .iter()
            .map(|l| text(&l["path"]))
            .collect::<BTreeSet<_>>()
            .len()
    };
    Ok(Report {
        relation: if left_id == right_id {
            Relation::SameTarget
        } else if diff.files.is_empty() {
            Relation::Identical
        } else {
            Relation::Different
        },
        diff,
        left_locations: count(a),
        right_locations: count(b),
    })
}
