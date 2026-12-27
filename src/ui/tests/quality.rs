//! Exercise real egui layout at fractional native DPI. Unlike a resized bitmap,
//! this covers pixel rounding and text measurement in the rendering backend.
use super::*;

fn frame(gui: &mut Harness, dpi: f32) -> FullOutput {
    gui.time += 0.1;
    let mut input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, gui.size)),
        time: Some(gui.time),
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(dpi);
    gui.ctx.run(input, |ctx| gui.app.render(ctx))
}

#[test]
fn chart_and_dialog_actions_fit_at_fractional_native_dpi() -> Result<()> {
    let mut h = Harness::new()?;
    for dpi in [1.25, 1.5] {
        for size in [vec2(960., 660.), vec2(1360., 868.)] {
            h.size = size;
            for _ in 0..2 {
                h.app.switch_theme(&h.ctx);
                h.app.go(Page::Home);
                for (dialog, actions) in [
                    (Dialog::None, &["重新扫描", "用 AI 分析", "技能事件"][..]),
                    (Dialog::History, &["关闭  ×"][..]),
                ] {
                    if !matches!(dialog, Dialog::None) {
                        h.app.open(dialog);
                    }
                    for _ in 0..3 {
                        frame(&mut h, dpi);
                    }
                    let output = frame(&mut h, dpi);
                    assert!((output.pixels_per_point - dpi).abs() < 0.001);
                    let visible = Rect::from_min_size(Pos2::ZERO, size);
                    for label in actions {
                        let rect = output
                            .shapes
                            .iter()
                            .find_map(|shape| match &shape.shape {
                                Shape::Text(t) if t.galley.job.text == *label => Some((
                                    Rect::from_min_size(t.pos, t.galley.size()),
                                    shape.clip_rect,
                                )),
                                _ => None,
                            })
                            .unwrap_or_else(|| panic!("missing {label} at {dpi}x {size:?}"));
                        assert!(
                            visible.contains_rect(rect.0)
                                && rect.1.expand(2.).contains_rect(rect.0),
                            "{label} at {dpi}x {size:?} is clipped: {rect:?}"
                        );
                    }
                    h.app.dialog = Dialog::None;
                }
            }
        }
    }
    Ok(())
}

#[test]
fn expected_only_is_visible_for_review_but_not_counted_as_an_observation() -> Result<()> {
    let mut h = Harness::new()?;
    let sid = text(&h.app.data.sessions[0]["id"]).to_owned();
    let before = h.app.data.sessions[0]["events"].clone();
    h.app.db.review(
        &sid,
        "beta",
        0,
        Some(json!({"note":"Expected only","result":"fail","step":"遗漏"})),
    )?;
    h.app.db.scan(Default::default())?;
    h.restart()?;
    assert!(h.app.ids("beta").is_empty());
    let r = &h.app.data.sessions[0];
    assert_eq!(r["events"], before);
    assert_eq!(r["stats"]["beta"]["manual"], true);
    let e = myskills::advisor::summarize(&h.app.data, "beta");
    assert_eq!((e.total, e.expected_only, e.failed), (0, 1, 0));
    let rev = r["reviews"]["beta"]["rev"].as_i64().unwrap();
    h.app.db.review(&sid, "beta", rev, None)?;
    h.app.reload();
    assert!(h.app.ids("beta").is_empty());
    assert_eq!(
        myskills::advisor::summarize(&h.app.data, "beta").expected_only,
        0
    );
    Ok(())
}

#[test]
fn review_quick_feedback_evidence_restart_and_undo() -> Result<()> {
    let mut gui = Harness::new()?;
    gui.size = vec2(960., 660.);
    gui.app.go(Page::Replay);
    gui.click_text("任务验收");
    gui.click_text("技能职责");
    gui.click_text("线程与成本");
    gui.click_text("验收结果");
    gui.label("尚未验收 · 本次交付只计一次");
    gui.click_text("一次通过");
    gui.click_text("保存记录");
    let data = gui.app.db.load()?;
    assert_eq!(data.tasks.metrics(&data.sessions)["reviewed"], 0);
    assert_eq!(data.tasks.metrics(&data.sessions)["impressions"], 1);
    let at = gui.label("例如，回读结果与目标清单一致，12 项检查全部通过");
    gui.click(at);
    gui.draw(vec![Event::Text("检查编号 SYNTH-12".to_owned())]);
    gui.click_text("保存记录");
    gui.restart()?;
    gui.app.start_at("tasks", None);
    gui.click_text("质量概览");
    let ds = &gui.app.data;
    assert_eq!(ds.tasks.metrics(&ds.sessions)["firstPass"], 1);
    assert_eq!(ds.tasks.metrics(&ds.sessions)["reviewed"], 1);
    gui.click_text("返回验收");
    gui.click_text("撤销上次");
    assert!(!gui.app.data.tasks.items[0].formal());
    gui.click_text("未通过");
    gui.key(Key::Escape, Modifiers::NONE);
    gui.click_text("继续编辑");
    gui.key(Key::Escape, Modifiers::NONE);
    gui.click_text("放弃并继续");
    assert!(gui.app.task_review.is_none());
    assert_eq!(gui.app.db.load()?.tasks.items[0].review["final"], "pass");
    Ok(())
}

