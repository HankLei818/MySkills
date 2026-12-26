use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Observed<'a> {
    count: usize,
    failed: usize,
    recovered: usize,
    loaded: usize,
    read: usize,
    inferred: usize,
    requested: usize,
    versions: BTreeSet<&'a str>,
    triggers: BTreeSet<&'a str>,
}
impl Observed<'_> {
    fn trigger(&self, expectation: &V) -> &'static str {
        let declared = text(&expectation["trigger"]);
        match declared {
            "named" => "named",
            "natural" => "natural",
            _ if self.triggers.len() == 1 && self.triggers.contains("named") => "named",
            _ if self.triggers.len() == 1 && self.triggers.contains("natural") => "natural",
            _ => "unknown",
        }
    }
    fn loaded(&self, expectation: &V) -> &'static str {
        match (self.loaded > 0, text(&expectation["loaded"])) {
            (true, "no") => "conflict",
            (true, _) | (false, "yes") => "yes",
            (false, "no") => "no",
            _ => "unknown",
        }
    }
}

#[derive(Default)]
struct Effort {
    tokens: Option<u64>,
    elapsed: Option<u64>,
    input: Option<u64>,
    output: Option<u64>,
    cached: Option<u64>,
    cache_write: Option<u64>,
    retries: Option<u64>,
    cost: Option<f64>,
}
impl Task {
    // The log reader reports entire thread counters. A split leaves the shared
    // total on the original thread, never prorated or counted on both tasks.
    fn effort(&self, sessions: &[V]) -> Effort {
        if self.parts.is_empty() || self.parts.iter().any(|p| !p.whole(&sessions[p.session])) {
            return Effort::default();
        }
        let rows = || self.parts.iter().map(|p| &sessions[p.session]);
        let sum = |key: &str| {
            rows().try_fold(0u64, |total, row| {
                let usage = &row["usage"];
                // The reader tracks completeness per counter. Its "partial"
                // marker refers to the aggregate token count alone.
                if usage["partial"] == true && key == "tokens" {
                    return None;
                }
                let n = if key == "tokens" {
                    &row["tokens"]
                } else {
                    &usage[key]
                };
                total.checked_add(n.as_u64()?)
            })
        };
        let elapsed = if self.parts.len() == 1 {
            sessions[self.parts[0].session]["elapsedMs"].as_u64()
        } else {
            union_duration(rows())
        };
        let cost = rows().try_fold(0., |total, row| {
            let usage = &row["usage"];
            let n = usage["costUsd"].as_f64()?;
            (n >= 0. && (total + n).is_finite()).then_some(total + n)
        });
        Effort {
            tokens: sum("tokens"),
            elapsed,
            input: sum("input"),
            output: sum("output"),
            cached: sum("cached"),
            cache_write: sum("cacheWrite"),
            retries: sum("retries"),
            cost,
        }
    }
    fn observations<'a>(&self, sessions: &'a [V]) -> BTreeMap<&'a str, Observed<'a>> {
        let mut out = BTreeMap::<&str, Observed>::new();
        for part in &self.parts {
            let mut pending = HashMap::<(&str, Option<u64>), usize>::new();
            for e in part.events(&sessions[part.session]) {
                let slug = text(&e["skill"]);
                let o = out.entry(slug).or_default();
                o.count += 1;
                if let Some(v) = e["version"].as_str().filter(|s| !s.is_empty()) {
                    o.versions.insert(v);
                }
                if let t @ ("named" | "natural") = text(&e["trigger"]) {
                    o.triggers.insert(t);
                }
                if e["failed"] == true {
                    o.failed += 1;
                    // New records distinguish an in-flight request from an actual
                    // retry. Never reach across a manual task boundary for proof.
                    match e.get("recoveredByLine") {
                        Some(line) if line.is_u64() => {
                            *pending.entry((slug, line.as_u64())).or_default() += 1
                        }
                        None => *pending.entry((slug, None)).or_default() += 1,
                        _ => (),
                    }
                } else if matches!(text(&e["kind"]), "loaded" | "read") {
                    o.recovered += pending.remove(&(slug, None)).unwrap_or(0);
                    if let Some(line) = e["resultLine"].as_u64().or_else(|| e["line"].as_u64()) {
                        o.recovered += pending.remove(&(slug, Some(line))).unwrap_or(0);
                    }
                }
                match text(&e["kind"]) {
                    "loaded" if e["failed"] != true => o.loaded += 1,
                    "read" if e["failed"] != true => o.read += 1,
                    "inferred" => o.inferred += 1,
                    "requested" => o.requested += 1,
                    _ => (),
                }
            }
        }
        out
    }
    pub fn summary(&self, sessions: &[V]) -> V {
        let mut observed = self.observations(sessions);
        let mut agents = BTreeSet::new();
        let mut models = BTreeSet::new();
        for part in &self.parts {
            let r = &sessions[part.session];
            agents.insert(text(&r["agent"]));
            for e in part.events(r) {
                models.insert(crate::evidence::model(r, e));
            }
        }
        for (slug, _) in self.review["expectations"]
            .as_object()
            .into_iter()
            .flatten()
        {
            observed.entry(slug).or_default();
        }
        let (mut events, mut failed, mut recovered) = (0, 0, 0);
        let mut skills = json!({});
        for (name, o) in observed {
            events += o.count;
            failed += o.failed;
            recovered += o.recovered;
            let e = &self.review["expectations"][name];
            skills[name] = json!({"events":o.count,"failed":o.failed,"recovered":o.recovered,"loaded":o.loaded,
                "read":o.read,"requested":o.requested,"inferred":o.inferred,"versions":o.versions,
                "trigger":o.trigger(e),"loadedState":o.loaded(e),"visibility":e["visibility"],"expected":e["expected"],"origin":e["origin"]});
        }
        let cost = self.effort(sessions);
        json!({"events":events,"failed":failed,"recovered":recovered,"skills":skills,"agents":agents,"models":models,
            "tokens":cost.tokens,"elapsedMs":cost.elapsed,"usage":{"input":cost.input,"output":cost.output,"cached":cost.cached,
            "cacheWrite":cost.cache_write,"retries":cost.retries,"costUsd":cost.cost}})
    }
}

