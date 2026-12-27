//! All entry points resolve to one source turn. A filtered list is a view,
//! never another numbering scheme for the conversation.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const PAGE: usize = 12;
#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub(super) enum View {
    #[default]
    Dialogue,
    Overview,
    Graph,
}

#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub(super) enum Range {
    #[default]
    All,
    Skills,
    Failures,
    Conversation,
}

#[derive(Clone, Default)]
pub(super) struct Browse {
    pub view: View,
    pub range: Range,
    pub detail: bool,
    pub expanded: BTreeSet<usize>,
    pub long: BTreeSet<(usize, bool)>,
    pub reveal: bool,
    pub single: bool,
    pub manual_turn: Option<usize>,
    pub offset: usize,
    pub scroll_offset: f32,
    pub restore_scroll: Option<f32>,
    pub back_to: Option<Selection>,
}

#[derive(Clone)]
pub(super) struct Selection {
    pub range: Range,
    lane: String,
    turn: usize,
    pub event: Option<usize>,
    offset: usize,
    scroll_offset: f32,
    expanded: BTreeSet<usize>,
    detail: bool,
}

pub(super) struct TurnMap<'a> {
    pub logs: &'a [Value],
    pub turns: BTreeMap<usize, Vec<usize>>,
    pub skills: BTreeMap<&'a str, usize>,
    pub total: usize,
    pub failures: FailureSummary,
    pub follow_ups: FollowUps<'a>,
}
impl<'a> TurnMap<'a> {
    pub fn new(row: &'a Value) -> Self {
        let logs = entries(row);
        let mut turns = BTreeMap::<usize, Vec<usize>>::new();
        let mut skills = BTreeMap::new();
        let follow_ups = FollowUps::new(row);
        for (i, e) in logs.iter().enumerate() {
            turns.entry(turn(e).max(1) as usize).or_default().push(i);
            *skills.entry(s(&e["skill"])).or_default() += 1;
        }
        let total = (row["turns"].as_u64().unwrap_or(1) as usize)
            .max(turns.last_key_value().map_or(1, |(&n, _)| n));
        Self {
            logs,
            turns,
            skills,
            total,
            failures: follow_ups.summary(),
            follow_ups,
        }
    }
    pub fn at(&self, n: usize) -> &[usize] {
        self.turns.get(&n).map_or(&[], |v| v.as_slice())
    }
    pub fn initial(&self) -> Range {
        if self.total > PAGE && !self.turns.is_empty() {
            Range::Skills
        } else {
            Range::All
        }
    }
    pub fn allowed(&self, i: usize, range: Range, lane: &str) -> bool {
        let e = &self.logs[i];
        (lane.is_empty() || e["skill"] == lane) && (range != Range::Failures || e["failed"] == true)
    }
    pub fn choose(&self, n: usize, range: Range, lane: &str, prefer: &str) -> Option<usize> {
        self.at(n)
            .iter()
            .copied()
            .filter(|&i| self.allowed(i, range, lane))
            .min_by_key(|&i| {
                (
                    self.logs[i]["skill"] != prefer,
                    self.logs[i]["failed"] != true,
                )
            })
    }
    pub fn list(&self, range: Range, lane: &str, hidden: Option<&BTreeSet<usize>>) -> Sequence {
        if !lane.is_empty() || matches!(range, Range::Skills | Range::Failures) {
            Sequence::Only(
                self.turns
                    .iter()
                    .filter_map(|(&n, indexes)| {
                        indexes
                            .iter()
                            .any(|&i| self.allowed(i, range, lane))
                            .then_some(n)
                    })
                    .collect(),
            )
        } else {
            let skip = if range == Range::Conversation {
                hidden
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|n| *n > 0 && *n <= self.total && !self.turns.contains_key(n))
                    .collect()
            } else {
                Vec::new()
            };
            Sequence::Except(self.total, skip)
        }
    }
}

