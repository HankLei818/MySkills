//! Explicit release benchmark. One profile per process, no user home or data.
//! MYSKILLS_PERF_N=1000 MYSKILLS_PERF_SHAPE=short cargo test --release
//! --locked --offline --bin myskills ui::tests::performance::isolated_gui
//! -- --exact --ignored --test-threads=1 --nocapture
use super::*;
use myskills::i18n::tr;
use myskills::organize::Change;
use std::fmt::Write as _;
use std::io::Write as _;
use tempfile::TempDir;

const SAMPLES: usize = 24;
const SKILLS: usize = 20;

fn ms(t: Instant) -> f64 {
    (t.elapsed().as_secs_f64() * 1_000_000.).round() / 1000.
}

fn timings(mut t: Vec<f64>) -> V {
    t.sort_by(f64::total_cmp);
    let rank = |p: usize| t[(t.len() * p).div_ceil(100) - 1];
    json!({"n":t.len(),"median":rank(50),"p95":rank(95),"max":rank(100)})
}

fn store(dir: &TempDir) -> Result<Store> {
    Store::new(dir.path().join("用户"), dir.path().join("索引"))
}

fn log(root: &TempDir, i: usize) -> PathBuf {
    root.path()
        .join("用户/.codex/sessions")
        .join(format!("{:03}/rollout-{i:05}.jsonl", i / 500))
}

// These are transcript strings, never commands. Each of twenty projects has
// exactly 5% of threads. The first call fails in one thread out of five.
fn fixture(root: &TempDir, n: usize, turns: usize) -> Result<()> {
    for i in 0..SKILLS {
        let slug = format!("sample-{i:02}");
        let path = root.path().join("用户/.agents/skills").join(&slug);
        fs::create_dir_all(&path)?;
        fs::write(
            path.join("SKILL.md"),
            format!("---\nname: {slug}\ndescription: 隔离样例 {i}\n---\nRead"),
        )?;
    }
    let now = myskills::store::now() - 200;
    let mut data = String::new();
    for i in 0..n {
        let path = log(root, i);
        if i % 500 == 0 {
            fs::create_dir_all(path.parent().unwrap())?;
        }
        data.clear();
        let start = now - i as i64;
        writeln!(
            data,
            "{}",
            json!({"type":"session_meta","timestamp":start,
            "payload":{"id":format!("session-{i}"),"cwd":format!("/demo/perf-{:02}",i%SKILLS)}})
        )?;
        writeln!(
            data,
            "{}",
            json!({"type":"turn_context","payload":{"model":format!("local-{}",i%4)}})
        )?;
        for j in 0..turns {
            let ts = start + j as i64 * 4;
            writeln!(
                data,
                r#"{{"type":"event_msg","timestamp":{ts},"payload":{{"type":"task_started"}}}}"#
            )?;
            writeln!(
                data,
                r#"{{"type":"event_msg","timestamp":{ts},"payload":{{"type":"user_message","message":"核对这一轮隔离样例的记录"}}}}"#
            )?;
            if j == 0 || j == turns / 2 || j + 1 == turns {
                let slug = format!("sample-{:02}", (i + usize::from(j > 0)) % SKILLS);
                let command = json!({"cmd":format!("cat ~/.agents/skills/{slug}/SKILL.md")});
                writeln!(
                    data,
                    "{}",
                    json!({"type":"response_item","timestamp":ts+1,
                    "payload":{"type":"function_call","name":"exec_command","call_id":format!("call-{j}"),"arguments":command.to_string()}})
                )?;
                let code = usize::from(j == 0 && i % 5 == 0);
                writeln!(
                    data,
                    "{}",
                    json!({"type":"response_item","timestamp":ts+2,
                    "payload":{"type":"function_call_output","call_id":format!("call-{j}"),"output":format!("Process exited with code {code}")}})
                )?;
            }
            writeln!(
                data,
                r#"{{"type":"event_msg","timestamp":{},"payload":{{"type":"task_complete"}}}}"#,
                ts + 3
            )?;
        }
        fs::write(path, &data)?;
    }
    Ok(())
}

fn key_event(key: Key, pressed: bool) -> Event {
    Event::Key {
        key,
        pressed,
        repeat: false,
        physical_key: None,
        modifiers: Modifiers::COMMAND,
    }
}

