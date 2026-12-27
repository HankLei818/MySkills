//! Read-only snapshot. A path, an old runtime event and an installed CLI
//! answer different questions. None alone proves a current account can run.
use crate::{
    access,
    catalog::{ROOTS, text},
    evidence,
    store::Dataset,
};
use serde_json::{Value as V, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Default)]
struct Seen<'a> {
    locations: usize,
    entries: Vec<V>,
    loaded: usize,
    reads: usize,
    inferred: usize,
    requested: usize,
    failed: usize,
    retained: bool,
    confirmed: bool,
    evidence_time: Option<f64>,
    latest: Option<Hit<'a>>,
}

struct Hit<'a> {
    sid: &'a str,
    index: usize,
    event: &'a V,
    time: Option<f64>,
    retained: bool,
}

impl Hit<'_> {
    fn summary(&self) -> V {
        json!({"sid":self.sid,"eventIndex":self.index,"turn":self.event["turn"].as_u64(),
            "kind":label(&self.event["kind"]),"failed":self.event["failed"]==true,
            "time":self.time,"retained":self.retained})
    }
}

impl<'a> Seen<'a> {
    fn observe(&mut self, sid: &'a str, index: usize, event: &'a V, retained: bool) {
        if event["manual"] == true {
            return;
        }
        let time = event["time"].as_f64().filter(|v| *v > 0.);
        match text(&event["kind"]) {
            _ if event["failed"] == true => self.failed += 1,
            "loaded" => {
                self.loaded += 1;
                self.confirmed |= !retained;
                if let Some(t) = time {
                    self.evidence_time = Some(self.evidence_time.map_or(t, |p| p.max(t)));
                }
            }
            "read" => self.reads += 1,
            "inferred" => self.inferred += 1,
            "requested" => self.requested += 1,
            _ => return,
        }
        self.retained |= retained;
        // Never turn the file's mtime into an event timestamp. Within a
        // transcript prefer the later recorded item when the clock is absent.
        if !sid.is_empty()
            && self.latest.as_ref().is_none_or(|prev| {
                time > prev.time || (time == prev.time && sid == prev.sid && index > prev.index)
            })
        {
            self.latest = Some(Hit {
                sid,
                index,
                event,
                time,
                retained,
            });
        }
    }
}

// Older catalogs may lack scope names. Do not treat a restored path as a
// client label or include it in a portable evidence summary.
fn label(value: &V) -> Option<&str> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && !s.contains(['/', '\\']))
}

fn scope_kind(name: &str) -> &'static str {
    match name {
        "共享目录" => "shared",
        "源码库" => "project",
        "自定义" => "custom",
        _ if ROOTS.iter().any(|(a, _)| *a == name) => "client",
        _ => "unknown",
    }
}

pub(crate) fn directory_allowed(config: &V, name: &str, loc: &V) -> bool {
    if name == "草稿"
        || loc["scope"] == "草稿"
        || !access::enabled(config, &format!("skills|{name}"))
    {
        return false;
    }
    match text(&loc["scope"]) {
        "项目" | "源码" => access::enabled(config, "project"),
        "登记" => config["roots"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(V::as_str)
            .any(|root| {
                Path::new(root).is_absolute()
                    && Path::new(text(&loc["path"])).starts_with(root)
                    && access::enabled(config, &format!("folder|{root}"))
            }),
        _ => true,
    }
}

/// Protocol support depends on the discovered executable, not past log coverage.
pub fn isolation(name: &str, installed: bool) -> &'static str {
    match (name, installed) {
        ("Codex" | "Pi", true) => "可隔离",
        ("FreeHand", true) => "普通模式",
        ("Codex" | "Pi" | "FreeHand", false) => "未就绪",
        _ => "不支持",
    }
}