#[test]
fn task_review_actions_fit_both_themes_and_scales() -> Result<()> {
    let mut h = Harness::new()?;
    for dpi in [1.0, 1.25, 1.5] {
        for size in [vec2(960., 660.), vec2(1360., 868.)] {
            h.size = size;
            for _ in 0..2 {
                h.app.switch_theme(&h.ctx);
                h.app.start_at("tasks", None);
                for _ in 0..3 {
                    frame(&mut h, dpi);
                }
                let output = frame(&mut h, dpi);
                for label in [
                    "任务验收",
                    "技能职责",
                    "关闭  ×",
                    "关联本机产物",
                    "保存记录",
                ] {
                    assert!(
                        output.shapes.iter().any(|shape| {
                            if let Shape::Text(t) = &shape.shape
                                && t.galley.job.text == label
                            {
                                let r = Rect::from_min_size(t.pos, t.galley.size());
                                return Rect::from_min_size(Pos2::ZERO, size).contains_rect(r)
                                    && shape.clip_rect.expand(2.).contains_rect(r);
                            }
                            false
                        }),
                        "hidden {label} in {size:?} at {dpi}x"
                    );
                }
                h.app.task_review = None;
            }
        }
    }
    Ok(())
}

#[test]
fn improvement_from_review_retains_consent_history_and_exact_event() -> Result<()> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    h.app.open_task_queue();
    h.click_text("技能职责");
    h.click_text("改进这个技能");
    h.label("改进跟踪");
    let at = h.label("用脱敏摘要说明失败表现、期望结果和不能改变的行为");
    h.click(at);
    h.draw(vec![Event::Text(
        "Synthetic guard for documentation".into(),
    )]);
    h.click_text("保存并跟踪");
    assert!(myskills::changes::list(&h.app.db)?.is_empty());
    h.click_text("在本机保留改进摘要、依据和进度，不发送给模型");
    h.click_text("保存并跟踪");
    let events = myskills::changes::list(&h.app.db)?;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["stage"], "pending");
    h.click_text("搁置");
    assert_eq!(myskills::changes::list(&h.app.db)?[0]["stage"], "paused");
    h.restart()?;
    h.app.start_at("changes", Some("alpha"));
    h.click_text("继续处理");
    h.click_text("原始证据");
    assert_eq!(h.app.nav.page, Page::Replay);
    assert_eq!(h.app.nav.focus, "alpha");
    let records = myskills::changes::list(&h.app.db)?;
    assert_eq!(records[0]["stage"], "pending");
    assert!(!records[0].to_string().contains("REDACTED"));
    Ok(())
}

#[test]
fn improvement_actions_stay_in_view_at_fractional_scales() -> Result<()> {
    let mut h = Harness::new()?;
    for dpi in [1., 1.25, 1.5] {
        for size in [vec2(960., 660.), vec2(1360., 868.)] {
            h.size = size;
            for _ in 0..2 {
                h.app.switch_theme(&h.ctx);
                h.app.start_at("changes", Some("alpha"));
                for _ in 0..3 {
                    frame(&mut h, dpi);
                }
                let output = frame(&mut h, dpi);
                for label in ["改进跟踪", "关闭  ×", "保存并跟踪", "问题证据", "相似记录"]
                {
                    assert!(
                        output.shapes.iter().any(|shape| {
                            if let Shape::Text(t) = &shape.shape
                                && t.galley.job.text == label
                            {
                                let r = Rect::from_min_size(t.pos, t.galley.size());
                                return Rect::from_min_size(Pos2::ZERO, size).contains_rect(r)
                                    && shape.clip_rect.expand(2.).contains_rect(r);
                            }
                            false
                        }),
                        "hidden {label} in {size:?} at {dpi}x"
                    );
                }
                h.app.tracking = Default::default();
            }
        }
    }
    Ok(())
}

