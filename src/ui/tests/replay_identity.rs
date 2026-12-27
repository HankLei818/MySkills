use super::*;

fn transcript(id: &str, parent: &str, project: &str, skill: &str, time: i64) -> V {
    let mut row = json!({"agent":"Codex","model":"local","project":project,
        "id":id, "parent":parent, "time":time, "turns":2, "events":[], "stats":{}});
    if !skill.is_empty() {
        row["events"] = json!([{"skill":skill,"turn":1,"time":time,"kind":"read","model":"local"}]);
        row["stats"][skill] = json!({"read":true,"count":1,"turn":1});
    }
    row
}

fn replay_fixture() -> Result<Harness> {
    let mut h = Harness::new()?;
    let mut ds = h.app.db.load()?;
    ds.sessions = vec![
        transcript("a0a0a01", "d0d0d02", "new-chat", "query-plan", 1700000000),
        transcript("4040402", "d0d0d02", "new-chat", "read-doc", 1700000000),
        transcript("d0d0d02", "", "new-chat", "etl-review", 1700000000),
        transcript("9090903", "", "new-chat", "etl-review", 1700000000),
    ];
    h.app.load(ds);
    h.app.go(Page::Replay);
    h.app.nav.sid = "d0d0d02".into();
    Ok(h)
}

fn seen(frame: &FullOutput, s: &str) -> bool {
    frame
        .shapes
        .iter()
        .any(|sh| matches!(&sh.shape, Shape::Text(t) if t.galley.job.text.contains(s)))
}

#[test]
fn discard_settings_resumes_the_requested_history_entry() -> Result<()> {
    for back in [true, false] {
        let mut h = Harness::new()?;
        if !back {
            h.app.go(Page::Settings);
            h.wait_idle();
        }
        h.app.go(Page::Replay);
        h.app.nav.query = "alpha".into();
        h.app.nav.filter.clear();
        let sid = h.app.nav.sid.clone();
        if back {
            h.app.go(Page::Settings);
        } else {
            h.app.prev();
        }
        h.wait_idle();
        h.app.settings["days"] = json!(42);
        assert!(h.app.dirty());
        let navigate = |app: &mut App| if back { app.prev() } else { app.next() };
        navigate(&mut h.app);
        h.click_text("取消");
        assert!(h.app.dirty());
        assert_eq!(h.app.nav.page, Page::Settings);
        navigate(&mut h.app);
        h.click_text("放弃并离开");
        assert_eq!(h.app.nav.page, Page::Replay);
        assert_eq!(h.app.nav.sid, sid);
        assert_eq!(h.app.nav.query, "alpha");
        assert!(h.app.nav.filter.is_empty());
        assert!(!h.app.dirty());
        if back {
            h.app.next()
        } else {
            h.app.prev()
        }
        assert_eq!(h.app.nav.page, Page::Settings);
    }
    Ok(())
}

#[test]
fn reread_replaces_one_session_without_losing_navigation_or_showing_stale_answers() -> Result<()> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    h.app.go(Page::Replay);
    h.app.nav.query = "alpha".into();
    h.app.nav.filter.clear();
    let sid = h.app.nav.sid.clone();
    let history = h.app.back.len();
    let path = h
        .app
        .db
        .home
        .join(".freehand/sessions/test/log/journal.jsonl");
    h.app.replay.read_selected(&sid);
    h.settle();
    assert!(h.app.replay.answers_open());
    let log = fs::read_to_string(&path)?;
    fs::write(
        &path,
        log.replace("\"input_tokens\":10", "\"input_tokens\":20")
            .replace("REDACTED", "REVISED"),
    )?;
    h.click_text("重新读取");
    h.wait_idle();
    assert_eq!(h.app.nav.page, Page::Replay);
    assert_eq!(h.app.nav.sid, sid);
    assert_eq!(h.app.nav.query, "alpha");
    assert!(h.app.nav.filter.is_empty());
    assert_eq!(h.app.back.len(), history);
    assert_eq!(h.app.data.sessions[0]["tokens"], 24, "{:?}", h.app.notice);
    assert_eq!(h.app.data.sessions[0]["events"][0]["kind"], "inferred");
    assert!(h.app.replay.answers_open());
    let start = Instant::now();
    while !seen(&h.settle(), "REVISED") {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "new question missing"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    fs::remove_file(path)?;
    h.click_text("重新读取");
    h.wait_idle();
    assert!(!h.app.replay.answers_open());
    assert!(!seen(&h.settle(), "REVISED"));
    assert!(!h.app.names.titles.contains_key(&sid));
    Ok(())
}

#[test]
fn manual_rescan_keeps_the_replay_filter_selection_and_history() -> Result<()> {
    let mut h = Harness::new()?;
    h.app.go(Page::Replay);
    h.app.nav.query = "alpha".into();
    h.app.nav.filter.clear();
    h.settle();
    let sid = h.app.nav.sid.clone();
    assert!(!sid.is_empty());
    let history = h.app.back.len();
    h.app.scan();
    assert!(h.app.task.is_some());
    h.wait_idle();
    assert_eq!(h.app.nav.page, Page::Replay);
    assert_eq!(h.app.nav.sid, sid);
    assert_eq!(h.app.nav.query, "alpha");
    assert!(h.app.nav.filter.is_empty());
    assert_eq!(h.app.back.len(), history);
    Ok(())
}

