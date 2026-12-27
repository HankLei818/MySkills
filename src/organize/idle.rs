//! Absence is a scoped observation, never permission to remove an installation.
//! Compute per-client bounds once, then combine them with each package's history.
use super::*;
use crate::{
    access,
    evidence::{self, Window},
    logreaders,
    store::now,
};
use chrono::{Days, Local, NaiveDate, TimeZone};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Idle,
    Used,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    LogsOff,
    Unavailable,
    Paused,
    Stale,
    ShortWindow,
    NoDates,
    Gap,
    WasDisabled,
    WasUnreadable,
    Damaged,
    Ambiguous,
    Unconfirmed,
    Recent,
    Undated,
    LateStart,
    Unsupported,
}

impl Reason {
    pub fn label(self) -> &'static str {
        match self {
            Self::LogsOff => "日志已关闭",
            Self::Unavailable => "来源未授权或不可读",
            Self::Paused => "扫描已暂停",
            Self::Stale => "缺少最近一天内完成的扫描",
            Self::ShortWindow => "扫描范围短于核对时段",
            Self::NoDates => "没有带日期的有效记录",
            Self::Gap => "此前扫描中断过",
            Self::WasDisabled => "这段时间内曾停用来源",
            Self::WasUnreadable => "这段时间内曾有日志无法核对",
            Self::Damaged => "日志损坏、读取失败或沿用旧记录",
            Self::Ambiguous => "有同名包、链接或无法确认的版本",
            Self::Unconfirmed => "当前安装的首次记录未知",
            Self::Recent => "当前安装的记录晚于核对起点",
            Self::Undated => "存在日期不明的技能事件",
            Self::LateStart => "最早记录晚于核对起点",
            Self::Unsupported => "此来源不提供客户端日志。",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Client {
    pub agent: String,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub missing: Option<(NaiveDate, NaiveDate)>,
    pub reasons: Vec<Reason>,
}
#[derive(Clone, Debug)]
pub struct Assessment {
    pub index: usize,
    pub last: Option<i64>,
    /// First observation of this installation, not its creation time.
    pub installed: Option<i64>,
    pub decision: Decision,
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub clients: Vec<Client>,
    pub reasons: Vec<Reason>,
}

#[derive(Default)]
struct Usage<'a> {
    agents: BTreeSet<&'a str>,
    last: Option<i64>,
    undated: bool,
}

#[derive(Default)]
struct Earliest {
    at: Option<i64>,
    retained: bool,
}
impl Earliest {
    fn observe(&mut self, t: Option<i64>) {
        if let Some(t) = t {
            self.at = Some(self.at.map_or(t, |old| old.min(t)));
        }
    }
}
fn timestamp(value: &V, now: i64) -> Option<i64> {
    value
        .as_f64()
        .filter(|&t| t >= 1. && t <= now as f64 + 1.)
        .map(|t| t as i64)
}

struct Period<'a> {
    ds: &'a Dataset,
    start: NaiveDate,
    end: NaiveDate,
    days: i64,
    now: i64,
    cutoff: i64,
    earliest: BTreeMap<&'a str, Earliest>,
    usage: BTreeMap<&'a str, Usage<'a>>,
    copies: BTreeMap<&'a str, usize>,
}
impl<'a> Period<'a> {
    fn new(ds: &'a Dataset, days: i64) -> Option<Self> {
        let Window { start, end } = Window::new(ds, days);
        let start = start?;
        let cutoff = Local
            .from_local_datetime(&start.and_hms_opt(0, 0, 0)?)
            .earliest()?
            .timestamp();
        let now = now();
        let mut this = Self {
            ds,
            start,
            end,
            days,
            now,
            cutoff,
            earliest: BTreeMap::new(),
            usage: BTreeMap::new(),
            copies: BTreeMap::new(),
        };
        for s in &ds.skills {
            if s["locations"][0]["scope"] != "草稿" {
                *this.copies.entry(text(&s["slug"])).or_default() += 1;
            }
        }
        for row in &ds.sessions {
            let agent = text(&row["agent"]);
            if !access::enabled(&ds.config, &format!("logs|{agent}")) {
                continue;
            }
            let first = this.earliest.entry(agent).or_default();
            let retained = ds.retained.contains(text(&row["id"]));
            first.retained |= retained;
            if !retained {
                first.observe(timestamp(&row["created"], now));
                if matches!(text(&row["activitySource"]), "created" | "event") {
                    first.observe(timestamp(&row["time"], now));
                }
            }
            for event in evidence::events(row).filter(|e| e["manual"] != true) {
                let usage = this.usage.entry(text(&event["skill"])).or_default();
                usage.agents.insert(agent);
                if retained {
                    continue;
                }
                let t = timestamp(&event["time"], now);
                first.observe(t);
                usage.last = usage.last.max(t);
                usage.undated |= t.is_none();
            }
        }
        Some(this)
    }

