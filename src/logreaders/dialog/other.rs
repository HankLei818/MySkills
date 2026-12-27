//! Match the same turn boundaries as the evidence readers. Provider-specific
//! envelopes are never used as a text fallback.
use super::*;

// Let the shared text filters operate on individual user blocks, so an
// injected reminder beside a genuine question does not hide that question.
fn parts(content: &Value) -> impl Iterator<Item = &str> {
    content.as_str().into_iter().chain(
        array(content)
            .iter()
            .filter(|b| b["type"] == "text" && b["isMeta"] != true)
            .filter_map(|b| b["text"].as_str()),
    )
}

fn question(r: &mut Reader, content: &Value) {
    r.user_parts(parts(content), Input::Other);
}

fn assistant(r: &mut Reader, m: &Value) {
    let stop = first(
        m,
        &["stopReason", "stop_reason", "finishReason", "finish_reason"],
    );
    if !matches!(
        stop,
        "" | "stop" | "end_turn" | "stop_sequence" | "completed"
    ) || m["isError"] == true
        || m["isFinal"] == false
        || m["isMeta"] == true
        || !matches!(text(&m["role"]), "" | "assistant")
        || !matches!(text(&m["phase"]), "" | "final_answer")
        || ["toolRequests", "tool_calls", "toolCalls"]
            .iter()
            .any(|k| !array(&m[*k]).is_empty())
        || array(&m["content"]).iter().any(|b| {
            matches!(
                text(&b["type"]),
                "tool_use" | "toolCall" | "tool-call" | "tool_result" | "server_tool_use"
            )
        })
    {
        r.clear_answer();
        return;
    }
    let content = &m["content"];
    if let Some(s) = content.as_str() {
        r.answer(s);
    } else {
        r.answer(&parts(content).collect::<Vec<_>>().join("\n"));
    }
}

fn dsh(r: &mut Reader, row: &Value) {
    let d = &row["data"];
    match text(&row["type"]) {
        "session" => {
            r.identify(text(&row["id"]));
            r.seeded = row["isSeeded"] == true;
        }
        "session/end-seed" if d["inherited"] == true || r.seeded => {
            r.seeded = false;
            r.reset();
        }
        _ if r.seeded => (),
        "turn/start" => r.begin(&row["time"]),
        "user/message"
            if matches!(text(&d["source"]["kind"]), "" | "user" | "steering")
                && d["isMeta"] != true =>
        {
            question(r, &d["content"])
        }
        "assistant/message" => {
            let finish = array(&d["stream"])
                .iter()
                .rev()
                .find(|e| e["type"] == "finish");
            if finish.is_some_and(|e| !matches!(text(&e["reason"]["kind"]), "" | "stop")) {
                r.clear_answer();
            } else {
                assistant(r, &d["message"]);
            }
        }
        "tool/call" => r.clear_answer(),
        "turn/end" if !matches!(text(&d["reason"]["kind"]), "" | "completed") => r.clear_answer(),
        _ => (),
    }
}

fn freehand(r: &mut Reader, row: &Value) {
    match text(&row["kind"]) {
        "user" => {
            r.begin(&row["ts"]);
            if row["context_only"] != true && row["isMeta"] != true {
                question(r, &row["text"]);
            }
        }
        "assistant" if row["isMeta"] != true && row["isFinal"] != false => {
            r.answer(text(&row["text"]))
        }
        // Interactive runs may not emit a finish record. A tool call after
        // assistant prose means that prose was a progress update.
        "tool_call" | "interrupt" => r.clear_answer(),
        "model_call" if row["purpose"] != "compaction" => r.clear_answer(),
        "finish" | "turn_end" if !matches!(text(&row["status"]), "done" | "replied") => {
            r.clear_answer()
        }
        "finish" if r.get(r.turn).is_none_or(|x| x.answer.is_empty()) => {
            r.answer(text(&row["summary"]));
        }
        _ => (),
    }
}