#[test]
fn same_project_and_minute_show_distinct_stable_ids_without_reading_titles() -> Result<()> {
    let mut h = replay_fixture()?;
    for size in [vec2(1360., 868.), vec2(960., 660.)] {
        h.size = size;
        let frame = h.settle();
        assert!(seen(&frame, "#d0d0d0") && seen(&frame, "#909090"));
        assert!(seen(&frame, "按会话归组"));
        assert!(seen(&frame, "读取标题"));
    }
    Ok(())
}

#[test]
fn narrow_heading_keeps_the_entire_thread_switcher_on_screen() -> Result<()> {
    let mut h = replay_fixture()?;
    h.size = vec2(960., 660.);
    let mut ds = h.app.db.load()?;
    ds.sessions = h.app.data.sessions.clone();
    ds.sessions[2]["tokens"] = json!(123_456_789);
    ds.sessions[2]["model"] = json!("long-model-v2-with-many-settings");
    ds.sessions[2]["project"] = json!("项目特别长的名称-quick-worktree-演示");
    h.app.load(ds);
    h.app
        .set_titles([("d0d0d02".into(), "文档和审批流程的长标题".repeat(8))].into());
    let frame = h.settle();
    for needle in ["关联线程", "Token", "任务验收", "分析会话"] {
        let (shape, clip) = frame
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.job.text.contains(needle) => Some((t, shape.clip_rect)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {needle}"));
        let ink = shape.visual_bounding_rect();
        assert!(
            ink.right() <= clip.right() + 1. && ink.right() <= h.size.x && ink.height() < 24.,
            "{needle} ink={ink:?} clip={clip:?}"
        );
    }
    Ok(())
}

#[test]
fn clicking_a_group_and_child_keeps_selected_evidence_and_can_jump_back() -> Result<()> {
    let mut h = replay_fixture()?;
    h.app.set_titles(
        [
            ("d0d0d02".into(), "补齐字段".into()),
            ("a0a0a01".into(), "核实来源".into()),
            ("4040402".into(), "检查明细".into()),
            ("9090903".into(), "补齐字段".into()),
        ]
        .into(),
    );
    let closed = h.settle();
    assert!(seen(&closed, "补齐字段"));
    assert!(!seen(&closed, "核实来源"));
    h.click_text("补齐字段");
    assert_eq!(h.app.nav.open_thread, "d0d0d02");
    h.click_text("核实来源");
    assert_eq!(h.app.nav.sid, "a0a0a01");
    assert!(seen(&h.settle(), "query-plan"));
    h.click_text("主会话  ›  补齐字段   #d0d0d0");
    assert_eq!(h.app.nav.sid, "d0d0d02");
    h.click_text("按会话归组");
    assert!(h.app.nav.flat_threads);
    h.key(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(h.app.nav.sid, "4040402");
    h.app.nav.query = "#909090".into();
    h.settle();
    assert_eq!(h.app.nav.sid, "9090903");
    Ok(())
}

#[test]
fn replay_switcher_does_not_stack_glyphs_at_the_right_edge() -> Result<()> {
    let mut h = replay_fixture()?;
    let mut ds = h.app.db.load()?;
    ds.sessions = h.app.data.sessions.clone();
    ds.sessions[2]["tokens"] = json!(123_456_789);
    ds.sessions[2]["model"] = json!("test-model-x");
    ds.sessions[2]["project"] = json!("shop_ui");
    ds.sessions[2]["turns"] = json!(22);
    h.app.load(ds);
    h.app
        .set_titles([("d0d0d02".into(), "检查项目".into())].into());
    for width in [
        960., 980., 995., 1030., 1075., 1129., 1130., 1180., 1270., 1360.,
    ] {
        h.size = vec2(width, 660.);
        let frame = h.settle();
        let related = frame
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.job.text.contains("关联线程") => Some(t),
                _ => None,
            })
            .expect("missing menu");
        assert_eq!(related.galley.rows.len(), 1, "switcher wrapped at {width}");
        assert!(
            related.visual_bounding_rect().right() < width - 10.,
            "switcher clipped at {width}"
        );
    }
    Ok(())
}

#[test]
fn title_arrival_refreshes_active_query_and_respects_scoped_evidence_and_hiding() -> Result<()> {
    let mut h = replay_fixture()?;
    h.app.nav.query = "Q3 交付".into();
    assert!(seen(&h.settle(), "没有匹配的记录"));
    h.app.set_titles(
        [
            ("d0d0d02".to_owned(), "q3 交付".into()),
            ("a0a0a01".to_owned(), "来源核验".into()),
        ]
        .into(),
    );
    assert!(seen(&h.settle(), "3 / 4"));
    h.app.nav.mode = 1;
    h.app.nav.focus = "query-plan".into();
    h.app.nav.model = "local".into();
    assert!(seen(&h.settle(), "1 / 4"));
    assert_eq!(h.app.nav.sid, "a0a0a01");
    h.app.nav.model = "other".into();
    assert!(seen(&h.settle(), "没有匹配的记录"));
    h.app.nav.model.clear();
    h.app.nav.query = "来源核验".into();
    assert!(seen(&h.settle(), "1 / 4"));
    h.click_text("隐藏标题");
    assert!(h.app.names.titles.is_empty());
    assert!(seen(&h.settle(), "没有匹配的记录"));
    h.app.nav.query.clear();
    assert!(!seen(&h.settle(), "来源核验"));
    assert!(!seen(&h.settle(), "q3 交付"));
    Ok(())
}

