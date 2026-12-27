//! Files, historical calls, and client discovery are independent evidence.
use anyhow::Result;
use myskills::{
    capabilities::snapshot,
    store::{Dataset, Store},
};
use serde_json::{Value, json};
use std::fs;

fn agent<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["agent"] == name)
        .unwrap()
}

#[test]
fn real_installations_keep_disk_spelling_without_granting_visibility() -> Result<()> {
    let root = tempfile::tempdir()?;
    let home = root.path().join("private-home");
    for (client, file) in [
        ("codex", "SKILL.md"),
        ("freehand", "skill.MD"),
        ("agents", "SKILL.md"),
    ] {
        let dir = home.join(format!(".{client}/skills/audit"));
        fs::create_dir_all(&dir)?;
        fs::write(dir.join(file), "---\nname: audit\n---\nRAW-skill")?;
    }
    let logs = home.join(".codex/sessions");
    fs::create_dir_all(&logs)?;
    let db = Store::new(home.clone(), root.path().join("index"))?;
    db.scan(Default::default())?;
    let first = snapshot(&db.load()?, "audit", &["Codex", "FreeHand"]);
    let codex = agent(&first, "Codex");
    assert_eq!(codex["locations"], 1);
    assert_eq!(codex["entryLocations"][0]["entryName"], "SKILL.md");
    assert_eq!(codex["visibility"], "unknown");
    let other = agent(&first, "FreeHand");
    assert_eq!(other["entryLocations"][0]["entryName"], "skill.MD");
    assert_eq!(other["visibility"], "unknown");
    assert_eq!(agent(&first, "共享目录")["scopeKind"], "shared");
    assert_eq!(agent(&first, "共享目录")["history"]["state"], "unsupported");
    assert_eq!(agent(&first, "Pi")["locations"], 0);
    assert!(!first.to_string().contains("private-home"));
    assert!(!first.to_string().contains("RAW-"));
    let calls = [
        json!({"type":"session_meta","payload":{"id":"one"}}),
        json!({"type":"event_msg","payload":{"type":"task_started"}}),
        json!({"type":"response_item","timestamp":1798340400,"payload":{"type":"function_call","name":"skill","call_id":"1","arguments":{"name":"audit"}}}),
        json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"1","output":"Process exited with code 0"}}),
    ];
    fs::write(
        logs.join("demo.jsonl"),
        calls.iter().map(|r| format!("{r}\n")).collect::<String>(),
    )?;
    db.scan(Default::default())?;
    let report = snapshot(&db.load()?, "audit", &[]);
    let seen = agent(&report, "Codex");
    assert_eq!(seen["visibility"], "seen");
    assert_eq!(seen["history"]["loaded"], 1);
    assert_eq!(seen["history"]["last"]["eventIndex"], 0);
    assert_eq!(seen["history"]["last"]["turn"], 1);
    assert_eq!(agent(&report, "FreeHand")["visibility"], "unknown");
    fs::rename(
        home.join(".codex/skills/audit"),
        home.join("archived-audit"),
    )?;
    db.scan(Default::default())?;
    let after = snapshot(&db.load()?, "audit", &[]);
    let absent = agent(&after, "Codex");
    assert_eq!(absent["locations"], 0);
    assert_eq!(absent["entryLocations"], json!([]));
    assert_eq!(absent["history"], seen["history"]);
    Ok(())
}

#[test]
fn gated_sources_and_unconfirmed_history_never_infer_current_client_access() {
    let mut ds = Dataset {
        config: json!({"days":30,"noDirs":["Pi"],"project":false}),
        status: json!({"readable":{"logs|Codex":["r"]}}),
        skills: vec![json!({"id":"local-id","slug":"audit","locations":[
            {"agent":"Codex","scope":"个人","path":"/private-home/audit"},
            {"agent":"Codex","scope":"项目","entryName":"SKILL.md"},
            {"agent":"Codex","broken":true,"link":true},
            {"agent":"Pi","scope":"个人","entryName":"SKILL.md"},
            {"agent":"Other","scope":"个人","entryName":"/private-home/audit/SKILL.md"},
            {"agent":"草稿","scope":"草稿"}
        ]})],
        sessions: vec![json!({"agent":"Codex","id":"one","events":[
            {"skill":"elsewhere","kind":"loaded","time":1000},
            {"skill":"audit","kind":"loaded","time":800,"manual":true},
            {"skill":"audit","kind":"read","time":300,"turn":2},
            {"skill":"audit","kind":"inferred","time":400,"turn":3},
            {"skill":"audit","kind":"requested","time":200,"turn":1},
            {"skill":"audit","kind":"loaded","failed":true,"time":500,"turn":4}
        ]})],
        ..Default::default()
    };
    let report = snapshot(&ds, "audit", &["Codex"]);
    let row = agent(&report, "Codex");
    assert_eq!(row["locations"], 1);
    assert_eq!(row["entryLocations"].as_array().unwrap().len(), 2);
    assert_eq!(row["entryLocations"][1]["locationIndex"], 2);
    assert!(row["entryLocations"][0]["entryName"].is_null());
    assert_eq!(row["visibility"], "unknown");
    assert_eq!(row["events"], 4);
    assert_eq!(row["history"]["state"], "available");
    for category in ["reads", "inferred", "requested", "failed"] {
        assert_eq!(row["history"][category], 1);
    }
    assert_eq!(row["history"]["last"]["eventIndex"], 5);
    assert_eq!(row["history"]["last"]["failed"], true);
    assert_eq!(agent(&report, "Other")["scopeKind"], "unknown");
    assert!(agent(&report, "Other")["entryLocations"][0]["entryName"].is_null());
    assert_eq!(agent(&report, "Pi")["entryLocations"], json!([]));
    assert!(!report.to_string().contains("/private-home"));
    assert!(!report.to_string().contains("草稿"));
    let all = snapshot(&ds, "", &[]);
    assert_eq!(agent(&all, "Codex")["entryLocations"], json!([]));
    ds.retained.insert("one".into());
    let retained = snapshot(&ds, "elsewhere", &[]);
    let row = agent(&retained, "Codex");
    assert_eq!(row["visibility"], "unknown");
    assert_eq!(row["history"]["state"], "partial");
    assert_eq!(row["history"]["last"]["retained"], true);
    ds.status["restricted"] = json!(["logs|Codex"]);
    assert_eq!(
        agent(&snapshot(&ds, "audit", &[]), "Codex")["history"]["state"],
        "restricted"
    );
    ds.config["noLogs"] = json!(["Codex"]);
    let disabled = snapshot(&ds, "audit", &[]);
    let row = agent(&disabled, "Codex");
    assert_eq!(row["history"]["state"], "disabled");
    assert_eq!(row["events"], 0);
    assert!(row["history"]["last"].is_null());
    assert_eq!(row["locations"], 1);
}
