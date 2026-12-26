use anyhow::Result;
use myskills::{store::Store, tasks::Index};
use rusqlite::{Connection, params};
use serde_json::{Value as V, json};

fn row(sid: &str, parent: &str, created: i64) -> V {
    json!({"id":sid,"parent":parent,"turns":4,"created":created,"time":created+4,"elapsedMs":4000,
    "tokens":100,"usage":{"input":80,"output":20,"cached":10,"retries":0},
    "agent":"A","events":[
        {"skill":"a","turn":1,"kind":"requested","failed":true,"time":created},
        {"skill":"a","turn":2,"kind":"read","time":created+1},
        {"skill":"b","turn":3,"kind":"loaded","time":created+2},
        {"skill":"b","turn":4,"kind":"loaded","time":created+3}
    ]})
}

fn setup(rows: &[V]) -> Result<(tempfile::TempDir, Store)> {
    let root = tempfile::tempdir()?;
    let store = Store::new(root.path().to_owned(), root.path().join("data"))?;
    // Like a committed scan, the fixture must record its authorized scope.
    store.configure(&json!({"days":30,"skills":false,"project":false}))?;
    let db = Connection::open(store.data.join("index.sqlite3"))?;
    for r in rows {
        db.execute(
            "insert into logs(path,stamp,info,error) values(?,'',?,'')",
            params![r["id"].as_str(), r.to_string()],
        )?;
    }
    Ok((root, store))
}
#[test]
fn nested_and_unresolved_threads_partition_without_guessing_or_duplicate_cost() -> Result<()> {
    let db = Connection::open_in_memory()?;
    let rows = [
        row("sub", "main", 101),
        row("missing", "absent", 110),
        row("child", "sub", 102),
        row("main", "", 100),
        row("a", "b", 111),
        row("b", "a", 112),
    ];
    let idx = Index::read(&db, &rows)?;
    assert_eq!(idx.items.len(), 4);
    let root = idx.locate("main", 1).unwrap();
    assert_eq!(idx.items[root].parts[0].session, 3);
    assert_eq!(idx.locate("child", 3), Some(root));
    assert_eq!(idx.locate("sub", 4), Some(root));
    assert!(idx.locate("sub", 5).is_none());
    assert_eq!(idx.items.iter().filter(|t| t.uncertain).count(), 3);
    let summary = idx.items[root].summary(&rows);
    assert_eq!(summary["tokens"], 300);
    assert_eq!(summary["usage"]["input"], 240);
    assert_eq!(summary["elapsedMs"], 6000);
    assert_eq!(summary["events"], 12);
    assert_eq!(summary["failed"], 3);
    assert_eq!(summary["recovered"], 3);
    let mut reversed = rows.clone();
    reversed.reverse();
    let later = Index::read(&db, &reversed)?;
    assert_eq!(
        idx.items[root].id,
        later.items[later.locate("main", 1).unwrap()].id
    );
    Ok(())
}
#[test]
fn equal_timestamps_keep_review_and_replay_rows_in_a_stable_order() -> Result<()> {
    let mut rows = (0..24)
        .rev()
        .map(|i| row(&format!("session-{i:02}"), "", 100))
        .collect::<Vec<_>>();
    rows.push(row("newest", "", 201));
    let (_tmp, store) = setup(&rows)?;
    let first = store.load()?;
    assert_eq!(first.sessions[0]["id"], "newest");
    for (i, session) in first.sessions[1..].iter().enumerate() {
        assert_eq!(session["id"], format!("session-{i:02}"));
    }
    assert_eq!(store.load()?.sessions, first.sessions);
    Ok(())
}