fn message(r: &mut Reader, row: &Value, source: &Source) {
    match text(&row["type"]) {
        "session" => {
            r.identify(text(&row["id"]));
            return;
        }
        "message" | "user" | "assistant" => (),
        _ => return,
    }
    let id = text(&row["sessionId"]);
    if !id.is_empty() {
        // Claude subagent records carry their parent sessionId.
        let stem = source
            .path
            .file_stem()
            .and_then(|v| v.to_str())
            .unwrap_or("");
        r.identify(if stem.starts_with("agent-") { stem } else { id });
    }
    if row["isMeta"] == true {
        return;
    }
    let m = &row["message"];
    match text(&m["role"]) {
        "user"
            if !array(&m["content"])
                .iter()
                .any(|b| b["type"] == "tool_result") =>
        {
            r.begin(&row["timestamp"]);
            if row["isCompactSummary"] != true && m["isMeta"] != true {
                question(r, &m["content"]);
            }
        }
        "assistant" if row["isApiErrorMessage"] == true => r.clear_answer(),
        "assistant" => assistant(r, m),
        _ => (),
    }
}

pub(super) fn accept(r: &mut Reader, row: &Value, source: &Source) {
    match source.format.as_str() {
        "dsh" => dsh(r, row),
        "freehand" => freehand(r, row),
        "pi" | "claude" => message(r, row, source),
        "copilot" => {
            let d = &row["data"];
            match text(&row["type"]) {
                "session.start" => r.identify(text(&d["sessionId"])),
                "user.message" => {
                    r.begin(&row["timestamp"]);
                    if d["isMeta"] != true {
                        question(r, &d["content"]);
                    }
                }
                "assistant.message" => assistant(r, d),
                "tool.execution_start" | "session.error" | "abort" => r.clear_answer(),
                _ => (),
            }
        }
        _ => (),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn replay(format: &str, rows: &[Value]) -> Reader {
        let mut reader = Reader::default();
        let src = Source {
            path: "demo.jsonl".into(),
            agent: format.into(),
            format: format.into(),
            size: 0,
            mtime: 0.,
        };
        for row in rows {
            accept(&mut reader, row, &src);
        }
        reader
    }
    fn check(reader: &Reader, turn: usize, question: &str, answer: &str) {
        let x = reader.get(turn).unwrap();
        assert_eq!((x.question.as_str(), x.answer.as_str()), (question, answer));
    }

    #[test]
    fn deepseek_skips_seeded_content_and_counts_explicit_turns() {
        let r = replay(
            "dsh",
            &[
                json!({"type":"session","id":"child","isSeeded":true}),
                json!({"type":"turn/start"}),
                json!({"type":"user/message","data":{"content":"parent"}}),
                json!({"type":"session/end-seed","data":{"inherited":true}}),
                json!({"type":"turn/start"}),
                json!({"type":"user/message","data":{"source":{"kind":"hook"},"content":"injected"}}),
                json!({"type":"user/message","data":{"source":{"kind":"user"},"content":[{"type":"text","text":"问题一"}]}}),
                json!({"type":"assistant/message","data":{"message":{"content":[{"type":"text","text":"progress"},{"type":"tool-call","arguments":"private"}]}}}),
                json!({"type":"tool/result","data":{"message":{"content":[{"type":"text","text":"tool result"}]}}}),
                json!({"type":"assistant/message","data":{"stream":[{"type":"finish","reason":{"kind":"stop"}}],"message":{"role":"assistant","content":[{"type":"reasoning","text":"private"},{"type":"text","text":"答一"}]}}}),
                json!({"type":"turn/end","data":{"reason":{"kind":"completed"}}}),
                json!({"type":"turn/start"}),
                json!({"type":"user/message","data":{"content":"问题二"}}),
                json!({"type":"assistant/message","data":{"message":{"content":"partial"}}}),
                json!({"type":"turn/end","data":{"reason":{"kind":"aborted"}}}),
            ],
        );
        assert_eq!(r.turn, 2);
        check(&r, 1, "问题一", "答一");
        check(&r, 2, "问题二", "");
    }

    #[test]
    fn freehand_distinguishes_progress_interactive_and_headless_replies() {
        let r = replay(
            "freehand",
            &[
                json!({"kind":"user","text":"Q1"}),
                json!({"kind":"assistant","text":"progress"}),
                json!({"kind":"tool_call","tool":"read"}),
                json!({"kind":"tool_result","result":"private"}),
                json!({"kind":"user","text":"Q2"}),
                json!({"kind":"reasoning","text":"private"}),
                json!({"kind":"assistant","text":"full answer"}),
                json!({"kind":"finish","status":"done","summary":"truncated"}),
                json!({"kind":"user","text":"Q3"}),
                json!({"kind":"assistant","text":"interactive"}),
                json!({"kind":"user","text":"Q4"}),
                json!({"kind":"assistant","text":"cancelled"}),
                json!({"kind":"interrupt"}),
            ],
        );
        assert_eq!(r.turn, 4);
        check(&r, 1, "Q1", "");
        check(&r, 2, "Q2", "full answer");
        check(&r, 3, "Q3", "interactive");
        check(&r, 4, "Q4", "");
    }

    #[test]
    fn pi_style_blocks_never_expose_thinking_or_tool_results() {
        let r = replay(
            "pi",
            &[
                json!({"type":"session","id":"pi"}),
                json!({"type":"message","message":{"role":"user","content":[{"type":"text","text":"<skill>private</skill>"},{"type":"text","text":"请看图"},{"type":"image","data":"private"}]}}),
                json!({"type":"message","message":{"role":"assistant","stopReason":"toolUse","content":[{"type":"text","text":"progress"},{"type":"toolCall","name":"read"}]}}),
                json!({"type":"message","message":{"role":"toolResult","content":[{"type":"text","text":"private"}]}}),
                json!({"type":"message","message":{"role":"assistant","stopReason":"stop","content":[{"type":"thinking","text":"private"},{"type":"text","text":"图中有鸟"}]}}),
                json!({"type":"message","message":{"role":"user","content":"追问"}}),
                json!({"type":"message","message":{"role":"assistant","stopReason":"error","content":"private error"}}),
            ],
        );
        assert_eq!(r.turn, 2);
        check(&r, 1, "请看图", "图中有鸟");
        check(&r, 2, "追问", "");
    }

    #[test]
    fn mixed_visible_and_injected_text_uses_the_same_boundaries_as_codex() {
        let r = replay(
            "pi",
            &[
                json!({"type":"session","id":"mixed"}),
                json!({"type":"message","message":{"role":"user","content":[
                {"type":"text","text":"# AGENTS.md instructions\nprivate"},
                {"type":"text","text":"private","isMeta":true},
                {"type":"text","text":"<system-reminder>private</system-reminder>"},
                {"type":"text","text":"见到什么？"}]}}),
                json!({"type":"message","message":{"role":"assistant","stopReason":"stop","content":[
                {"type":"text","text":"<think>hidden analysis</think>画面上有小鸟。"},
                {"type":"text","text":"private","isMeta":true},
                {"type":"text","text":"背景是树林。"}]}}),
            ],
        );
        check(&r, 1, "见到什么？", "画面上有小鸟。\n背景是树林。");
    }

    #[test]
    fn claude_meta_and_mixed_tool_results_are_not_turns() {
        let r = replay(
            "claude",
            &[
                json!({"type":"user","sessionId":"claude","message":{"role":"user","content":"Q"}}),
                json!({"type":"user","isMeta":true,"message":{"role":"user","content":"private"}}),
                json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","input":"private"}]}}),
                json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"private"},{"type":"text","text":"private"}]}}),
                json!({"type":"assistant","message":{"role":"assistant","stop_reason":"end_turn","content":[{"type":"text","text":"A"}]}}),
            ],
        );
        assert_eq!(r.turn, 1);
        check(&r, 1, "Q", "A");
    }

    #[test]
    fn copilot_ignores_tool_requests_and_stream_fragments() {
        let r = replay(
            "copilot",
            &[
                json!({"type":"session.start","data":{"sessionId":"session"}}),
                json!({"type":"user.message","data":{"content":"Q1"}}),
                json!({"type":"assistant.message","data":{"toolRequests":[{"name":"x"}],"content":"work in progress"}}),
                json!({"type":"tool.execution_complete","data":{"content":"private"}}),
                json!({"type":"user.message","data":{"content":"Q2"}}),
                json!({"type":"assistant.message_delta","data":{"content":"private"}}),
                json!({"type":"assistant.message","data":{"reasoningText":"private","content":"A"}}),
            ],
        );
        assert_eq!(r.turn, 2);
        check(&r, 1, "Q1", "");
        check(&r, 2, "Q2", "A");
    }
}
