//! Synthetic transcripts. No user paths, clients or network are consulted.
use anyhow::Result;
use myskills::logreaders::{Source, parse};
use myskills::replay_ui::FollowUps;
use serde_json::{Value as V, json};

fn session(format: &str, rows: Vec<V>) -> Result<V> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("log/session.jsonl");
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(
        &path,
        rows.iter().map(|v| format!("{v}\n")).collect::<String>(),
    )?;
    let source = Source {
        path,
        agent: format.into(),
        format: format.into(),
        mtime: 2_000_000_000.,
        size: 0,
    };
    Ok(parse(&source)?.expect("recognized transcript"))
}

#[test]
fn thread_snapshot_wins_without_charging_subtotals_or_inherited_tokens() -> Result<()> {
    let raw = session(
        "codex",
        vec![
            json!({"type":"session_meta","timestamp":1000,"payload":{"id":"child","forked_from_id":"parent","version":"client-v1"}}),
            json!({"type":"event_msg","timestamp":1001,"payload":{"type":"task_started"}}),
            json!({"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":10001}}}}),
            json!({"type":"turn_context","payload":{"model":"inherited"}}),
            json!({"type":"token_usage_record","payload":{"thread_id":"parent","thread_token_usage":{"total_tokens":10001}}}),
            json!({"type":"event_msg","timestamp":1002,"payload":{"type":"task_started"}}),
            json!({"type":"response_item","timestamp":1003,"payload":{"type":"function_call","name":"skill","call_id":"first","arguments":{"name":"alpha","version":"untrusted"}}}),
            json!({"type":"token_usage_record","timestamp":1004,"payload":{"thread_id":"child","thread_token_usage":{"total_tokens":12,"input_tokens":10,"output_tokens":2,"cached_input_tokens":6}}}),
            json!({"type":"token_usage_record","timestamp":1005,"payload":{"thread_id":"child","thread_token_usage":{"total_tokens":19,"input_tokens":15,"output_tokens":4,"cached_input_tokens":10,"reasoning_output_tokens":1,"cache_write_input_tokens":0}}}),
            json!({"type":"event_msg","timestamp":1006,"payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":50000}}}}),
            json!({"type":"event_msg","timestamp":1007.5,"payload":{"type":"task_complete"}}),
        ],
    )?;
    assert_eq!(raw["tokens"], 19);
    assert_eq!(raw["usage"]["input"], 15);
    assert_eq!(raw["usage"]["output"], 4);
    assert_eq!(raw["usage"]["cached"], 10);
    assert_eq!(raw["usage"]["cacheWrite"], 0);
    assert_eq!(raw["usage"]["reasoning"], 1);
    assert!(raw["usage"]["retries"].is_null());
    assert!(raw["events"][0]["model"].is_null());
    assert!(raw["events"][0]["version"].is_null());
    assert!(raw["events"][0]["versionSource"].is_null());
    assert_eq!(raw["created"], 1000.);
    assert_eq!(raw["elapsedMs"], 7500);
    assert!(!raw.to_string().contains("untrusted"));
    Ok(())
}

#[test]
fn measured_skill_trigger_failure_recovery_and_version_never_use_current_files() -> Result<()> {
    let raw = session(
        "codex",
        vec![
            json!({"type":"session_meta","payload":{"id":"one"}}),
            json!({"type":"event_msg","payload":{"type":"task_started"}}),
            json!({"type":"event_msg","payload":{"type":"user_message","message":"$alpha RAW-PRIVATE use this"}}),
            json!({"type":"turn_context","payload":{"model":"first"}}),
            json!({"type":"response_item","timestamp":100,"payload":{"type":"function_call","call_id":"a","name":"skill","arguments":{"name":"alpha"}}}),
            json!({"type":"response_item","timestamp":101,"payload":{"type":"function_call_output","call_id":"a","output":"Process exited with code 1\nRAW-PRIVATE"}}),
            json!({"type":"event_msg","payload":{"type":"task_started"}}),
            json!({"type":"turn_context","payload":{"model":"second"}}),
            json!({"type":"response_item","timestamp":102,"payload":{"type":"function_call","call_id":"b","name":"skill","trigger":"natural","arguments":{"name":"alpha"}}}),
            json!({"type":"response_item","timestamp":102.25,"payload":{"type":"function_call_output","call_id":"b","skillVersion":"1.2.3","output":"Process exited with code 0"}}),
            json!({"type":"response_item","payload":{"type":"function_call","call_id":"c","name":"skill","arguments":{"name":"beta"}}}),
            json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"c","skillVersion":"/private/RAW-PRIVATE","output":"Process exited with code 0"}}),
        ],
    )?;
    let events = &raw["events"];
    assert_eq!(events[0]["trigger"], "named");
    assert_eq!(events[0]["model"], "first");
    assert_eq!(events[0]["failed"], true);
    assert_eq!(events[0]["recoveredByLine"], 10);
    assert_eq!(events[1]["trigger"], "natural");
    assert_eq!(events[1]["kind"], "loaded");
    assert_eq!(events[1]["elapsedMs"], 250);
    assert_eq!(events[1]["model"], "second");
    assert_eq!(events[1]["version"], "1.2.3");
    assert_eq!(events[1]["versionSource"], "receipt");
    assert_eq!(events[2]["trigger"], "unknown");
    assert!(events[2]["version"].is_null());
    assert!(raw["elapsedMs"].is_null() && raw["created"].is_null());
    assert!(!raw.to_string().contains("RAW-PRIVATE"));
    Ok(())
}

