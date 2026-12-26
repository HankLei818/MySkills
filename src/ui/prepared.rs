//! Build read-only indexes once per snapshot. A background scan prepares these
//! before handing the result to the UI. No session text leaves this process.
use super::*;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Threads {
    ids: HashMap<String, usize>,
    children: HashMap<String, Vec<usize>>,
    roots: Vec<usize>,
    pub(super) widths: HashMap<String, usize>,
    pub(super) terms: Vec<String>,
}
impl Threads {
    // Adjacent sorted IDs have the longest common prefix. Extend only
    // references that would otherwise be ambiguous in the current index.
    fn index_references(&mut self) {
        let mut ids = self.ids.keys().map(String::as_str).collect::<Vec<_>>();
        ids.sort_unstable();
        for pair in ids.windows(2) {
            let common = pair[0]
                .chars()
                .zip(pair[1].chars())
                .take_while(|(a, b)| a == b)
                .count();
            if common >= 6 {
                for id in pair {
                    let width = self.widths.entry((*id).to_owned()).or_insert(6);
                    *width = (*width).max(common + 1);
                }
            }
        }
    }
    // Only an explicit chain within the same Agent is a conversation. A
    // missing parent, cycle or manually assigned task is not evidence of one.
    fn index_roots(&mut self, rows: &[V]) {
        if self.children.is_empty() {
            return;
        }
        self.roots = vec![usize::MAX; rows.len()];
        let mut path = Vec::new();
        for start in 0..rows.len() {
            if self.roots[start] != usize::MAX {
                continue;
            }
            let mut i = start;
            let root = loop {
                if self.roots[i] != usize::MAX {
                    break self.roots[i];
                }
                self.roots[i] = usize::MAX - 1;
                path.push(i);
                let Some(parent) = self.get(text(&rows[i]["parent"])) else {
                    break i;
                };
                if rows[i]["agent"] != rows[parent]["agent"] {
                    break i;
                }
                i = parent;
            };
            for i in path.drain(..) {
                self.roots[i] = if root < rows.len() { root } else { i };
            }
        }
    }
    pub(super) fn root(&self, i: usize) -> usize {
        self.roots.get(i).copied().unwrap_or(i)
    }
    pub(super) fn has_children(&self) -> bool {
        !self.roots.is_empty()
    }
    fn insert(&mut self, row: &V, index: usize) {
        self.ids.insert(text(&row["id"]).to_owned(), index);
        let parent = text(&row["parent"]);
        if !parent.is_empty() {
            self.children.entry(parent.into()).or_default().push(index);
        }
        self.terms.push(library::search_terms(row));
    }
    pub(super) fn get(&self, sid: &str) -> Option<usize> {
        self.ids.get(sid).copied()
    }
    pub(super) fn related<'a>(&self, rows: &'a [V], sid: &str) -> Vec<&'a V> {
        let Some(row) = self.get(sid).and_then(|i| rows.get(i)) else {
            return vec![];
        };
        let parent = self.get(text(&row["parent"]));
        parent
            .into_iter()
            .chain(
                self.children
                    .get(sid)
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|i| Some(*i) != parent),
            )
            .filter_map(|i| rows.get(i))
            .filter(|r| r["id"] != sid)
            .collect()
    }
}
pub(super) struct Prepared {
    pub(super) ds: Dataset,
    pub(super) lookup: BTreeMap<String, Vec<usize>>,
    pub(super) threads: Threads,
    pub(super) agents: Vec<String>,
    pub(super) home: home::Home,
    pub(super) summary: myskills::organize::Summary,
    pub(super) next_review: Option<usize>,
}
impl Prepared {
    pub(super) fn read(db: &Store) -> Result<Self> {
        Ok(Self::new(db.load()?, db))
    }
    pub(super) fn new(mut ds: Dataset, db: &Store) -> Self {
        let mut lookup = BTreeMap::<String, Vec<usize>>::new();
        let mut threads = Threads::default();
        let mut agents = vec![
            "Codex".to_string(),
            "Claude Code".to_string(),
            "FreeHand".to_string(),
            "DeepSeek Harness".to_string(),
        ];
        for (i, r) in ds.sessions.iter().enumerate() {
            threads.insert(r, i);
            agents.push(text(&r["agent"]).into());
            if let Some(stats) = r["stats"].as_object() {
                for (slug, stat) in stats {
                    if myskills::evidence::observed(stat) {
                        lookup.entry(slug.clone()).or_default().push(i)
                    }
                }
            }
        }
        threads.index_roots(&ds.sessions);
        threads.index_references();
        for (slug, indices) in &mut lookup {
            indices.sort_by_cached_key(|&idx| {
                std::cmp::Reverse(
                    myskills::evidence::last(&ds.sessions[idx], slug).map(f64::to_bits),
                )
            });
        }
        for s in &ds.skills {
            for l in list(&s["locations"]) {
                agents.push(text(&l["agent"]).into())
            }
        }
        for cat in ["noDirs", "noLogs"] {
            for a in list(&ds.config[cat]) {
                agents.push(text(a).into())
            }
        }
        let mut seen = HashSet::new();
        agents.retain(|a| seen.insert(a.clone()) && !a.is_empty());

        ds.skills.sort_by_cached_key(|s| {
            let n = lookup.get(text(&s["slug"])).map_or(0, Vec::len);
            (
                s["archived"] == true,
                text(&s["version"]).is_empty(),
                lookup.get(text(&s["slug"])).is_none_or(|ids| {
                    !ids.iter()
                        .any(|i| ds.sessions[*i]["agent"] != ds.sessions[ids[0]]["agent"])
                }),
                std::cmp::Reverse(n),
                title(s).to_lowercase(),
            )
        });

        let mut home = home::Home::default();
        home.refresh(&ds, db);
        let summary = myskills::organize::Summary::from_data(&ds);
        let next_review = task_review::next(&ds);
        Self {
            ds,
            lookup,
            threads,
            agents,
            home,
            summary,
            next_review,
        }
    }
}