pub fn snapshot(ds: &Dataset, slug: &str, installed: &[&str]) -> V {
    let mut rows = ROOTS
        .iter()
        .map(|(a, _)| (*a, Seen::default()))
        .collect::<BTreeMap<_, _>>();
    for a in installed {
        rows.entry(*a).or_default();
    }
    for skill in ds
        .skills
        .iter()
        .filter(|s| slug.is_empty() || s["slug"] == slug)
    {
        for (i, loc) in skill["locations"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let name = label(&loc["agent"]).unwrap_or("未知");
            if !directory_allowed(&ds.config, name, loc) {
                continue;
            }
            let row = rows.entry(name).or_default();
            let broken = loc["broken"] == true;
            let blocked = loc["blocked"] == true;
            row.locations += usize::from(!broken && !blocked);
            if !slug.is_empty() {
                // Resolve the full path only in the local view. The CLI also
                // consumes this report; never export paths or linked targets.
                let entry = loc["entryName"]
                    .as_str()
                    .filter(|file| !broken && !blocked && file.eq_ignore_ascii_case("SKILL.md"));
                row.entries.push(json!({"skillId":label(&skill["id"]),"locationIndex":i,"entryName":entry,
                    "scope":label(&loc["scope"]),"link":loc["link"]==true,"broken":broken,"blocked":blocked}));
            }
        }
    }
    if ds.config["days"] != 0 {
        for session in &ds.sessions {
            let name = label(&session["agent"]).unwrap_or("未知");
            if !access::enabled(&ds.config, &format!("logs|{name}")) {
                continue;
            }
            let row = rows.entry(name).or_default();
            let sid = label(&session["id"]).unwrap_or_default();
            let retained = ds.retained.contains(sid);
            for (index, event) in evidence::events(session).enumerate() {
                if slug.is_empty() || event["skill"] == slug {
                    row.observe(sid, index, event, retained);
                }
            }
        }
    }
    let restricted = ds.status["restricted"]
        .as_array()
        .into_iter()
        .flatten()
        .map(text)
        .collect::<BTreeSet<_>>();
    let readable = |id: &str| {
        ds.status["readable"][id]
            .as_array()
            .is_some_and(|v| !v.is_empty())
    };
    let mut agents = vec![];
    for (name, s) in rows {
        let live = installed.contains(&name) && ds.config["assistant"] != "";
        let dirs = format!("skills|{name}");
        let logs = format!("logs|{name}");
        let enabled = access::enabled(&ds.config, &dirs);
        let history = access::enabled(&ds.config, &logs);
        let events = s.loaded + s.reads + s.inferred + s.requested + s.failed;
        let scope = scope_kind(name);
        let observed = crate::logreaders::READERS.contains(&name);
        let loc = if !enabled {
            "已停用"
        } else if restricted.contains(dirs.as_str()) {
            "受限"
        } else if s.locations > 0 {
            "已发现"
        } else if readable(&dirs) && !slug.is_empty() {
            "未见该项"
        } else if readable(&dirs) {
            "目录可读"
        } else {
            "未发现"
        };
        let runtime = if !history {
            "未授权"
        } else if s.loaded > 0 {
            "曾加载"
        } else {
            "未知"
        };
        let (log, state) = if !history {
            ("已停用", "disabled")
        } else if !observed {
            ("未确认", "unsupported")
        } else if restricted.contains(logs.as_str())
            || !ds.status["readable"]["_restricted"][&logs].is_null()
        {
            ("受限", "restricted")
        } else if s.retained || ds.status["failures"][name].as_u64().unwrap_or(0) > 0 {
            ("有异常", "partial")
        } else if readable(&logs) {
            ("可读取", "available")
        } else {
            ("未确认", "unconfirmed")
        };
        let client = matches!(name, "Codex" | "FreeHand" | "Pi");
        let analysis = if !client {
            "无适配"
        } else if ds.config["assistant"] == "" {
            "已停用"
        } else if live {
            "已安装"
        } else {
            "未检测"
        };
        let isolation = isolation(name, live);
        let known = live
            || events > 0
            || !s.entries.is_empty()
            || s.locations > 0
            || (enabled && readable(&dirs))
            || (history && readable(&logs))
            || client;
        let last = s
            .latest
            .as_ref()
            .filter(|_| !slug.is_empty())
            .map(Hit::summary);
        let visibility = if observed && s.confirmed {
            "seen"
        } else {
            "unknown"
        };
        agents.push(json!({"agent":name,"directory":loc,"runtime":runtime,"logs":log,"analysis":analysis,
            "scopeKind":scope,"entryLocations":s.entries,"visibility":visibility,
            "history":{"state":state,"loaded":s.loaded,"reads":s.reads,"inferred":s.inferred,
                "requested":s.requested,"failed":s.failed,"retained":s.retained,"last":last},
            "isolation":isolation,"package":"需外部验证","locations":s.locations,"loadEvents":s.loaded,
            "lastLoad":s.evidence_time,"events":events,"active":known}));
    }
    agents.sort_by_key(|v| {
        (
            v["analysis"] == "无适配",
            v["analysis"] != "已安装",
            v["active"] != true,
        )
    });
    json!({"skill":slug,"scanned":ds.status["finished"],"agents":agents})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn binary_is_not_runtime_or_authorization() {
        let mut ds = Dataset {
            config: json!({}),
            status: json!({"readable":{"skills|Codex":["r"],"logs|Codex":["l"]}}),
            ..Default::default()
        };
        ds.skills
            .push(json!({"slug":"alpha","locations":[{"agent":"Codex"}]}));
        ds.sessions.push(json!({"agent":"Codex","events":[{"skill":"alpha","kind":"read"},{"skill":"beta","kind":"loaded","time":555}]}));
        let pick = |slug: &str, ds: &Dataset, a: &str| {
            snapshot(ds, slug, &["Codex", "FreeHand"])["agents"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["agent"] == a)
                .unwrap()
                .clone()
        };
        let r = pick("alpha", &ds, "Codex");
        assert_eq!(r["directory"], "已发现");
        assert_eq!(r["runtime"], "未知");
        assert_eq!(r["analysis"], "已安装");
        assert_eq!(r["logs"], "可读取");
        assert_eq!(pick("beta", &ds, "Codex")["runtime"], "曾加载");
        assert_eq!(pick("beta", &ds, "FreeHand")["isolation"], "普通模式");
        ds.config = json!({"assistant":"","days":0,"skills":false});
        let r = pick("beta", &ds, "Codex");
        assert_eq!(r["runtime"], "未授权");
        assert_eq!(r["analysis"], "已停用");
        assert_eq!(r["directory"], "已停用");
        assert_eq!(r["logs"], "已停用");
        assert_eq!(r["events"], 0);
        assert_eq!(r["loadEvents"], 0);
        assert!(r["lastLoad"].is_null());
    }
}