#[test]
fn unrelated_threads_cycles_and_missing_parents_cannot_share_a_title() -> Result<()> {
    let mut h = replay_fixture()?;
    let mut ds = h.app.db.load()?;
    ds.sessions = h.app.data.sessions.clone();
    ds.sessions[0]["parent"] = json!("4040402");
    ds.sessions[1]["parent"] = json!("a0a0a01");
    ds.sessions.push(transcript(
        "orphan", "not-here", "new-chat", "alpha", 1700000000,
    ));
    let mut cross = transcript("cross", "d0d0d02", "new-chat", "alpha", 1700000000);
    cross["agent"] = json!("Pi");
    ds.sessions.push(cross);
    h.app.load(ds);
    for i in 0..h.app.data.sessions.len() {
        assert_eq!(h.app.threads.root(i), i);
    }
    h.app
        .set_titles([("d0d0d02".to_owned(), "父会话标题".into())].into());
    h.app.nav.query = "父会话标题".into();
    assert!(seen(&h.settle(), "1 / 6"));
    h.app.nav.filter = "子线程".into();
    assert!(seen(&h.settle(), "没有匹配的记录"));
    Ok(())
}

#[test]
fn no_scan_does_not_read_titles_until_requested_and_a_refresh_drops_stale_names() -> Result<()> {
    let mut h = Harness::new()?;
    let dir = h.app.db.home.join(".codex/sessions");
    fs::create_dir_all(&dir)?;
    fs::write(
        dir.join("main.jsonl"),
        json!({"type":"session_meta","payload":{"id":"sample"}}).to_string(),
    )?;
    fs::write(
        dir.parent().unwrap().join("session_index.jsonl"),
        json!({"id":"sample","thread_name":"仅在窗口内可见"}).to_string(),
    )?;
    h.app.db.scan(Default::default())?;
    h.app.reload();
    h.app.go(Page::Replay);
    h.app.nav.filter.clear();
    assert!(h.app.names.titles.is_empty());
    assert!(!seen(&h.settle(), "仅在窗口内可见"));
    h.click_text("读取标题");
    let start = Instant::now();
    while h.app.names.busy() && start.elapsed() < Duration::from_secs(4) {
        h.draw(vec![]);
        std::thread::sleep(Duration::from_millis(8));
    }
    assert!(seen(&h.settle(), "仅在窗口内可见"));
    assert!(
        !h.app
            .data
            .sessions
            .iter()
            .any(|row| row.to_string().contains("仅在窗口内可见"))
    );
    let mut config = h.app.data.config.clone();
    config["noLogs"] = json!(["Codex"]);
    h.app.db.scan_scope(Default::default(), &config, true)?;
    h.app.reload();
    assert!(!seen(&h.settle(), "仅在窗口内可见"));
    assert!(h.app.names.titles.is_empty());
    Ok(())
}

#[test]
fn recent_activity_wins_over_an_old_failure_and_an_empty_thread_is_findable() -> Result<()> {
    let mut h = Harness::new()?;
    let mut ds = h.app.db.load()?;
    let mut old = transcript("older", "", "work", "check", 100);
    old["events"] = V::Array(vec![
        json!({"skill":"check","turn":1,"kind":"requested","time":100,"failed":true});
        5
    ]);
    ds.sessions = vec![
        transcript("newest", "", "work", "clean", 300),
        transcript("untouched", "", "work", "", 200),
        old,
    ];
    h.app.load(ds);
    h.app.go(Page::Replay);
    h.settle();
    assert_eq!(h.app.nav.sid, "newest");
    h.app
        .set_titles([("untouched".into(), "第一次讨论".into())].into());
    h.app.nav.query = "第一次讨论".into();
    h.click_text("在全部会话中搜索");
    assert_eq!(h.app.nav.query, "第一次讨论");
    assert_eq!(h.app.nav.sid, "untouched");
    assert!(seen(&h.settle(), "这条线程没有可定位的技能事件"));
    Ok(())
}

