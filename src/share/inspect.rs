use super::*;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

/// Cap the allocation cost of deeply nested or extremely dense JSON before
/// serde_json builds a tree. Count object members outside escaped strings.
/// A repeated key (including an escape-equivalent key) disappears in a Value.
fn decode(bytes: &[u8]) -> Result<Value, Problem> {
    if bytes.len() > MAX_BYTES {
        return Err(Problem::TooLarge);
    }
    let (mut string, mut escaped) = (false, false);
    let (mut members, mut delimiters, mut depth) = (0, 0, 0usize);
    for &b in bytes {
        if escaped {
            escaped = false;
        } else if string && b == b'\\' {
            escaped = true;
        } else if b == b'"' {
            string = !string;
        } else if !string {
            match b {
                b':' => members += 1,
                b',' => delimiters += 1,
                b'[' | b'{' => depth += 1,
                b']' | b'}' => depth = depth.saturating_sub(1),
                _ => (),
            }
            if members > 5000 || delimiters > 5000 || depth > 8 {
                return Err(Problem::TooLarge);
            }
        }
    }
    fn fields(v: &Value) -> usize {
        match v {
            Value::Array(a) => a.iter().map(fields).sum(),
            Value::Object(m) => m.len() + m.values().map(fields).sum::<usize>(),
            _ => 0,
        }
    }
    let v = serde_json::from_slice(bytes).map_err(|_| Problem::Syntax)?;
    if members != fields(&v) {
        return Err(Problem::DuplicateKey);
    }
    Ok(v)
}

fn allowed(v: &Value, names: &[&str]) -> bool {
    v.as_object()
        .is_some_and(|o| o.keys().all(|k| names.contains(&k.as_str())))
}

fn number(v: &Value) -> Option<u16> {
    v.as_u64()
        .filter(|id| (1..=9999).contains(id))
        .map(|id| id as u16)
}

fn small(v: &Value) -> Option<u8> {
    u8::try_from(v.as_u64()?).ok().filter(|&n| n > 0)
}

fn content(v: &Value, limit: usize) -> Option<String> {
    let s = v.as_str()?;
    if s.trim().is_empty() || s.chars().count() > limit || s.chars().any(|c|
        c.is_control() && !matches!(c, '\n' | '\r' | '\t')
        || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return None;
    }
    Some(s.to_owned())
}

fn body(v: &Value, comparison: &str) -> Option<Body> {
    let candidate_task = if comparison == "prompt" {
        Some(content(&v["candidateTask"], 2000)?)
    } else if v.get("candidateTask").is_some() {
        return None;
    } else {
        None
    };
    allowed(v, &["task", "rule", "candidateTask"]).then_some(Body {
        task: content(&v["task"], 2000)?,
        rule: content(&v["rule"], 1000)?,
        candidate_task,
    })
}

impl Issue {
    fn new(problem: Problem) -> Self {
        Self {
            problem,
            number: None,
            client: None,
            repeat: None,
            side: None,
        }
    }

    fn at(v: &Value) -> Self {
        Self {
            problem: Problem::Result,
            number: number(&v["number"]),
            client: small(&v["client"]),
            repeat: small(&v["repeat"]),
            side: match v["side"].as_str() {
                Some("baseline") => Some("baseline"),
                Some("candidate") => Some("candidate"),
                _ => None,
            },
        }
    }
}

fn read_cases(review: &mut Review, cases: &[Value]) -> BTreeSet<u16> {
    let mut seen = BTreeSet::new();
    let mut invalid = BTreeSet::new();
    for entry in cases {
        let Some(n) = number(&entry["number"]) else {
            review.issues.push(Issue::new(Problem::Case));
            continue;
        };
        if !seen.insert(n) {
            invalid.insert(n);
            review.issues.push(Issue {
                number: Some(n),
                ..Issue::new(Problem::DuplicateCase)
            });
            continue;
        }
        let body = entry.get("body").and_then(|v| body(v, review.comparison));
        if !allowed(entry, &["number", "body"]) || (entry.get("body").is_some() && body.is_none()) {
            invalid.insert(n);
            review.issues.push(Issue {
                number: Some(n),
                ..Issue::new(Problem::Case)
            });
        }
        review.cases.push(Case { number: n, body });
    }
    for case in &mut review.cases {
        if invalid.contains(&case.number) {
            case.body = None;
        }
    }
    invalid
}