#[test]
fn cache_accounting_respects_provider_boundaries_and_duplicate_message_ids() -> Result<()> {
    let dsh = session(
        "dsh",
        vec![
            json!({"type":"session","id":"ds","createdAt":1700000000000u64}),
            json!({"type":"turn/start","time":1700000001000u64}),
            json!({"type":"assistant/message","data":{"usage":{"inputTokens":3,"cacheReadTokens":6,"outputTokens":2,"totalTokens":11}}}),
            json!({"type":"turn/end","time":1700000003000u64}),
        ],
    )?;
    assert_eq!(dsh["usage"]["input"], 9);
    assert_eq!(dsh["usage"]["cached"], 6);
    assert_eq!(dsh["tokens"], 11);
    assert_eq!(dsh["elapsedMs"], 3000);

    let pi = session(
        "pi",
        vec![
            json!({"type":"session","id":"pi","version":3,"timestamp":100}),
            json!({"type":"message","id":"a","timestamp":105,"message":{"role":"assistant","model":"m","usage":{"input":3,"output":4,"cacheRead":5,"cacheWrite":1,"totalTokens":13}}}),
        ],
    )?;
    assert_eq!(pi["tokens"], 13);
    assert_eq!(pi["usage"]["cached"], 5);
    assert_eq!(pi["usage"]["input"], 9);
    assert_eq!(pi["usage"]["output"], 4);
    assert_eq!(pi["usage"]["cacheWrite"], 1);

    let claude=session("claude", [1,4,4].into_iter().map(|n|
        json!({"type":"assistant","sessionId":"claude","message":{"role":"assistant","id":"same","usage":{"input_tokens":2,"output_tokens":n,"cache_read_input_tokens":9,"cache_creation_input_tokens":3}}})
    ).collect())?;
    assert_eq!(claude["tokens"], 18);
    assert_eq!(claude["usage"]["input"], 14);
    assert_eq!(claude["usage"]["output"], 4);
    assert_eq!(claude["usage"]["cached"], 9);
    Ok(())
}

#[test]
fn incomplete_usage_and_retries_stay_separate_from_zero() -> Result<()> {
    let free = session(
        "freehand",
        vec![
            json!({"kind":"user","ts":2000,"text":"no personal text"}),
            json!({"kind":"model_call","model":"m","input_tokens":5,"output_tokens":3,"cached_tokens":2,"cost_usd":0.005,"retry_count":1}),
            json!({"kind":"model_call","model":"m","input_tokens":7,"retry_count":0}),
            json!({"kind":"tool_call","tool":"read","args":{"path":"/skills/safe/SKILL.md"}}),
        ],
    )?;
    assert_eq!(free["usage"]["input"], 12);
    assert_eq!(free["usage"]["retries"], 1);
    assert_eq!(free["usage"]["partial"], true);
    for key in ["output", "cached", "costUsd"] {
        assert!(free["usage"][key].is_null());
    }
    assert!(free["tokens"].is_null());
    assert!(free["elapsedMs"].is_null());
    assert_eq!(free["events"][0]["kind"], "inferred");
    assert_eq!(free["events"][0]["trigger"], "unknown");
    assert!(!free.to_string().contains("personal text"));
    Ok(())
}

#[test]
fn in_flight_and_unrelated_calls_do_not_mark_failure_recovery() -> Result<()> {
    let raw = session(
        "dsh",
        vec![
            json!({"type":"session","id":"s","createdAt":4000}),
            json!({"type":"turn/start","time":4000}),
            json!({"type":"user/message","data":{"content":[{"type":"text","text":"[$alpha](/skills/alpha/SKILL.md) PRIVATE"}]}}),
            json!({"type":"tool/call","time":4001,"data":{"callId":"x","name":"skill","arguments":{"name":"alpha"}}}),
            json!({"type":"tool/call","time":4001,"data":{"callId":"y","name":"skill","arguments":{"name":"alpha"}}}),
            json!({"type":"tool/result","time":4002,"data":{"message":{"toolCallId":"x","isError":true}}}),
            json!({"type":"tool/result","time":4003,"data":{"message":{"toolCallId":"y","isError":false}}}),
            json!({"type":"tool/call","time":4004,"data":{"callId":"z","name":"skill","arguments":{"name":"other"}}}),
            json!({"type":"tool/result","time":4005,"data":{"message":{"toolCallId":"z","isError":false}}}),
        ],
    )?;
    let a = &raw["events"][0];
    assert!(a["recoveredByLine"].is_null());
    assert!(FollowUps::new(&raw).links(0).next().is_none());
    assert_eq!(a["trigger"], "named");
    assert_eq!(raw["events"][2]["trigger"], "unknown");
    assert!(raw["usage"]["costUsd"].is_null());
    assert!(raw["tokens"].is_null());
    assert!(!raw.to_string().contains("PRIVATE"));
    Ok(())
}