#[test]
fn newer_child_stays_first_and_its_own_skill_labels_a_filtered_result() -> Result<()> {
    let mut h = replay_fixture()?;
    let mut ds = h.app.db.load()?;
    ds.sessions = vec![
        transcript("newchild", "parent", "new-chat", "query-plan", 1700200000),
        transcript("unrelated", "", "new-chat", "calendar", 1700100000),
        transcript("parent", "", "new-chat", "etl-review", 1700000000),
    ];
    ds.sessions[0]["events"][0]["failed"] = json!(true);
    h.app.load(ds);
    h.app.nav.sid = "unrelated".into();
    let out = h.settle();
    assert!(seen(&out, "1 次请求失败 · 后续未确认"));
    h.key(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(h.app.nav.sid, "newchild");
    h.app.nav.mode = 1;
    h.app.nav.focus = "query-plan".into();
    let frame = h.settle();
    assert!(frame.shapes.iter().any(|s|matches!(&s.shape, Shape::Text(t) if t.pos.x>200. && t.pos.x<495. && t.galley.job.text.contains("query-plan"))));
    assert!(!frame.shapes.iter().any(|s|matches!(&s.shape, Shape::Text(t) if t.pos.x>200. && t.pos.x<495. && t.galley.job.text.contains("etl-review"))));
    Ok(())
}

#[test]
fn colliding_short_ids_still_select_exactly_one_thread() -> Result<()> {
    let mut h = replay_fixture()?;
    let mut ds = h.app.db.load()?;
    ds.sessions = vec![
        transcript("aabbcc1", "", "new-chat", "review", 1700000000),
        transcript("aabbcc2", "", "new-chat", "review", 1700000000),
    ];
    h.app.load(ds);
    let frame = h.settle();
    assert!(seen(&frame, "#aabbcc1") && seen(&frame, "#aabbcc2"));
    h.app.nav.query = "#aabbcc2".into();
    assert!(seen(&h.settle(), "1 / 2"));
    assert_eq!(h.app.nav.sid, "aabbcc2");
    Ok(())
}

fn exchange_fixture(events: bool) -> Result<Harness> {
    let mut rows =
        vec![json!({"type":"session_meta","payload":{"id":"pair","cwd":"/projects/test-case"}})];
    for n in 1..=3 {
        rows.extend([
            json!({"type":"event_msg","payload":{"type":"task_started","turn_id":n.to_string()}}),
            json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":format!("核对第{n}份样例")}]}}),
            json!({"type":"response_item","payload":{"type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"private progress"}]}})
        ]);
        if events && n != 2 {
            rows.push(json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<skill><name>alpha</name><path>/demo/skills/alpha/SKILL.md</path>private body</skill>"}]}}));
        }
        rows.push(json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":n.to_string(),"last_agent_message":format!("第{n}份核对完成")}}));
    }
    open_exchange(&rows)
}

fn open_exchange(rows: &[V]) -> Result<Harness> {
    let mut h = Harness::new()?;
    let dir = h.app.db.home.join(".codex/sessions");
    fs::create_dir_all(&dir)?;
    fs::write(
        dir.join("sample.jsonl"),
        rows.iter().map(V::to_string).collect::<Vec<_>>().join("\n") + "\n",
    )?;
    h.app.db.scan(Default::default())?;
    h.app.reload();
    h.app.session(&catalog::key("Codex/pair"), "");
    Ok(h)
}

fn wait_for_text(h: &mut Harness, needle: &str) -> FullOutput {
    let start = Instant::now();
    loop {
        let frame = h.draw(vec![]);
        if seen(&frame, needle) {
            return frame;
        }
        assert!(
            !seen(&frame, "无法核对这页问答"),
            "failed to read synthetic exchange"
        );
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "timed out waiting for {needle}"
        );
        std::thread::sleep(Duration::from_millis(6));
    }
}

#[test]
fn replay_keeps_codex_browser_comments_and_requests_without_page_metadata() -> Result<()> {
    let user = |s: &str| json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":s}]}});
    let context =
        r#"<in-app-browser-context source="ambient-ui-state">hidden</in-app-browser-context>"#;
    let open = |request: &str| {
        open_exchange(&[
            json!({"type":"session_meta","payload":{"id":"pair","cwd":"/projects/test-case"}}),
            json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"1"}}),
            user(
                r#"<external_codex_apps_open_page>{"page_id":null}</external_codex_apps_open_page>"#,
            ),
            user(&format!(
                "# Browser comments:\n\n## User Comment 1\nBrowser\nPage URL: https://example.invalid/hidden\nTarget: \"hidden\"\nComment:\n修正标题\n\n{context}\n\n## My request:\n"
            )),
            user("<skill><name>alpha</name><path>/demo/skills/alpha/SKILL.md</path>body</skill>"),
            json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":"1","last_agent_message":"标题已更新"}}),
            json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"2"}}),
            json!({"type":"event_msg","payload":{"type":"user_message","message":format!("{context}\n\n## My request:\n{request}")}}),
            user("<skill><name>beta</name><path>/demo/skills/beta/SKILL.md</path>body</skill>"),
            json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":"2","last_agent_message":"第二轮答复"}}),
        ])
    };
    let check_metadata = |frame: &FullOutput| {
        for label in [
            "external_codex_apps_open_page",
            "Browser",
            "Page URL:",
            "Target:",
            "Comment:",
            "in-app-browser-context",
            "hidden",
            "My request:",
        ] {
            assert!(!seen(frame, label), "leaked {label}");
        }
    };
    let long = "真实问题\n检查首页\n检查列表\n检查详情\n核对页尾";
    for request in ["真实问题", long] {
        let mut h = open(request)?;
        h.size = vec2(1360., 1050.);
        h.click_text("显示问答");
        let mut frame = wait_for_text(&mut h, "标题已更新");
        check_metadata(&frame);
        if request == long {
            assert!(!seen(&frame, "核对页尾"));
            h.click_text("展开全文");
            frame = h.settle();
            check_metadata(&frame);
        }
        let mut lines = frame.shapes.iter().filter_map(|s| match &s.shape {
            Shape::Text(t) => Some(t.galley.text()),
            _ => None,
        });
        let turns = [
            ["修正标题", "alpha", "标题已更新"],
            [request, "beta", "第二轮答复"],
        ];
        for label in turns.into_iter().flatten() {
            assert!(
                lines.any(|s| s == label),
                "missing or out of order: {label}"
            );
        }
    }
    Ok(())
}

