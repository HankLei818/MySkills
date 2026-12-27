//! Follow the original calls in one thread. A read and a native load are
//! distinct observations. Neither changes the outcome of a human review.
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct FollowUp {
    read: Option<usize>,
    loaded: Option<usize>,
}

impl FollowUp {
    pub fn targets(self) -> impl Iterator<Item = usize> {
        let mut pair = [self.read, self.loaded];
        pair.sort_unstable();
        pair.into_iter().flatten()
    }

    pub fn is_empty(self) -> bool {
        self.read.is_none() && self.loaded.is_none()
    }

    pub fn label(event: &Value) -> String {
        if event["kind"] == "loaded" {
            msg!("第 {} 轮已加载技能", turn(event))
        } else {
            msg!("第 {} 轮已读取入口", turn(event))
        }
    }
}

/// Event indices are local to a single session, including when the UI groups
/// a parent and its children in the sidebar.
pub struct FollowUps<'a> {
    logs: &'a [Value],
    by_failure: BTreeMap<usize, FollowUp>,
}

impl<'a> FollowUps<'a> {
    pub fn new(row: &'a Value) -> Self {
        let logs = entries(row);
        let mut by_failure = BTreeMap::new();
        // Calls are stored in request order, not receipt order. Search each
        // kind independently so an in-flight load cannot qualify after a read.
        let mut confirmed = HashMap::<&str, [Vec<usize>; 2]>::new();
        for (i, e) in logs.iter().enumerate() {
            if e["failed"] == true {
                by_failure.insert(i, FollowUp::default());
                confirmed.entry(s(&e["skill"])).or_default();
            } else if let Some(indices) = confirmed.get_mut(s(&e["skill"])) {
                match s(&e["kind"]) {
                    "read" => indices[0].push(i),
                    "loaded" => indices[1].push(i),
                    _ => (),
                }
            }
        }
        for (&i, outcome) in &mut by_failure {
            let e = &logs[i];
            let marker = e.get("recoveredByLine");
            if marker.is_some_and(|v| !v.is_u64()) || s(&e["skill"]).is_empty() {
                continue;
            }
            let first = |calls: &[usize]| {
                let failed_at = e["resultLine"].as_u64();
                let offset = calls.partition_point(|&j| {
                    j <= i || failed_at.is_some_and(|line| logs[j]["line"].as_u64() <= Some(line))
                });
                calls.get(offset).copied()
            };
            let [reads, loads] = &confirmed[s(&e["skill"])];
            let pair = FollowUp {
                read: first(reads),
                loaded: first(loads),
            };
            // Keep the parser's paired receipt authoritative. Older rows
            // without this key still have their original ordered events.
            if let Some(line) = marker.and_then(Value::as_u64)
                && pair.targets().next().and_then(|j| {
                    logs[j]["resultLine"]
                        .as_u64()
                        .or_else(|| logs[j]["line"].as_u64())
                }) != Some(line)
            {
                continue;
            }
            *outcome = pair;
        }
        Self { logs, by_failure }
    }

    pub(super) fn get(&self, i: usize) -> FollowUp {
        self.by_failure.get(&i).copied().unwrap_or_default()
    }

    pub(super) fn summary(&self) -> FailureSummary {
        self.by_failure.values().copied().collect()
    }

    pub fn scoped_status(&self, indices: impl Iterator<Item = usize>) -> (String, Color32) {
        indices
            .filter_map(|i| self.by_failure.get(&i).copied())
            .collect::<FailureSummary>()
            .status()
    }

    pub fn links(&self, i: usize) -> impl Iterator<Item = (usize, String)> {
        self.get(i)
            .targets()
            .map(move |j| (j, FollowUp::label(&self.logs[j])))
    }

    pub(super) fn origin(&self, target: usize, preferred: Option<usize>) -> Option<usize> {
        let points_here = |&i: &usize| self.get(i).targets().any(|j| j == target);
        preferred.filter(points_here).or_else(|| {
            self.by_failure
                .range(..target)
                .rev()
                .find_map(|(&i, result)| result.targets().any(|j| j == target).then_some(i))
        })
    }
}

#[derive(Default)]
pub(super) struct FailureSummary {
    pub total: usize,
    pub unresolved: usize,
    reads: usize,
    loads: usize,
}

impl FromIterator<FollowUp> for FailureSummary {
    fn from_iter<T: IntoIterator<Item = FollowUp>>(iter: T) -> Self {
        let mut summary = Self::default();
        for result in iter {
            summary.add(result);
        }
        summary
    }
}

