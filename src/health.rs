//! Offline global triage. A delivery is counted once even if it spans agents
//! or contains multiple versions. The sample illustrates the aggregate; it
//! never determines the recommendation or the denominators.
use crate::{advisor, catalog::text, evidence, store::Dataset, tasks::Task};
use serde_json::{Value as V, json};
use std::collections::{BTreeMap, BTreeSet};

mod gaps;

#[derive(Clone, Copy, PartialOrd, Ord, PartialEq, Eq)]
enum Outcome {
    Fail,
    Pass,
    Unknown,
}
impl Outcome {
    fn label(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(PartialOrd, Ord, PartialEq, Eq)]
struct Stratum<'a> {
    kind: String,
    agents: BTreeSet<&'a str>,
    // Never substitute a currently installed version for an unknown event.
    versions: BTreeSet<(&'a str, &'a str, &'a str)>,
    outcome: Outcome,
}
impl Stratum<'_> {
    fn fields(&self) -> V {
        let versions = self
            .versions
            .iter()
            .map(|(agent, slug, version)| {
                json!({
                    "agent":agent,"slug":slug,"version":version
                })
            })
            .collect::<Vec<_>>();
        json!({"type":self.kind, "agent":self.agents.iter().copied().collect::<Vec<_>>().join(" + "),
            "versions":versions, "outcome":self.outcome.label()})
    }
}

struct Record<'a> {
    task: &'a Task,
    sid: &'a str,
    turn: i64,
    tags: Vec<String>,
    key: Stratum<'a>,
    loaded: BTreeSet<&'a str>,
    read: bool,
    failed: bool,
    rework: bool,
}
impl<'a> Record<'a> {
    fn new(ds: &'a Dataset, task: &'a Task) -> Self {
        let review = &task.review;
        let tags = review["tags"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| clean(text(v), 64))
            .collect::<Vec<_>>();
        let formal = task.formal();
        let outcome = match (formal, text(&review["final"])) {
            (true, "fail") => Outcome::Fail,
            (true, "pass") => Outcome::Pass,
            _ => Outcome::Unknown,
        };
        let mut key = Stratum {
            kind: tags.first().cloned().unwrap_or_default(),
            agents: BTreeSet::new(),
            versions: BTreeSet::new(),
            outcome,
        };
        let mut loaded = BTreeSet::new();
        let (mut failed, mut read) = (false, false);
        for part in &task.parts {
            let row = &ds.sessions[part.session];
            let agent = text(&row["agent"]);
            key.agents.insert(agent);
            for e in
                evidence::events(row).filter(|e| part.contains(e["turn"].as_i64().unwrap_or(1)))
            {
                let slug = text(&e["skill"]);
                failed |= e["failed"] == true && e["manual"] != true;
                if slug.is_empty() || !evidence::verified_access(e) {
                    continue;
                }
                key.versions.insert((agent, slug, text(&e["version"])));
                if e["kind"] == "loaded" {
                    loaded.insert(slug);
                } else {
                    read = true;
                }
            }
        }
        let first = task.parts[0];
        Self {
            task,
            sid: text(&ds.sessions[first.session]["id"]),
            turn: first.start,
            tags,
            key,
            loaded,
            read,
            failed,
            rework: formal
                && ((review["first"] == "fail" && review["final"] == "pass")
                    || review["corrections"].as_u64().is_some_and(|n| n > 0)),
        }
    }
    fn sample(&self, group: usize, reason: &str) -> V {
        let mut row = self.key.fields();
        let evidence = if self.task.formal() {
            "reviewed"
        } else if !self.loaded.is_empty() {
            "loaded"
        } else if self.read {
            "read"
        } else if self.failed {
            "signal"
        } else {
            "unverified"
        };
        row["stratum"] = json!(group);
        row["task"] = json!(self.task.id);
        row["sid"] = json!(self.sid);
        row["turn"] = json!(self.turn);
        row["time"] = json!(self.task.latest);
        row["evidence"] = json!(evidence);
        row["failedEvent"] = json!(self.failed);
        row["rework"] = json!(self.rework);
        row["reason"] = json!(reason);
        row
    }
}

fn clean(s: &str, max: usize) -> Option<String> {
    let s = advisor::clean(s.trim(), max);
    (!s.is_empty() && !s.contains("[已遮蔽]")).then_some(s)
}

pub fn report(ds: &Dataset, extras: &[String], limit: usize) -> V {
    supplement(ds, extras, limit, None)
}

/// Add all remaining members of one selected stratum without displacing any
/// previously selected task. Stratum IDs are local to this dataset snapshot.
pub fn supplement(ds: &Dataset, extras: &[String], limit: usize, focus: Option<usize>) -> V {
    calculate(ds, extras, limit, focus, true)
}