    fn client(&self, agent: &str, installed_here: bool) -> Client {
        let ds = self.ds;
        let status = &ds.status;
        let mut reasons = vec![];
        let mut c = Client {
            agent: agent.into(),
            from: None,
            to: None,
            missing: None,
            reasons: vec![],
        };
        let logs = format!("logs|{agent}");
        let dirs = format!("skills|{agent}");
        let unreadable = |id: &str| {
            !access::enabled(&ds.config, id)
                || status["restricted"]
                    .as_array()
                    .is_some_and(|r| r.iter().any(|x| x == id))
                || status["readable"][id].as_array().is_none_or(Vec::is_empty)
                || !status["readable"]["_restricted"][id].is_null()
        };
        let coverage = &status["coverage"][agent];
        if !logreaders::READERS.contains(&agent) {
            c.reasons.push(Reason::Unsupported);
        } else if !access::enabled(&ds.config, &logs) {
            c.reasons.push(Reason::LogsOff);
        } else if unreadable(&logs) || installed_here && unreadable(&dirs) {
            c.reasons.push(Reason::Unavailable);
        }
        if !c.reasons.is_empty() {
            return c;
        }
        let observed = self.earliest.get(agent);
        if ["unknown", "retained", "damaged", "unreadable"]
            .iter()
            .any(|k| coverage[*k].as_u64().unwrap_or(0) > 0)
            || status["failures"][agent].as_u64().unwrap_or(0) > 0
            || observed.is_some_and(|r| r.retained)
        {
            reasons.push(Reason::Damaged);
        }
        let first = observed
            .and_then(|r| r.at)
            .and_then(|t| evidence::local_day(t as f64));
        let window = |n: i64| {
            if n == -1 {
                self.days
            } else {
                n.clamp(0, self.days)
            }
        };
        let configured = ds.config["days"].as_i64().map(window).unwrap_or_default();
        let applied = status["scanDays"].as_i64().map(window).unwrap_or_default();
        let usable = configured.min(applied);
        let mut from = self.start;
        if usable < self.days {
            reasons.push(Reason::ShortWindow);
            if let Some(d) = Window::ending(self.end, usable).start {
                from = d.max(from)
            }
        }
        if let Some(day) = first {
            if day > from {
                reasons.push(Reason::LateStart);
            }
            from = day.max(from);
        } else {
            reasons.push(Reason::NoDates);
        }
        if coverage["indexed"].as_u64().unwrap_or(0) == 0 && !reasons.contains(&Reason::NoDates) {
            reasons.push(Reason::NoDates);
        }
        if let Some(t) = status["gaps"][agent].as_i64().filter(|&t| t > self.cutoff) {
            reasons.push(match text(&status["gapReason"][agent]) {
                "off" => Reason::WasDisabled,
                "damaged" | "unknown" | "empty" | "unreadable" | "restricted" | "missing" => {
                    Reason::WasUnreadable
                }
                _ => Reason::Gap,
            });
            // We know a failed observation date, not when it started.
            if let Some(day) =
                evidence::local_day(t as f64).and_then(|d| d.checked_add_days(Days::new(1)))
            {
                c.missing = day.pred_opt().map(|g| (g, g));
                from = from.max(day);
            }
        }
        if applied > 0
            && first.is_some()
            && from <= self.end
            && status["finished"].as_i64().is_some()
            && !reasons.contains(&Reason::NoDates)
        {
            c.from = Some(from);
            c.to = Some(self.end);
            if from > self.start && c.missing.is_none() {
                c.missing = from.pred_opt().map(|to| (self.start, to));
            }
        }
        if installed_here && !access::covered(ds, agent, self.cutoff) && reasons.is_empty() {
            reasons.push(Reason::Unavailable);
        }
        c.reasons = reasons;
        c
    }
    fn assess(
        &self,
        index: usize,
        s: &V,
        cache: &mut BTreeMap<(String, bool), Client>,
    ) -> Option<Assessment> {
        if s["archived"] == true {
            return None;
        }
        let locations = s["locations"].as_array()?;
        let personal = locations
            .iter()
            .filter(|l| l["scope"] == "个人" && l["broken"] != true)
            .collect::<Vec<_>>();
        if personal.is_empty() {
            return None;
        }
        let slug = text(&s["slug"]);
        let usage = self.usage.get(slug);
        let mut agents: BTreeSet<_> = personal.iter().map(|loc| text(&loc["agent"])).collect();
        let mut reasons = vec![];
        let installed = timestamp(&s["observedSince"], self.now);
        let last = usage.and_then(|u| u.last);
        if let Some(u) = usage {
            agents.extend(&u.agents);
            if u.undated {
                reasons.push(Reason::Undated);
            }
        }
        if self.ds.status["paused"] != false {
            reasons.push(Reason::Paused);
        }
        if timestamp(&self.ds.status["finished"], self.now).is_none_or(|t| t <= self.now - 86400) {
            reasons.push(Reason::Stale);
        }
        if slug.is_empty()
            || text(&s["version"]).is_empty()
            || locations.len() != 1
            || personal
                .iter()
                .any(|l| l["link"] == true || l["blocked"] == true)
            || self.copies.get(slug) != Some(&1)
        {
            reasons.push(Reason::Ambiguous);
        }
        match installed {
            None => reasons.push(Reason::Unconfirmed),
            Some(n) if n > self.cutoff => reasons.push(Reason::Recent),
            _ => {}
        }
        let clients: Vec<_> = agents
            .into_iter()
            .map(|agent| {
                let here = personal.iter().any(|l| l["agent"] == agent);
                cache
                    .entry((agent.into(), here))
                    .or_insert_with(|| self.client(agent, here))
                    .clone()
            })
            .collect();
        let decision = if last.is_some_and(|t| t >= self.cutoff) {
            Decision::Used
        } else if reasons.is_empty() && clients.iter().all(|c| c.reasons.is_empty()) {
            Decision::Idle
        } else {
            Decision::Unknown
        };
        Some(Assessment {
            index,
            installed,
            last,
            clients,
            reasons,
            decision,
            start: self.start,
            end: self.end,
        })
    }
}

/// Ineligible rows remain explainable and never enter the cleanup queue.
pub fn inspect(ds: &Dataset, days: i64) -> Vec<Assessment> {
    let Some(period) = Period::new(ds, days) else {
        return Vec::new();
    };
    let mut cache = BTreeMap::new();
    ds.skills
        .iter()
        .enumerate()
        .filter_map(|(i, s)| period.assess(i, s, &mut cache))
        .collect()
}
