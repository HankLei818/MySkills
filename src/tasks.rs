//! Partition recorded threads into reviewable deliveries without copying their events.
use crate::{catalog::text, store::Store};
use anyhow::{Result, ensure};
use rusqlite::Connection;
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

mod metrics;
mod persistence;

#[derive(Default, Debug)]
pub struct Index {
    pub items: Vec<Task>,
    by_sid: HashMap<String, Vec<(i64, i64, usize)>>,
}
#[derive(Default, Debug)]
pub struct Task {
    pub id: String,
    pub parts: Vec<Part>,
    pub uncertain: bool,
    pub review: V,
    pub latest: f64,
}
#[derive(Debug, Clone, Copy)]
pub struct Part {
    pub session: usize,
    pub start: i64,
    pub end: i64,
}
impl Part {
    pub fn contains(&self, turn: i64) -> bool {
        (self.start..=self.end).contains(&turn)
    }
    fn whole(&self, row: &V) -> bool {
        self.start == 1 && self.end == turns(row)
    }
    fn events<'a>(&self, row: &'a V) -> impl Iterator<Item = &'a V> {
        crate::evidence::events(row).filter(|e| self.contains(e["turn"].as_i64().unwrap_or(1)))
    }
    fn latest(&self, row: &V) -> f64 {
        if self.end == turns(row)
            && let Some(time) = row["time"].as_f64()
        {
            return time;
        }
        self.events(row)
            .filter_map(|e| e["time"].as_f64())
            .fold(0., f64::max)
    }
}
fn turns(row: &V) -> i64 {
    row["turns"].as_i64().unwrap_or(1).max(1)
}
impl Task {
    pub fn formal(&self) -> bool {
        !self.uncertain
            && !text(&self.review["evidence"]).trim().is_empty()
            && ["first", "final"]
                .iter()
                .any(|key| matches!(text(&self.review[*key]), "pass" | "fail"))
    }
    // Scope is immutable. A new child, new turn, or split never silently
    // inherits an earlier acceptance. Restoring the same scope finds its history.
    fn identify(&mut self, sessions: &[V]) {
        let sid = |part: &Part| text(&sessions[part.session]["id"]);
        self.parts[1..].sort_unstable_by_key(|p| (sid(p), p.start));
        let mut h = Sha256::new();
        h.update(b"myskills.task/v1");
        for part in &self.parts {
            h.update((sid(part).len() as u64).to_be_bytes());
            h.update(sid(part).as_bytes());
            h.update(part.start.to_be_bytes());
            h.update(part.end.to_be_bytes());
        }
        self.id = format!("{:x}", h.finalize());
    }
}

#[derive(Default)]
struct Edits {
    parents: HashMap<String, (String, i64)>,
    splits: HashMap<String, Vec<i64>>,
}

impl Index {
    pub fn read(db: &Connection, sessions: &[V]) -> Result<Self> {
        persistence::initialize(db)?;
        let edits = persistence::edits(db)?;
        let mut index = Self::group(sessions, &edits)?;
        persistence::attach_reviews(db, &mut index)?;
        Ok(index)
    }
    pub fn locate(&self, sid: &str, turn: i64) -> Option<usize> {
        self.by_sid
            .get(sid)?
            .iter()
            .find(|(start, end, _)| (*start..=*end).contains(&turn))
            .map(|v| v.2)
    }
    fn group(sessions: &[V], edits: &Edits) -> Result<Self> {
        let mut parts = Vec::with_capacity(sessions.len());
        let mut ranges = HashMap::with_capacity(sessions.len());
        for (session, row) in sessions.iter().enumerate() {
            let sid = text(&row["id"]);
            ensure!(
                !sid.is_empty() && !ranges.contains_key(sid),
                "会话编号缺失或重复，请重新扫描"
            );
            let offset = parts.len();
            let end = turns(row);
            let mut start = 1;
            if let Some(cuts) = edits.splits.get(sid) {
                for &turn in cuts.iter().filter(|&&n| n > 1 && n <= end) {
                    parts.push(Part {
                        session,
                        start,
                        end: turn - 1,
                    });
                    start = turn;
                }
            }
            parts.push(Part {
                session,
                start,
                end,
            });
            ranges.insert(sid, offset..parts.len());
        }

        let mut links = vec![None; parts.len()];
        let mut uncertain = vec![false; parts.len()];
        for (i, p) in parts.iter().enumerate() {
            if p.start > 1 {
                continue;
            }
            let row = &sessions[p.session];
            let (parent, at) = edits
                .parents
                .get(text(&row["id"]))
                .map(|(id, turn)| (id.as_str(), *turn))
                .unwrap_or_else(|| {
                    (
                        text(&row["parent"]),
                        row["parentTurn"].as_i64().unwrap_or_default(),
                    )
                });
            if parent.is_empty() {
                continue;
            }
            links[i] = ranges.get(parent).and_then(|range| {
                if at > 0 {
                    range.clone().find(|&j| parts[j].contains(at))
                } else if range.len() == 1 {
                    Some(range.start)
                } else {
                    None
                }
            });
            // Without a recorded parent turn, a split makes the former link ambiguous.
            uncertain[i] = links[i].is_none();
        }
        let roots = resolve(&links, &mut uncertain);
        let mut groups = Vec::new();
        let mut positions = vec![0; parts.len()];
        for (i, p) in parts.iter().enumerate().filter(|(i, _)| roots[*i] == *i) {
            positions[i] = groups.len();
            groups.push(Task {
                parts: vec![*p],
                uncertain: uncertain[i],
                latest: p.latest(&sessions[p.session]),
                review: json!({}),
                ..Default::default()
            });
        }
        for (i, p) in parts
            .into_iter()
            .enumerate()
            .filter(|(i, _)| roots[*i] != *i)
        {
            let task = &mut groups[positions[roots[i]]];
            task.latest = task.latest.max(p.latest(&sessions[p.session]));
            task.parts.push(p);
        }
        for task in &mut groups {
            task.identify(sessions);
        }
        groups.sort_unstable_by(|a, b| b.latest.total_cmp(&a.latest).then_with(|| a.id.cmp(&b.id)));
        let mut index = Self {
            items: groups,
            by_sid: HashMap::with_capacity(sessions.len()),
        };
        for (i, t) in index.items.iter().enumerate() {
            for p in &t.parts {
                index
                    .by_sid
                    .entry(text(&sessions[p.session]["id"]).into())
                    .or_default()
                    .push((p.start, p.end, i));
            }
        }
        Ok(index)
    }
}

// Iterative path compression keeps even malformed deep chains bounded. Never
// choose an arbitrary winner among parents in a cycle.
fn resolve(links: &[Option<usize>], uncertain: &mut [bool]) -> Vec<usize> {
    let mut state = vec![0; links.len()];
    let mut root: Vec<_> = (0..links.len()).collect();
    let mut path = Vec::new();
    for start in 0..links.len() {
        if state[start] == 2 {
            continue;
        }
        let mut cursor = start;
        while state[cursor] == 0 {
            state[cursor] = 1;
            path.push(cursor);
            let Some(next) = links[cursor] else {
                break;
            };
            cursor = next;
        }
        if state[cursor] == 1 && links[cursor].is_some() {
            while let Some(node) = path.pop() {
                state[node] = 2;
                uncertain[node] = true;
                if node == cursor {
                    break;
                }
            }
        }
        while let Some(node) = path.pop() {
            if let Some(next) = links[node] {
                root[node] = root[next];
            }
            state[node] = 2;
        }
    }
    root
}