type Positions = BTreeMap<(u16, u8, u8, &'static str), Outcome>;

fn read_results(review: &mut Review, results: &[Value]) -> Positions {
    let mut positions = Positions::new();
    let numbers = review
        .cases
        .iter()
        .map(|c| c.number)
        .collect::<BTreeSet<_>>();
    for item in results {
        let issue = Issue::at(item);
        let (Some(n), Some(client), Some(repeat), Some(side)) =
            (issue.number, issue.client, issue.repeat, issue.side)
        else {
            review.issues.push(issue);
            continue;
        };
        if !numbers.contains(&n) || client > review.clients || repeat > review.repeats {
            review.issues.push(Issue {
                problem: Problem::OutOfPlan,
                ..issue
            });
            continue;
        }
        let outcome = match item["outcome"].as_str() {
            Some("pass") => Outcome::Pass,
            Some("fail") => Outcome::Fail,
            Some("timeout") => Outcome::Timeout,
            Some("unknown") => Outcome::Unknown,
            Some("invalid") => Outcome::Invalid,
            _ => Outcome::Conflict,
        };
        let outcome = if allowed(item, &["number", "client", "repeat", "side", "outcome"]) {
            outcome
        } else {
            Outcome::Conflict
        };
        if outcome == Outcome::Conflict {
            review.issues.push(issue);
        }
        match positions.entry((n, client, repeat, side)) {
            Entry::Vacant(slot) => {
                slot.insert(outcome);
            }
            Entry::Occupied(mut slot) => {
                slot.insert(Outcome::Conflict);
                review.issues.push(Issue {
                    problem: Problem::DuplicateResult,
                    ..issue
                });
            }
        }
    }
    positions
}

fn score(review: &mut Review, positions: &Positions, invalid: &BTreeSet<u16>) {
    let counts = &mut review.counts;
    counts.cases = review.cases.len();
    for &Case { number, .. } in &review.cases {
        for repeat in 1..=review.repeats {
            for client in 1..=review.clients {
                let [baseline, candidate] = ["baseline", "candidate"].map(|side| {
                    let outcome = positions
                        .get(&(number, client, repeat, side))
                        .copied()
                        .unwrap_or(Outcome::Missing);
                    let problem = match outcome {
                        Outcome::Missing => {
                            counts.missing += 1;
                            Problem::Missing
                        }
                        Outcome::Unknown => Problem::Unknown,
                        Outcome::Invalid => Problem::Invalid,
                        _ => return outcome,
                    };
                    review.issues.push(Issue {
                        problem,
                        number: Some(number),
                        client: Some(client),
                        repeat: Some(repeat),
                        side: Some(side),
                    });
                    outcome
                });
                let pair = [baseline, candidate];
                let status = if invalid.contains(&number) || pair.contains(&Outcome::Conflict) {
                    counts.invalid += 1;
                    Status::Invalid
                } else if pair
                    .iter()
                    .any(|o| matches!(o, Outcome::Missing | Outcome::Unknown | Outcome::Invalid))
                {
                    counts.incomplete += 1;
                    Status::Incomplete
                } else if baseline == Outcome::Pass && candidate != Outcome::Pass {
                    counts.regressions += 1;
                    Status::Regression
                } else if baseline != Outcome::Pass && candidate == Outcome::Pass {
                    counts.improved += 1;
                    Status::Improved
                } else {
                    counts.same += 1;
                    counts.both_failed += usize::from(baseline != Outcome::Pass);
                    Status::Same
                };
                review.rows.push(Row {
                    number,
                    client,
                    repeat,
                    baseline,
                    candidate,
                    status,
                });
            }
        }
    }
    counts.pairs = review.rows.len();
}

fn parse(v: &Value) -> Result<Review, Problem> {
    if v["format"] != FORMAT {
        return Err(Problem::Format);
    }
    let comparison = match v["comparison"].as_str() {
        Some("version") => "version",
        Some("switch") => "switch",
        Some("prompt") => "prompt",
        _ => return Err(Problem::Plan),
    };
    let clients = small(&v["clients"])
        .filter(|&n| n <= MAX_CLIENTS)
        .ok_or(Problem::Plan)?;
    let repeats = small(&v["repeats"])
        .filter(|&n| n <= MAX_REPEATS)
        .ok_or(Problem::Plan)?;
    let cases = v["cases"]
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or(Problem::Case)?;
    let results = v["results"].as_array().ok_or(Problem::Result)?;
    if cases.len() > MAX_CASES || results.len() > MAX_RESULTS {
        return Err(Problem::TooLarge);
    }
    let mut review = Review {
        comparison,
        clients,
        repeats,
        cases: vec![],
        rows: vec![],
        issues: vec![],
        counts: Counts::default(),
    };
    if !allowed(
        v,
        &[
            "format",
            "comparison",
            "clients",
            "repeats",
            "cases",
            "results",
        ],
    ) {
        review.issues.push(Issue::new(Problem::Format));
    }
    let invalid = read_cases(&mut review, cases);
    let positions = read_results(&mut review, results);
    score(&mut review, &positions, &invalid);
    Ok(review)
}

/// Never propagate a JSON decoder error or an unrecognized value into the UI
/// or process logs. A partial review can still show unaffected comparisons.
pub fn inspect(bytes: &[u8]) -> Review {
    decode(bytes)
        .and_then(|v| parse(&v))
        .unwrap_or_else(Review::rejected)
}

impl Review {
    pub fn rejected(problem: Problem) -> Self {
        Self {
            comparison: "",
            clients: 0,
            repeats: 0,
            cases: vec![],
            rows: vec![],
            issues: vec![Issue::new(problem)],
            counts: Counts::default(),
        }
    }
}
