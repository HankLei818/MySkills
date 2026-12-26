//! Paired, offline comparison on an independent set. Labels are never passed
//! to either search function or written to a skill, a review or the index.
use crate::{advisor, catalog::text, store::Dataset, suggestions};
use anyhow::{Context, Result, ensure};
use serde_json::{Value as V, json};
use std::{collections::BTreeSet, io::Read, path::Path, time::Instant};

const LIMIT: usize = 256;

pub fn from_file(path: &Path) -> Result<Vec<V>> {
    const BYTES: u64 = 1024 * 1024;
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= BYTES,
        "请选择不超过 1 MiB 的本地 JSON 文件"
    );
    let mut raw = String::new();
    std::fs::File::open(path)?
        .take(BYTES + 1)
        .read_to_string(&mut raw)?;
    ensure!(raw.len() <= BYTES as usize, "文件读取期间发生变化");
    let cases: Vec<V> = serde_json::from_str(&raw).context("需要一组 JSON 任务")?;
    validate(&cases)?;
    Ok(cases)
}

fn safe(s: &str, max: usize) -> bool {
    !s.trim().is_empty()
        && s.trim() == s
        && s.chars().count() <= max
        && !s.chars().any(char::is_control)
        && advisor::clean(s, max) == s
}

pub fn validate(cases: &[V]) -> Result<()> {
    ensure!(
        (1..=LIMIT).contains(&cases.len()),
        "请提供 1 至 {LIMIT} 项独立任务"
    );
    let mut seen = BTreeSet::new();
    for (i, case) in cases.iter().enumerate() {
        let n = i + 1;
        let object = case.as_object().context("每个任务须为 JSON 对象")?;
        ensure!(
            object.keys().all(|k| matches!(
                k.as_str(),
                "query" | "agent" | "expected" | "before" | "available"
            )),
            "第 {n} 项包含未知字段"
        );
        let (query, agent) = (text(&case["query"]), text(&case["agent"]));
        ensure!(
            safe(query, 2000) && safe(agent, 64),
            "请检查第 {n} 项的任务与目标端，移除路径、链接和敏感内容"
        );
        let normalized = query
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        ensure!(
            seen.insert((agent.to_lowercase(), normalized)),
            "第 {n} 项任务与目标端重复"
        );
        let labels = case
            .get("expected")
            .context("请明确标注预期，未知时填 null")?;
        if !labels.is_null() {
            let xs = labels
                .as_array()
                .context("预期应是技能名数组、空数组或 null")?;
            ensure!(
                xs.len() <= 32 && xs.iter().all(|s| safe(text(s), 160)),
                "请检查第 {n} 项预期技能名"
            );
        }
        if let Some(map) = case.get("available") {
            ensure!(
                map.as_object().is_some_and(
                    |m| m.len() <= 256 && m.iter().all(|(k, v)| safe(k, 160) && v.is_boolean())
                ),
                "第 {n} 项的可用性需用技能名和布尔值标注"
            );
        }
        if let Some(cut) = case.get("before") {
            ensure!(
                cut.as_i64()
                    .is_some_and(|t| t > 0 && t <= crate::store::now()),
                "第 {n} 项的历史截止时间需使用过去的 Unix 秒数"
            );
        }
    }
    Ok(())
}

