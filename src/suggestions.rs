//! Local-only recommendations. The baseline retains the original keyword order.
//! Personal ranking uses only catalog metadata, reviewed tags and observed uses.
use crate::{
    advisor::{self, query_terms},
    catalog::text,
    evidence::events,
    store::Dataset,
    tasks::Task,
};
use serde_json::{Value as V, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
mod feedback;
pub use feedback::{Action, Feedback, REASONS, active, feedback_report};

pub fn group(skill: &V, agent: &str) -> Option<&'static str> {
    if skill["archived"] == true
        || skill["broken"] == true
        || skill["blocked"] == true
        || text(&skill["version"]).trim().is_empty()
    {
        return None;
    }
    let mut fallback = None;
    for l in skill["locations"].as_array()? {
        if l["broken"] == true
            || l["blocked"] == true
            || !l.is_object()
            || l["version"].as_str().is_some_and(|v| v != skill["version"])
        {
            continue;
        }
        if l["scope"] == "草稿" {
            fallback.get_or_insert("draft");
            continue;
        }
        if !agent.trim().is_empty()
            && l["agent"] == agent
            && l["visible"] != false
            && matches!(text(&l["scope"]), "个人" | "内置" | "系统")
        {
            return Some("ready");
        }
        fallback = Some("install");
    }
    fallback
}

fn observations<'a>(
    ds: &'a Dataset,
    task: &'a Task,
) -> impl Iterator<Item = (usize, &'a V, &'a V)> {
    // A retained part can invalidate a review of the combined delivery.
    let fresh = task.parts.iter().all(|p| {
        ds.sessions.get(p.session).is_some_and(|r| {
            !ds.retained.contains(text(&r["id"]))
                && crate::access::enabled(&ds.config, &format!("logs|{}", text(&r["agent"])))
        })
    });
    task.parts.iter().filter(move |_| fresh).flat_map(move |p| {
        let r = &ds.sessions[p.session];
        events(r)
            .enumerate()
            .filter(move |(_, e)| {
                p.contains(e["turn"].as_i64().unwrap_or(1)) && crate::evidence::verified_access(e)
            })
            .map(move |(i, e)| (i, r, e))
    })
}

pub fn baseline(ds: &Dataset, query: &str, agent: &str) -> Vec<V> {
    let index = ds
        .skills
        .iter()
        .enumerate()
        .map(|(i, s)| (text(&s["id"]), (i, s)))
        .collect::<HashMap<_, _>>();
    advisor::recommend(ds,query,agent,ds.skills.len()).into_iter().filter_map(|m|{
        let &(i,s)=index.get(m.id.as_str())?;
        let group=group(s,agent)?;
        Some(json!({"id":m.id,"slug":s["slug"],"group":group,"terms":m.terms,"index":i,"version":s["version"]}))
    }).collect()
}

struct Example<'a> {
    task_index: usize,
    task: &'a Task,
    row: &'a V,
    event: usize,
    version: &'a str,
    terms: Vec<String>,
    together: Vec<&'a str>,
}
impl Example<'_> {
    fn passed(&self) -> bool {
        self.task.review["final"] == "pass"
    }
    fn value(&self) -> V {
        json!({"sid":self.row["id"],"event":self.event,"agent":self.row["agent"],"at":self.task.latest,
            "version":self.version,"outcome":self.task.review["final"],"terms":self.terms,"corrections":self.task.review["corrections"]})
    }
}
fn history<'a>(
    ds: &'a Dataset,
    terms: &BTreeSet<String>,
    agent: &str,
    before: Option<i64>,
) -> HashMap<&'a str, Vec<Example<'a>>> {
    let mut out: HashMap<&str, Vec<Example>> = HashMap::new();
    for (task_index, task) in ds.tasks.items.iter().enumerate() {
        let reviewed = task.review["at"].as_f64().unwrap_or_default();
        if !task.formal()
            || !matches!(text(&task.review["final"]), "pass" | "fail")
            || before.is_some_and(|limit| {
                !(task.latest > 0.
                    && task.latest < limit as f64
                    && reviewed > 0.
                    && reviewed < limit as f64)
            })
        {
            continue;
        }
        let shared = task.review["tags"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|v| query_terms(text(v)))
            .filter(|t| terms.contains(t))
            .collect::<BTreeSet<_>>();
        if shared.is_empty() {
            continue;
        }
        let mut history = BTreeMap::new();
        for (index, row, e) in observations(ds, task) {
            if (!agent.is_empty() && row["agent"] != agent)
                || before.is_some_and(|limit| e["time"].as_f64().is_some_and(|t| t >= limit as f64))
            {
                continue;
            }
            let name = text(&e["skill"]);
            if name.is_empty() || task.review["expectations"][name]["expected"] == "no" {
                continue;
            }
            let version = text(&e["version"]);
            // One task is one example, even when it reads a skill repeatedly.
            history.entry((name, version)).or_insert((row, index));
        }
        for (&(slug, version), &(row, event)) in &history {
            let together = history
                .keys()
                .map(|(n, _)| *n)
                .filter(|&n| n != slug)
                .collect::<Vec<_>>();
            out.entry(slug).or_default().push(Example {
                task_index,
                task,
                row,
                event,
                version,
                terms: shared.iter().cloned().collect(),
                together,
            });
        }
    }
    out
}

