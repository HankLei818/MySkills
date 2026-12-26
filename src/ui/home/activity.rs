//! Keep one set of event coordinates for every local date. The chart, its
//! detail rows and the skill ranking all read the same coordinates.
use super::*;
use myskills::evidence::{self, Window};
use myskills::i18n::tr;

pub(super) const PERIODS: [usize; 3] = [7, 14, 30];
// The final bucket follows the 30 calendar days and never contributes to a time window.
pub(super) const UNKNOWN: usize = PERIODS[2];
pub(super) type EventRef = (usize, usize);

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Metric {
    #[default]
    Events,
    Skills,
    Active,
}

impl Metric {
    pub const ALL: [Self; 3] = [Self::Events, Self::Skills, Self::Active];
    pub fn name(self) -> &'static str {
        match self {
            Self::Events => tr("技能事件"),
            Self::Skills => tr("涉及技能"),
            Self::Active => tr("活跃会话"),
        }
    }
    pub fn unit(self) -> &'static str {
        match self {
            Self::Events => tr("条"),
            Self::Skills => tr("个"),
            Self::Active => tr("场"),
        }
    }
}

#[derive(Default)]
pub(super) struct Day {
    pub active: Vec<usize>,
    pub events: Vec<EventRef>,
    names: usize,
}
impl Day {
    pub fn counts(&self) -> [usize; 3] {
        [self.events.len(), self.names, self.active.len()]
    }
}

pub(super) struct WindowData {
    pub dates: Vec<NaiveDate>,
    pub totals: [usize; 3],
    pub series: Vec<[usize; 3]>,
    pub rank: Vec<(String, usize)>,
}
impl WindowData {
    pub fn start(&self) -> usize {
        UNKNOWN - self.dates.len()
    }
}

impl Home {
    pub(super) fn activity(&mut self, ds: &Dataset) {
        self.detail = None;
        self.failed.clear();
        self.active.clear();
        self.event_count = 0;
        self.sources = ds
            .sessions
            .iter()
            .map(|r| text(&r["agent"]))
            .collect::<HashSet<_>>()
            .len();
        self.days = (0..=UNKNOWN).map(|_| Day::default()).collect();
        let window = Window::new(ds, UNKNOWN as i64);
        let start = window.start.unwrap();
        let slot = |time: &V| match evidence::day(time) {
            None => Some(UNKNOWN),
            Some(day) if (start..=window.end).contains(&day) => {
                Some((day - start).num_days() as usize)
            }
            _ => None,
        };
        for (i, row) in ds.sessions.iter().enumerate() {
            if list(&row["events"]).is_empty() {
                continue;
            }
            self.active.push(i);
            self.event_count += list(&row["events"]).len();
            if let Some(d) = slot(&row["time"]) {
                self.days[d].active.push(i);
            }
            for (j, event) in evidence::events(row).enumerate() {
                if let Some(d) = slot(&event["time"]) {
                    self.days[d].events.push((i, j));
                }
                if event["failed"] == true && grade(row, text(&event["skill"])) == 0 {
                    self.failed.push((i, j));
                }
            }
        }
        let name = |&(i, j): &EventRef| text(&ds.sessions[i]["events"][j]["skill"]);
        for day in &mut self.days {
            day.names = day.events.iter().map(name).collect::<HashSet<_>>().len();
        }
        // Fold from newest to oldest. A thread contributes at most once per
        // name per period, even if it reads that skill many times across days.
        self.windows.clear();
        let mut threads = BTreeMap::<&str, HashSet<usize>>::new();
        let mut totals = [0; 3];
        for d in (0..UNKNOWN).rev() {
            let day = &self.days[d];
            for event in &day.events {
                threads.entry(name(event)).or_default().insert(event.0);
            }
            totals[Metric::Events as usize] += day.events.len();
            totals[Metric::Active as usize] += day.active.len();
            if !PERIODS.contains(&(UNKNOWN - d)) {
                continue;
            }
            totals[Metric::Skills as usize] = threads.len();
            let mut rank = threads
                .iter()
                .map(|(slug, ids)| (slug.to_string(), ids.len()))
                .collect::<Vec<_>>();
            rank.sort_by_key(|row| std::cmp::Reverse(row.1));
            self.windows.push(WindowData {
                dates: (d..UNKNOWN)
                    .map(|i| start + chrono::Duration::days(i as i64))
                    .collect(),
                series: self.days[d..UNKNOWN].iter().map(Day::counts).collect(),
                totals,
                rank,
            });
        }
    }

    pub(super) fn skill_events(&self, ds: &Dataset, slug: &str) -> Vec<EventRef> {
        let start = self.windows[self.period.unwrap_or(1)].start();
        self.days[start..UNKNOWN]
            .iter()
            .rev()
            .flat_map(|d| d.events.iter().copied())
            .filter(|&(i, j)| ds.sessions[i]["events"][j]["skill"] == slug)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Local, TimeZone};

    #[test]
    fn resumed_threads_do_not_move_events_and_every_window_matches_export() {
        let midnight = |d| {
            Local
                .with_ymd_and_hms(2026, 5, d, 0, 0, 0)
                .earliest()
                .unwrap()
                .timestamp()
        };
        let ds = Dataset {
            status: json!({"finished":midnight(31)}),
            sessions: vec![
                json!({"id":"continued","time":midnight(31),"events":[
                    {"skill":"alpha","time":midnight(25)-1},
                    {"skill":"alpha","time":midnight(25)},
                    {"skill":"alpha","time":midnight(25)+1},
                    {"skill":"alpha","time":midnight(26)},
                    {"skill":"other","time":midnight(1)},
                    {"skill":"undated","time":null},
                    {"skill":"future","time":midnight(31)+86400}
                ]}),
                json!({"id":"b","time":midnight(24),"events":[{"skill":"b","time":midnight(24)}]}),
                json!({"id":"expected","time":midnight(31),"stats":{"manual":{"count":0,"manual":true}}}),
                json!({"id":"c","time":null,"events":[{"skill":"alpha","time":midnight(27)}]}),
            ],
            ..Default::default()
        };
        let mut home = Home::default();
        home.activity(&ds);
        assert_eq!(home.days[UNKNOWN].events, [(0, 5)]);
        assert_eq!(home.days[UNKNOWN].active, [3]);
        assert_eq!(home.windows[0].totals, [4, 1, 1]);
        assert_eq!(home.windows[0].series[0], [2, 1, 0]);
        assert_eq!(home.windows[0].series[6], [0, 0, 1]);
        assert_eq!(home.windows[0].rank, [("alpha".to_string(), 2)]);
        for (i, n) in PERIODS.iter().copied().enumerate() {
            home.period = Some(i);
            let w = &home.windows[i];
            let export = evidence::export(&ds, n as i64, None, None);
            assert_eq!(export["count"], w.totals[0]);
            assert_eq!(export["names"], w.totals[1]);
            assert_eq!(export["activeThreads"], w.totals[2]);
            for (slug, count) in &w.rank {
                let events = home.skill_events(&ds, slug);
                let export = evidence::export(&ds, n as i64, Some(slug), None);
                assert_eq!(export["eventThreads"], *count);
                assert_eq!(export["count"], events.len());
                for (i, j) in events {
                    assert!(
                        list(&export["events"])
                            .iter()
                            .any(|e| e["thread"] == ds.sessions[i]["id"] && e["event"] == j)
                    );
                }
            }
        }
    }
}
