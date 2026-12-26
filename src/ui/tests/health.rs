use super::*;
use myskills::lab;

fn start(count: usize) -> Result<Harness> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    let mut ds = h.app.db.load()?;
    if count > 0 {
        ds.sessions = (0..count)
            .map(|n| {
                json!({"id":format!("local-{n}"),"agent":"Codex","turns":1,"time":1000+n,
            "events":[{"turn":1,"skill":"alpha","kind":"loaded","version":"version1"}]})
            })
            .collect();
        ds.tasks =
            myskills::tasks::Index::read(&rusqlite::Connection::open_in_memory()?, &ds.sessions)?;
        for task in &mut ds.tasks.items {
            task.review = json!({"tags":["核对清单"],"evidence":"仅本机验收依据","first":"fail","final":"pass","corrections":2});
        }
        ds.tasks.items[0].review["first"] = json!("pass");
        ds.tasks.items[0].review["corrections"] = json!(0);
        h.app.load(ds);
    }
    h.app.go(Page::Organize);
    Ok(h)
}

fn visible(h: &mut Harness, label: &str) -> Pos2 {
    let start = Instant::now();
    loop {
        let output = h.settle();
        let labels = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((
                    t.galley.job.text.as_str(),
                    t.pos + t.galley.size() * 0.5,
                    s.clip_rect,
                )),
                _ => None,
            })
            .collect::<Vec<_>>();
        if let Some((_, p, _)) = labels
            .iter()
            .find(|(s, p, clip)| *s == label && clip.contains(*p))
        {
            assert!(Rect::from_min_size(Pos2::ZERO, h.size).contains(*p));
            return *p;
        }
        assert!(
            start.elapsed() < Duration::from_secs(6),
            "missing {label}: {:?}",
            labels.iter().rev().take(38).collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(8));
    }
}
fn click(h: &mut Harness, label: &str) {
    let pos = visible(h, label);
    h.click(pos);
}

#[test]
fn health_layers_expand_without_recounting_results_and_link_to_task_review() -> Result<()> {
    let mut h = start(29)?;
    click(&mut h, "分层与遗漏");
    visible(&mut h, "入样 24 / 29");
    click(&mut h, "补齐此层");
    visible(&mut h, "入样 29 / 29");
    click(&mut h, "撤销补样");
    visible(&mut h, "入样 24 / 29");
    click(&mut h, "依据与反例");
    visible(&mut h, "全量支持 28 项　反例 1 项　补充任务 0 条");
    click(&mut h, "打开验收");
    assert!(h.app.task_review.is_some());
    visible(&mut h, "任务验收");
    Ok(())
}

#[test]
fn health_adds_only_selected_frozen_cases_and_keyboard_examples_without_writing_reviews()
-> Result<()> {
    let mut h = start(0)?;
    h.size = vec2(1360., 868.);
    let store = h.app.db.clone();
    let skills = &h.app.data.skills;
    let id = &skills[0]["id"];
    let call = |action: &str, body: V| lab::handle(action, &body, &store.data, skills);
    let saved = call(
        "save",
        json!({"id":id,"name":"冻结清单","task":"清单按主键去重","rule":"无重复"}),
    )?;
    call(
        "freeze",
        json!({"id":id,"uid":saved["case"]["uid"],"rev":saved["case"]["rev"],"reviewed":true}),
    )?;
    call(
        "save",
        json!({"id":id,"name":"未冻结","task":"其他任务按主键去重","rule":"无重复"}),
    )?;
    let before = store.load()?.tasks.items[0].review.clone();
    click(&mut h, "补充脱敏任务");
    click(&mut h, "选择冻结用例");
    visible(&mut h, "选入");
    let painted = h.settle();
    assert!(!painted.shapes.iter().any(|s|matches!(&s.shape,Shape::Text(t) if t.galley.job.text.contains("未冻结") || t.galley.job.text.contains("清单按主键去重"))));
    click(&mut h, "选入");
    visible(&mut h, "另补充 1 条");
    click(&mut h, "例如，日报汇总前按主键去重");
    h.draw(vec![Event::Paste("对账前按主键去重".to_owned())]);
    h.key(Key::Enter, Modifiers::COMMAND);
    visible(&mut h, "另补充 2 条");
    click(&mut h, "整理 Prompt");
    assert_eq!(h.app.nav.tab, 3);
    assert_eq!(before, store.load()?.tasks.items[0].review);
    assert!(store.load()?.changes.is_empty());
    Ok(())
}