/// The recommendation switch disables candidate generation itself, even for
/// an in-memory local report. The remaining sampling audit stays available.
pub fn coverage(ds: &Dataset, limit: usize, focus: Option<usize>) -> V {
    calculate(ds, &[], limit, focus, false)
}

fn calculate(
    ds: &Dataset,
    extras: &[String],
    limit: usize,
    focus: Option<usize>,
    advice: bool,
) -> V {
    let total = ds.tasks.items.len();
    let (mut retained, mut uncertain, mut missing) = (0usize, 0usize, 0usize);
    let mut disabled = 0usize;
    let mut records = Vec::with_capacity(total);
    for task in &ds.tasks.items {
        if task.parts.is_empty() || task.parts.iter().any(|p| p.session >= ds.sessions.len()) {
            missing += 1;
        } else if task
            .parts
            .iter()
            .any(|p| ds.retained.contains(text(&ds.sessions[p.session]["id"])))
        {
            retained += 1;
        } else if task.parts.iter().any(|p| {
            !crate::access::enabled(
                &ds.config,
                &format!("logs|{}", text(&ds.sessions[p.session]["agent"])),
            )
        }) {
            disabled += 1;
        } else if task.uncertain {
            uncertain += 1;
        } else {
            records.push(Record::new(ds, task));
        }
    }
    records.sort_by(|a, b| {
        b.task
            .latest
            .total_cmp(&a.task.latest)
            .then_with(|| a.task.id.cmp(&b.task.id))
    });
    let mut strata: BTreeMap<&Stratum, usize> = BTreeMap::new();
    let mut groups = vec![];
    let mut positions = vec![];
    let mut rounds = BTreeMap::new();
    let (mut outcomes, mut reviewed, mut labeled, mut reworked) = ([0; 3], 0usize, 0usize, 0usize);
    for (i, r) in records.iter().enumerate() {
        let outcome = r.key.outcome;
        outcomes[outcome as usize] += 1;
        reviewed += usize::from(r.task.formal());
        labeled += usize::from(!r.tags.is_empty());
        reworked += usize::from(r.rework);
        let group = *strata.entry(&r.key).or_insert_with(|| {
            groups.push((&r.key, 0usize, Vec::new()));
            groups.len() - 1
        });
        let rank = groups[group].1;
        groups[group].1 += 1;
        // One per stratum before repeats. Alternate terminal outcomes inside
        // each round, with the most recent delivery first in each stratum.
        let order = rounds.entry((rank, outcome)).or_insert(0usize);
        positions.push((rank, *order, outcome, i, group));
        *order += 1;
    }
    positions.sort_unstable();
    let mut samples = vec![];
    let mut chosen = vec![None; records.len()];
    for (n, (rank, _, _, i, group)) in positions.into_iter().enumerate() {
        let reason = if n >= limit {
            if Some(group) != focus {
                continue;
            }
            "手动补齐此层"
        } else if rank == 0 {
            "本层最近一项，优先覆盖不同终验结果"
        } else {
            "本层按时间补样，各层轮流选取"
        };
        groups[group].2.push(samples.len());
        chosen[i] = Some(samples.len());
        samples.push(records[i].sample(group, reason));
    }
    let layers = groups
        .into_iter()
        .enumerate()
        .map(|(i, (key, count, members))| {
            let sampled = members.len();
            let mut item = key.fields();
            item["id"] = json!(i);
            item["total"] = json!(count);
            item["sampled"] = json!(sampled);
            item["omitted"] = json!(count - sampled);
            item["members"] = json!(members);
            item
        })
        .collect::<Vec<_>>();
    let extras = extras
        .iter()
        .filter_map(|s| clean(s, 2000))
        .map(|s| {
            s.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        })
        .filter(|s| !s.is_empty())
        .collect::<BTreeSet<_>>();
    let gaps = if advice {
        gaps::rank(ds, &records, &chosen, &extras)
    } else {
        Vec::new()
    };
    let review = records
        .iter()
        .filter(|r| r.key.outcome == Outcome::Unknown)
        .min_by_key(|r| (!r.failed, r.loaded.is_empty() && !r.read))
        .map(|r| r.task.id.as_str());
    let sampled = samples.len();
    let mut result = json!({
        "total":total,"eligible":records.len(),"retained":retained,"disabled":disabled,"missing":missing,"uncertain":uncertain,
        "sampled":sampled,"omitted":total-sampled,"unselected":records.len()-sampled,"limit":limit,
        "outcomes":{"pass":outcomes[1],"fail":outcomes[0],"unknown":outcomes[2]},
        "reviewed":reviewed,"labeled":labeled,"reworked":reworked,"extras":extras.len(),
        "next":gaps.first(),"reviewTask":review
    });
    result["strata"] = V::Array(layers);
    result["samples"] = V::Array(samples);
    result["gaps"] = V::Array(gaps);
    result
}
