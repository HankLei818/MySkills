//! Preserve the last resolved target of an alias across partial inventories.
//! Scope changes never imply that an alias disappeared. Only the selected
//! location's recorded aliases may be included in a one-shot metadata check.
use super::{Store, V, locs, text};
use crate::{
    access,
    store::{meta, write_meta},
};
use anyhow::{Context, Result, ensure};
use rusqlite::Connection;
use serde_json::json;
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
};

const KEY: &str = "known_skill_links";

// Migrate the last 0.4.1 inventory before replacing it, including when the
// first post-upgrade operation narrows the selected sources.
fn known(db: &Connection) -> Result<V> {
    let mut links = meta(db, KEY, V::Null)?;
    if links.is_null() {
        links = json!({});
        let old = meta(db, "catalog", json!([]))?;
        merge(&mut links, old.as_array().context("已有目录索引无效")?);
    }
    ensure!(links.is_object(), "引用记录无效，请先核对目录");
    Ok(links)
}

fn merge(links: &mut V, skills: &[V]) {
    for l in skills.iter().flat_map(locs) {
        let path = text(&l["path"]);
        // A broken or unreadable link may be temporarily offline.
        if l["broken"] == true || l["blocked"] == true || path.is_empty() {
            continue;
        }
        if l["link"] == true && l["target"] != path {
            links[path] = json!({"target":l["target"],"scope":l["scope"],"agent":l["agent"]});
        } else if let Some(map) = links.as_object_mut() {
            map.remove(path);
        }
    }
}

pub(crate) fn remember_references(tx: &Connection, skills: &[V]) -> Result<()> {
    let mut links = known(tx)?;
    merge(&mut links, skills);
    write_meta(tx, KEY, &links)
}

/// This check uses only source identifiers and path components. In particular
/// it must run before opening a previously indexed (now disabled) location.
pub(super) fn selected(db: &Store, conf: &V, l: &V, path: &Path) -> bool {
    let agent = text(&l["agent"]);
    if agent == "自定义" {
        return conf["roots"].as_array().into_iter().flatten().any(|r| {
            let root = Path::new(text(r));
            root.is_absolute()
                && path.starts_with(root)
                && access::enabled(conf, &format!("folder|{}", root.display()))
        });
    }
    if (matches!(text(&l["scope"]), "项目" | "源码") || path.starts_with(db.home.join("Projects")))
        && !access::enabled(conf, "project")
    {
        return false;
    }
    access::enabled(conf, &format!("skills|{agent}"))
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReferenceReport {
    pub confirmed: Vec<PathBuf>,
    pub pending: Vec<PathBuf>,
    pub cleared: usize,
}

impl ReferenceReport {
    pub(super) fn verify(&self) -> Result<()> {
        ensure!(
            self.pending.is_empty(),
            "有 {} 个历史引用待核实，暂时保留实体",
            self.pending.len()
        );
        ensure!(
            self.confirmed.is_empty(),
            "仍有 {} 个入口引用此目录，请保留实体",
            self.confirmed.len()
        );
        Ok(())
    }
}

pub(super) struct Index {
    pub config: V,
    links: V,
    observed: HashSet<PathBuf>,
}
impl Index {
    pub fn read(db: &Store, skills: &[V]) -> Result<Self> {
        let mut links = known(&db.db()?)?;
        merge(&mut links, skills);
        let observed = skills
            .iter()
            .flat_map(locs)
            .filter(|l| l["link"] == true && l["broken"] != true && l["blocked"] != true)
            .map(|l| PathBuf::from(text(&l["path"])))
            .collect();
        Ok(Self {
            config: db.config()?,
            links,
            observed,
        })
    }

    pub fn report(&self, db: &Store, path: &Path, approved: &[PathBuf]) -> ReferenceReport {
        let mut report = ReferenceReport::default();
        for (source, l) in self.links.as_object().into_iter().flatten() {
            if Path::new(text(&l["target"])) != path {
                continue;
            }
            let source = Path::new(source);
            let enabled = selected(db, &self.config, l, source);
            // A disabled source's status must not depend on the current state
            // of the filesystem until the user explicitly selects this check.
            let state = if enabled && self.observed.contains(source) {
                Some(true)
            } else if enabled || approved.iter().any(|p| p == source) {
                still_points_to(source, path)
            } else {
                None
            };
            match state {
                Some(true) => report.confirmed.push(source.to_owned()),
                Some(false) => report.cleared += 1,
                None => report.pending.push(source.to_owned()),
            }
        }
        report
    }
}

/// Read metadata of this alias only. A missing volume, unavailable parent,
/// new symlinked ancestor or unresolvable destination is not proof of absence.
fn still_points_to(source: &Path, target: &Path) -> Option<bool> {
    if !source.is_absolute()
        || source
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    {
        return None;
    }
    let parent = source.parent()?;
    // Verify ancestors from the root down. Never chase a replacement link
    // (including one which points to a location outside the selected scope).
    for part in parent.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let meta = part.symlink_metadata().ok()?;
        if !meta.is_dir() || crate::catalog::linked_meta(&meta) {
            return None;
        }
    }
    match source.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
        Ok(meta) if !crate::catalog::linked_meta(&meta) => Some(false),
        Ok(_) => {
            // Only read the entered link text. A new or indirect destination
            // requires a full authorized rescan, never a probe outside it.
            let raw = parent.join(source.read_link().ok()?);
            let mut resolved = PathBuf::new();
            for part in raw.components() {
                if part == std::path::Component::ParentDir {
                    if !resolved.pop() {
                        return None;
                    }
                } else {
                    resolved.push(part);
                }
            }
            (resolved == target).then_some(true)
        }
    }
}
