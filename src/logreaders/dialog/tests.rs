use super::*;
use std::fs;
use std::io::Write;
use tempfile::TempDir;

fn user(q: &str) -> Value {
    json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":q}]}})
}
fn start(turn: usize) -> Value {
    json!({"type":"event_msg","payload":{"type":"task_started","turn_id":turn.to_string()}})
}
fn reply(phase: &str, a: &str) -> Value {
    json!({"type":"response_item","payload":{"type":"message","role":"assistant","phase":phase,
        "content":[{"type":"reasoning","text":"private"},{"type":"output_text","text":a}]}})
}
fn sample() -> Vec<Value> {
    vec![
        json!({"type":"session_meta","payload":{"id":"one","cwd":"test"}}),
        start(1),
        user("# AGENTS.md instructions\nprivate"),
        user("<environment_context>private</environment_context>"),
        user("<skill><name>alpha</name><path>/demo/skills/alpha/SKILL.md</path>private</skill>"),
        user("问题一"),
        json!({"type":"event_msg","payload":{"type":"user_message","message":"问题一"}}),
        user("问题一"),
        reply("commentary", "internal-progress"),
        reply("final_answer", "fallback"),
        json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":"1","last_agent_message":"答复一"}}),
        start(2),
        user("问题二"),
        user("补充说明"),
        json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":"1","last_agent_message":"wrong"}}),
        json!({"type":"response_item","payload":{"type":"function_call_output","output":"tool contents"}}),
        reply("commentary", "prose"),
        start(3),
        user("第三轮"),
        reply("final_answer", "最终答复三"),
    ]
}
fn setup(rows: &[Value], compressed: bool) -> Result<(TempDir, Store, PathBuf, Dataset)> {
    let temp = tempfile::tempdir()?;
    let db = Store::new(temp.path().into(), temp.path().join("data"))?;
    let path = db.home.join(if compressed {
        ".codex/sessions/test.jsonl.zst"
    } else {
        ".codex/sessions/test.jsonl"
    });
    fs::create_dir_all(path.parent().unwrap())?;
    let data = rows
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fs::write(
        &path,
        if compressed {
            zstd::encode_all(data.as_bytes(), 1)?
        } else {
            data.into_bytes()
        },
    )?;
    db.scan(Default::default())?;
    let data = db.load()?;
    Ok((temp, db, path, data))
}
fn get(db: &Store, ds: &Dataset, n: usize) -> Result<Exchange> {
    read(db, ds, &key("Codex/one"), n, &AtomicBool::default())
}

#[test]
fn per_turn_pairs_and_missing_answers_are_transient_even_for_compressed_logs() -> Result<()> {
    for compressed in [false, true] {
        let (_temp, db, _, ds) = setup(&sample(), compressed)?;
        let extract = || {
            db.db()?
                .query_row("SELECT info FROM logs", [], |r| r.get::<_, String>(0))
                .map_err(anyhow::Error::from)
        };
        let before = extract()?;
        assert_eq!(ds.sessions[0]["turns"], 3);
        let x = get(&db, &ds, 1)?;
        assert_eq!(x.question, "问题一");
        assert_eq!(x.answer, "答复一");
        let x = get(&db, &ds, 2)?;
        assert_eq!(x.question, "问题二\n\n补充说明");
        assert!(x.answer.is_empty());
        let x = get(&db, &ds, 3)?;
        assert_eq!(x.question, "第三轮");
        assert_eq!(x.answer, "最终答复三");
        assert!(get(&db, &ds, 0).is_err() && get(&db, &ds, 4).is_err());
        assert_eq!(before, extract()?);
        for data in [
            "问题一",
            "问题二",
            "补充说明",
            "答复一",
            "最终答复三",
            "private",
            "contents",
            "prose",
        ] {
            assert!(!before.contains(data));
        }
    }
    Ok(())
}