fn visible(out: &FullOutput) -> impl Iterator<Item = &str> {
    out.shapes.iter().filter_map(|s| match &s.shape {
        Shape::Text(t) if s.clip_rect.contains_rect(t.visual_bounding_rect()) => {
            Some(t.galley.job.text.as_str())
        }
        _ => None,
    })
}

fn check_count(h: &Harness, frame: &FullOutput, hits: usize, total: usize) {
    // The right-aligned label's origin is its right edge, so compare
    // translated glyph bounds with the clip rectangle, not pos + size.
    let label = format!("{hits} / {total}");
    assert!(
        visible(frame).any(|s| s == label),
        "missing visible count {label}"
    );
    let sid = &h.app.nav.sid;
    let selected = h
        .app
        .data
        .sessions
        .iter()
        .find(|r| r["id"] == *sid)
        .unwrap();
    assert!(h.app.matches_session(selected, &h.app.nav.query));
}

fn open(root: TempDir, n: usize) -> Result<(Harness, V)> {
    let start = Instant::now();
    let db = store(&root)?;
    let data = db.load()?;
    let read = ms(start);
    let ctx = Context::default();
    let mut app = App::new(&ctx, db, data, false);
    app.start_at("", None);
    let mut h = Harness {
        _root: root,
        ctx,
        app,
        size: vec2(1360., 868.),
        time: 0.,
    };
    let initialized = ms(start);
    let home = h.draw(vec![]);
    let first = ms(start);
    assert!(visible(&home).any(|s| s == tr("技能库")));
    h.draw(vec![key_event(Key::Num2, true)]);
    let replay = h.draw(vec![key_event(Key::Num2, false)]);
    let interactive = ms(start);
    assert_eq!(h.app.nav.page, Page::Replay);
    check_count(&h, &replay, n, n);
    Ok((
        h,
        json!({"store":read,"initialized":initialized,"home":first,"interactive":interactive}),
    ))
}

fn replay(h: &mut Harness, n: usize) -> V {
    let pos = h.label(tr("搜索标题、项目、技能、模型"));
    h.click(pos);
    let mut search = Vec::new();
    for i in 0..SAMPLES {
        let q = format!("perf-{:02}", i % SKILLS);
        let events = vec![
            key_event(Key::A, true),
            Event::Paste(q.clone()),
            key_event(Key::A, false),
        ];
        let t = Instant::now();
        h.draw(events);
        // The sidebar reads its index before dispatching input. Include the
        // following frame so the timing covers the new results, not just typing.
        let found = h.draw(vec![]);
        search.push(ms(t));
        assert_eq!(h.app.nav.query, q);
        check_count(h, &found, n / SKILLS, n);
    }
    h.app.nav.query.clear();
    h.app.nav.filter.clear();
    h.settle();
    let mut filter = Vec::new();
    for i in 0..SAMPLES {
        let (name, hits) = match i % 4 {
            0 => ("有失败回执", n / 5),
            1 => ("待核验", n),
            2 => ("有技能事件", n),
            _ => ("", n),
        };
        let t = Instant::now();
        h.app.nav.filter = name.to_owned();
        h.app.reveal = true;
        let frame = h.draw(vec![]);
        filter.push(ms(t));
        check_count(h, &frame, hits, n);
    }
    let pos = pos + vec2(0., 240.);
    let mut heads = HashSet::new();
    let mut scroll = Vec::new();
    for _ in 0..SAMPLES {
        let events = vec![
            Event::PointerMoved(pos),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., -199.),
                modifiers: Modifiers::NONE,
            },
        ];
        let t = Instant::now();
        let frame = h.draw(events);
        scroll.push(ms(t));
        if let Some(label) = visible(&frame).find(|s| s.starts_with("perf-")) {
            heads.insert(label.to_owned());
        }
    }
    assert!(heads.len() > 3, "wheel did not move session rows");
    json!({"search":timings(search),"filter":timings(filter),"scroll":timings(scroll),"firstRows":heads.len()})
}

fn categories(h: &mut Harness) -> V {
    h.app.go(Page::Library);
    h.settle();
    assert!(h.app.edit_categories(Change::Create("基准分类"), "已创建"));
    h.draw(vec![]);
    let cat = h
        .app
        .data
        .categories
        .iter()
        .find(|(_, label)| *label == "基准分类")
        .unwrap()
        .0
        .clone();
    let ids = [h.app.nav.id.clone()];
    let mut times = Vec::new();
    for i in 0..5 {
        let target = if i % 2 == 0 { &cat } else { "" };
        let t = Instant::now();
        assert!(
            h.app
                .edit_categories(Change::Assign(&ids, target), "已更改分类")
        );
        h.draw(vec![]);
        times.push(ms(t));
        assert_eq!(text(&h.app.skill().unwrap()["category"]), target);
    }
    timings(times)
}