#[test]
fn claude_and_codex_keep_their_own_calls_even_when_ids_and_turns_repeat() -> Result<()> {
    let claude = session(
        "claude",
        vec![
            json!({"type":"user","sessionId":"a","message":{"role":"user","content":"test"}}),
            json!({"type":"assistant","message":{"id":"m1","role":"assistant","content":[
                {"type":"tool_use","id":"failed","name":"Skill","input":{"skill":"cart"}},
                {"type":"tool_use","id":"pending","name":"Skill","input":{"skill":"cart"}}
            ]}}),
            json!({"type":"user","message":{"role":"user","content":[
                {"type":"tool_result","tool_use_id":"failed","is_error":true},
                {"type":"tool_result","tool_use_id":"pending","is_error":false}
            ]}}),
            json!({"type":"assistant","message":{"id":"m2","role":"assistant","content":[
                {"type":"tool_use","id":"read","name":"Read","input":{"file_path":"/skills/cart/SKILL.md"}},
                {"type":"tool_use","id":"no-receipt","name":"Skill","input":{"skill":"cart"}}
            ]}}),
            json!({"type":"user","message":{"role":"user","content":[
                {"type":"tool_result","tool_use_id":"read","is_error":false},
                {"type":"tool_result","tool_use_id":"mismatch","is_error":false}
            ]}}),
            json!({"type":"assistant","message":{"id":"m3","role":"assistant","content":[
                {"type":"tool_use","id":"load","name":"Skill","input":{"skill":"cart"}}
            ]}}),
            json!({"type":"user","message":{"role":"user","content":[
                {"type":"tool_result","tool_use_id":"load","is_error":false}
            ]}}),
        ],
    )?;
    let codex = session(
        "codex",
        vec![
            json!({"type":"session_meta","payload":{"id":"a"}}),
            json!({"type":"event_msg","payload":{"type":"task_started"}}),
            json!({"type":"response_item","payload":{"type":"function_call","call_id":"failed","name":"skill","arguments":{"name":"cart"}}}),
            json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"failed","output":"Process exited with code 1"}}),
            json!({"type":"response_item","payload":{"type":"function_call","call_id":"load","name":"skill","arguments":{"name":"cart"}}}),
            json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"mismatch","output":"Process exited with code 0"}}),
        ],
    )?;
    let links: Vec<_> = FollowUps::new(&claude).links(0).map(|(i, _)| i).collect();
    assert_eq!(links, [2, 4]);
    assert_eq!(claude["events"][2]["kind"], "read");
    assert_eq!(claude["events"][4]["kind"], "loaded");
    assert_eq!(claude["events"][2]["turn"], claude["events"][4]["turn"]);
    assert!(FollowUps::new(&codex).links(0).next().is_none());
    Ok(())
}

#[test]
fn usage_snapshot_unknown_fields_and_overflow_are_not_treated_as_zero() -> Result<()> {
    let row = session(
        "codex",
        vec![
            json!({"type":"session_meta","payload":{"id":"s"}}),
            json!({"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":12,"cached_input_tokens":7}}}}),
            json!({"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":25}}}}),
        ],
    )?;
    assert_eq!(row["tokens"], 25);
    assert!(row["usage"]["cached"].is_null());
    let row = session(
        "freehand",
        vec![
            json!({"kind":"user","ts":2000}),
            json!({"kind":"model_call","ts":1999,"input_tokens":u64::MAX,"output_tokens":2,"retry_count":0,"cost_usd":0.}),
        ],
    )?;
    assert!(row["tokens"].is_null());
    assert!(row["elapsedMs"].is_null());
    assert_eq!(row["usage"]["retries"], 0);
    assert_eq!(row["usage"]["costUsd"], 0.);
    Ok(())
}

#[test]
fn repeated_tool_block_is_not_an_extra_event_and_a_mention_is_not_a_trigger() -> Result<()> {
    let row = session(
        "claude",
        vec![
            json!({"type":"user","sessionId":"s","message":{"role":"user","content":"please review the string $alpha"}}),
            json!({"type":"assistant","message":{"id":"m","role":"assistant","model":"A","content":[{"type":"tool_use","id":"i","name":"Skill","input":{"skill":"alpha","trigger":"natural","skillVersion":"2.0.0"}}]}}),
            json!({"type":"assistant","message":{"id":"m","role":"assistant","model":"B","content":[{"type":"tool_use","id":"i","name":"Skill","input":{"skill":"alpha"}}]}}),
            json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"i","content":"secret result","is_error":false}]}}),
        ],
    )?;
    let events = row["events"].as_array().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["trigger"], "unknown");
    assert!(events[0]["version"].is_null());
    assert_eq!(events[0]["model"], "A");
    assert_eq!(events[0]["kind"], "loaded");
    assert_eq!(events[0]["source"], "native_tool");
    assert!(!row.to_string().contains("secret result"));
    Ok(())
}