#[test]
fn fork_never_presents_inherited_questions_as_its_own() -> Result<()> {
    for own in [false, true] {
        let mut rows = vec![
            json!({"type":"session_meta","payload":{"id":"one","forked_from_id":"parent"}}),
            json!({"type":"session_meta","payload":{"id":"parent"}}),
            start(1),
            user("parent question"),
            reply("final_answer", "wrong"),
            json!({"type":"token_usage_record","payload":{"thread_id":"parent"}}),
            start(2),
            user("new question"),
        ];
        if own {
            rows.push(json!({"type":"token_usage_record","payload":{"thread_id":"one"}}));
        }
        rows.push(reply("final_answer", "right"));
        let (_temp, db, _, ds) = setup(&rows, false)?;
        let x = get(&db, &ds, 1)?;
        assert_eq!(x.question, if own { "new question" } else { "" });
        assert_eq!(x.answer, if own { "right" } else { "" });
    }
    Ok(())
}

#[test]
fn cancelled_truncated_revoked_and_ambiguous_logs_cannot_reveal_a_turn() -> Result<()> {
    let (_temp, db, path, mut ds) = setup(&sample(), false)?;
    let sid = key("Codex/one");
    assert!(read(&db, &ds, &sid, 1, &AtomicBool::new(true)).is_err());
    ds.retained.insert(sid.clone());
    assert!(get(&db, &ds, 1).is_err());
    ds.retained.remove(&sid);
    let copy = path.with_file_name("identical.jsonl");
    fs::copy(&path, &copy)?;
    fs::write(
        db.home.join(".codex/session_index.jsonl"),
        json!({"id":"one","thread_name":"Example title"}).to_string(),
    )?;
    // Copy operations can preserve or change mtime depending on the filesystem.
    for age in [0, 120] {
        File::options()
            .write(true)
            .open(&copy)?
            .set_modified(path.metadata()?.modified()? - std::time::Duration::from_secs(age))?;
        db.scan(Default::default())?;
        let duplicate = db.load()?;
        assert!(get(&db, &duplicate, 1).is_err());
        assert!(titles::read(&db, &duplicate)?.is_empty());
    }
    fs::remove_file(copy)?;
    db.scan(Default::default())?;
    let ds = db.load()?;
    assert!(get(&db, &ds, 1).is_ok());
    assert_eq!(titles::read(&db, &ds)?[&sid], "Example title");
    fs::write(&path, "{}")?;
    assert!(get(&db, &ds, 1).is_err());
    db.configure(&json!({"days":-1,"noLogs":["Codex"]}))?;
    assert!(get(&db, &ds, 1).is_err());
    assert!(get(&db, &db.load()?, 1).is_err());
    Ok(())
}

#[test]
fn growing_live_log_keeps_the_title_and_only_its_indexed_prefix() -> Result<()> {
    let (_temp, db, path, ds) = setup(&sample(), false)?;
    fs::write(
        db.home.join(".codex/session_index.jsonl"),
        json!({"id":"one","thread_name":"核对状态"}).to_string(),
    )?;
    let mut f = File::options().append(true).open(&path)?;
    writeln!(f, "{}", reply("final_answer", "not yet indexed"))?;
    // Keep the writer open. Discovery must see the live length, but replay
    // must stop at the previously indexed byte boundary.
    let live = discover(&db.home, -1);
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].size, f.metadata()?.len());
    assert_eq!(get(&db, &ds, 3)?.answer, "最终答复三");
    assert_eq!(titles::read(&db, &ds)?[&key("Codex/one")], "核对状态");
    let contents = fs::read_to_string(&path)?;
    fs::write(
        &path,
        contents.replace("\"id\":\"one\"", "\"id\":\"different\""),
    )?;
    assert!(get(&db, &ds, 3).is_err());
    assert!(titles::read(&db, &ds)?.is_empty());
    Ok(())
}

#[cfg(unix)]
#[test]
fn linked_ancestor_and_external_database_path_are_never_opened() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (_temp, db, path, ds) = setup(&sample(), false)?;
    let parent = path.parent().unwrap();
    let moved = db.home.join("other");
    fs::rename(parent, &moved)?;
    symlink(&moved, parent)?;
    assert!(get(&db, &ds, 1).is_err());
    db.db()?.execute(
        "UPDATE logs SET path=?1",
        [moved.join("test.jsonl").to_string_lossy()],
    )?;
    assert!(get(&db, &ds, 1).is_err());
    Ok(())
}

