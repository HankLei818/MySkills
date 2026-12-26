//! Read-only snapshot. A path, an old runtime event and an installed CLI
//! answer different questions. None alone proves a current account can run.
use crate::{
    access,
    catalog::{ROOTS, text},
    evidence,
    store::Dataset,
};
use serde_json::{Value as V, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Seen {
    locations: usize,
    loaded: usize,
    requests: usize,
    evidence_time: Option<f64>,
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
        for loc in skill["locations"].as_array().into_iter().flatten() {
            let name = text(&loc["agent"]);
            if loc["broken"] != true
                && loc["blocked"] != true
                && let Some(row) = rows.get_mut(name)
            {
                row.locations += 1;
            }
        }
    }
    for r in &ds.sessions {
        let row = rows.entry(text(&r["agent"])).or_default();
        for e in evidence::events(r).filter(|e| slug.is_empty() || e["skill"] == slug) {
            row.requests += 1;
            if e["kind"] == "loaded" && e["failed"] != true {
                row.loaded += 1;
                if let Some(t) = e["time"].as_f64() {
                    row.evidence_time = Some(row.evidence_time.map_or(t, |p| p.max(t)));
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
        let s = Seen {
            locations: if enabled { s.locations } else { 0 },
            ..if history { s } else { Seen::default() }
        };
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
        let log = if !history {
            "已停用"
        } else if restricted.contains(logs.as_str()) {
            "受限"
        } else if ds.status["failures"][name].as_u64().unwrap_or(0) > 0 {
            "有异常"
        } else if readable(&logs) {
            "可读取"
        } else {
            "未确认"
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
            || s.requests > 0
            || s.locations > 0
            || (enabled && readable(&dirs))
            || (history && readable(&logs))
            || client;
        agents.push(json!({"agent":name,"directory":loc,"runtime":runtime,"logs":log,"analysis":analysis,
            "isolation":isolation,"package":"需外部验证","locations":s.locations,"loadEvents":s.loaded,
            "lastLoad":s.evidence_time,"events":s.requests,"active":known}));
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