/// Sparse by construction, including in imported threads with huge counters.
pub(super) enum Sequence {
    Only(Vec<usize>),
    Except(usize, Vec<usize>),
}
impl Sequence {
    pub fn len(&self) -> usize {
        match self {
            Self::Only(xs) => xs.len(),
            Self::Except(count, skip) => count - skip.len(),
        }
    }
    pub fn index(&self, n: usize) -> Option<usize> {
        match self {
            Self::Only(xs) => xs.binary_search(&n).ok(),
            Self::Except(count, skip) if (1..=*count).contains(&n) => {
                skip.binary_search(&n).err().map(|i| n - 1 - i)
            }
            _ => None,
        }
    }
    pub fn get(&self, index: usize) -> Option<usize> {
        if index >= self.len() {
            return None;
        }
        match self {
            Self::Only(xs) => xs.get(index).copied(),
            Self::Except(_, skip) => {
                // Count how many hidden positions occur before this visible index.
                let (mut left, mut right) = (0, skip.len());
                while left < right {
                    let middle = left + (right - left) / 2;
                    if skip[middle] - middle <= index + 1 {
                        left = middle + 1;
                    } else {
                        right = middle;
                    }
                }
                Some(index + 1 + left)
            }
        }
    }
    /// A direct jump leaves room for context on both sides. Keep this
    /// alignment while paging, including a possibly shorter first page.
    pub fn window(&self, index: usize, offset: usize) -> std::ops::Range<usize> {
        let offset = if self.len() <= PAGE { 0 } else { offset % PAGE };
        if index < offset {
            return 0..offset;
        }
        let first = index - (index - offset) % PAGE;
        first..first.saturating_add(PAGE).min(self.len())
    }
    pub fn page(&self, index: usize, offset: usize) -> Vec<usize> {
        self.window(index, offset)
            .filter_map(|i| self.get(i))
            .collect()
    }
}

/// One visit to a thread. Navigation never owns a dialogue excerpt, a title or
/// a reader. On return the current source must still allow a fresh page read.
#[derive(Clone)]
pub struct ReplayBookmark {
    sid: String,
    focus: String,
    lane: String,
    manual: String,
    cursor: usize,
    browse: Browse,
    open: bool,
}

impl ReplayUi {
    pub fn bookmark(&self, sid: &str) -> Option<ReplayBookmark> {
        (!sid.is_empty() && sid == self.sid).then(|| ReplayBookmark {
            sid: sid.into(),
            focus: self.focus.clone(),
            lane: self.lane.clone(),
            manual: self.manual.clone(),
            cursor: self.cursor,
            browse: self.browse.clone(),
            open: self.answers.open,
        })
    }

    pub fn restore(&mut self, place: ReplayBookmark) {
        self.close_answers();
        self.pending = None;
        self.next_at = None;
        self.evidence = false;
        self.scroll_up = false;
        self.sid = place.sid;
        self.focus = place.focus;
        self.lane = place.lane;
        self.manual = place.manual;
        self.cursor = place.cursor;
        self.browse = place.browse;
        self.browse.reveal = false;
        self.browse.restore_scroll = Some(self.browse.scroll_offset);
        if place.open && !self.concealed {
            self.answers.open = true;
        } else {
            self.close_answers();
        }
    }