#[test]
fn local_turn_is_opt_in_and_follows_evidence_and_intervening_turns() -> Result<()> {
    let mut h = exchange_fixture(true)?;
    for size in [vec2(1360., 868.), vec2(960., 660.)] {
        h.size = size;
        let frame = h.settle();
        assert!(seen(&frame, "显示问答"));
        assert!(!seen(&frame, "核对第1份样例") && !h.app.replay.answers_open());
        h.click_text("显示问答");
        let first = wait_for_text(&mut h, "第1份核对完成");
        assert!(seen(&first, "核对第1份样例") && !seen(&first, "private"));
        assert!(h.label("逐轮对话").y < h.label("提问").y);
        assert!(h.label("提问").y < h.label("技能").y);
        assert!(h.label("技能").y < h.label("最终回答").y);
        h.click_text("下一轮");
        let mid = wait_for_text(&mut h, "第2份核对完成");
        assert!(seen(&mid, "本轮未记录技能事件") && seen(&mid, "第2份核对完成"));
        assert!(h.label("2").y < h.label("核对第2份样例").y);
        h.key(Key::ArrowRight, Modifiers::NONE);
        wait_for_text(&mut h, "第3份核对完成");
        assert!(h.label("3").y < h.label("核对第3份样例").y);
        h.click_text("上一轮");
        wait_for_text(&mut h, "核对第2份样例");
        h.key(Key::ArrowLeft, Modifiers::NONE);
        wait_for_text(&mut h, "核对第1份样例");
        assert!(h.label("1").y < h.label("核对第1份样例").y);
        h.click_text("隐藏问答");
        assert!(!h.app.replay.answers_open());
        assert!(!seen(&h.settle(), "核对第1份样例"));
    }
    Ok(())
}

#[test]
fn turn_without_any_skill_and_switches_clear_private_text() -> Result<()> {
    let mut h = exchange_fixture(false)?;
    let sid = h.app.nav.sid.clone();
    assert!(seen(&h.settle(), "这条线程没有可定位的技能事件"));
    h.click_text("显示问答");
    wait_for_text(&mut h, "第1份核对完成");
    h.click_text("下一轮");
    wait_for_text(&mut h, "第2份核对完成");
    let other = text(
        &h.app
            .data
            .sessions
            .iter()
            .find(|r| r["agent"] == "FreeHand")
            .unwrap()["id"],
    )
    .to_owned();
    h.app.session(&other, "");
    let frame = h.settle();
    assert!(!h.app.replay.answers_open());
    assert!(!seen(&frame, "核对第2份样例") && !seen(&frame, "REDACTED"));
    h.click_text("显示问答");
    let frame = wait_for_text(&mut h, "REDACTED");
    assert!(seen(&frame, "本轮未记录最终回答"));
    h.app.session(&sid, "");
    h.settle();
    assert!(!h.app.replay.answers_open());
    h.click_text("显示问答");
    wait_for_text(&mut h, "第1份核对完成");
    h.app.nav.query = "unmatched-secret".into();
    assert!(seen(&h.settle(), "没有匹配的记录") && !h.app.replay.answers_open());
    h.app.nav.query.clear();
    h.app.session(&sid, "");
    h.click_text("显示问答");
    h.app.go(Page::Library);
    h.settle();
    assert!(!h.app.replay.answers_open());
    h.app.session(&sid, "");
    assert!(!seen(&h.settle(), "核对第1份样例"));
    Ok(())
}

#[test]
fn global_search_opens_the_same_failed_call_and_never_restores_revoked_text() -> Result<()> {
    let mut h = scheduled_fixture()?;
    h.size = vec2(960., 660.);
    let sid = h.app.nav.sid.clone();
    h.app.nav.query = "daily".into();
    h.settle();
    h.app.open(Dialog::Search);
    h.app.form.name = "alpha".into();
    let hits = h.settle();
    assert!(seen(&hits, "命中技能 · alpha"));
    let row = h
        .app
        .data
        .sessions
        .iter()
        .find(|r| r["id"] == sid)
        .unwrap()
        .clone();
    h.app.open_search_hit(
        &row,
        Nav {
            query: "alpha".into(),
            ..Default::default()
        },
    );
    wait_for_text(&mut h, "问题第136份");
    assert_eq!(h.app.replay.selected_turn(&sid), Some(136));
    h.app.prev();
    h.settle();
    assert_eq!(h.app.nav.query, "daily");
    h.app.next();
    wait_for_text(&mut h, "问题第136份");
    assert_eq!(h.app.replay.selected_turn(&sid), Some(136));
    h.app.go(Page::Library);
    h.settle();
    let mut ds = h.app.db.load()?;
    ds.config["noLogs"] = json!(["Codex"]);
    h.app.load(ds);
    h.app.prev();
    let frame = h.settle();
    assert!(!h.app.replay.answers_open() && !seen(&frame, "问题第136份"));
    Ok(())
}

#[test]
fn retained_or_disabled_data_cannot_be_revealed_from_the_panel() -> Result<()> {
    let mut h = exchange_fixture(true)?;
    h.click_text("显示问答");
    wait_for_text(&mut h, "第1份核对完成");
    let mut ds = h.app.db.load()?;
    ds.retained.insert(h.app.nav.sid.clone());
    h.app.load(ds);
    let f = h.settle();
    assert!(!h.app.replay.answers_open() && seen(&f, "原始日志未启用或不可读"));
    assert!(!seen(&f, "核对第1份样例"));
    let mut ds = h.app.db.load()?;
    ds.config["noLogs"] = json!(["Codex"]);
    h.app.load(ds);
    assert!(seen(&h.settle(), "原始日志未启用或不可读"));
    Ok(())
}