impl FailureSummary {
    pub fn add(&mut self, result: FollowUp) {
        self.total += 1;
        if result.loaded.is_some() {
            self.loads += 1;
        } else if result.read.is_some() {
            self.reads += 1;
        } else {
            self.unresolved += 1;
        }
    }

    pub fn status(&self) -> (String, Color32) {
        let mut parts = vec![if self.total == 1 {
            tr("1 次请求失败").to_owned()
        } else {
            msg!("{} 次请求失败", self.total)
        }];
        if self.unresolved == self.total {
            parts.push(tr("后续未确认").into());
        } else if self.reads == self.total {
            parts.push(tr("随后仅读取入口").into());
        } else if self.loads == self.total {
            parts.push(tr("随后已加载技能").into());
        } else {
            if self.unresolved > 0 {
                parts.push(msg!("{} 次无后续确认", self.unresolved));
            }
            if self.reads > 0 {
                parts.push(msg!("{} 次仅确认读取", self.reads));
            }
            if self.loads > 0 {
                parts.push(msg!("{} 次随后已加载", self.loads));
            }
        }
        let color = if self.unresolved > 0 {
            pal().bad
        } else if self.reads > 0 {
            pal().warn
        } else {
            pal().sea
        };
        (parts.join(" · "), color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn independent_signals_require_matching_skill_and_a_new_call_after_failure() {
        let row = json!({"events":[
            {"skill":"cart","turn":2,"failed":true,"line":2,"resultLine":5,"recoveredByLine":14},
            {"skill":"cart","turn":2,"kind":"loaded","line":3,"resultLine":20},
            {"skill":"cart","turn":2,"kind":"read","line":4,"resultLine":6},
            {"skill":"cart","turn":2,"kind":"requested","line":7},
            {"skill":"cart","turn":2,"kind":"inferred","line":8},
            {"skill":"other","turn":2,"kind":"loaded","line":9,"resultLine":10},
            {"skill":"cart","turn":2,"kind":"read","line":13,"resultLine":14},
            {"skill":"cart","turn":2,"kind":"read","line":15,"resultLine":16},
            {"skill":"cart","turn":2,"kind":"loaded","line":17,"resultLine":18},
            {"skill":"cart","turn":2,"kind":"loaded","line":21,"resultLine":22}
        ]});
        let index = FollowUps::new(&row);
        let jumps = index.get(0).targets().collect::<Vec<_>>();
        assert_eq!(jumps, [6, 8]);
        assert_eq!(index.origin(1, None), None);
        assert_eq!(index.origin(6, None), Some(0));
        assert_eq!(index.origin(8, None), Some(0));
        assert_eq!(index.origin(9, None), None);
        assert_eq!(index.summary().loads, 1);
        assert_eq!(index.summary().reads, 0);
    }

    #[test]
    fn a_failure_is_counted_once_and_scope_keeps_the_paired_event_in_its_own_thread() {
        let row = json!({"id":"main","events":[
            {"skill":"cart","failed":true,"line":2,"resultLine":3,"recoveredByLine":5},
            {"skill":"cart","kind":"read","line":4,"resultLine":5},
            {"skill":"cart","failed":true,"line":6,"resultLine":7,"recoveredByLine":null},
            {"skill":"other","failed":true,"line":8,"resultLine":9,"recoveredByLine":11},
            {"skill":"other","kind":"loaded","line":10,"resultLine":11},
            {"skill":"other","kind":"loaded","line":12,"resultLine":13},
            {"skill":"cart","failed":true,"line":14,"resultLine":15,"recoveredByLine":99},
            {"skill":"cart","kind":"inferred","line":16}
        ]});
        let child = json!({"id":"child","parent":"main","events":[
            {"skill":"cart","kind":"loaded","line":98,"resultLine":99}
        ]});
        let index = FollowUps::new(&row);
        let summary = index.summary();
        assert_eq!(
            (
                summary.total,
                summary.reads,
                summary.loads,
                summary.unresolved
            ),
            (4, 1, 1, 2)
        );
        assert_eq!(index.get(3).targets().collect::<Vec<_>>(), [4]);
        assert!(index.get(6).is_empty());
        assert!(index.get(2).is_empty());
        assert_eq!(FollowUps::new(&child).origin(0, Some(6)), None);
        assert_eq!(
            index.scoped_status([0, 1].into_iter()).0,
            "1 次请求失败 · 随后仅读取入口"
        );
    }
}
