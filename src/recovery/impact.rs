//! One pass over allowed, current evidence. A slug match does not identify an
//! installation. Projects and last observations are hints, never delete rules.
use super::*;
use crate::{access, evidence, store::Dataset};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct Index {
    agents: BTreeMap<String, BTreeMap<String, Use>>,
}
#[derive(Default)]
pub struct Use {
    pub last: Option<f64>,
    pub kind: &'static str,
    pub version: String,
    pub projects: BTreeSet<String>,
    pub unknown_time: usize,
    tasks: BTreeSet<usize>,
    events: usize,
    loaded: usize,
}

impl Index {
    pub fn read(ds: &Dataset) -> Self {
        let mut out = Self::default();
        for r in &ds.sessions {
            let agent = text(&r["agent"]);
            if ds.retained.contains(text(&r["id"]))
                || !access::enabled(&ds.config, &format!("logs|{agent}"))
            {
                continue;
            }
            let entries = out.agents.entry(agent.to_owned()).or_default();
            for e in evidence::events(r).filter(|e| evidence::verified_access(e)) {
                let kind = if e["kind"] == "loaded" {
                    "已加载"
                } else {
                    "读到入口"
                };
                let slug = text(&e["skill"]);
                if slug.is_empty() {
                    continue;
                }
                let item = entries.entry(slug.to_owned()).or_default();
                item.events += 1;
                item.loaded += usize::from(e["kind"] == "loaded");
                if let Some(index) = ds
                    .tasks
                    .locate(text(&r["id"]), e["turn"].as_i64().unwrap_or(1))
                {
                    item.tasks.insert(index);
                }
                let project = text(&r["project"]).trim();
                if !matches!(project, "" | "本地" | "未知") {
                    item.projects.insert(project.to_owned());
                }
                let Some(t) = e["time"]
                    .as_f64()
                    .filter(|v| *v > 0. && evidence::day(&e["time"]).is_some())
                else {
                    item.unknown_time += 1;
                    continue;
                };
                if item.last.is_none_or(|last| t > last) {
                    item.last = Some(t);
                    item.kind = kind;
                    item.version = text(&e["version"]).to_owned();
                }
            }
        }
        out
    }
    pub fn get(&self, agent: &str, slug: &str) -> Option<&Use> {
        self.agents.get(agent)?.get(slug)
    }
    pub fn totals(&self) -> V {
        let mut agents = BTreeMap::new();
        for (agent, items) in &self.agents {
            let mut tasks = BTreeSet::new();
            let (mut observed, mut loaded) = (0, 0);
            for item in items.values() {
                tasks.extend(item.tasks.iter().copied());
                observed += item.events;
                loaded += item.loaded;
            }
            agents.insert(
                agent,
                json!({"tasks":tasks.len(),"accesses":observed,"loaded":loaded}),
            );
        }
        json!(agents)
    }
}

pub fn summary(db: &Store, ds: &Dataset) -> Result<V> {
    let mut groups = BTreeMap::new();
    let (mut links, mut broken) = (0usize, 0usize);
    for skill in &ds.skills {
        let version = text(&skill["version"]);
        for l in locs(skill) {
            broken += usize::from(l["broken"] == true);
            links += usize::from(l["link"] == true && l["broken"] != true);
        }
        if !version.is_empty() {
            let versions = groups
                .entry(text(&skill["slug"]))
                .or_insert_with(BTreeMap::new);
            *versions.entry(version).or_insert(0usize) += 1;
        }
    }
    let same = groups
        .values()
        .flat_map(|v| v.values())
        .filter(|n| **n > 1)
        .count();
    let divergent = groups.values().filter(|v| v.len() > 1).count();
    let cx = db.db()?;
    let exists:bool=cx.query_row("select exists(select 1 from sqlite_master where type='table' and name='recovery_receipts')",[],|r|r.get(0))?;
    let (mut total, mut redundant, mut restored, mut broken_removed) =
        (0usize, 0usize, 0usize, 0usize);
    if exists {
        let mut qry = cx.prepare("select data from recovery_receipts")?;
        for row in qry.query_map([], |r| r.get::<_, String>(0))? {
            let entry: V = serde_json::from_str(&row?)?;
            if entry["installOp"].is_string() {
                continue;
            }
            if entry["state"] == "saved" {
                if !storage(db, &entry).is_ok_and(|p| p.symlink_metadata().is_ok()) {
                    continue;
                }
            } else if !matches!(text(&entry["state"]), "restored" | "draft" | "purged") {
                continue;
            }
            total += 1;
            redundant += usize::from(entry["redundant"] == true);
            restored += usize::from(matches!(text(&entry["state"]), "restored" | "draft"));
            broken_removed += usize::from(entry["broken"] == true);
        }
    }
    let (mut complete, mut checked) = (0usize, 0usize);
    if db.data.join("git/connections.json").is_file() {
        for r in crate::backup_schedule::connections(db)? {
            for src in r["scope"].as_array().into_iter().flatten() {
                checked += 1;
                if r["lastCoverage"][text(&src["key"])]["status"] == "complete" {
                    complete += 1;
                }
            }
        }
    }
    Ok(
        json!({"sameVersionGroups":same,"divergentNames":divergent,"links":links,"broken":broken,
        "moved":total,"confirmedRedundant":redundant,"restored":restored,"brokenRemoved":broken_removed,
        "lastBackup":{"complete":complete,"scoped":checked},"verifiedAccessByAgent":Index::read(ds).totals()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_inferred_old_and_undated_access_never_replace_the_last_verified_use() {
        let ds = Dataset {
            retained: ["prior".into()].into(),
            config: json!({"noLogs":["Hidden"]}),
            sessions: vec![
                json!({"agent":"A","project":"x","events":[
                {"skill":"s","time":200,"kind":"read","failed":true},
                {"skill":"s","time":500,"kind":"inferred","failed":false},
                {"skill":"s","time":100,"kind":"read","failed":null,"resultLine":4},
                {"skill":"s","time":106,"kind":"loaded","manual":true},
                {"skill":"s","kind":"loaded"},
                {"skill":"s","time":900,"kind":"requested","failed":false}]}),
                json!({"agent":"A","project":"stale","id":"prior","events":[{"skill":"s","kind":"loaded","time":300}]}),
                json!({"agent":"Hidden","events":[{"skill":"s","kind":"loaded","time":600}]}),
            ],
            ..Default::default()
        };
        let index = Index::read(&ds);
        let row = index.get("A", "s").unwrap();
        assert_eq!(row.last, Some(100.));
        assert_eq!(row.kind, "读到入口");
        assert_eq!(row.projects, BTreeSet::from(["x".to_string()]));
        assert_eq!(row.unknown_time, 1);
        assert!(index.get("Hidden", "s").is_none());
        assert_eq!(index.totals()["A"]["accesses"], 2);
    }
}