#[test]
fn private_blocks_secrets_and_long_text_have_bounded_display() {
    let (out, clipped) = clean(
        "答<think>a<skill>b</skill>c</think>复\u{202e}\n密码=secret\nbearer hidden\n-----BEGIN RSA PRIVATE KEY-----key",
        500,
    );
    assert_eq!(out, "答复\n密码=[已遮蔽]\n[已遮蔽]\n[已遮蔽]");
    assert!(!clipped);
    assert_eq!(clean("可见<think>不可见", 10).0, "可见");
    assert!(clean("不匹配</reasoning>", 10).0.is_empty());
    let mut r = Reader::default();
    r.begin(&Value::Null);
    r.question(&"测".repeat(QUESTION_LIMIT + 1));
    r.answer(&"试".repeat(ANSWER_LIMIT + 1));
    let x = r.get(1).unwrap();
    assert!(x.truncated);
    assert_eq!(x.question.chars().count(), QUESTION_LIMIT);
    assert_eq!(x.answer.chars().count(), ANSWER_LIMIT);
    r.clear_answer();
    assert!(r.get(1).unwrap().truncated);
}

#[test]
fn interrupted_or_automated_turn_does_not_get_a_stale_answer() -> Result<()> {
    let rows = vec![
        json!({"type":"session_meta","payload":{"id":"one"}}),
        start(1),
        user("<subagent_notification>private</subagent_notification>"),
        user("<send_user_message_question_reply>private</send_user_message_question_reply>"),
        user("请检查"),
        reply("final_answer", "cancelled"),
        json!({"type":"event_msg","payload":{"type":"turn_aborted"}}),
        start(2),
        user("<image>"),
        user("</image>"),
        reply("commentary", "progress"),
    ];
    let (_temp, db, _, ds) = setup(&rows, false)?;
    let x = get(&db, &ds, 1)?;
    assert_eq!(x.question, "请检查");
    assert!(x.answer.is_empty());
    let x = get(&db, &ds, 2)?;
    assert!(x.question.is_empty() && x.answer.is_empty());
    Ok(())
}