fn skill_free(query: &str) -> bool {
    let query = query.to_lowercase();
    let compact = query.split_whitespace().collect::<String>();
    [
        "无需技能",
        "无需使用技能",
        "不需要技能",
        "不用技能",
        "不用任何技能",
        "不调用技能",
        "不要调用工具",
        "无需工具",
        "不需要工具",
        "不用工具",
        "notools",
        "withouttools",
        "noskills",
        "withoutskills",
    ]
    .iter()
    .any(|s| compact.contains(s))
}

fn relevant(t: &str) -> bool {
    !matches!(
        t,
        "make"
            | "create"
            | "give"
            | "help"
            | "need"
            | "write"
            | "using"
            | "your"
            | "can"
            | "you"
            | "how"
            | "what"
            | "are"
            | "all"
            | "out"
            | "as"
            | "it"
            | "or"
            | "by"
            | "from"
            | "with"
            | "into"
            | "做一"
            | "生成"
            | "创建"
            | "写一"
            | "给我"
            | "请求"
            | "为了"
            | "并且"
            | "任务"
            | "内容"
            | "请问"
            | "告诉"
            | "调用"
    )
}

pub fn rank(ds: &Dataset, query: &str, agent: &str, before: Option<i64>) -> Vec<V> {
    if skill_free(query) {
        return vec![];
    }
    let terms = query_terms(query)
        .into_iter()
        .filter(|t| relevant(t))
        .collect::<BTreeSet<_>>();
    if terms.is_empty() {
        return vec![];
    }
    let history = history(ds, &terms, agent, before);
    let mut hits = vec![];
    let normalized = query.trim().to_lowercase();
    for (i, s) in ds.skills.iter().enumerate() {
        let Some(group) = group(s, agent) else {
            continue;
        };
        let slug = text(&s["slug"]);
        if slug.is_empty() || text(&s["id"]).is_empty() {
            continue;
        }
        let name = format!("{} {} {}", slug, text(&s["name"]), text(&s["alias"])).to_lowercase();
        let labels = s["tags"]
            .as_array()
            .into_iter()
            .flatten()
            .map(text)
            .chain([text(&s["group"])])
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let desc = text(&s["desc"]).to_lowercase();
        let mut score = 0i64;
        let mut matched = BTreeSet::new();
        for t in &terms {
            let contains = |s: &str| {
                if t.is_ascii() && t.len() <= 3 {
                    s.split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|w| w == t)
                } else {
                    s.contains(t)
                }
            };
            let weight = if contains(&name) {
                8
            } else if contains(&labels) {
                6
            } else if contains(&desc) {
                2
            } else {
                0
            };
            if weight > 0 {
                score += weight;
                matched.insert(t.clone());
            }
        }
        if normalized == slug.to_lowercase()
            || (slug.len() >= 3
                && normalized
                    .split_whitespace()
                    .any(|w| w.trim_start_matches('$').eq_ignore_ascii_case(slug)))
        {
            score += 24;
            matched.insert(slug.into());
        }
        let mut seen = HashSet::new();
        let mut examples = history
            .get(slug)
            .into_iter()
            .flatten()
            .filter(|x| x.version.is_empty() || x.version == s["version"])
            .collect::<Vec<_>>();
        examples.sort_by(|x, y| {
            x.version
                .is_empty()
                .cmp(&y.version.is_empty())
                .then_with(|| y.task.latest.total_cmp(&x.task.latest))
        });
        examples.retain(|x| seen.insert(x.task_index));
        let passed = examples.iter().filter(|e| e.passed()).count();
        let failed = examples.len() - passed;
        // A single prose word is not evidence of a matching capability.
        if score < 4 && passed == 0 {
            continue;
        }
        let mut cases = Vec::new();
        let mut combos = BTreeSet::new();
        for pass in [true, false] {
            if let Some(sample) = examples.iter().find(|e| e.passed() == pass) {
                cases.push(sample.value());
                if pass {
                    matched.extend(sample.terms.iter().cloned());
                    combos.extend(sample.together.iter().copied());
                }
            }
        }
        let exact = examples.iter().any(|e| e.passed() && !e.version.is_empty());
        if !examples.is_empty() {
            let weight = if exact { 16 } else { 8 };
            score += weight * (passed as i64 - failed as i64) / (examples.len() as i64 + 1);
            score = score.max(1);
        }
        let visibility = match group {
            "ready" => 2,
            "install" => 1,
            _ => 0,
        };
        let details = json!({"id":s["id"],"slug":slug,"group":group,"index":i,"version":s["version"],
            "terms":matched.into_iter().take(6).collect::<Vec<_>>().join(" · "),"passed":passed,"failed":failed,
            "examples":cases,"combo":combos.into_iter().take(4).collect::<Vec<_>>()});
        hits.push((score + visibility * 2, visibility, slug, i, details));
    }
    hits.sort_by_key(|&(score, visibility, slug, i, _)| {
        (std::cmp::Reverse((score, visibility)), slug, i)
    });
    let mut seen = HashSet::new();
    hits.into_iter()
        .filter(|(_, _, name, _, _)| seen.insert(*name))
        .map(|(_, _, _, _, v)| v)
        .collect()
}