#[test]
fn health_top_action_is_visible_in_both_themes_and_scaled_minimum_window() -> Result<()> {
    let mut h = start(8)?;
    visible(&mut h, "整理 Prompt");
    for dpi in [1.25, 1.5] {
        for size in [vec2(960., 660.), vec2(1360., 868.)] {
            h.size = size;
            for _ in 0..2 {
                h.app.switch_theme(&h.ctx);
                let mut frame = || {
                    h.time += 0.08;
                    let mut raw = RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        time: Some(h.time),
                        ..Default::default()
                    };
                    raw.viewports
                        .get_mut(&ViewportId::ROOT)
                        .unwrap()
                        .native_pixels_per_point = Some(dpi);
                    h.ctx.run(raw, |ctx| h.app.render(ctx))
                };
                for _ in 0..3 {
                    frame();
                }
                let out = frame();
                for label in [
                    "本机体检",
                    "整理 Prompt",
                    "依据与反例",
                    "分层与遗漏",
                    "补充脱敏任务",
                ] {
                    assert!(
                        out.shapes.iter().any(|s| match &s.shape {
                            Shape::Text(t) if t.galley.job.text == label => {
                                let rect = Rect::from_min_size(t.pos, t.galley.size());
                                Rect::from_min_size(Pos2::ZERO, size).contains_rect(rect)
                                    && s.clip_rect.expand(2.).contains_rect(rect)
                            }
                            _ => false,
                        }),
                        "clipped {label} at {dpi}x, {size:?}"
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn health_disabling_recommendations_keeps_audit_and_hides_manual_suggestions() -> Result<()> {
    let mut h = start(5)?;
    visible(&mut h, "整理 Prompt");
    h.app.nav.tab = 1;
    click(&mut h, "关闭推荐");
    h.app.nav.tab = 0;
    visible(&mut h, "能力建议已关闭");
    let out = h.settle();
    assert!(!out.shapes.iter().any(|s|matches!(&s.shape,Shape::Text(t) if matches!(t.galley.job.text.as_str(),"补充脱敏任务"|"整理 Prompt"|"依据与反例"))));
    click(&mut h, "分层与遗漏");
    visible(&mut h, "入样 5 / 5");
    Ok(())
}

#[test]
fn health_prompt_action_preserves_an_existing_edit() -> Result<()> {
    let mut h = start(5)?;
    h.size = vec2(1360., 868.);
    h.app.nav.tab = 3;
    click(&mut h, "输入需要优化的 Prompt");
    h.draw(vec![Event::Paste("原有任务草稿".into())]);
    visible(&mut h, "原有任务草稿");
    h.app.nav.tab = 0;
    click(&mut h, "整理 Prompt");
    assert_eq!(h.app.nav.tab, 3);
    visible(&mut h, "原有任务草稿");
    Ok(())
}

#[test]
fn health_toggle_off_and_on_discards_examples_before_reopening_audit() -> Result<()> {
    let mut h = start(0)?;
    h.size = vec2(1360., 868.);
    click(&mut h, "补充脱敏任务");
    click(&mut h, "例如，日报汇总前按主键去重");
    h.draw(vec![Event::Paste("日报先去重\n周报先去重".into())]);
    click(&mut h, "加入本次体检");
    visible(&mut h, "另补充 2 条");
    h.app.nav.tab = 1;
    click(&mut h, "关闭推荐");
    click(&mut h, "恢复推荐");
    h.app.nav.tab = 0;
    visible(&mut h, "本机体检");
    assert!(!h.settle().shapes.iter().any(|s| {
        matches!(&s.shape, Shape::Text(t) if matches!(t.galley.job.text.as_str(), "另补充 2 条" | "整理 Prompt"))
    }));
    Ok(())
}