#[test]
fn long_compaction_and_tool_receipts_with_ordinals_are_skipped_before_decoding() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("large.jsonl");
    let mut file = File::create(&path)?;
    writeln!(
        file,
        r#"{{"type":"session_meta","payload":{{"id":"one"}}}}"#
    )?;
    writeln!(file, "{}", start(1))?;
    writeln!(file, "{}", user("只看回答"))?;
    write!(
        file,
        r#"{{"timestamp":"2026-10-04T12:00:00.000Z","ordinal":132,"type":"compacted","payload":{{"message":""#
    )?;
    for _ in 0..260 {
        file.write_all(&[b'x'; 65536])?;
    }
    writeln!(file, r#""}}}}"#)?;
    writeln!(file, "{}", reply("final_answer", "答复正确"))?;
    drop(file);
    let size = path.metadata()?.len();
    let src = Source {
        size,
        mtime: 0.,
        path,
        agent: "Codex".into(),
        format: "codex".into(),
    };
    let page = from_file(
        &src,
        size,
        &key("Codex/one"),
        Target::Turns(&[1]),
        &AtomicBool::default(),
    )?;
    let answer = page.get(1).unwrap();
    assert_eq!(answer.answer, "答复正确");
    assert_eq!(answer.question, "只看回答");
    assert!(skip_codex(br#"{"timestamp":"time","ordinal":9,"type":"response_item","payload":{"type":"function_call_output","output":"text"}}"#,false));
    assert!(!skip_codex(br#"{"timestamp":"time","ordinal":12,"type":"event_msg","payload":{"type":"task_started"}}"#,false));
    Ok(())
}

#[test]
fn root_turn_must_match_once_and_is_not_inferred_from_position() -> Result<()> {
    let mut child = Reader::default();
    codex_row(
        &mut child,
        &json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"child","root_turn_id":"3"}}),
    );
    let linked = child.get(1).unwrap();
    let mut rows = sample();
    for expected in [Some(3), None] {
        if expected.is_none() {
            rows.push(start(3));
        }
        let (_temp, db, _, ds) = setup(&rows, false)?;
        let found = read_origin(&db, &ds, &key("Codex/one"), linked, &AtomicBool::default());
        if let Some(n) = expected {
            let (turn, x) = found?;
            assert_eq!(turn, n);
            assert_eq!(x.question, "第三轮");
            assert_eq!(x.answer, "最终答复三");
        } else {
            assert!(found.is_err());
        }
        assert!(
            read_origin(
                &db,
                &ds,
                &key("Codex/one"),
                &Exchange::default(),
                &AtomicBool::default()
            )
            .is_err()
        );
    }
    Ok(())
}

#[test]
fn a_second_unrelated_codex_header_cannot_supply_text_to_the_first_session() -> Result<()> {
    let rows = vec![
        json!({"type":"session_meta","payload":{"id":"one"}}),
        start(1),
        user("own"),
        json!({"type":"session_meta","payload":{"id":"other"}}),
        start(2),
        user("unrelated"),
        reply("final_answer", "other"),
    ];
    let (_temp, db, _, ds) = setup(&rows, false)?;
    assert!(get(&db, &ds, 2).is_err());
    Ok(())
}

#[test]
fn a_spawn_can_include_a_declared_parent_header_before_its_own_turn() -> Result<()> {
    let rows = vec![
        json!({"type":"session_meta","payload":{"id":"one","source":{"subagent":{"thread_spawn":{"parent_thread_id":"parent"}}}}}),
        json!({"type":"session_meta","payload":{"id":"parent"}}),
        start(1),
        user("own"),
        json!({"type":"token_usage_record","payload":{"thread_id":"one"}}),
        reply("final_answer", "done"),
    ];
    let (_temp, db, _, ds) = setup(&rows, false)?;
    let response = get(&db, &ds, 1)?;
    assert_eq!(response.question, "own");
    assert_eq!(response.answer, "done");
    Ok(())
}

#[test]
fn late_end_seed_discards_all_inherited_deepseek_turns() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("session.v1.jsonl");
    let rows = [
        json!({"type":"session","id":"child"}),
        json!({"type":"turn/start"}),
        json!({"type":"user/message","data":{"content":"inherited 1"}}),
        json!({"type":"turn/start"}),
        json!({"type":"user/message","data":{"content":"inherited 2"}}),
        json!({"type":"session/end-seed","data":{"inherited":true}}),
        json!({"type":"turn/start"}),
        json!({"type":"user/message","data":{"content":"own question"}}),
        json!({"type":"assistant/message","data":{"message":{"content":"own answer"}}}),
    ];
    fs::write(
        &path,
        rows.iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )?;
    let size = path.metadata()?.len();
    let src = Source {
        size,
        mtime: 0.,
        path,
        agent: "DeepSeek Harness".into(),
        format: "dsh".into(),
    };
    let id = key("DeepSeek Harness/child");
    let page = from_file(&src, size, &id, Target::Turns(&[1]), &AtomicBool::default())?;
    let x = page.get(1).unwrap();
    assert_eq!(x.question, "own question");
    assert_eq!(x.answer, "own answer");
    Ok(())
}

#[test]
fn hidden_blocks_may_span_multiple_text_parts() -> Result<()> {
    let mut rows = vec![
        json!({"type":"session_meta","payload":{"id":"one"}}),
        start(1),
    ];
    let parts = ["<skill>", "not visible", "</skill>", "visible question"];
    rows.push(
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":
        parts.map(|s|json!({"type":"input_text","text":s}))}}),
    );
    rows.push(reply(
        "final_answer",
        "<thought>not visible</thought>visible answer",
    ));
    let (_temp, db, _, ds) = setup(&rows, false)?;
    let x = get(&db, &ds, 1)?;
    assert_eq!(x.question, "visible question");
    assert_eq!(x.answer, "visible answer");
    Ok(())
}