#[test]
fn capability_snapshot_is_read_only_and_reachable_in_both_themes() -> Result<()> {
    let mut h = Harness::new()?;
    for (size, dpi) in [(vec2(960., 660.), 1.25), (vec2(1360., 868.), 1.5)] {
        h.size = size;
        h.app.switch_theme(&h.ctx);
        h.app.start_at("compare", Some("alpha"));
        h.click_text("各端能力");
        assert!(matches!(&h.app.dialog,Dialog::Capabilities(v) if v["skill"]=="alpha"));
        for _ in 0..3 {
            frame(&mut h, dpi);
        }
        let output = frame(&mut h, dpi);
        for name in [
            "关闭  ×",
            "检查连接",
            "技能目录",
            "运行时可见",
            "日志",
            "分析连接",
            "隔离文本",
            "完整包",
        ] {
            assert!(
                output.shapes.iter().any(|shape| {
                    let Shape::Text(t) = &shape.shape else {
                        return false;
                    };
                    let rect = Rect::from_min_size(t.pos, t.galley.size());
                    t.galley.job.text == name
                        && shape.clip_rect.expand(2.).contains_rect(rect)
                        && Rect::from_min_size(Pos2::ZERO, size).contains_rect(rect)
                }),
                "{name} invisible at {dpi} × {size:?}"
            );
        }
        h.click_text("关闭  ×");
        assert!(matches!(h.app.dialog, Dialog::None));
        assert_eq!(h.app.nav.page, Page::Compare);
    }
    Ok(())
}

#[test]
fn forecast_explains_the_required_restore_and_never_enables_by_visiting() -> Result<()> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    for _ in 0..2 {
        h.app.switch_theme(&h.ctx);
        h.app.start_at("backup-plan", None);
        let start = std::time::Instant::now();
        loop {
            let output = h.settle();
            if output.shapes.iter().any(
                |s| matches!(&s.shape,Shape::Text(t) if t.galley.job.text=="先完成一次手动恢复"),
            ) {
                break;
            }
            anyhow::ensure!(start.elapsed().as_secs() < 5, "没有显示恢复前置条件");
            std::thread::yield_now();
        }
        assert!(h.app.schedule.visible());
        h.click_text("关闭  ×");
        assert!(!h.app.schedule.visible());
        assert!(myskills::backup_schedule::load(&h.app.db)?.is_null());
    }
    Ok(())
}

#[test]
fn heldout_evaluation_runs_locally_and_clears_on_return() -> Result<()> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    let previous = h.app.data.tasks.items[0].review.clone();
    h.app.start_at("recommend", None);
    for _ in 0..2 {
        h.app.switch_theme(&h.ctx);
        h.click_text("对照评测");
        h.click_text("加入本组");
        h.label("请选择目标端、填写脱敏任务和对应的预期。");
        h.click_text("试用两道示例");
        h.label("2 项留出任务");
        h.click_text("开始对照");
        let mut done = false;
        for _ in 0..90 {
            if h.draw(Vec::new())
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.job.text=="默认仍用关键词"))
            {
                done = true;
                break;
            }
            std::thread::yield_now();
        }
        assert!(done, "missing local comparison");
        h.label("前三命中");
        h.label("无需技能却推荐");
        h.click_text("返回推荐");
        h.click_text("对照评测");
        h.label("0 项留出任务");
        h.click_text("返回推荐");
    }
    assert_eq!(h.app.data.tasks.items.len(), 1);
    assert_eq!(h.app.db.load()?.tasks.items[0].review, previous);
    Ok(())
}

#[test]
fn recommendation_and_evaluation_actions_fit_at_fractional_scales() -> Result<()> {
    let mut h = Harness::new()?;
    for dpi in [1.25, 1.5] {
        for size in [vec2(960., 660.), vec2(1360., 868.)] {
            h.size = size;
            for _ in 0..2 {
                h.app.switch_theme(&h.ctx);
                for (view, labels) in [
                    ("recommend", &["对照评测", "匹配本机技能"][..]),
                    ("evaluate", &["返回推荐", "加入本组", "试用两道示例"][..]),
                ] {
                    h.app.start_at(view, None);
                    for _ in 0..3 {
                        frame(&mut h, dpi);
                    }
                    let out = frame(&mut h, dpi);
                    for label in labels {
                        let (rect, clip) = out
                            .shapes
                            .iter()
                            .find_map(|s| match &s.shape {
                                Shape::Text(t) if t.galley.job.text == *label => {
                                    Some((Rect::from_min_size(t.pos, t.galley.size()), s.clip_rect))
                                }
                                _ => None,
                            })
                            .unwrap_or_else(|| panic!("missing {label} in {view}"));
                        assert!(
                            clip.expand(1.5).contains_rect(rect)
                                && Rect::from_min_size(Pos2::ZERO, size).contains_rect(rect),
                            "{label} {rect:?} {clip:?}"
                        );
                    }
                    if view == "evaluate" {
                        h.click_text("返回推荐");
                    }
                }
            }
        }
    }
    Ok(())
}

