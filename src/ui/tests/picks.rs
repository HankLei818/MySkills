use super::*;
use myskills::suggestions::{Feedback, feedback_report};

const INPUT: &str = "例如，读取指定表格，按主键汇总并写入飞书文档。";
fn open(h: &mut Harness) {
    h.app.go(Page::Organize);
    h.app.nav.tab = 1;
    h.app.nav.id = text(
        &h.app
            .data
            .skills
            .iter()
            .find(|s| s["slug"] == "alpha")
            .unwrap()["id"],
    )
    .to_owned();
    h.settle();
}
fn visible(h: &mut Harness, label: &str) -> Pos2 {
    let frame = h.settle();
    let (r, clip) = frame
        .shapes
        .iter()
        .find_map(|s| {
            if let Shape::Text(t) = &s.shape
                && t.galley.job.text == label
            {
                Some((Rect::from_min_size(t.pos, t.galley.size()), s.clip_rect))
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("missing {label} at {:?}", h.size));
    assert!(
        Rect::from_min_size(Pos2::ZERO, h.size).contains_rect(r)
            && clip.expand(2.).contains_rect(r),
        "clipped {label} {r:?} {clip:?}"
    );
    r.center()
}
fn click(h: &mut Harness, label: &str) {
    let p = visible(h, label);
    h.click(p);
}
fn input(h: &mut Harness, query: &str) {
    click(h, INPUT);
    h.draw(vec![Event::Text(query.into())]);
    h.key(Key::Enter, Modifiers::COMMAND);
    h.settle();
}

#[test]
fn picks_compact_actions_and_long_input_remain_visible_in_both_themes() -> Result<()> {
    for dark in [false, true] {
        let mut h = Harness::new()?;
        h.size = vec2(960., 660.);
        if dark {
            h.app.switch_theme(&h.ctx);
        }
        open(&mut h);
        for label in [
            "从用例库选择",
            "匹配本机技能",
            "优化任务描述",
            "推荐反馈",
            "关闭推荐",
            "参考本机验收记录",
        ] {
            visible(&mut h, label);
        }
        input(
            &mut h,
            &format!("alpha {}", "脱敏输入会自然换行".repeat(180)),
        );
        visible(&mut h, "匹配本机技能");
        visible(&mut h, "推荐反馈");
        visible(&mut h, "推荐先核对这些技能");
        assert!(Feedback::read(&h.app.db)?.rows().is_empty());
        click(&mut h, "关闭推荐");
        assert!(h.app.picks_disabled());
        visible(&mut h, "恢复推荐");
        h.restart()?;
        open(&mut h);
        assert!(h.app.picks_disabled());
        click(&mut h, "恢复推荐");
        visible(&mut h, "匹配本机技能");
        assert!(!Feedback::read(&h.app.db)?.personal());
    }
    Ok(())
}

#[test]
fn picks_native_click_adoption_dismiss_restore_and_privacy() -> Result<()> {
    let mut h = Harness::new()?;
    h.size = vec2(1380., 1010.);
    open(&mut h);
    input(&mut h, "beta UNSAVED_TASK_CONTENT");
    visible(&mut h, "本机已有 · 待选目标端");
    click(&mut h, "查看依据");
    let report = feedback_report(&h.app.db, &h.app.data)?;
    assert_eq!(report["clicked"], 1);
    assert_eq!(report["adopted"], 0);
    click(&mut h, "收起依据");
    click(&mut h, "采纳");
    let report = feedback_report(&h.app.db, &h.app.data)?;
    assert_eq!(report["adopted"], 1);
    assert_eq!(report["used"], 0);
    click(&mut h, "撤销采纳");
    click(&mut h, "暂缓 7 天");
    visible(&mut h, "匹配到的技能已隐藏，可在「推荐反馈」中恢复。");
    click(&mut h, "推荐反馈");
    click(&mut h, "恢复显示");
    click(&mut h, "收起反馈");
    click(&mut h, "不适用");
    click(&mut h, "权限不足");
    let saved = Feedback::read(&h.app.db)?;
    assert_eq!(saved.rows()[0]["reason"], "权限不足");
    assert!(
        !json!(saved.rows())
            .to_string()
            .contains("UNSAVED_TASK_CONTENT")
    );
    click(&mut h, "推荐反馈");
    click(&mut h, "清除反馈");
    assert!(!Feedback::read(&h.app.db)?.rows().is_empty());
    click(&mut h, "确认清除全部反馈");
    assert!(Feedback::read(&h.app.db)?.rows().is_empty());
    click(&mut h, "收起反馈");
    click(&mut h, "查看位置");
    assert_eq!(h.app.nav.page, Page::Library);
    assert_eq!(h.app.nav.tab, 3);
    assert_eq!(h.app.skill().unwrap()["slug"], "beta");
    Ok(())
}

#[test]
fn picks_case_library_and_retest_keep_the_original_selected_source() -> Result<()> {
    let mut h = Harness::new()?;
    h.size = vec2(1320., 960.);
    open(&mut h);
    myskills::lab::handle(
        "save",
        &json!({"id":h.app.nav.id,"name":"仅测试用例","task":"beta","rule":"返回核验记录"}),
        &h.app.db.data,
        &h.app.data.skills,
    )?;
    click(&mut h, "从用例库选择");
    click(&mut h, "仅测试用例");
    click(&mut h, "匹配本机技能");
    click(&mut h, "参考本机验收记录");
    assert!(Feedback::read(&h.app.db)?.personal());
    let start = Instant::now();
    while !h
        .settle()
        .shapes
        .iter()
        .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.job.text=="用此技能复测"))
    {
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "personal search did not finish"
        );
        std::thread::yield_now();
    }
    click(&mut h, "用此技能复测");
    assert_eq!(h.app.nav.page, Page::Labs);
    assert_eq!(h.app.skill().unwrap()["slug"], "beta");
    assert_eq!(feedback_report(&h.app.db, &h.app.data)?["adopted"], 0);
    Ok(())
}