#[test]
fn scope_edits_do_not_copy_a_judgment_or_prorate_session_totals() -> Result<()> {
    let (_tmp, store) = setup(&[row("main", "", 100), row("sub", "main", 101)])?;
    let data = store.load()?;
    let id = &data.tasks.items[0].id;
    store.review_task(id, 0, json!({"first":"pass","evidence":"checked"}))?;
    assert!(store.review_task(id, 0, json!({})).is_err());
    assert!(store.split_task("main", 1, true).is_err());
    assert!(store.split_task("main", 5, true).is_err());
    assert!(store.assign_task("main", Some("sub")).is_err());
    assert!(store.assign_task("sub", Some("absent")).is_err());
    store.split_task("main", 3, true)?;
    let split = store.load()?;
    assert_eq!(split.tasks.items.len(), 3);
    for turn in [1, 3] {
        let item = &split.tasks.items[split.tasks.locate("main", turn).unwrap()];
        let summary = item.summary(&split.sessions);
        assert_eq!(summary["events"], 2);
        assert!(summary["tokens"].is_null() && summary["elapsedMs"].is_null());
        assert!(!item.formal());
    }
    assert!(split.tasks.items[split.tasks.locate("sub", 1).unwrap()].uncertain);
    assert!(
        store
            .review_task(id, 1, json!({"first":"fail","evidence":"stale"}))
            .is_err()
    );
    store.assign_task_at("sub", "main", 3)?;
    let joined = store.load()?;
    assert_eq!(
        joined.tasks.locate("sub", 1),
        joined.tasks.locate("main", 3)
    );
    assert_eq!(joined.tasks.items.len(), 2);
    assert!(joined.tasks.items.iter().all(|t| !t.formal()));
    store.assign_task("sub", None)?;
    store.split_task("main", 3, false)?;
    let restored = store.load()?;
    assert_eq!(restored.tasks.items[0].id, *id);
    assert!(restored.tasks.items[0].formal());
    store.assign_task("sub", Some(""))?;
    let detached = store.load()?;
    assert_eq!(detached.tasks.items.len(), 2);
    assert!(detached.tasks.items.iter().all(|t| !t.formal()));
    Ok(())
}
#[test]
fn explicit_reviews_are_versioned_and_observed_reads_never_prove_loading() -> Result<()> {
    let mut partial = row("other", "", 110);
    partial["tokens"] = V::Null;
    let (_tmp, store) = setup(&[row("main", "", 100), row("sub", "main", 101), partial])?;
    let data = store.load()?;
    let tid = |sid: &str| {
        data.tasks.items[data.tasks.locate(sid, 1).unwrap()]
            .id
            .clone()
    };
    let id = tid("main");
    let review = json!({"first":"fail","final":"pass","reason":"fixed","evidence":"two checks completed","corrections":2,"tags":["test","demo"],
    "expectations":{
        "a":{"expected":"yes","visibility":"yes","trigger":"natural","origin":"prior"},
        "b":{"expected":"yes","visibility":"yes","trigger":"named","origin":"prior"},
        "c":{"expected":"yes","visibility":"yes","loaded":"no","trigger":"natural","origin":"after"},
        "d":{"expected":"no","visibility":"yes","loaded":"yes","trigger":"natural","origin":"after"},
        "e":{"expected":"yes","visibility":"no","trigger":"unknown","origin":"prior"}
    }});
    store.review_task(&id, 0, review.clone())?;
    store.review_task(&tid("other"), 0, json!({"first":"pass","final":"pass"}))?;
    let reloaded = Store::new(store.home.clone(), store.data.clone())?.load()?;
    let metrics = reloaded.tasks.metrics(&reloaded.sessions);
    for (k, n) in [
        ("tasks", 2),
        ("reviewed", 1),
        ("impressions", 1),
        ("firstKnown", 1),
        ("firstPass", 0),
        ("finalKnown", 1),
        ("finalPass", 1),
        ("corrections", 2),
    ] {
        assert_eq!(metrics[k], n, "{k}");
    }
    let trigger = &metrics["trigger"];
    for (k, n) in [
        ("positive", 2),
        ("hits", 1),
        ("negative", 1),
        ("falsePositives", 1),
        ("misses", 1),
        ("unknown", 1),
        ("unavailable", 1),
    ] {
        assert_eq!(trigger[k], n, "{k}");
    }
    assert_eq!(trigger["natural"], 3);
    assert_eq!(trigger["named"], 1);
    assert_eq!(trigger["prior"], 3);
    assert_eq!(trigger["after"], 2);
    assert_eq!(trigger["byGroup"]["natural"]["misses"], 1);
    assert_eq!(trigger["byGroup"]["named"]["hits"], 1);
    assert_eq!(metrics["tokens"]["known"], 1);
    assert_eq!(metrics["tokens"]["total"], 200);
    let current = || -> Result<V> {
        let d = store.load()?;
        Ok(d.tasks.items[d.tasks.locate("main", 1).unwrap()]
            .review
            .clone())
    };
    let rev = current()?["rev"].as_i64().unwrap();
    for bad in [
        json!({"first":"maybe"}),
        json!({"tags":[2]}),
        json!({"corrections":-1}),
        json!({"additions":1000}),
        json!({"expectations":{"a":{"expected":"maybe"}}}),
        json!({"evidence":"a".repeat(8193)}),
    ] {
        assert!(store.review_task(&id, rev, bad).is_err());
    }
    store.review_task(&id, rev, json!({"final":"fail","evidence":"new check"}))?;
    assert!(store.undo_task_review(&id, rev).is_err());
    let later = current()?["rev"].as_i64().unwrap();
    store.undo_task_review(&id, later)?;
    assert!(current()?["rev"].as_i64().unwrap() > later);
    assert_eq!(current()?["evidence"], review["evidence"]);
    Ok(())
}

#[test]
fn task_queue_handles_long_chains_and_never_invents_missing_denominators() -> Result<()> {
    let db = Connection::open_in_memory()?;
    let rows:Vec<_>=(0..10_000).map(|i|
        json!({"id":i.to_string(),"parent":if i<9999 {(i+1).to_string()}else{String::new()},"turns":1}))
        .collect();
    let index = Index::read(&db, &rows)?;
    assert_eq!(index.items.len(), 1);
    assert_eq!(index.items[0].parts.len(), 10_000);
    assert_eq!(index.items[0].parts[0].session, 9999);
    assert_eq!(index.locate("0", 1), Some(0));
    let m = index.metrics(&rows);
    assert_eq!(m["firstKnown"], 0);
    assert_eq!(m["trigger"]["positive"], 0);
    for k in ["tokens", "input", "output", "cached", "costUsd", "retries"] {
        assert!(m[k]["total"].is_null());
    }
    assert!(m["elapsedMs"]["median"].is_null() && m["elapsedMs"]["p90"].is_null());
    Ok(())
}