fn check_visible_actions(h: &mut Harness, labels: &[&str], hidden: &[&str]) {
    use myskills::i18n::Locale;
    for locale in Locale::ALL {
        h.app.shell.language = locale;
        for _theme in 0..2 {
            h.app.switch_theme(&h.ctx);
            for size in [vec2(960., 660.), vec2(1360., 868.)] {
                h.size = size;
                for dpi in [1., 1.25, 1.5] {
                    frame(h, dpi);
                    let output = frame(h, dpi);
                    let mut previous = Vec::<Rect>::new();
                    for label in labels.iter().map(|name| tr(name)) {
                        let (rect, clip) = output
                            .shapes
                            .iter()
                            .find_map(|s| match &s.shape {
                                Shape::Text(t) if t.galley.text() == label && !t.galley.elided => {
                                    Some((t.visual_bounding_rect(), s.clip_rect))
                                }
                                _ => None,
                            })
                            .unwrap_or_else(|| {
                                panic!("missing {label} at {dpi}x {size:?} {locale:?}")
                            });
                        assert!(
                            clip.expand(2.).contains_rect(rect)
                                && Rect::from_min_size(Pos2::ZERO, size).contains_rect(rect),
                            "{label} clipped at {dpi}x {size:?} {locale:?} {rect:?} {clip:?}"
                        );
                        assert!(
                            previous.iter().all(|r| !rect.intersects(*r)),
                            "{label} overlaps at {dpi}x {size:?} {locale:?}"
                        );
                        previous.push(rect);
                    }
                    assert!(!output.shapes.iter().any(
                        |s| matches!(&s.shape, Shape::Text(t) if hidden.iter().any(|needle| t.galley.text().contains(needle)))
                    ));
                }
            }
        }
    }
    h.app.shell.language = Locale::Zh;
}

#[test]
fn case_review_keeps_problem_numbers_and_copy_visible_on_a_small_display() -> Result<()> {
    let mut h = Harness::unconfigured(None)?;
    h.click_text("先看看工作台");
    h.wait_idle();
    let config = h.app.db.config()?;
    h.click_text("对照实验");
    h.click_text("体验三题示例");
    h.click_text("预览 Markdown");
    check_visible_actions(
        &mut h,
        &[
            "Markdown 摘要",
            "取消",
            "#2",
            "#3",
            "复制 Markdown",
            "另存为文件",
        ],
        &["$49.99"],
    );
    h.size = vec2(960., 660.);
    h.click_text("#2");
    h.wait_visible_label("查看题面和验收规则");
    assert_eq!(h.app.db.config()?, config);
    Ok(())
}

#[test]
fn restored_migration_progress_shows_the_next_step_and_blocks_schedule_links() -> Result<()> {
    let mut h = Harness::new()?;
    let archive = h._root.path().join("snapshot");
    let dest = h._root.path().join("restored");
    myskills::migration::snapshot(&h.app.db.data, &archive)?;
    myskills::migration::restore(&archive, &dest)?;
    let db = Store::new(h.app.db.home.clone(), dest)?;
    h.app = App::new(&h.ctx, db.clone(), db.load()?, true);
    let initial = db.config()?;
    h.app.start_at("backup-plan", None);
    h.wait_visible_label("恢复时与快照数量一致。后续新增的记录单独计入本机。");
    check_visible_actions(
        &mut h,
        &[
            "换机进度",
            "核对本机回执",
            "前往读取范围",
            "恢复副本已暂停读取和同步。请先确认这台电脑可读取的目录。",
            "恢复时与快照数量一致。后续新增的记录单独计入本机。",
            "本机暂无换机回执。",
        ],
        &[],
    );
    assert!(!h.app.schedule.visible() && h.app.nav.focus.is_empty());
    assert!(h.app.task.is_none());
    h.size = vec2(960., 660.);
    h.click_text("核对本机回执");
    h.wait_visible_label("恢复时与快照数量一致。后续新增的记录单独计入本机。");
    h.click_text("前往读取范围");
    assert!(matches!(h.app.nav.page, Page::Settings));
    assert_eq!(h.app.nav.tab, 0);
    assert_eq!(db.setup_state()?, "restored");
    assert_eq!(db.config()?, initial);
    Ok(())
}
