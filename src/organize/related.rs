//! Rank only the chosen source against the catalog. Similar descriptions are
//! leads for review. Evidence belongs to a task and name, never a current copy.
use super::*;
use crate::{catalog, evidence::events};
use std::collections::HashMap;
// Boilerplate from descriptions should not make unrelated skills look similar.
static STOP: std::sync::LazyLock<std::collections::HashSet<&'static str>> =
    std::sync::LazyLock::new(|| {
        "use uses used and for the from user skill skills this that with when what can you your should
     asks using need help will agent into only automatically any are based also how all not such has have
     用于 用户 当用 需要 户需 使用 技能 触发 可以 自动 一个 根据 进行 包括 支持 适用 帮助 请求 相关 场景 提供 要求"
        .split_whitespace().collect()
    });
fn terms(v: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut word = String::new();
    let mut prev = None;
    for c in v.chars().take(1600).chain([' ']) {
        if c.is_ascii_alphanumeric() {
            prev = None;
            word.push(c.to_ascii_lowercase());
            continue;
        }
        if word.len() >= 3 && !STOP.contains(word.as_str()) {
            out.insert(std::mem::take(&mut word));
        }
        word.clear();
        if ('\u{3400}'..='\u{9fff}').contains(&c) {
            if let Some(a) = prev {
                let pair = format!("{a}{c}");
                if !STOP.contains(pair.as_str()) {
                    out.insert(pair);
                }
            }
            prev = Some(c);
        } else {
            prev = None;
        }
    }
    out
}

#[derive(Default)]
struct Signals<'a> {
    tasks: BTreeMap<usize, (&'a str, usize)>,
    triggers: BTreeSet<&'a str>,
}

pub fn related(ds: &Dataset, id: &str) -> Result<Vec<V>> {
    let current = ds
        .skills
        .iter()
        .find(|s| s["id"] == id)
        .context("来源已变化，请重新选择")?;
    let slug = text(&current["slug"]);
    let mine = terms(text(&current["desc"]));
    if mine.is_empty() {
        return Ok(vec![]);
    }
    let mut matches = Vec::new();
    for s in &ds.skills {
        if s["archived"] == true
            || text(&s["slug"]).eq_ignore_ascii_case(slug)
            || text(&s["desc"]).is_empty()
        {
            continue;
        }
        let other = terms(text(&s["desc"]));
        let overlap = mine.intersection(&other).cloned().collect::<Vec<_>>();
        let total = mine.len() + other.len() - overlap.len();
        if overlap.len() >= 2 && overlap.len() * 10 >= total {
            let score = overlap.len() * 1000 / total;
            matches.push((
                std::cmp::Reverse(score),
                text(&s["slug"]),
                text(&s["id"]),
                overlap,
                s,
            ));
        }
    }
    matches.sort_by(|a, b| (&a.0, a.1, a.2).cmp(&(&b.0, b.1, b.2)));
    matches.truncate(12);
    if matches.is_empty() {
        return Ok(vec![]);
    }
    let mut observations: HashMap<&str, Signals> = HashMap::new();
    observations.entry(slug).or_default();
    for row in &matches {
        observations.entry(row.1).or_default();
    }
    for (i, task) in ds.tasks.items.iter().enumerate() {
        if task.parts.iter().any(|part| {
            let r = &ds.sessions[part.session];
            ds.retained.contains(text(&r["id"]))
                || !crate::access::enabled(&ds.config, &format!("logs|{}", text(&r["agent"])))
        }) {
            continue;
        }
        for part in &task.parts {
            let r = &ds.sessions[part.session];
            for (event, e) in events(r).enumerate() {
                if !part.contains(e["turn"].as_i64().unwrap_or(1))
                    || !crate::evidence::verified_access(e)
                {
                    continue;
                }
                let Some(obs) = observations.get_mut(text(&e["skill"])) else {
                    continue;
                };
                obs.tasks.entry(i).or_insert((text(&r["id"]), event));
                if let trigger @ ("named" | "natural") = text(&e["trigger"]) {
                    obs.triggers.insert(trigger);
                }
            }
        }
    }
    let source = &observations[slug];
    let mut out = Vec::new();
    for (score, name, peer_id, overlap, s) in matches {
        let other = &observations[name];
        let mut examples = BTreeMap::new();
        let mut together = 0;
        let mut results = [[0usize; 2]; 2];
        for (i, (who, own, counterpart)) in [(name, other, source), (slug, source, other)]
            .into_iter()
            .enumerate()
        {
            for (&index, &(sid, event)) in &own.tasks {
                let task = &ds.tasks.items[index];
                let both = counterpart.tasks.contains_key(&index);
                together += usize::from(i == 0 && both);
                let verdict = text(&task.review["final"]);
                if !task.formal() || !matches!(verdict, "pass" | "fail") {
                    continue;
                }
                results[i][usize::from(verdict == "fail")] += 1;
                if i == 1 && both {
                    continue;
                }
                let role = if both {
                    "both"
                } else if i == 0 {
                    "peer"
                } else {
                    "source"
                };
                examples.entry((verdict,role)).or_insert_with(||json!({
                    "sid":sid,"event":event,"task":task.id,"result":verdict,"together":both,
                    "role":role,"skill":who,"evidence":catalog::redact(text(&task.review["evidence"]))
                }));
            }
        }
        let [peer, origin] = results.map(|[pass, fail]| (pass + fail > 0).then_some((pass, fail)));
        let triggers = source
            .triggers
            .intersection(&other.triggers)
            .collect::<Vec<_>>();
        out.push(json!({
            "id":peer_id,"slug":name,"score":score.0,"terms":overlap,
            "sourceTasks":source.tasks.len(),"tasks":other.tasks.len(),"together":together,
            "triggers":triggers,"pass":peer.map(|r|r.0),"fail":peer.map(|r|r.1),
            "sourcePass":origin.map(|r|r.0),"sourceFail":origin.map(|r|r.1),
            "examples":examples.into_values().collect::<Vec<_>>(),
            "version":s["version"],"desc":s["desc"],"agent":s["locations"][0]["agent"],"scope":s["locations"][0]["scope"]
        }));
    }
    Ok(out)
}

