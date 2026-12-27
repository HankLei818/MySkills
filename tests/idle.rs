use chrono::{Days, Local};
use myskills::{
    organize::idle::{Decision, Reason, inspect},
    store::{Dataset, now},
};
use serde_json::json;

fn history() -> Dataset {
    let old = now() - 130 * 86400;
    Dataset {
        config: json!({"days": 180}),
        skills: vec![
            json!({"id":"cart","slug":"cart-tests","observedSince":old,"version":"v1",
            "locations":[{"agent":"Codex","scope":"个人","path":"shop/cart-tests"}]}),
        ],
        sessions: vec![
            json!({"id":"first","agent":"Codex","activitySource":"event","time":old,
            "events":[{"skill":"other","kind":"loaded","time":old}]}),
        ],
        status: json!({"finished":now(),"scanDays":180,"paused":false,
            "coverage":{"Codex":{"indexed":1}},
            "readable":{"logs|Codex":["log"],"skills|Codex":["folder"]}}),
        ..Default::default()
    }
}

#[test]
fn a_shorter_window_retracts_the_suggestion_and_identifies_the_missing_dates() {
    let mut ds = history();
    let row = &inspect(&ds, 90)[0];
    assert_eq!(row.decision, Decision::Idle);
    let today = Local::now().date_naive();
    assert_eq!(row.start, today - Days::new(89));
    assert_eq!(row.clients[0].from, Some(row.start));
    assert_eq!(row.clients[0].to, Some(today));
    assert_eq!(row.clients[0].missing, None);
    for (saved, applied) in [(30, 180), (180, 30), (30, 30)] {
        ds.config["days"] = json!(saved);
        ds.status["scanDays"] = json!(applied);
        let row = &inspect(&ds, 90)[0];
        assert_eq!(row.decision, Decision::Unknown);
        let client = &row.clients[0];
        assert!(client.reasons.contains(&Reason::ShortWindow));
        assert_eq!(client.missing, Some((row.start, today - Days::new(30))));
        assert_eq!(client.from, Some(today - Days::new(29)));
        assert_eq!(inspect(&ds, 30)[0].decision, Decision::Idle);
    }
}

#[test]
fn absence_needs_a_stable_installation_and_dated_history() {
    for reason in [
        Reason::Paused,
        Reason::Stale,
        Reason::Damaged,
        Reason::Gap,
        Reason::LogsOff,
        Reason::Unavailable,
        Reason::NoDates,
        Reason::Recent,
        Reason::Unconfirmed,
        Reason::Undated,
        Reason::Ambiguous,
    ] {
        let mut ds = history();
        match reason {
            Reason::Paused => ds.status["paused"] = json!(true),
            Reason::Stale => ds.status["finished"] = json!(now() - 90_000),
            Reason::Damaged => ds.status["coverage"]["Codex"]["damaged"] = json!(1),
            Reason::Gap => ds.status["gaps"]["Codex"] = json!(now() - 15 * 86400),
            Reason::LogsOff => ds.config["noLogs"] = json!(["Codex"]),
            Reason::Unavailable => ds.status["restricted"] = json!(["skills|Codex"]),
            Reason::NoDates => {
                ds.sessions[0]["events"] = json!([]);
                ds.sessions[0]["activitySource"] = json!("mtime");
            }
            Reason::Recent => ds.skills[0]["observedSince"] = json!(now() - 86400),
            Reason::Unconfirmed => {
                ds.skills[0]["observedSince"] = json!(null);
                ds.versions.insert(
                    "cart".to_owned(),
                    vec![("v1".to_owned(), now() - 140 * 86400)],
                );
            }
            Reason::Undated => {
                ds.sessions[0]["events"] = json!([{"skill":"cart-tests","kind":"read","time":null}])
            }
            Reason::Ambiguous => ds.skills[0]["locations"][0]["link"] = json!(true),
            _ => unreachable!(),
        }
        let row = &inspect(&ds, 90)[0];
        assert_eq!(row.decision, Decision::Unknown, "{reason:?}");
        assert!(
            row.reasons
                .iter()
                .chain(row.clients.iter().flat_map(|r| &r.reasons))
                .any(|&r| r == reason),
            "{reason:?} {row:?}"
        );
    }
}

#[test]
fn unrelated_clients_do_not_count_and_retained_rows_cannot_supply_coverage() {
    let mut ds = history();
    ds.config["noLogs"] = json!(["Pi"]);
    assert_eq!(inspect(&ds, 90)[0].decision, Decision::Idle);
    ds.retained.insert("first".to_owned());
    assert_eq!(inspect(&ds, 90)[0].decision, Decision::Unknown);
    ds.retained.clear();
    ds.sessions.push(json!({"agent":"FreeHand","id":"old","events":[{"skill":"cart-tests","kind":"read","time":now()-120*86400}]}));
    let row = &inspect(&ds, 90)[0];
    assert_eq!(row.clients.len(), 2);
    assert_eq!(row.decision, Decision::Unknown);
    ds.sessions[1]["events"][0]["time"] = json!(now() - 60);
    assert_eq!(inspect(&ds, 90)[0].decision, Decision::Used);
    ds.skills[0]["archived"] = json!(true);
    assert!(inspect(&ds, 90).is_empty());
}
