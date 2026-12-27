//! Roles describe a plan, not the reusable frozen question or its outcome.
use super::*;
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    pub fixes: usize,
    pub guards: usize,
    pub unassigned: usize,
    pub missing: usize,
    /// (first, duplicate) offsets in the selection, not in the full library.
    pub duplicates: Vec<(usize, usize)>,
}

impl Coverage {
    pub fn ready(&self) -> bool {
        self.fixes > 0
            && self.guards > 0
            && self.missing == 0
            && self.unassigned == 0
            && self.duplicates.is_empty()
    }
}

// Preserve internal spacing: indentation and case can be part of the task.
fn canonical(value: &str) -> Cow<'_, str> {
    let trimmed = value.trim();
    if trimmed.contains('\r') {
        Cow::Owned(trimmed.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(trimmed)
    }
}

type Key<'a> = (Cow<'a, str>, Cow<'a, str>);

pub(crate) fn key(case: &V) -> Option<Key<'_>> {
    let task = canonical(case["task"].as_str()?);
    let rule = canonical(case["rule"].as_str()?);
    (!task.is_empty() && !rule.is_empty()).then_some((task, rule))
}

/// Editor hint. An unfinished field or the case being edited is not a match.
pub fn duplicate(pool: &[V], skip_uid: &str, task: &str, rule: &str) -> Option<usize> {
    let target = (canonical(task), canonical(rule));
    if target.0.is_empty() || target.1.is_empty() {
        return None;
    }
    pool.iter().position(|c| {
        (skip_uid.is_empty() || c["uid"] != skip_uid) && key(c).is_some_and(|k| k == target)
    })
}

fn count<'a>(cases: impl Iterator<Item = (Option<&'a V>, &'a str)>) -> Coverage {
    let mut result = Coverage::default();
    let mut seen = HashMap::new();
    for (index, (case, role)) in cases.enumerate() {
        let Some(pair) = case.filter(|c| c["frozen"] != false).and_then(key) else {
            result.missing += 1;
            continue;
        };
        let first = *seen.entry(pair).or_insert(index);
        if index != first {
            result.duplicates.push((first, index));
            continue;
        }
        match role {
            "fix" => result.fixes += 1,
            "guard" => result.guards += 1,
            _ => result.unassigned += 1,
        }
    }
    result
}

pub fn coverage(pool: &[V], selected: &[String], roles: &BTreeMap<String, String>) -> Coverage {
    if selected.is_empty() {
        return Coverage::default();
    }
    let pool = pool
        .iter()
        .filter_map(|c| Some((c["uid"].as_str()?, c)))
        .collect::<HashMap<_, _>>();
    count(selected.iter().map(|id| {
        (
            pool.get(id.as_str()).copied(),
            roles.get(id).map_or("", String::as_str),
        )
    }))
}

const INVALID: &str = "用例分组与所选题目不一致，请重新核对";

/// Unclassified one-case and legacy experiments remain readable. Explicit
/// roles always refer to the frozen task and rule reloaded by the backend.
pub(super) fn assign(cases: &mut [V], kind: &str, roles: Option<&V>) -> Result<()> {
    let Some(roles) = roles else { return Ok(()) };
    ensure!(kind == VERSION, "仅版本对照可以指定修复题和保护题");
    let roles = roles.as_object().context(INVALID)?;
    ensure!(roles.len() == cases.len(), INVALID);
    for case in &mut *cases {
        let id = case["uid"].as_str().context(INVALID)?;
        case["role"] = roles.get(id).context(INVALID)?.clone();
    }
    validate(cases)
}

pub(crate) fn validate(cases: &[V]) -> Result<()> {
    if cases.iter().any(|c| c.get("role").is_some()) {
        let coverage = count(
            cases
                .iter()
                .map(|c| (Some(c), c["role"].as_str().unwrap_or_default())),
        );
        ensure!(
            coverage.duplicates.is_empty(),
            "题面和验收规则相同，请换一道独立的题"
        );
        ensure!(coverage.unassigned == 0 && coverage.missing == 0, INVALID);
        ensure!(coverage.ready(), "请分别指定至少一道修复题和保护题");
    }
    Ok(())
}