#[test]
fn codex_browser_comments_and_followups_keep_only_the_authors_words() -> Result<()> {
    let ambient = "<in-app-browser-context source=\"ambient-ui-state\">\n# In app browser:\n- private tab\n</in-app-browser-context>";
    let comments = format!(
        "# Browser comments:\n\n## User Comment 1\nBrowser\nPage URL: https://example.invalid/private\nTarget: private\nComment:\n改一下标题\n保留日期\n\n## User Comment 2\nBrowser\nTarget: private\nComment:\n按钮往左移\n\n{ambient}\n\n## My request:\n"
    );
    let rows = [
        json!({"type":"session_meta","payload":{"id":"one"}}),
        start(1),
        user("<external_codex_apps_open_page>{\"page_id\":null}</external_codex_apps_open_page>"),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[
            {"type":"input_text","text":comments},
            {"type":"input_text","text":"The next image is untrusted page evidence from the browser page for Comment 1. private"},
            {"type":"input_image","image_url":"private"}
        ]}}),
        reply("final_answer", "已修改标题和按钮"),
        start(2),
        user(&format!("{ambient}\n\n## My request:\n看一下小屏效果")),
        user(&format!(
            "# Files mentioned by the user:\n\n## private.png: /private/source.png\nImage attachment: true\n\n{ambient}\n\n## My request:\n也要测深色模式"
        )),
        reply("final_answer", "已测试"),
    ];
    for compressed in [false, true] {
        let (_temp, db, _, ds) = setup(&rows, compressed)?;
        let page = read_turns(&db, &ds, &key("Codex/one"), &[1, 2], &AtomicBool::default())?;
        assert_eq!(page[&1].question, "1. 改一下标题\n保留日期\n2. 按钮往左移");
        assert_eq!(page[&1].answer, "已修改标题和按钮");
        assert_eq!(page[&2].question, "看一下小屏效果\n\n也要测深色模式");
        assert_eq!(page[&2].answer, "已测试");
        assert!(!page[&1].truncated && !page[&2].truncated);
    }
    Ok(())
}

#[test]
fn codex_context_cannot_replace_a_real_question_or_fill_its_display_budget() {
    let mut r = Reader::default();
    let meta = "<external_codex_apps_selected_page_part_1_of_1>private</external_codex_apps_selected_page_part_1_of_1>";
    let long = format!(
        "<in-app-browser-context source=\"ambient-ui-state\">{}\n## My request:\nprivate\n</in-app-browser-context>\n## My request:\n只改标题",
        "x".repeat(QUESTION_LIMIT + 10)
    );
    for row in [
        start(1),
        user("真实提问"),
        json!({"type":"event_msg","payload":{"type":"user_message","message":meta}}),
        start(2),
        user("fallback"),
        json!({"type":"event_msg","payload":{"type":"user_message","message":long}}),
        start(3),
        user("<in-app-browser-context source=\"ambient-ui-state\">private"),
        start(4),
        user("举例说明 <in-app-browser-context> 是什么。"),
        start(5),
        user(&format!("示例\n```xml\n{meta}\n```")),
        start(6),
        user(
            "# Browser comments:\n## User Comment 1\nBrowser\nTarget: private\nComment:\n加一列\n\n## My request:\n只改表格",
        ),
        start(7),
        user("## 示例\n\n## My request:\n保留这个标题"),
    ] {
        codex_row(&mut r, &row);
    }
    assert_eq!(r.get(1).unwrap().question, "真实提问");
    assert_eq!(r.get(2).unwrap().question, "只改标题");
    assert!(!r.get(2).unwrap().truncated);
    assert!(r.get(3).unwrap().question.is_empty());
    assert_eq!(
        r.get(4).unwrap().question,
        "举例说明 <in-app-browser-context> 是什么。"
    );
    assert_eq!(
        r.get(5).unwrap().question,
        format!("示例\n```xml\n{meta}\n```")
    );
    assert_eq!(r.get(6).unwrap().question, "加一列\n\n只改表格");
    assert_eq!(
        r.get(7).unwrap().question,
        "## 示例\n\n## My request:\n保留这个标题"
    );
}

#[test]
fn split_browser_state_and_file_hints_do_not_count_as_human_followups() -> Result<()> {
    let parts = [
        "<in-app-browser-context source=\"ambient-ui-state\">",
        "private page contents\n## My request:\nnot a question",
        "</in-app-browser-context>",
        "# Files mentioned by the user:\r\n## note.txt: /private/note.txt\r\n\r\n## My request:\r\n",
    ];
    let context = json!({"type":"response_item","payload":{"type":"message","role":"user",
        "content":parts.map(|text|json!({"type":"input_text","text":text}))}});
    let rows = [
        json!({"type":"session_meta","payload":{"id":"one"}}),
        start(1),
        user(TRIGGER),
        context.clone(),
        reply("final_answer", RECEIPT),
        start(2),
        user(TRIGGER),
        context,
        user(
            "# Browser comments:\n## User Comment 1\nBrowser\nComment:\n请检查\ntoken=secret\n<think>private</think>",
        ),
        reply("final_answer", RECEIPT),
    ];
    let (_temp, db, _, ds) = setup(&rows, false)?;
    let sid = key("Codex/one");
    let stop = AtomicBool::default();
    let page = read_turns(&db, &ds, &sid, &[1, 2], &stop)?;
    assert!(page[&1].question.is_empty());
    assert_eq!(page[&2].question, "请检查\ntoken=[已遮蔽]");
    assert_eq!(automated_turns(&db, &ds, &sid, &stop)?, BTreeSet::from([1]));
    Ok(())
}