fn incremental(h: &mut Harness, n: usize, turns: usize) -> Result<V> {
    let changed = n / 100;
    let now = myskills::store::now();
    for i in 0..changed {
        let mut file = fs::OpenOptions::new().append(true).open(log(&h._root, i))?;
        writeln!(
            file,
            r#"{{"type":"event_msg","timestamp":{now},"payload":{{"type":"task_started"}}}}"#
        )?;
    }
    let mut frames = vec![];
    let mut pause = None;
    let mut responded = false;
    let start = Instant::now();
    h.app.scan();
    assert!(h.app.task.is_some(), "foreground scan did not start");
    while h.app.task.is_some() {
        let frame = Instant::now();
        let out = h.draw(pause.into_iter().map(Event::PointerMoved).collect());
        frames.push(ms(frame));
        if pause.is_none() {
            pause = out.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.job.text == tr("暂停") => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            });
        } else if h.app.task.is_some()
            && out.platform_output.cursor_icon == CursorIcon::PointingHand
        {
            // Confirm live input processing without pausing or skewing scan duration.
            responded = true;
        }
        if h.app.task.is_some() {
            std::thread::sleep(Duration::from_millis(12));
        }
        assert!(start.elapsed() < Duration::from_secs(180));
    }
    let total = ms(start);
    assert!(
        responded || n == 1000,
        "scan progress did not respond to pointer input"
    );
    let data = &h.app.data;
    assert_eq!(data.sessions.len(), n);
    assert_eq!(
        data.sessions
            .iter()
            .filter(|r| r["turns"] == turns + 1)
            .count(),
        changed
    );
    assert_eq!(data.status["cached"], n - changed);
    assert_eq!(data.status["done"], n);
    assert!(data.skills.iter().any(|s| !text(&s["category"]).is_empty()));
    let publish = frames.pop().unwrap();
    Ok(
        json!({"wall":total,"changed":changed,"cached":data.status["cached"],"interactive":responded,
        "progress":(!frames.is_empty()).then(||timings(frames)),"publish":publish}),
    )
}

#[test]
#[ignore = "opt-in release performance profile, generates up to 50k temporary logs"]
fn isolated_gui() -> Result<()> {
    anyhow::ensure!(!cfg!(debug_assertions), "run with --release");
    let n = std::env::var("MYSKILLS_PERF_N")
        .unwrap_or_else(|_| "1000".into())
        .parse::<usize>()?;
    anyhow::ensure!(matches!(n, 1_000 | 10_000 | 50_000));
    let shape = std::env::var("MYSKILLS_PERF_SHAPE").unwrap_or_else(|_| "short".into());
    let turns = match shape.as_str() {
        "short" => 1,
        "long" => 32,
        _ => anyhow::bail!("unknown profile"),
    };
    let root = tempfile::tempdir()?;
    fixture(&root, n, turns)?;
    let db = store(&root)?;
    let t = Instant::now();
    db.scan(Default::default())?;
    let scan = ms(t);
    drop(db);
    let events = if turns == 1 { 1 } else { 3 };
    let (root, cold, bytes) = {
        let (first, cold) = open(root, n)?;
        let ds = &first.app.data;
        assert_eq!(ds.skills.len(), SKILLS);
        assert_eq!(ds.tasks.items.len(), n);
        assert_eq!(ds.status["cached"], 0);
        assert!(
            ds.sessions
                .iter()
                .all(|r| r["turns"] == turns && list(&r["events"]).len() == events)
        );
        (first._root, cold, ds.status["bytes"].clone())
    };
    let (mut h, warm) = open(root, n)?;
    let ui = replay(&mut h, n);
    let labels = categories(&mut h);
    let delta = incremental(&mut h, n, turns)?;
    let out = json!({"version":env!("CARGO_PKG_VERSION"),"os":std::env::consts::OS,
        "arch":std::env::consts::ARCH,"threads":n,"profile":shape,
        "turns":turns,"events":events,"bytes":bytes,"fullScan":scan,"first":cold,"warm":warm,
        "replay":ui,"category":labels,"incremental":delta});
    println!("MYSKILLS_GUI_PERF {out}");
    Ok(())
}