#[derive(Default)]
struct Arm {
    hits: usize,
    false_alarms: usize,
    proposals: usize,
    known: usize,
    unavailable: usize,
    claimed_ready: usize,
    false_ready: usize,
    checked_ready: usize,
    unseen: usize,
    times: Vec<u64>,
}
impl Arm {
    fn record(&mut self, case: &V, picks: &[V], start: Instant) -> Option<bool> {
        self.times
            .push(start.elapsed().as_micros().min(u64::MAX as u128) as u64);
        for pick in picks {
            self.proposals += 1;
            let ready = pick["group"] == "ready";
            self.claimed_ready += usize::from(ready);
            self.unseen += usize::from(!ready);
            if let Some(available) = case["available"][text(&pick["slug"])].as_bool() {
                self.known += 1;
                self.unavailable += usize::from(!available);
                self.checked_ready += usize::from(ready);
                self.false_ready += usize::from(ready && !available);
            }
        }
        let targets = case["expected"].as_array()?;
        if targets.is_empty() {
            self.false_alarms += usize::from(!picks.is_empty());
            return Some(picks.is_empty());
        }
        let hit = picks.iter().any(|m| targets.contains(&m["slug"]));
        self.hits += usize::from(hit);
        Some(hit)
    }
    fn report(&mut self) -> V {
        self.times.sort_unstable();
        let percentile = |p: usize| self.times[(self.times.len() * p).div_ceil(100) - 1];
        json!({"hit":self.hits,"falsePositive":self.false_alarms,"proposals":self.proposals,
            "notReady":self.unseen,"availableKnown":self.known,"availableUnknown":self.proposals-self.known,
            "unavailable":self.unavailable,"declaredReady":self.claimed_ready,
            "readyChecked":self.checked_ready,"falseReady":self.false_ready,
            "p50us":percentile(50usize),"p95us":percentile(95usize)})
    }
}

fn display(picks: Vec<V>) -> Vec<V> {
    picks
        .into_iter()
        .take(3)
        .map(|v| json!({"slug":v["slug"],"group":v["group"]}))
        .collect()
}

/// Both arms use the same catalog. With a historical split only earlier
/// evidence may inform ranking. Current directory state isn't historical proof.
pub fn compare(ds: &Dataset, cases: &[V]) -> Result<V> {
    validate(cases)?;
    let mut base = Arm::default();
    let mut next = Arm::default();
    let mut rows = vec![];
    let (mut positive, mut negative, mut better, mut worse, mut split) =
        (0usize, 0usize, 0usize, 0usize, 0usize);
    for (i, q) in cases.iter().enumerate() {
        if let Some(labels) = q["expected"].as_array() {
            if labels.is_empty() {
                negative += 1;
            } else {
                positive += 1;
            }
        }
        let (query, agent) = (text(&q["query"]), text(&q["agent"]));
        let cutoff = q["before"].as_i64();
        split += usize::from(cutoff.is_some());
        let mut baseline = || {
            let start = Instant::now();
            let picks = display(suggestions::baseline(ds, query, agent));
            let hit = base.record(q, &picks, start);
            (picks, hit)
        };
        let mut candidate = || {
            let start = Instant::now();
            let picks = display(suggestions::rank(ds, query, agent, cutoff));
            let hit = next.record(q, &picks, start);
            (picks, hit)
        };
        // Alternate first run to reduce warm-cache bias.
        let ((a, old), (b, new)) = if i % 2 == 0 {
            (baseline(), candidate())
        } else {
            let second = candidate();
            (baseline(), second)
        };
        better += usize::from(old == Some(false) && new == Some(true));
        worse += usize::from(old == Some(true) && new == Some(false));
        rows.push(
            json!({"number":i+1,"baseline":a,"candidate":b,"oldCorrect":old,"newCorrect":new}),
        );
    }
    let original = base.report();
    let updated = next.report();
    let p95 = |v: &V| v["p95us"].as_u64().unwrap_or(0);
    let slow = p95(&updated)
        > p95(&original)
            .saturating_add(5000)
            .max(p95(&original).saturating_mul(2));
    let reason = if positive == 0 || negative == 0 {
        "补充有明确预期和无需技能的任务"
    } else if next.hits < base.hits || next.false_alarms > base.false_alarms || better <= worse {
        "本组任务的命中或误报表现未达到改进条件"
    } else if next.false_ready > 0 {
        "发现把不可用技能标为目标端可用的情况"
    } else if slow {
        "本机耗时明显增加"
    } else if next.checked_ready < next.claimed_ready || next.checked_ready == 0 {
        "部分目标端可用性尚未独立核实"
    } else {
        "本组任务有改善，继续核对采纳后的首验和返工"
    };
    Ok(
        json!({"tasks":cases.len(),"positive":positive,"negative":negative,"unknown":cases.len()-positive-negative,
        "cutoffCases":split,"improved":better,"regressed":worse,"unchanged":positive+negative-better-worse,
        "baseline":original,"candidate":updated,"default":"keyword","reason":reason,"slow":slow,
        "modelRequests":0,"rows":rows}),
    )
}