    pub(super) fn current(&self, logs: &[Value]) -> usize {
        self.browse
            .manual_turn
            .unwrap_or_else(|| logs.get(self.cursor).map_or(1, |e| turn(e).max(1) as usize))
    }
    pub(super) fn reveal_turn(&mut self) {
        self.browse.restore_scroll = None;
        self.browse.reveal = true;
        self.browse.single = false;
        self.next_at = None;
        self.answers.cancel_link();
        self.evidence = false;
    }
    pub(super) fn remember_filter(&mut self, map: &TurnMap<'_>, n: usize) {
        if self.browse.range == Range::All && self.lane.is_empty() {
            return;
        }
        let event = if self.current(map.logs) == n && self.browse.manual_turn.is_none() {
            map.logs.get(self.cursor).map(|_| self.cursor)
        } else {
            map.choose(n, self.browse.range, &self.lane, "")
        };
        self.browse.back_to = Some(Selection {
            range: self.browse.range,
            lane: self.lane.clone(),
            turn: n,
            event,
            offset: self.browse.offset,
            scroll_offset: self.browse.scroll_offset,
            expanded: self.browse.expanded.clone(),
            detail: self.browse.detail && self.current(map.logs) == n,
        });
    }
    pub(super) fn show_context(&mut self, map: &TurnMap<'_>, n: usize) {
        self.remember_filter(map, n);
        self.browse.range = Range::All;
        self.lane.clear();
        self.browse.detail = false;
        self.move_to(map, n);
        self.align_page(map);
    }
    pub(super) fn align_page(&mut self, map: &TurnMap<'_>) {
        let index = map
            .list(self.browse.range, &self.lane, self.answers.hidden_turns())
            .index(self.current(map.logs))
            .unwrap_or(0);
        self.browse.offset = index.saturating_sub(2) % PAGE;
    }
    pub(super) fn return_to_filter(&mut self, map: &TurnMap<'_>) {
        let Some(back) = self.browse.back_to.take() else {
            return;
        };
        self.apply_filter(map, back.range, back.lane);
        self.browse.offset = back.offset;
        self.move_to(map, back.turn);
        if let Some(i) = back.event.filter(|i| {
            map.at(back.turn).contains(i) && map.allowed(*i, self.browse.range, &self.lane)
        }) {
            self.go_event(map, i, back.detail);
        }
        self.browse.expanded = back.expanded;
        self.browse.restore_scroll = Some(back.scroll_offset);
        self.scroll_up = false;
    }
    pub(super) fn follow(&mut self, map: &TurnMap<'_>, origin: usize, target: usize) {
        if self.browse.range == Range::Failures {
            self.remember_filter(map, turn(&map.logs[origin]).max(1) as usize);
            if let Some(back) = &mut self.browse.back_to {
                back.event = Some(origin);
            }
            self.browse.range = Range::Skills;
        }
        self.go_event(map, target, true);
    }
    pub(super) fn move_to(&mut self, map: &TurnMap<'_>, n: usize) {
        let n = n.clamp(1, map.total);
        let current = map.logs.get(self.cursor).map_or("", |e| s(&e["skill"]));
        let previous = self.current(map.logs);
        if map
            .list(self.browse.range, &self.lane, self.answers.hidden_turns())
            .index(n)
            .is_none()
        {
            self.lane.clear();
            self.browse.range = Range::All;
        }
        self.reveal_turn();
        if let Some(i) = map.choose(n, self.browse.range, &self.lane, current) {
            self.jump(i);
        } else {
            self.manual.clear();
            self.browse.manual_turn = Some(n);
            self.browse.detail = false;
        }
        if previous != n {
            self.browse.expanded.clear();
        }
    }
    pub(super) fn go_event(&mut self, map: &TurnMap<'_>, i: usize, detail: bool) {
        if i >= map.logs.len() {
            return;
        }
        if self.browse.range == Range::Failures && map.logs[i]["failed"] != true {
            self.remember_filter(map, self.current(map.logs));
        }
        if !self.lane.is_empty() && map.logs[i]["skill"] != self.lane {
            self.lane.clear();
        }
        if self.browse.range == Range::Failures && map.logs[i]["failed"] != true {
            self.browse.range = Range::Skills;
        }
        self.browse.view = View::Dialogue;
        self.browse.detail = detail;
        self.reveal_turn();
        self.jump(i);
    }
    pub(super) fn apply_filter(&mut self, map: &TurnMap<'_>, range: Range, lane: String) {
        let current = self.current(map.logs);
        self.browse.range = range;
        self.browse.back_to = None;
        self.browse.offset = 0;
        self.lane = lane;
        self.browse.detail = false;
        self.browse.expanded.clear();
        if range != Range::Conversation {
            self.answers.stop_filter();
        }
        let list = map.list(range, &self.lane, self.answers.hidden_turns());
        if let Some(n) = list.index(current).map(|_| current).or_else(|| list.get(0)) {
            self.move_to(map, n);
            self.scroll_up = true;
        } else {
            self.reveal_turn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn suppress_only_scheduled_checks_without_skills_and_preserve_original_numbers() {
        let row = json!({"turns":12,"events":[{"turn":4,"skill":"check"},{"turn":4,"skill":"check"},{"turn":7,"skill":"other","failed":true}]});
        let map = TurnMap::new(&row);
        let skip = BTreeSet::from([1, 2, 4, 7, 8, 9, 12]);
        let list = map.list(Range::Conversation, "", Some(&skip));
        assert_eq!(list.len(), 7);
        assert_eq!(list.page(0, 0), [3, 4, 5, 6, 7, 10, 11]);
        assert_eq!(list.get(6), Some(11));
        for i in 0..list.len() {
            assert_eq!(list.index(list.get(i).unwrap()), Some(i));
        }
        assert_eq!(list.index(12), None);
        assert_eq!(map.list(Range::Skills, "", None).page(0, 0), [4, 7]);
        assert_eq!(map.list(Range::Failures, "", None).page(0, 0), [7]);
        assert_eq!(map.list(Range::Skills, "check", None).page(0, 0), [4]);
    }
    #[test]
    fn following_a_visible_failure_returns_to_that_exact_call_and_scroll_position() {
        let row = json!({"turns":48,"events":[
            {"turn":1,"skill":"one","failed":true},
            {"turn":3,"skill":"one","failed":true},
            {"turn":3,"skill":"one","failed":true},
            {"turn":3,"skill":"one","kind":"read"},
            {"turn":48,"skill":"one","kind":"loaded"}
        ]});
        let map = TurnMap::new(&row);
        let mut view = ReplayUi::default();
        view.apply_filter(&map, Range::Failures, "one".to_owned());
        view.browse.offset = 2;
        view.browse.scroll_offset = 358.5;
        view.browse.expanded.insert(3);
        for target in [3, 4] {
            view.follow(&map, 2, target);
            assert_eq!(view.cursor, target);
            assert_eq!(view.browse.range, Range::Skills);
            assert!(view.browse.detail);
            assert_eq!(
                map.follow_ups
                    .origin(target, view.browse.back_to.as_ref().unwrap().event),
                Some(2)
            );
            view.browse.scroll_offset = 0.;
            view.return_to_filter(&map);
            assert_eq!(view.browse.range, Range::Failures);
            assert_eq!(view.cursor, 2);
            assert_eq!(view.lane, "one");
            assert_eq!(view.browse.offset, 2);
            assert!(view.browse.expanded.contains(&3));
            assert_eq!(view.browse.restore_scroll, Some(358.5));
            view.browse.scroll_offset = view.browse.restore_scroll.take().unwrap();
        }
    }
    #[test]
    fn a_direct_jump_to_an_untracked_turn_invalidates_every_event_action() {
        let row = json!({"turns":1208,"events":[{"turn":136,"skill":"one","failed":true},{"turn":137,"skill":"one","kind":"read"}]});
        let map = TurnMap::new(&row);
        let mut view = ReplayUi::default();
        view.apply_filter(&map, Range::Failures, "one".into());
        view.go_event(&map, 0, true);
        assert_eq!(view.current(map.logs), 136);
        view.move_to(&map, 131);
        assert_eq!(view.current(map.logs), 131);
        assert_eq!(view.browse.range, Range::All);
        assert!(view.lane.is_empty() && !view.browse.detail && !view.evidence);
        view.move_to(&map, 132);
        assert_eq!(view.current(map.logs), 132);
        view.apply_filter(&map, Range::Skills, String::new());
        assert_eq!(view.current(map.logs), 136);
    }
}
