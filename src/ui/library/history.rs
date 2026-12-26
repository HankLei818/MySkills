//! Filter individual events first. A thread may span several days, models
//! and skills, and a failed request is not evidence of a successful load.
use super::*;
use myskills::evidence::{Window, day, events, model};
use myskills::i18n::tr;
use std::{collections::BTreeSet, sync::Weak};

pub const UNKNOWN_TIME: u16 = u16::MAX;
pub const LABELS: [&str; 4] = ["明确加载", "读取入口", "推断读取", "仅有请求"];

pub fn timestamp(time: &V) -> String {
    if day(time).is_some() {
        shown(time)
    } else {
        tr("时间未知").into()
    }
}

#[derive(Default)]
pub struct Sample {
    pub index: usize,
    pub level: usize,
    pub count: usize,
    pub latest: usize,
    pub failure: Option<usize>,
    pub recovered: Option<usize>,
    best: usize,
    time: Option<u64>,
    unknown: usize,
}

impl Sample {
    pub fn collect(
        row: &V,
        index: usize,
        slug: &str,
        window: Window,
        unknown_only: bool,
        selected_model: &str,
    ) -> Option<Self> {
        let mut s = Self {
            index,
            level: 3,
            ..Self::default()
        };
        for (i, e) in events(row).enumerate() {
            if e["skill"] != slug || (!selected_model.is_empty() && model(row, e) != selected_model)
            {
                continue;
            }
            let time = &e["time"];
            if !window.contains(time) {
                continue;
            }
            let known = window.start.is_some() || day(time).is_some();
            if unknown_only && known {
                continue;
            }
            let failed = e["failed"] == true;
            let level = match (failed, text(&e["kind"])) {
                (false, "loaded") => 0,
                (false, "read") => 1,
                (false, "inferred") => 2,
                _ => 3,
            };
            if failed {
                s.failure = Some(i);
                s.recovered = None;
            } else if level <= 1 && s.failure.is_some() {
                s.recovered = Some(i);
            }
            if level <= s.level {
                s.best = i;
                s.level = level;
            }
            let instant = time.as_f64().filter(|_| known).map(f64::to_bits);
            if instant >= s.time {
                s.time = instant;
                s.latest = i;
            }
            s.unknown += usize::from(!known);
            s.count += 1;
        }
        (s.count > 0).then_some(s)
    }

    fn matches(&self, mode: usize, rating: usize) -> bool {
        match mode {
            1..=3 => self.level + 1 == mode,
            4 => self.failure.is_some(),
            5 => self.recovered.is_some(),
            6 => rating == 1,
            7 => rating == 2,
            8 => rating == 0,
            9 => self.level == 3,
            _ => true,
        }
    }

    pub fn focus(&self, mode: usize, evidence_filter: bool) -> usize {
        match mode {
            4 => self.failure.unwrap_or(self.latest),
            5 => self.recovered.unwrap_or(self.latest),
            1..=3 | 9 => self.best,
            _ if evidence_filter => self.best,
            _ => self.latest,
        }
    }
}

#[derive(Default)]
pub struct Counts {
    pub evidence: [usize; 4],
    pub fail: usize,
    pub reviewed: usize,
    pub passed: usize,
}
impl Counts {
    pub fn total(&self) -> usize {
        self.evidence.iter().sum()
    }
    fn push(&mut self, s: &Sample, rating: usize) {
        self.evidence[s.level] += 1;
        self.fail += usize::from(s.failure.is_some());
        self.reviewed += usize::from(rating != 0);
        self.passed += usize::from(rating == 1);
    }
    pub fn rate(&self) -> String {
        if self.reviewed == 0 {
            "—".into()
        } else {
            format!("{:.0}%", 100. * self.passed as f64 / self.reviewed as f64)
        }
    }
}

#[derive(Default)]
pub struct Choices {
    pub projects: BTreeSet<String>,
    pub models: BTreeSet<String>,
}
#[derive(Default)]
pub struct Report {
    pub counts: BTreeMap<String, Counts>,
    pub rows: Vec<Sample>,
    pub unknown: usize,
    pub events: usize,
    pub threads: usize,
}

#[derive(PartialEq)]
struct Filter {
    days: u16,
    end: chrono::NaiveDate,
    project: String,
    model: String,
    threshold: String,
    agent: String,
    mode: usize,
}

#[derive(Default)]
pub struct Index {
    dataset: Weak<Dataset>,
    slug: String,
    choices: Arc<Choices>,
    filter: Option<Filter>,
    report: Arc<Report>,
}

impl Index {
    pub fn choices(&mut self, ds: &Arc<Dataset>, ids: &[usize], slug: &str) -> Arc<Choices> {
        let dataset = Arc::downgrade(ds);
        if self.dataset.ptr_eq(&dataset) && self.slug == slug {
            return self.choices.clone();
        }
        let mut choices = Choices::default();
        for &i in ids {
            let row = &ds.sessions[i];
            if let Some(project) = row["project"].as_str().filter(|p| !p.is_empty()) {
                choices.projects.insert(project.to_owned());
            }
            for e in events(row).filter(|e| e["skill"] == slug) {
                choices.models.insert(model(row, e).to_owned());
            }
        }
        self.dataset = dataset;
        self.slug = slug.into();
        self.filter = None;
        self.choices = Arc::new(choices);
        self.choices.clone()
    }

    pub fn report(
        &mut self,
        ds: &Arc<Dataset>,
        ids: &[usize],
        slug: &str,
        nav: &Nav,
        days: u16,
        agents: &[String],
    ) -> Arc<Report> {
        self.choices(ds, ids, slug);
        let unknown_only = days == UNKNOWN_TIME;
        let window = Window::new(ds, if unknown_only { 0 } else { i64::from(days) });
        let key = Filter {
            days,
            end: window.end,
            project: nav.project.clone(),
            model: nav.model.clone(),
            threshold: nav.filter.clone(),
            agent: nav.agent.clone(),
            mode: nav.mode,
        };
        if self.filter.as_ref() == Some(&key) {
            return self.report.clone();
        }
        let mut report = Report::default();
        for name in agents
            .iter()
            .filter(|a| myskills::logreaders::READERS.contains(&a.as_str()))
        {
            report.counts.entry(name.clone()).or_default();
        }
        for &i in ids {
            let row = &ds.sessions[i];
            if !nav.project.is_empty() && row["project"] != nav.project {
                continue;
            }
            let Some(s) = Sample::collect(row, i, slug, window, unknown_only, &nav.model) else {
                continue;
            };
            if (nav.filter == "明确加载" && s.level != 0)
                || (nav.filter == "读取或加载" && s.level > 1)
            {
                continue;
            }
            let rating = grade(row, slug);
            let agent = text(&row["agent"]);
            report
                .counts
                .entry(agent.to_owned())
                .or_default()
                .push(&s, rating);
            report.threads += 1;
            report.unknown += s.unknown;
            report.events += s.count;
            if (nav.agent.is_empty() || agent == nav.agent) && s.matches(nav.mode, rating) {
                report.rows.push(s);
            }
        }
        report.rows.sort_by_key(|s| std::cmp::Reverse(s.time));
        self.filter = Some(key);
        self.report = Arc::new(report);
        self.report.clone()
    }
}