#[test]
fn later_turns_and_partial_usage_cannot_inherit_previous_verified_outcomes() -> Result<()> {
    let mut thread = row("root", "", 100);
    thread["usage"]["partial"] = json!(true);
    thread["usage"]["costUsd"] = json!(0.4);
    thread["usage"]["output"] = V::Null;
    let (_tmp, store) = setup(&[thread.clone()])?;
    let ds = store.load()?;
    let task = &ds.tasks.items[0];
    let summary = task.summary(&ds.sessions);
    assert!(summary["tokens"].is_null() && summary["usage"]["output"].is_null());
    assert_eq!(summary["usage"]["input"], 80);
    assert_eq!(summary["usage"]["costUsd"], 0.4);
    store.review_task(
        &task.id,
        0,
        json!({"final":"pass","evidence":"PASS password=secret-text","tags":["test","test"],"additions":3}),
    )?;
    let confirmed = store.load()?;
    let current = &confirmed.tasks.items[0];
    assert!(current.formal());
    assert!(!current.review.to_string().contains("secret-text"));
    assert_eq!(current.review["tags"], json!(["test"]));
    let m = confirmed.tasks.metrics(&confirmed.sessions);
    assert_eq!(m["finalPass"], 1);
    assert_eq!(m["firstKnown"], 0);
    assert_eq!(m["additions"], 3);
    assert_eq!(m["additionsKnown"], 1);
    assert_eq!(m["rework"], 0);
    assert_eq!(m["costUsd"]["reviewedKnown"], 1);
    assert_eq!(m["costUsd"]["reviewedTotal"], 0.4);
    assert_eq!(m["elapsedMs"]["median"], 4000);
    let revision = current.review["rev"].as_i64().unwrap();
    thread["turns"] = json!(5);
    let db = Connection::open(store.data.join("index.sqlite3"))?;
    db.execute("UPDATE logs SET info=?", [thread.to_string()])?;
    assert!(
        store
            .review_task(&task.id, revision, json!({"final":"fail"}))
            .is_err()
    );
    let expanded = store.load()?;
    assert!(!expanded.tasks.items[0].formal());
    store.split_task("root", 5, true)?;
    let split = store.load()?;
    let earlier = &split.tasks.items[split.tasks.locate("root", 1).unwrap()];
    assert!(earlier.formal());
    store.undo_task_review(&earlier.id, revision)?;
    let blank = store.load()?;
    let reset = &blank.tasks.items[blank.tasks.locate("root", 1).unwrap()];
    assert_eq!(reset.review["canUndo"], false);
    assert!(reset.review["rev"].as_i64().unwrap() > revision);
    assert!(!reset.formal());
    Ok(())
}

#[test]
fn recovery_requires_the_linked_receipt_in_the_same_task() -> Result<()> {
    let mut thread = row("thread", "", 100);
    thread["events"] = json!([
        {"skill":"a","turn":1,"kind":"requested","failed":true,"recoveredByLine":null},
        {"skill":"a","turn":1,"kind":"requested","failed":true,"recoveredByLine":12},
        {"skill":"a","turn":2,"kind":"read","resultLine":7},
        {"skill":"a","turn":3,"kind":"read","resultLine":12}
    ]);
    let (_tmp, store) = setup(&[thread])?;
    let data = store.load()?;
    let summary = data.tasks.items[0].summary(&data.sessions);
    assert_eq!(summary["failed"], 2);
    assert_eq!(summary["recovered"], 1);
    store.split_task("thread", 3, true)?;
    let split = store.load()?;
    assert!(
        split
            .tasks
            .items
            .iter()
            .all(|task| task.summary(&split.sessions)["recovered"] == 0)
    );
    Ok(())
}

#[test]
fn fresh_short_thread_wins_over_stale_duplicate_also_when_saving_review() -> Result<()> {
    for state in [None, Some("")] {
        let mut fresh = row("one", "", 110);
        fresh["turns"] = json!(1);
        fresh["events"] = json!([]);
        let (_temp, store) = setup(&[fresh])?;
        let db = Connection::open(store.data.join("index.sqlite3"))?;
        db.execute("UPDATE logs SET error=?", [state])?;
        let longer = row("one", "", 100);
        db.execute(
            "INSERT INTO logs VALUES('damaged-file','',?,'damaged')",
            [longer.to_string()],
        )?;
        let data = store.load()?;
        assert_eq!(data.sessions.len(), 1);
        assert!(data.retained.is_empty());
        assert_eq!(data.sessions[0]["turns"], 1);
        store.review_task(
            &data.tasks.items[0].id,
            0,
            json!({"first":"pass","evidence":"current delivery"}),
        )?;
        assert_eq!(store.load()?.tasks.items[0].review["first"], "pass");
    }
    Ok(())
}
