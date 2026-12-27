//! Project saved experiments onto an independent report. Never forward an
//! input object, a client name, a note, an evidence string or a local ID.
use super::*;
use crate::{catalog::text, lab};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn side(outcome: Outcome) -> Result<Option<&'static str>, Problem> {
    Ok(Some(match outcome {
        Outcome::Pass => "pass",
        Outcome::Fail => "fail",
        Outcome::Timeout => "timeout",
        Outcome::Unknown => "unknown",
        Outcome::Invalid => "invalid",
        Outcome::Missing => return Ok(None),
        Outcome::Conflict => return Err(Problem::DuplicateResult),
    }))
}

fn make_body(task: &str, rule: &str, candidate_task: Option<&str>) -> Value {
    let mut fields = json!({"task":task,"rule":rule});
    if let Some(candidate) = candidate_task {
        fields["candidateTask"] = json!(candidate);
    }
    fields
}

impl Review {
    /// No implicit consent. Each requested number must identify a visible body
    /// in this review. Empty selection is a fully checkable, text-free package.
    pub fn package(&self, approved: &[u16]) -> Result<Value, Problem> {
        if self.exit_code() == 3 {
            return Err(Problem::Format);
        }
        let mut requested = BTreeSet::new();
        if approved.len() > self.cases.len() || !approved.iter().all(|&n| requested.insert(n)) {
            return Err(Problem::Case);
        }
        let mut cases = Vec::with_capacity(self.cases.len());
        for c in &self.cases {
            let mut entry = json!({"number":c.number});
            if requested.remove(&c.number) {
                let b = c.body.as_ref().ok_or(Problem::Case)?;
                entry["body"] = make_body(&b.task, &b.rule, b.candidate_task.as_deref());
            }
            cases.push(entry);
        }
        if !requested.is_empty() {
            return Err(Problem::Case);
        }
        let mut results = Vec::with_capacity(self.rows.len() * 2);
        for row in &self.rows {
            for (key, outcome) in [("baseline", row.baseline), ("candidate", row.candidate)] {
                if let Some(outcome) = side(outcome)? {
                    results.push(json!({"number":row.number,"client":row.client,"repeat":row.repeat,"side":key,"outcome":outcome}));
                }
            }
        }
        let package = json!({"format":FORMAT,"comparison":self.comparison,"clients":self.clients,
            "repeats":self.repeats,"cases":cases,"results":results});
        let bytes = serde_json::to_vec_pretty(&package).map_err(|_| Problem::Format)?;
        if bytes.len() > MAX_BYTES {
            return Err(Problem::TooLarge);
        }
        let checked = inspect(&bytes);
        if checked.exit_code() == 3 || checked.rows != self.rows {
            return Err(Problem::Format);
        }
        Ok(package)
    }
}

type Position<'a> = (&'a str, &'a str, u64);
fn position(v: &Value) -> Position<'_> {
    (
        text(&v["case"]),
        text(&v["agent"]),
        v["repeat"].as_u64().unwrap_or_default(),
    )
}

fn measured(r: &Value) -> bool {
    matches!(text(&r["outcome"]), "pass" | "fail" | "timeout")
}

fn outcome(
    row: &Value,
    slot: &Value,
    invalid: bool,
    timeout: u64,
) -> Result<Option<&'static str>, Problem> {
    if row.is_null() {
        return Ok(None);
    }
    if !lab::matches_slot(slot, row) {
        return Err(Problem::Result);
    }
    match row["outcome"].as_str() {
        None if row["outcome"].is_null() => Ok(None),
        Some("unknown" | "cancelled" | "environment_error") => Ok(Some("unknown")),
        Some("pass" | "fail" | "timeout")
            if invalid || text(&row["evidence"]).trim().is_empty() =>
        {
            Ok(Some("invalid"))
        }
        Some("pass")
            if row["elapsedMs"]
                .as_u64()
                .is_some_and(|n| n > timeout * 1000) =>
        {
            Ok(Some("invalid"))
        }
        Some("pass") => Ok(Some("pass")),
        Some("fail") => Ok(Some("fail")),
        Some("timeout") => Ok(Some("timeout")),
        _ => Err(Problem::Result),
    }
}

