//! Evidence is timestamped independently of the thread that carries it.
//! Never attribute the last thread model, file timestamp or installed version
//! to an older event whose own observation is missing.
use crate::{catalog::text, store::Dataset};
use chrono::{DateTime, Days, Local, NaiveDate};
use serde_json::{Value, json};

pub fn day(timestamp: &Value) -> Option<NaiveDate> {
    local_day(timestamp.as_f64()?)
}

pub fn local_day(seconds: f64) -> Option<NaiveDate> {
    if !seconds.is_finite() || seconds <= 0. {
        return None;
    }
    DateTime::from_timestamp(seconds as i64, 0).map(|dt| dt.with_timezone(&Local).date_naive())
}

#[derive(Clone, Copy, Debug)]
pub struct Window {
    pub start: Option<NaiveDate>,
    pub end: NaiveDate,
}
impl Window {
    pub fn new(ds: &Dataset, days: i64) -> Self {
        Self::ending(
            day(&ds.status["finished"]).unwrap_or_else(|| Local::now().date_naive()),
            days,
        )
    }
    pub fn ending(end: NaiveDate, days: i64) -> Self {
        let start = if days <= 0 {
            None
        } else {
            Some(
                end.checked_sub_days(Days::new((days - 1) as u64))
                    .unwrap_or(NaiveDate::MIN),
            )
        };
        Self { start, end }
    }
    pub fn contains(&self, timestamp: &Value) -> bool {
        self.start
            .is_none_or(|start| day(timestamp).is_some_and(|d| (start..=self.end).contains(&d)))
    }
}

pub fn observed(stat: &Value) -> bool {
    stat.is_object() && stat["manual"] != true && stat["count"] != 0
}

/// Readers promote a request to "read" or "loaded" only after success.
/// A confirmed receipt normally leaves the optional failure flag unset.
pub fn verified_access(event: &Value) -> bool {
    matches!(text(&event["kind"]), "loaded" | "read")
        && event["failed"] != true
        && event["manual"] != true
}

/// Match the evidence type after the caller has paired the later receipt
/// and checked its task. Reading files cannot confirm a native tool load.
pub fn confirms_recovery(failed: &Value, later: &Value) -> bool {
    failed["failed"] == true
        && failed["manual"] != true
        && !text(&failed["skill"]).is_empty()
        && failed["skill"] == later["skill"]
        && verified_access(later)
        && (later["kind"] == "loaded" || failed["source"] == "entry_read")
}

pub fn events(row: &Value) -> impl Iterator<Item = &Value> {
    row["events"].as_array().into_iter().flatten()
}
pub fn last(row: &Value, slug: &str) -> Option<f64> {
    events(row)
        .filter(|e| e["skill"] == slug)
        .filter_map(|e| e["time"].as_f64())
        .filter(|s| *s > 0.)
        .max_by(f64::total_cmp)
}
pub fn model<'a>(_row: &'a Value, event: &'a Value) -> &'a str {
    event["model"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("未知模型")
}

/// A portable, text-free audit of the chart. The thread key is local and opaque.
pub fn export(ds: &Dataset, days: i64, slug: Option<&str>, agent: Option<&str>) -> Value {
    let window = Window::new(ds, days);
    let mut rows = vec![];
    let mut unknown = vec![];
    let mut threads = std::collections::BTreeSet::new();
    let mut active = std::collections::BTreeSet::new();
    let mut names = std::collections::BTreeSet::new();
    for r in &ds.sessions {
        if agent.is_some_and(|a| r["agent"] != a) {
            continue;
        }
        for (i, e) in events(r).enumerate() {
            if slug.is_some_and(|s| e["skill"] != s) {
                continue;
            }
            let id = text(&r["id"]);
            if window.contains(&r["time"]) {
                active.insert(id);
            }
            let date = day(&e["time"]);
            if date.is_some() && !window.contains(&e["time"]) {
                continue;
            }
            let item = json!({"thread":id,"event":i,"time":e["time"],"day":date.map(|d|d.to_string()),"turn":e["turn"],"line":e["line"],"agent":r["agent"],"model":model(r,e),"skill":e["skill"],"kind":e["kind"],"failed":e["failed"]});
            if date.is_none() {
                unknown.push(item);
                continue;
            }
            rows.push(item);
            names.insert(text(&e["skill"]));
            threads.insert(id);
        }
    }
    json!({"scope":{"scanDays":ds.config["days"],"from":window.start.map(|d|d.to_string()),"through":window.end.to_string(),"zone":"local","basis":"event","skill":slug,"agent":agent},"activeThreads":active.len(),"eventThreads":threads.len(),"names":names.len(),"count":rows.len(),"events":rows,"unknownTime":unknown})
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn inclusive_local_days_and_unknown_time_are_independent_of_activity() {
        let end = NaiveDate::from_ymd_opt(2026, 5, 8).unwrap();
        let midnight = |d| {
            Local
                .with_ymd_and_hms(2026, 5, d, 0, 0, 0)
                .earliest()
                .unwrap()
                .timestamp()
        };
        let ds = Dataset {
            status: json!({"finished":midnight(8)}),
            sessions: vec![
                json!({"id":"t","time":midnight(8),"agent":"A","model":"new","events":[
                    {"skill":"a","time":midnight(2)-1,"model":"old"},
                    {"skill":"a","time":midnight(2)},
                    {"skill":"a","time":midnight(8)},
                    {"skill":"b","time":midnight(9)},
                    {"skill":"x","time":null}
                ]}),
            ],
            ..Default::default()
        };
        let w = Window::new(&ds, 7);
        assert_eq!(w.end, end);
        assert_eq!(w.start.unwrap().to_string(), "2026-05-02");
        let x = export(&ds, 7, None, None);
        assert_eq!(x["count"], 2);
        assert_eq!(x["eventThreads"], 1);
        assert_eq!(x["names"], 1);
        assert_eq!(x["unknownTime"].as_array().unwrap().len(), 1);
        assert_eq!(x["events"][0]["model"], "未知模型");
        assert_eq!(export(&ds, 0, Some("a"), None)["events"][0]["model"], "old");
        assert_eq!(export(&ds, 7, Some("b"), None)["count"], 0);
    }
}