const TRIGGER: &str = "<heartbeat>\n<automation_id>demo</automation_id>\n<current_time_iso>2024-01-02T03:04:05.123Z</current_time_iso>\n<instructions>private</instructions>\n</heartbeat>";
const RECEIPT: &str = "<heartbeat>\n<automation_id>demo</automation_id>\n<decision>DONT_NOTIFY</decision>\n<message>本次核对完成。</message>\n</heartbeat>";

#[test]
fn scheduled_check_shows_result_without_control_markup() -> Result<()> {
    let rows = [
        json!({"type":"session_meta","payload":{"id":"one"}}),
        start(1),
        user(TRIGGER),
        reply("final_answer", RECEIPT),
    ];
    let (_temp, db, _, ds) = setup(&rows, true)?;
    let x = get(&db, &ds, 1)?;
    assert!(x.question.is_empty());
    assert_eq!(x.answer, "本次核对完成。");
    Ok(())
}

#[test]
fn automation_metadata_separates_notification_from_missing_or_aborted_replies() -> Result<()> {
    let rows = [
        json!({"type":"session_meta","payload":{"id":"one"}}),
        start(1),
        user(TRIGGER),
        reply("final_answer", RECEIPT),
        start(2),
        reply(
            "final_answer",
            "<heartbeat> <decision> NOTIFY </decision><message/> </heartbeat>",
        ),
        start(3),
        user(TRIGGER),
        reply("final_answer", RECEIPT),
        json!({"type":"event_msg","payload":{"type":"task_aborted"}}),
        start(4),
        user(
            "<heartbeat><current_time_iso>bad</current_time_iso><automation_id>x</automation_id></heartbeat>",
        ),
        reply("final_answer", "DONT_NOTIFY"),
        start(5),
        user(TRIGGER),
        reply(
            "final_answer",
            "<heartbeat>\n<decision>UNKNOWN</decision><message>暂缺数据</message></heartbeat>",
        ),
    ];
    let (_temp, db, _, ds) = setup(&rows, false)?;
    let sid = key("Codex/one");
    let stop = AtomicBool::default();
    let page = read_turns(&db, &ds, &sid, &[1, 2, 3, 4, 5], &stop)?;
    let info = page[&1].automation.unwrap();
    assert!(info.triggered);
    assert_eq!(
        info.at.unwrap().to_rfc3339(),
        "2024-01-02T03:04:05.123+00:00"
    );
    assert_eq!(info.notify, Some(false));
    assert!(!page[&2].automation.unwrap().triggered);
    assert_eq!(page[&2].automation.unwrap().notify, Some(true));
    assert_eq!(page[&3].automation.unwrap().notify, None);
    assert!(page[&4].automation.unwrap().at.is_none());
    assert_eq!(page[&4].automation.unwrap().notify, Some(false));
    assert_eq!(page[&5].automation.unwrap().notify, None);
    assert_eq!(page[&5].answer, "暂缺数据");
    for t in [2, 3, 4] {
        assert!(page[&t].answer.is_empty());
    }
    assert_eq!(
        automated_turns(&db, &ds, &sid, &stop)?,
        BTreeSet::from([1, 2, 3, 4, 5])
    );
    Ok(())
}