/// The normal lab scorer checks isolation, actual models and cross-client
/// conditions. Recompute it even if the caller supplied a favorable score.
fn incomparable<'a>(plan: &Value, pairs: &'a [Value]) -> BTreeSet<Position<'a>> {
    let complete = pairs
        .iter()
        .filter(|pair| !pair["off"].is_null() && !pair["on"].is_null())
        .collect::<Vec<_>>();
    let rows = complete
        .iter()
        .flat_map(|p| [p["off"].clone(), p["on"].clone()])
        .collect::<Vec<_>>();
    let checked = lab::report(plan, &rows);
    complete
        .into_iter()
        .enumerate()
        .filter(|(i, p)| {
            measured(&p["off"])
                && measured(&p["on"])
                && (checked["pairs"][*i]["issue"] != "" || p["issue"] != "")
        })
        .map(|(_, p)| position(p))
        .collect()
}

pub fn from_report(report: &Value) -> Result<Review, Problem> {
    let plan = &report["plan"];
    lab::database::record(&plan.to_string(), text(&plan["uid"]), "plan")
        .map_err(|_| Problem::Plan)?;
    let comparison = lab::comparison(plan);
    if comparison == lab::VERSION
        && (text(&plan["candidateId"]).is_empty()
            || text(&plan["candidateVersion"]).is_empty()
            || plan["version"] == plan["candidateVersion"])
    {
        return Err(Problem::Plan);
    }
    let clients = plan["agents"].as_array().ok_or(Problem::Plan)?;
    if clients.len() == 2 && text(&clients[0]).to_lowercase() == text(&clients[1]).to_lowercase() {
        return Err(Problem::Plan);
    }
    let cases = plan["cases"].as_array().ok_or(Problem::Case)?;
    let mut numbered = Vec::with_capacity(cases.len());
    for (i, c) in cases.iter().enumerate() {
        let rewritten = if comparison == lab::PROMPT {
            if c["candidateTask"] == c["task"] {
                return Err(Problem::Case);
            }
            Some(c["candidateTask"].as_str().ok_or(Problem::Case)?)
        } else {
            None
        };
        let body = make_body(text(&c["task"]), text(&c["rule"]), rewritten);
        numbered.push(json!({"number":i+1,"body":body}));
    }
    let pairs = report["pairs"].as_array().ok_or(Problem::Result)?;
    if pairs.len() > MAX_RESULTS / 2 {
        return Err(Problem::TooLarge);
    }
    let planned = lab::slots(plan);
    let mut found = BTreeMap::new();
    for pair in pairs {
        if found.insert(position(pair), pair).is_some() {
            return Err(Problem::DuplicateResult);
        }
    }
    let excluded = incomparable(plan, pairs);
    let timeout = plan["timeout"].as_u64().ok_or(Problem::Plan)?;
    let repeats = plan["repeat"].as_u64().ok_or(Problem::Plan)? as usize;
    let mut results = vec![];
    for (i, slots) in planned.chunks_exact(2).enumerate() {
        let k = position(&slots[0]);
        let Some(pair) = found.remove(&k) else {
            continue;
        };
        let number = i / (clients.len() * repeats) + 1;
        let client = i % clients.len() + 1;
        for slot in slots {
            let (key, side) = if matches!(text(&slot["mode"]), "off" | "baseline") {
                ("off", "baseline")
            } else {
                ("on", "candidate")
            };
            if let Some(outcome) = outcome(&pair[key], slot, excluded.contains(&k), timeout)? {
                results.push(json!({"number":number,"client":client,"repeat":k.2,"side":side,"outcome":outcome}));
            }
        }
    }
    if !found.is_empty() {
        return Err(Problem::OutOfPlan);
    }
    let data = json!({"format":FORMAT,"comparison":comparison,"clients":clients.len(),
        "repeats":repeats,"cases":numbered,"results":results});
    let review = inspect(&serde_json::to_vec(&data).map_err(|_| Problem::Format)?);
    if let Some(issue) = review.issues.iter().find(|i| i.problem.malformed()) {
        return Err(issue.problem);
    }
    Ok(review)
}
