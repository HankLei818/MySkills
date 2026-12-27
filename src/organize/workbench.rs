//! Build the workbench from the current snapshot. An event identifies a skill
//! name and client, not which physical copy that client chose.
use super::*;
use crate::{access, capabilities, evidence, replay_ui::FollowUps};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Failure,
    Broken,
    Identical,
    Divergent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Stable keep key. The remaining indices are local to this Dataset.
    pub id: String,
    pub kind: Kind,
    pub slug: String,
    pub skills: Vec<usize>,
    /// Skill and exact installation, only for a broken link.
    pub location: Option<(usize, usize)>,
    pub agents: Vec<String>,
    pub tasks: Vec<usize>,
    /// One (session, event) for each entry in `tasks`, in the same order.
    pub task_events: Vec<(usize, usize)>,
    /// Session and event within that session.
    pub event: Option<(usize, usize)>,
    pub recovered: bool,
}

fn locations(skill: &V) -> &[V] {
    skill["locations"].as_array().map_or(&[], Vec::as_slice)
}

fn allowed(ds: &Dataset, loc: &V) -> bool {
    let agent = text(&loc["agent"]);
    loc["blocked"] != true
        && if agent == "草稿" {
            access::enabled(&ds.config, "skills|草稿")
        } else {
            capabilities::directory_allowed(&ds.config, agent, loc)
        }
}

// Match the persisted keys from the cleanup list. Its original Chinese
// descriptions are part of the on-disk format, independent of UI language.
pub fn cleanup_key(ds: &Dataset, tab: usize, items: &[usize], description: &str) -> String {
    let mut keys = items
        .iter()
        .map(|&i| {
            let skill = &ds.skills[i];
            format!(
                "{}:{}:{}",
                text(&skill["id"]),
                text(&skill["version"]),
                text(&skill["locations"][0]["target"])
            )
        })
        .collect::<Vec<_>>();
    keys.sort_unstable();
    key(&format!("{tab}/{description}/{}", keys.join("\n")))
}

fn package(
    ds: &Dataset,
    kind: Kind,
    skills: Vec<usize>,
    location: Option<(usize, usize)>,
    description: String,
) -> Item {
    let tab = match kind {
        Kind::Broken => 0,
        Kind::Identical => 1,
        Kind::Divergent => 2,
        Kind::Failure => unreachable!(),
    };
    let mut agents = BTreeSet::new();
    let mut record = |loc: &V| {
        let agent = text(&loc["agent"]);
        if !matches!(agent, "" | "共享目录" | "自定义" | "源码库" | "草稿") && allowed(ds, loc)
        {
            agents.insert(agent.to_owned());
        }
    };
    if let Some((i, j)) = location {
        record(&ds.skills[i]["locations"][j]);
    } else {
        for &i in &skills {
            for loc in locations(&ds.skills[i])
                .iter()
                .filter(|l| l["broken"] != true)
            {
                record(loc);
            }
        }
    }
    Item {
        id: cleanup_key(ds, tab, &skills, &description),
        kind,
        slug: text(&ds.skills[skills[0]]["slug"]).to_owned(),
        skills,
        location,
        agents: agents.into_iter().collect(),
        tasks: vec![],
        task_events: vec![],
        event: None,
        recovered: false,
    }
}

/// Catalog-only actions for cleanup. Session evidence is added by `inspect`.
pub fn packages(ds: &Dataset) -> Vec<Item> {
    let mut rows = vec![];
    let mut versions = BTreeMap::<&str, BTreeMap<&str, Vec<usize>>>::new();
    let mut targets = HashSet::new();
    for (i, s) in ds.skills.iter().enumerate() {
        let version = text(&s["version"]);
        if s["blocked"] != true
            && !version.is_empty()
            && !text(&s["slug"]).is_empty()
            && !text(&s["id"]).is_empty()
            && locations(s)
                .iter()
                .any(|l| l["broken"] != true && allowed(ds, l))
            && targets.insert(text(&s["id"]))
        {
            versions
                .entry(text(&s["slug"]))
                .or_default()
                .entry(version)
                .or_default()
                .push(i);
        }
    }
    let mut paths = HashSet::new();
    for (i, skill) in ds
        .skills
        .iter()
        .enumerate()
        .filter(|(_, s)| s["blocked"] != true)
    {
        let mut first = true;
        for (j, loc) in locations(skill).iter().enumerate() {
            if loc["broken"] != true || !allowed(ds, loc) {
                continue;
            }
            let path = text(&loc["path"]);
            if !path.is_empty() && !paths.insert(path) {
                continue;
            }
            let alt = if versions.contains_key(text(&skill["slug"])) {
                "有同名来源"
            } else {
                "未见其他来源"
            };
            let mut desc = format!("{} · {} · {alt}", text(&loc["agent"]), text(&loc["scope"]));
            // Current catalogs give every broken link its own physical ID.
            // A legacy row with several broken aliases still needs separate actions.
            if !first {
                desc.push_str(&format!("/{j}/{path}"));
            }
            first = false;
            rows.push(package(ds, Kind::Broken, vec![i], Some((i, j)), desc));
        }
    }
    for hashes in versions.into_values() {
        for (version, indices) in hashes.iter().filter(|(_, ids)| ids.len() > 1) {
            let personal = indices
                .iter()
                .filter(|&&i| {
                    locations(&ds.skills[i])
                        .iter()
                        .any(|l| l["scope"] == "个人" && l["link"] != true)
                })
                .count();
            let scope = if personal == 0 {
                "仅受保护来源".to_owned()
            } else {
                format!("{personal} 个个人副本")
            };
            let short = if version.chars().count() > 9 {
                format!("{}…", version.chars().take(8).collect::<String>())
            } else {
                version.to_string()
            };
            let desc = format!("{} 份 · {scope} · {short}", indices.len());
            rows.push(package(ds, Kind::Identical, indices.clone(), None, desc));
        }
        if hashes.len() > 1 {
            let desc = format!("{} 个版本 · 按位置查看差异", hashes.len());
            let mut indices = hashes.into_values().flatten().collect::<Vec<_>>();
            indices.sort_unstable();
            rows.push(package(ds, Kind::Divergent, indices, None, desc));
        }
    }
    rows
}