// Merge measured spans to avoid double-counting concurrently running children.
// A file modification time is not a task start or end.
fn union_duration<'a>(rows: impl Iterator<Item = &'a V>) -> Option<u64> {
    let mut spans = Vec::new();
    for r in rows {
        let start = r["created"].as_f64()? * 1000.;
        if !(0.0..(u64::MAX as f64)).contains(&start) {
            return None;
        }
        let start = start.round() as u64;
        spans.push((start, start.checked_add(r["elapsedMs"].as_u64()?)?));
    }
    spans.sort_unstable();
    let (mut sum, mut last) = (0u64, 0u64);
    for (start, end) in spans {
        sum = sum.checked_add(end.saturating_sub(start.max(last)))?;
        last = last.max(end);
    }
    Some(sum)
}

#[derive(Default)]
struct Trigger {
    positive: usize,
    hits: usize,
    negative: usize,
    false_positives: usize,
    unavailable: usize,
    unknown: usize,
    visible: usize,
    expected: usize,
}
impl Trigger {
    fn add(&mut self, e: &V, observed: &Observed, uncertain: bool) {
        let yes = e["expected"] == "yes";
        let loaded = observed.loaded(e);
        if uncertain
            || (!yes && e["expected"] != "no")
            || loaded == "conflict"
            || (loaded == "yes" && e["visibility"] == "no")
        {
            self.unknown += 1;
            return;
        }
        if yes {
            self.expected += 1;
            self.visible += usize::from(e["visibility"] == "yes");
        }
        if e["visibility"] == "no" {
            self.unavailable += 1;
        } else if e["visibility"] != "yes" || loaded == "unknown" {
            self.unknown += 1;
        } else if yes {
            self.positive += 1;
            self.hits += usize::from(loaded == "yes");
        } else {
            self.negative += 1;
            self.false_positives += usize::from(loaded == "yes");
        }
    }
    fn json(&self) -> V {
        json!({"positive":self.positive,"hits":self.hits,"negative":self.negative,"falsePositives":self.false_positives,
            "misses":self.positive-self.hits,"unavailable":self.unavailable,"unknown":self.unknown,"expected":self.expected,"visible":self.visible})
    }
}
#[derive(Default)]
struct Count {
    total: u64,
    known: usize,
}
impl Count {
    fn add(&mut self, n: Option<u64>) {
        if let Some(n) = n {
            self.known += 1;
            self.total = self.total.saturating_add(n);
        }
    }
    fn json(&self) -> V {
        json!({"total":(self.known>0).then_some(self.total),"known":self.known})
    }
}
impl Index {
    pub fn metrics(&self, sessions: &[V]) -> V {
        let (mut reviewed, mut impressions, mut uncertain) = (0, 0, 0);
        let (mut first_known, mut first_pass, mut final_known, mut final_pass) = (0, 0, 0, 0);
        let (mut corrections, mut corrections_known, mut rework) = (0u64, 0, 0);
        let (mut additions, mut additions_known) = (0u64, 0);
        let mut triggers = Trigger::default();
        let mut groups = HashMap::<&str, Trigger>::new();
        let mut counters: [Count; 6] = Default::default();
        let mut durations = Vec::new();
        let (mut cost, mut cost_known) = (0., 0);
        let (mut reviewed_cost, mut reviewed_cost_known) = (0., 0);
        for task in &self.items {
            let review = &task.review;
            uncertain += usize::from(task.uncertain);
            let formal = task.formal();
            if formal {
                reviewed += 1;
                first_known += usize::from(matches!(text(&review["first"]), "pass" | "fail"));
                first_pass += usize::from(review["first"] == "pass");
                final_known += usize::from(matches!(text(&review["final"]), "pass" | "fail"));
                final_pass += usize::from(review["final"] == "pass");
            } else if text(&review["evidence"]).is_empty()
                && ["first", "final"]
                    .iter()
                    .any(|k| !text(&review[*k]).is_empty())
            {
                impressions += 1;
            }
            if !task.uncertain
                && let Some(n) = review["corrections"].as_u64()
            {
                corrections += n;
                corrections_known += 1;
                rework += usize::from(n > 0);
            }
            if !task.uncertain
                && let Some(n) = review["additions"].as_u64()
            {
                additions += n;
                additions_known += 1;
            }
            if let Some(items) = review["expectations"].as_object().filter(|x| !x.is_empty()) {
                let observed = task.observations(sessions);
                let none = Observed::default();
                for (slug, expectation) in items {
                    let o = observed.get(slug.as_str()).unwrap_or(&none);
                    triggers.add(expectation, o, task.uncertain);
                    for key in [o.trigger(expectation), text(&expectation["origin"])] {
                        groups
                            .entry(key)
                            .or_default()
                            .add(expectation, o, task.uncertain);
                    }
                }
            }
            let e = task.effort(sessions);
            if let Some(ms) = e.elapsed {
                durations.push(ms);
            }
            if let Some(dollars) = e.cost {
                cost += dollars;
                cost_known += 1;
                if formal {
                    reviewed_cost += dollars;
                    reviewed_cost_known += 1;
                }
            }
            for (counter, value) in counters.iter_mut().zip([
                e.tokens,
                e.input,
                e.output,
                e.cached,
                e.cache_write,
                e.retries,
            ]) {
                counter.add(value);
            }
        }
        let mut trigger = triggers.json();
        for key in ["named", "natural", "prior", "after", "unknown"] {
            let group = groups.remove(key).unwrap_or_default();
            let name = if key == "unknown" { "unspecified" } else { key };
            trigger[name] =
                json!(group.positive + group.negative + group.unavailable + group.unknown);
            trigger["byGroup"][name] = group.json();
        }
        durations.sort_unstable();
        let n = durations.len();
        let median = if n == 0 {
            None
        } else {
            Some(durations[(n - 1) / 2].midpoint(durations[n / 2]))
        };
        let p90 = (n > 0).then(|| durations[(n * 9).div_ceil(10) - 1]);
        let mut out = json!({"tasks":self.items.len(),"reviewed":reviewed,"impressions":impressions,"uncertain":uncertain,
            "firstKnown":first_known,"firstPass":first_pass,"finalKnown":final_known,"finalPass":final_pass,
            "corrections":corrections,"correctionsKnown":corrections_known,"rework":rework,"trigger":trigger,
            "additions":additions,"additionsKnown":additions_known,
            "elapsedMs":{"known":n,"median":median,"p90":p90},
            "costUsd":{"known":cost_known,"total":(cost_known>0).then_some(cost),
                "reviewedKnown":reviewed_cost_known,"reviewedTotal":(reviewed_cost_known>0).then_some(reviewed_cost)}});
        for (key, c) in [
            "tokens",
            "input",
            "output",
            "cached",
            "cacheWrite",
            "retries",
        ]
        .into_iter()
        .zip(counters)
        {
            out[key] = c.json();
        }
        out
    }
}