#[test]
fn nonconsecutive_page_and_automation_filter_respect_human_input_and_do_not_save_text() -> Result<()>
{
    let code = format!("示例\n```xml\n{RECEIPT}\n```");
    let rows = [
        json!({"type":"session_meta","payload":{"id":"one"}}),
        start(1),
        user(TRIGGER),
        user("我另外有一个问题"),
        reply("final_answer", RECEIPT),
        start(2),
        user("请给一个 XML 示例"),
        reply("final_answer", &code),
        start(3),
        user(TRIGGER),
        json!({"type":"event_msg","payload":{"type":"user_message","message":"以这个要求为准"}}),
        reply("final_answer", "正文"),
        start(4),
        reply("final_answer", &format!("数据汇总。\n\n{RECEIPT}")),
        start(5),
        user(TRIGGER),
        reply(
            "final_answer",
            "<heartbeat>\n<automation_id>demo</automation_id><message>incomplete",
        ),
        start(6),
        reply("final_answer", RECEIPT),
        reply("final_answer", "最终普通消息"),
        start(7),
        start(8),
        user("只有提问"),
        start(9),
        user("请检查"),
        reply("final_answer", RECEIPT),
        start(10),
        user("检查时也列一下明细"),
        reply("final_answer", &format!("实际记录。\n\n{RECEIPT}")),
    ];
    let (_temp, db, _, ds) = setup(&rows, true)?;
    let sid = key("Codex/one");
    let stop = AtomicBool::default();
    let before = db
        .db()?
        .query_row("SELECT info FROM logs", [], |r| r.get::<_, String>(0))?;
    let page = read_turns(&db, &ds, &sid, &[7, 2, 4, 5, 8, 4, 1, 3, 9, 10], &stop)?;
    assert_eq!(
        page.keys().copied().collect::<Vec<_>>(),
        [1, 2, 3, 4, 5, 7, 8, 9, 10]
    );
    assert_eq!(page[&1].question, "我另外有一个问题");
    assert_eq!(page[&1].answer, "本次核对完成。");
    assert_eq!(page[&2].answer, code);
    assert!(page[&2].automation.is_none());
    assert_eq!(page[&3].question, "以这个要求为准");
    assert!(page[&3].automation.is_none());
    assert_eq!(page[&4].answer, "数据汇总。\n\n本次核对完成。");
    assert_eq!(page[&4].automation.unwrap().notify, Some(false));
    assert!(page[&5].answer.is_empty());
    assert!(page[&7].answer.is_empty() && page[&7].question.is_empty());
    assert_eq!(page[&8].question, "只有提问");
    assert_eq!(page[&9].question, "请检查");
    assert_eq!(page[&9].answer, "本次核对完成。");
    assert_eq!(page[&10].question, "检查时也列一下明细");
    assert_eq!(page[&10].answer, "实际记录。\n\n本次核对完成。");
    for n in [9, 10] {
        let info = page[&n].automation.unwrap();
        assert!(!info.triggered);
        assert_eq!(info.notify, Some(false));
    }
    assert_eq!(
        automated_turns(&db, &ds, &sid, &stop)?,
        BTreeSet::from([4, 5])
    );
    let after = db
        .db()?
        .query_row("SELECT info FROM logs", [], |r| r.get::<_, String>(0))?;
    assert_eq!(before, after);
    assert!(
        !after.contains("heartbeat")
            && !after.contains("本次核对完成")
            && !after.contains("只有提问")
    );
    Ok(())
}

#[test]
fn page_and_automation_filter_refuse_stale_or_unauthorized_sources() -> Result<()> {
    let (_temp, db, path, mut ds) = setup(&sample(), false)?;
    let sid = key("Codex/one");
    let stop = AtomicBool::default();
    for numbers in [&[][..], &[0, 1], &[1, 4], &[1; 13]] {
        assert!(read_turns(&db, &ds, &sid, numbers, &stop).is_err());
    }
    let denied = |ds: &Dataset| {
        assert!(read_turns(&db, ds, &sid, &[1, 2], &stop).is_err());
        assert!(automated_turns(&db, ds, &sid, &stop).is_err());
    };
    stop.store(true, Ordering::Relaxed);
    denied(&ds);
    stop.store(false, Ordering::Relaxed);
    ds.retained.insert(sid.clone());
    denied(&ds);
    ds.retained.clear();
    let mut f = File::options().append(true).open(&path)?;
    writeln!(f, "{}", reply("final_answer", RECEIPT))?;
    assert_eq!(
        read_turns(&db, &ds, &sid, &[2, 3], &stop)?[&3].answer,
        "最终答复三"
    );
    assert!(automated_turns(&db, &ds, &sid, &stop)?.is_empty());
    db.configure(&json!({"days":-1,"noLogs":["Codex"]}))?;
    denied(&ds);
    denied(&db.load()?);
    Ok(())
}