fn reviewed(row: &V, event: &V, index: usize) -> bool {
    let review = &row["reviews"][text(&event["skill"])];
    matches!(text(&review["result"]), "pass" | "fail")
        && (review["eventIndex"].is_null() || review["eventIndex"].as_u64() == Some(index as u64))
        && ["line", "turn"]
            .iter()
            .all(|k| review[*k].is_null() || review[*k] == event[*k])
        && !matches!((review["at"].as_f64(), event["time"].as_f64()), (Some(at), Some(time)) if time.floor() > at)
}

fn time(ds: &Dataset, event: Option<(usize, usize)>) -> Option<f64> {
    let (i, j) = event?;
    ds.sessions[i]["events"][j]["time"]
        .as_f64()
        .filter(|&v| v > 0.)
}

fn latest(ds: &Dataset, here: (usize, usize), previous: Option<(usize, usize)>) -> bool {
    let Some(before) = previous else { return true };
    let current = time(ds, Some(here));
    let older = time(ds, previous);
    current > older || (current == older && before.0 == here.0 && before.1 < here.1)
}

/// One row per unresolved call, broken location, equal-content group, or
/// multi-version name. The four units must never be added up as a skill count.
pub fn inspect(ds: &Dataset) -> Vec<Item> {
    with_retry(ds).0
}

/// The latest recovered request is useful for replay, but never counts as
/// pending work. Keep its original event coordinates outside the queue.
pub fn with_retry(ds: &Dataset) -> (Vec<Item>, Option<(usize, usize)>) {
    let mut retry = None;
    let mut rows = packages(ds);
    let mut per_task = vec![BTreeMap::new(); rows.len()];
    let mut by_name = HashMap::<String, HashMap<String, Vec<usize>>>::new();
    for (i, row) in rows.iter().enumerate() {
        let clients = by_name.entry(row.slug.clone()).or_default();
        for agent in &row.agents {
            clients.entry(agent.clone()).or_default().push(i);
        }
    }
    for (i, row) in ds.sessions.iter().enumerate() {
        let agent = text(&row["agent"]);
        let sid = text(&row["id"]);
        if sid.is_empty()
            || agent.is_empty()
            || ds.retained.contains(sid)
            || !access::enabled(&ds.config, &format!("logs|{agent}"))
        {
            continue;
        }
        let mut follow = None;
        let task_for = |event: &V| ds.tasks.locate(sid, event["turn"].as_i64().unwrap_or(1));
        for (j, event) in evidence::events(row).enumerate() {
            let slug = text(&event["skill"]);
            let failed = event["failed"] == true;
            if slug.is_empty()
                || event["manual"] == true
                || !failed && !evidence::verified_access(event)
            {
                continue;
            }
            let groups = by_name.get(slug).and_then(|clients| clients.get(agent));
            if !failed && groups.is_none() {
                continue;
            }
            let task = task_for(event);
            let recovered = failed
                && follow
                    .get_or_insert_with(|| FollowUps::new(row))
                    .links(j)
                    .any(|(next, _)| {
                        let later = &row["events"][next];
                        evidence::confirms_recovery(event, later) && task_for(later) == task
                    });
            let here = (i, j);
            if recovered && latest(ds, here, retry) {
                retry = Some(here);
            }
            if let Some(groups) = groups {
                for &index in groups {
                    let group = &mut rows[index];
                    if let Some(task) = task
                        && latest(ds, here, per_task[index].get(&task).copied())
                    {
                        per_task[index].insert(task, here);
                    }
                    if latest(ds, here, group.event) {
                        group.event = Some(here);
                        group.recovered = recovered;
                    }
                }
            }
            if failed && !recovered && !reviewed(row, event, j) {
                let id = key(&json!([
                    "failure/v1",
                    sid,
                    slug,
                    event["turn"],
                    event["line"],
                    event["resultLine"],
                    event["time"],
                    j
                ])
                .to_string());
                rows.push(Item {
                    id,
                    kind: Kind::Failure,
                    slug: slug.to_owned(),
                    skills: vec![],
                    location: None,
                    agents: vec![agent.to_owned()],
                    tasks: task.into_iter().collect(),
                    task_events: task.map(|_| here).into_iter().collect(),
                    event: Some(here),
                    recovered,
                });
            }
        }
    }
    for (row, evidence) in rows.iter_mut().zip(per_task) {
        (row.tasks, row.task_events) = evidence.into_iter().unzip();
    }
    rows.sort_by(|a, b| {
        b.tasks
            .len()
            .cmp(&a.tasks.len())
            .then_with(|| b.agents.len().cmp(&a.agents.len()))
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| {
                time(ds, b.event)
                    .partial_cmp(&time(ds, a.event))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| a.slug.cmp(&b.slug))
            .then_with(|| a.id.cmp(&b.id))
    });
    (rows, retry)
}