#[test]
fn child_link_opens_the_exact_parent_turn_including_a_turn_without_skills() -> Result<()> {
    for (target, expected) in [("2", Some(2)), ("3", Some(3)), ("not-found", None)] {
        let mut h = exchange_fixture(true)?;
        h.size = vec2(960., 660.);
        let dir = h.app.db.home.join(".codex/sessions");
        let rows = [
            json!({"type":"session_meta","payload":{"id":"sub","parent_thread_id":"pair"}}),
            json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"own","root_turn_id":target}}),
            json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<skill><name>beta</name><path>/demo/skills/beta/SKILL.md</path>body</skill>"}]}}),
            json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":"own","last_agent_message":"子线程答复"}}),
        ];
        fs::write(
            dir.join("sub.jsonl"),
            rows.iter().map(V::to_string).collect::<Vec<_>>().join("\n") + "\n",
        )?;
        h.app.db.scan(Default::default())?;
        h.app.reload();
        let child = catalog::key("Codex/sub");
        h.app.session(&child, "");
        h.click_text("显示问答");
        let f = wait_for_text(&mut h, "子线程答复");
        assert!(seen(&f, "子线程未记录本轮的独立提问") && !seen(&f, "核对第"));
        h.click_text("查看主会话问答");
        if let Some(n) = expected {
            let f = wait_for_text(&mut h, &format!("第{n}份核对完成"));
            assert_eq!(h.app.nav.sid, catalog::key("Codex/pair"));
            assert!(seen(&f, &format!("核对第{n}份样例")) && !seen(&f, "子线程答复"));
            assert_eq!(seen(&f, "本轮未记录技能事件"), n == 2);
            h.app.prev();
            let back = wait_for_text(&mut h, "子线程答复");
            assert_eq!(h.app.nav.sid, child);
            assert!(!seen(&back, "核对第"));
            h.app.next();
            let again = wait_for_text(&mut h, &format!("第{n}份核对完成"));
            assert!(!seen(&again, "子线程答复"));
            assert_eq!(h.app.replay.selected_turn(&h.app.nav.sid), Some(n));
        } else {
            let f = wait_for_text(&mut h, "未找到对应轮次");
            assert!(seen(&f, "子线程答复") && !seen(&f, "核对第"));
            assert_eq!(h.app.nav.sid, child);
        }
    }
    Ok(())
}

// Dialogue, graph and actions must all follow the selected turn.
#[test]
fn read_the_conversation_in_order_without_mixing_turns() -> Result<()> {
    let mut h = exchange_fixture(true)?;
    h.size = vec2(1360., 868.);
    let f = h.settle();
    assert!(seen(&f, "逐轮对话"));
    assert!(seen(&f, "技能总览"));
    assert!(seen(&f, "轨迹图"));
    assert!(!seen(&f, "核对第"));
    h.click_text("显示问答");
    let f = wait_for_text(&mut h, "第2份核对完成");
    assert!(seen(&f, "第1份核对完成"));
    assert!(h.label("核对第1份样例").y < h.label("第1份核对完成").y);
    h.click_text("下一轮");
    let middle = h.settle();
    assert!(seen(&middle, "本轮未记录技能事件"));
    assert!(!seen(&middle, "返回轨迹第"));
    assert!(!seen(&middle, "第 1 轮证据"));
    h.click_text("隐藏问答");
    let hidden = h.settle();
    assert!(!h.app.replay.answers_open() && !seen(&hidden, "核对第"));
    Ok(())
}