/// Explicit review reads each chosen package only. Never resolve or open any
/// path mentioned by the skill, including links to its peer.
pub fn review_dependencies(db: &Store, current: &V, peer: &V) -> Result<Vec<V>> {
    let index = crate::manage::indexed_packages(db)?;
    let config = db.config()?;
    let checked = |s: &V| -> Result<&V> {
        let row = index
            .get(text(&s["id"]))
            .context("来源已移除，请重新盘点")?;
        ensure!(
            ["version", "locations", "slug"]
                .iter()
                .all(|k| row[*k] == s[*k]),
            "来源已变化，请重新盘点"
        );
        ensure!(
            crate::manage::scoped(db, &config, &row["locations"][0]),
            "来源已停用，请先核对读取范围"
        );
        Ok(row)
    };
    let a = checked(current)?;
    let b = checked(peer)?;
    let mut out = Vec::with_capacity(2);
    for (s, other) in [(a, b), (b, a)] {
        ensure!(db.config()? == config, "读取范围已变化，请重新核对");
        out.push(package_dependencies(s, text(&other["slug"]))?);
    }
    ensure!(db.config()? == config, "读取范围已变化，请重新核对");
    Ok(out)
}

fn package_dependencies(skill: &V, peer: &str) -> Result<V> {
    let root = catalog::source(skill)?;
    let version = text(&skill["version"]);
    ensure!(
        !version.is_empty() && catalog::fingerprint(&root) == version,
        "来源已变化，请重新盘点"
    );
    let body = catalog::preview(skill, "SKILL.md")?;
    let files = catalog::bundle(&root)?
        .into_iter()
        .filter_map(|(f, _)| (f != "SKILL.md").then_some(f))
        .collect::<Vec<_>>();
    let referenced = files
        .iter()
        .filter(|f| body.contains(f.as_str()))
        .map(|f| catalog::redact(f))
        .collect::<Vec<_>>();
    let references_peer = !peer.is_empty()
        && (body.contains(&format!("/{peer}/SKILL.md"))
            || body.split('$').skip(1).any(|v| {
                v.strip_prefix(peer).is_some_and(|tail| {
                    !tail.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '-' | '_'))
                })
            }));
    ensure!(
        catalog::source(skill)? == root && catalog::fingerprint(&root) == version,
        "来源已变化，请重新盘点"
    );
    Ok(
        json!({"slug":skill["slug"],"extra":files.len(),"referenced":referenced,"peer":references_peer}),
    )
}