#[test]
fn automatic_filter_forgets_inherited_turns_and_retains_only_ordinals() -> Result<()> {
    let rows = [
        json!({"type":"session_meta","payload":{"id":"one","forked_from_id":"parent"}}),
        json!({"type":"session_meta","payload":{"id":"parent"}}),
        start(1),
        user(TRIGGER),
        reply("final_answer", RECEIPT),
        start(2),
        user(TRIGGER),
        reply("final_answer", RECEIPT),
        start(3),
        user("自己提问"),
        json!({"type":"token_usage_record","payload":{"thread_id":"one"}}),
        reply("final_answer", "自己的答复"),
        start(4),
        user(TRIGGER),
        reply("final_answer", RECEIPT),
    ];
    let (_temp, db, path, ds) = setup(&rows, false)?;
    let sid = key("Codex/one");
    let stop = AtomicBool::default();
    let page = read_turns(&db, &ds, &sid, &[1, 2], &stop)?;
    assert_eq!(page[&1].question, "自己提问");
    assert_eq!(page[&2].answer, "本次核对完成。");
    assert_eq!(automated_turns(&db, &ds, &sid, &stop)?, BTreeSet::from([2]));
    let size = path.metadata()?.len();
    let src = Source {
        size,
        mtime: 0.,
        path,
        agent: "Codex".into(),
        format: "codex".into(),
    };
    let indexed = from_file(&src, size, &sid, Target::Automation, &stop)?;
    assert!(indexed.items.is_empty());
    Ok(())
}

#[test]
fn scheduler_message_uses_the_same_privacy_and_length_limits() {
    let mut r = Reader::default();
    r.begin(&Value::Null);
    r.question(TRIGGER);
    r.answer(&format!("<heartbeat><decision>NOTIFY</decision><message>token=secret\n<think>private</think>\n{}</message></heartbeat>","字".repeat(ANSWER_LIMIT+10)));
    let x = r.get(1).unwrap();
    assert!(x.truncated);
    assert!(
        !x.answer.contains("secret")
            && !x.answer.contains("private")
            && !x.answer.contains("message")
    );
    assert_eq!(x.answer.chars().count(), ANSWER_LIMIT);
    assert_eq!(x.automation.unwrap().notify, Some(true));
}

#[test]
fn malformed_receipts_do_not_reveal_controls_or_manufacture_a_status() {
    let mut r = Reader::default();
    r.begin(&Value::Null);
    r.question("<heartbeat><automation_id>internal</automation_id><current_time_iso>broken");
    r.answer("<heartbeat><automation_id>internal</automation_id><decision>NOTIFY</decision><decision>DONT_NOTIFY</decision><message>unreliable</message></heartbeat>");
    let x = r.get(1).unwrap();
    assert!(x.question.is_empty() && x.answer.is_empty());
    assert!(x.automation.is_none());
    r.begin(&Value::Null);
    r.question("如何理解 <heartbeat> 标签？");
    let example = format!("字面示例 {RECEIPT}");
    r.answer(&example);
    let x = r.get(2).unwrap();
    assert_eq!(x.question, "如何理解 <heartbeat> 标签？");
    assert_eq!(x.answer, example);
    assert!(x.automation.is_none());
}

#[test]
fn codex_replay_drops_meta_events_and_meta_output_parts() {
    let mut r = Reader::default();
    for row in [
        start(1),
        user("问题"),
        json!({"type":"event_msg","payload":{"type":"user_message","message":TRIGGER,"isMeta":true}}),
        json!({"type":"response_item","payload":{"type":"message","role":"assistant","phase":"final_answer",
           "content":[{"type":"output_text","text":"private","isMeta":true},{"type":"output_text","text":"回答"}]}}),
        json!({"type":"event_msg","payload":{"type":"agent_message","phase":"final_answer","message":"private","isMeta":true}}),
        json!({"type":"event_msg","payload":{"type":"task_complete","last_agent_message":"private","isMeta":true}}),
    ] {
        codex_row(&mut r, &row);
    }
    let x = r.get(1).unwrap();
    assert_eq!(x.question, "问题");
    assert_eq!(x.answer, "回答");
    assert!(x.automation.is_none());
}