#[test]
fn first_read_and_first_load_have_separate_links_without_accepting_the_answer() -> Result<()> {
    let mut rows = vec![json!({"type":"session_meta","payload":{"id":"pair"}})];
    for n in 1..=5 {
        rows.extend([
            json!({"type":"event_msg","payload":{"type":"task_started","turn_id":n.to_string()}}),
            json!({"type":"event_msg","payload":{"type":"user_message","message":format!("核对第{n}轮")}}),
        ]);
        if n >= 2 {
            let (tool, args) = if n < 4 {
                (
                    "exec_command",
                    json!({"cmd":"cat ~/.agents/skills/cart-tests/SKILL.md"}),
                )
            } else {
                ("skill", json!({"name":"cart-tests"}))
            };
            rows.extend([
                json!({"type":"response_item","payload":{"type":"function_call","name":tool,"arguments":args,"call_id":n.to_string()}}),
                json!({"type":"response_item","payload":{"type":"function_call_output","call_id":n.to_string(),"output":if n==2{"Process exited with code 1"}else{"Process exited with code 0"}}}),
            ]);
        }
        rows.push(json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":n.to_string(),"last_agent_message":"回答声称测试已通过"}}));
    }
    let mut h = open_exchange(&rows)?;
    h.size = vec2(1380., 840.);
    h.click_text("显示问答");
    wait_for_text(&mut h, "核对第2轮");
    h.click_text("1 次请求失败 · 随后已加载技能");
    for (label, proof) in [
        ("第 3 轮已读取入口", "第 3 轮证据"),
        ("第 4 轮已加载技能", "第 4 轮证据"),
    ] {
        let failed = wait_for_text(&mut h, "核对第2轮");
        assert!(seen(&failed, "回答声称测试已通过"));
        assert!(seen(&failed, "尚未复核"));
        assert!(!seen(&failed, "第 5 轮已加载技能"));
        h.click_text(label);
        let details = wait_for_text(&mut h, proof);
        assert!(seen(&details, "查看第 2 轮失败"));
        h.click_text("返回失败筛选");
    }
    wait_for_text(&mut h, "核对第2轮");
    h.click_text("技能总览");
    let summary = h.settle();
    for label in ["第 2 轮请求失败", "第 3 轮已读取入口", "第 4 轮已加载技能"] {
        assert!(seen(&summary, label), "{label}");
    }
    h.click_text("第 4 轮已加载技能");
    wait_for_text(&mut h, "第 4 轮证据");
    h.click_text("返回失败筛选");
    wait_for_text(&mut h, "核对第2轮");
    Ok(())
}

#[test]
fn returning_to_failures_keeps_the_clicked_link_at_its_original_pixel_after_rereading_answers()
-> Result<()> {
    let mut rows = vec![json!({"type":"session_meta","payload":{"id":"pair"}})];
    for n in 1..=24 {
        rows.extend([
            json!({"type":"event_msg","payload":{"type":"task_started","turn_id":n.to_string()}}),
            json!({"type":"event_msg","payload":{"type":"user_message","message":format!("库存检查第{n}轮")}}),
            json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command","arguments":{"cmd":"cat ~/.agents/skills/cart/SKILL.md"},"call_id":n.to_string()}}),
            json!({"type":"response_item","payload":{"type":"function_call_output","call_id":n.to_string(),"output":format!("Process exited with code {}", n % 2)}}),
            json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":n.to_string(),"last_agent_message":format!("已完成检查 {n}")}}),
        ]);
    }
    let mut h = open_exchange(&rows)?;
    h.click_text("显示问答");
    wait_for_text(&mut h, "库存检查第1轮");
    h.click_text("12 次请求失败 · 随后仅读取入口");
    wait_for_text(&mut h, "库存检查第1轮");
    h.scroll_main();
    let (label, pos) = h
        .settle()
        .shapes
        .iter()
        .filter_map(|el| match &el.shape {
            Shape::Text(t)
                if t.galley.text().ends_with("轮已读取入口")
                    && el
                        .clip_rect
                        .shrink(12.)
                        .contains(t.visual_bounding_rect().center()) =>
            {
                Some((
                    t.galley.text().to_owned(),
                    t.visual_bounding_rect().center(),
                ))
            }
            _ => None,
        })
        .nth(1)
        .unwrap();
    let target: usize = label.split_whitespace().nth(1).unwrap().parse()?;
    assert!(target > 2);
    h.app.go(Page::Library);
    assert!(!seen(&h.settle(), "库存检查第"));
    h.app.prev();
    wait_for_text(&mut h, &format!("库存检查第{}轮", target - 1));
    let restored = h.label(&label);
    assert!(
        (restored.y - pos.y).abs() < 2.,
        "lost failure list position {pos} → {restored}"
    );
    h.click(pos);
    wait_for_text(&mut h, &format!("第 {target} 轮证据"));
    h.click_text("返回失败筛选");
    wait_for_text(&mut h, &format!("库存检查第{}轮", target - 1));
    let after = h.label(&label);
    assert!(
        (after.y - pos.y).abs() < 2.,
        "{label} moved from {pos} to {after}"
    );
    Ok(())
}

/// Exercise cross-page jumps between a scheduled check, a failed read and its retry.
fn scheduled_fixture() -> Result<Harness> {
    let mut h = Harness::new()?;
    let dir = h.app.db.home.join(".codex/sessions");
    fs::create_dir_all(&dir)?;
    let mut rows =
        vec![json!({"type":"session_meta","payload":{"id":"daily","cwd":"/projects/daily"}})];
    let now = myskills::store::now() - 2400;
    for n in 1..=144 {
        let when = now + n * 10;
        let (q, a) = if n == 131 || n == 8 {
            ("<heartbeat><automation_id>inventory</automation_id><current_time_iso>2024-01-02T03:04:05.123Z</current_time_iso></heartbeat>".to_string(),
             "<heartbeat><automation_id>inventory</automation_id><decision>DONT_NOTIFY</decision><message>巡检完成，12 件样品已登记。</message></heartbeat>".to_string())
        } else {
            (format!("问题第{n}份"), format!("办理第{n}份完毕"))
        };
        rows.extend([
            json!({"timestamp":when,"type":"event_msg","payload":{"type":"task_started","turn_id":n.to_string()}}),
            json!({"timestamp":when,"type":"event_msg","payload":{"type":"user_message","message":q}}),
        ]);
        if n == 136 || n == 138 || n <= 16 {
            rows.extend([
                json!({"timestamp":when+1,"type":"response_item","payload":{"type":"function_call","name":"exec_command","arguments":"{\"cmd\":\"cat ~/.agents/skills/alpha/SKILL.md\"}","call_id":n.to_string()}}),
                json!({"timestamp":when+2,"type":"response_item","payload":{"type":"function_call_output","call_id":n.to_string(),"output":if n==136{"Process exited with code 1\nfailed"}else{"Process exited with code 0"}}}),
            ]);
        }
        rows.push(json!({"timestamp":when+5,"type":"event_msg","payload":{"type":"task_complete","turn_id":n.to_string(),"last_agent_message":a}}));
    }
    fs::write(
        dir.join("daily.jsonl"),
        rows.iter().map(V::to_string).collect::<Vec<_>>().join("\n") + "\n",
    )?;
    h.app.db.scan(Default::default())?;
    h.app.reload();
    h.app.session(&catalog::key("Codex/daily"), "");
    h.app
        .set_titles([(h.app.nav.sid.clone(), "示例库存巡检".into())].into());
    Ok(h)
}

fn jump_to(h: &mut Harness, old: &str, new: &str) {
    h.click_text(old);
    h.draw(vec![Event::Text(new.into())]);
    h.key(Key::Enter, Modifiers::NONE);
    h.settle();
}

#[test]
fn scheduled_check_failure_context_and_recovery_share_a_single_turn() -> Result<()> {
    let mut h = scheduled_fixture()?;
    h.size = vec2(960., 660.);
    assert!(!seen(&h.settle(), "问题第1份"));
    let sidebar = h
        .settle()
        .shapes
        .iter()
        .filter_map(|el| match &el.shape {
            Shape::Text(t) if t.galley.text() == "示例库存巡检" => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            _ => None,
        })
        .min_by(|l, r| l.x.total_cmp(&r.x))
        .unwrap();
    assert!(sidebar.x < 425., "{sidebar:?}");
    h.click(sidebar);
    assert!(
        h.app.replay.answers_open(),
        "clicking sidebar must open the conversation"
    );
    wait_for_text(&mut h, "问题第1份");
    h.click_text("1 次请求失败 · 随后仅读取入口");
    let failed = wait_for_text(&mut h, "问题第136份");
    assert!(seen(&failed, "第 138 轮已读取入口"));
    h.click_text("看前后文");
    wait_for_text(&mut h, "问题第137份");
    h.click_text("返回失败筛选");
    wait_for_text(&mut h, "问题第136份");
    h.click_text("第 138 轮已读取入口");
    wait_for_text(&mut h, "办理第138份完毕");
    let recovered = h.settle();
    assert!(seen(&recovered, "第 138 轮证据"));
    h.click_text("返回失败筛选");
    wait_for_text(&mut h, "问题第136份");
    jump_to(&mut h, "136", "131");
    wait_for_text(&mut h, "巡检完成，12 件样品已登记。");
    let auto = h.settle();
    for label in [
        "第 131 轮",
        "定时检查",
        "无需通知",
        "执行结果",
        "无技能记录",
        "返回失败筛选",
    ] {
        assert!(seen(&auto, label), "missing {label}");
    }
    for label in [
        "<heartbeat>",
        "<automation_id>",
        "DONT_NOTIFY",
        "第 136 轮证据",
        "返回轨迹第",
        "第 138 轮证据",
    ] {
        assert!(!seen(&auto, label), "leaked {label}");
    }
    h.click_text("轨迹图");
    assert!(seen(&h.settle(), "第 131 轮无事件"));
    h.click_text("逐轮对话");
    wait_for_text(&mut h, "巡检完成，12 件样品已登记。");
    h.click_text("返回失败筛选");
    wait_for_text(&mut h, "问题第136份");
    h.click_text("技能总览");
    assert!(seen(&h.settle(), "第 136 轮请求失败"));
    h.click_text("第 138 轮已读取入口");
    wait_for_text(&mut h, "问题第138份");
    assert!(h.label("138").y < h.label("问题第138份").y);
    h.click_text("隐藏问答");
    h.click_text("示例库存巡检");
    assert!(!h.app.replay.answers_open());
    Ok(())
}

#[test]
fn scrolling_page_updates_the_active_round_and_paging_drops_previous_content() -> Result<()> {
    let mut h = scheduled_fixture()?;
    h.click_text("显示问答");
    wait_for_text(&mut h, "办理第1份完毕");
    assert!(h.label("1").y < h.label("第 1 轮").y);
    h.scroll_main();
    let page = h.settle();
    let top = page
        .shapes
        .iter()
        .find_map(|el| match &el.shape {
            Shape::Text(t)
                if t.galley.text().starts_with("第 ")
                    && t.galley.text().ends_with(" 轮")
                    && el.clip_rect.contains(t.visual_bounding_rect().center()) =>
            {
                Some(t.galley.text().to_owned())
            }
            _ => None,
        })
        .unwrap();
    assert_ne!(top, "第 1 轮");
    let number = top.split_whitespace().nth(1).unwrap();
    let picker = page
        .shapes
        .iter()
        .find_map(|el| match &el.shape {
            Shape::Text(t)
                if t.pos.x > h.size.x - 155.
                    && t.pos.y < 300.
                    && t.galley.text().parse::<usize>().is_ok() =>
            {
                Some(t.galley.text().to_owned())
            }
            _ => None,
        })
        .unwrap();
    assert_ne!(
        picker, "1",
        "selected turn still off screen, first visible {number}"
    );
    h.click_text("下一页");
    let next = wait_for_text(&mut h, "办理第13份完毕");
    assert!(!seen(&next, "问题第1份"));
    let selected = h.app.replay.selected_turn(&h.app.nav.sid);
    assert_eq!(selected, Some(13));
    h.app.go(Page::Home);
    assert!(!seen(&h.settle(), "问题第13份"));
    h.app.prev();
    let back = wait_for_text(&mut h, "办理第13份完毕");
    assert_eq!(h.app.replay.selected_turn(&h.app.nav.sid), selected);
    assert!(!seen(&back, "问题第1份"));
    h.click_text("上一页");
    wait_for_text(&mut h, "办理第1份完毕");
    Ok(())
}
