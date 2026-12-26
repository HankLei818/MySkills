use super::*;

fn offline() -> Result<Harness> {
    let mut h = Harness::new()?;
    let mut saved = h.app.db.config()?;
    saved["assistant"] = json!("");
    h.app.db.configure(&saved)?;
    h.app.reload();
    h.app.init_assistant();
    h.app.start_at("improve", Some("alpha"));
    h.size = vec2(960., 660.);
    Ok(h)
}

fn local_only(h: &mut Harness) {
    let frame = h.settle();
    assert!(frame.shapes.iter().all(|shape| {
        !matches!(&shape.shape, Shape::Text(t) if matches!(t.galley.job.text.as_str(),
            "测试连接" | "用 Codex 分析" | "用 Pi 分析" | "用 FreeHand 分析"))
    }));
    assert!(!h.app.advice.job_running());
    assert!(h.app.advice.lab_agents(&h.app.db).is_empty());
}

#[test]
fn disabled_assistant_can_review_sections_and_import_checked_findings() -> Result<()> {
    let mut h = offline()?;
    let saved = h.app.db.config()?;
    h.click_text("手动交换");
    h.click_text("选择指令段落");
    h.click_text("第 1 段");
    h.click_text("预览所选段落");
    local_only(&mut h);
    h.click_text("手动交给 Agent");
    h.click_text("复制分析请求");
    h.label("已复制，请核实接收方。");
    h.click_text("粘贴包含 findings 列表和证据编号的 JSON");
    let finding = json!({"findings":[{"refs":["E1"],"observation":"缺少回读","gap":"验收",
        "action":"先复核","draft":"回读后再交付。"}]})
    .to_string();
    h.draw(vec![Event::Paste(finding.replace("E1", "E999"))]);
    h.click_text("核对证据并查看");
    h.label("建议引用了预览中不存在的证据，请重新分析");
    h.click_text("返回预览");
    h.click_text("移除段落");
    h.click_text("选择指令段落");
    h.click_text("第 1 段");
    h.click_text("预览所选段落");
    h.click_text("手动交给 Agent");
    h.click_text("粘贴包含 findings 列表和证据编号的 JSON");
    h.draw(vec![Event::Paste(finding)]);
    h.click_text("核对证据并查看");
    h.label("分析建议");
    h.click_text("逐段核对修改");
    h.label("采纳此修改");
    local_only(&mut h);
    assert_eq!(h.app.db.config()?, saved);
    Ok(())
}

#[test]
fn disabled_assistant_keeps_failed_skill_and_prompt_feedback_local() -> Result<()> {
    let mut h = offline()?;
    let saved = h.app.db.config()?;
    h.app.go(Page::Labs);
    h.app.revise_from_report("未回读".into());
    h.label("核对实验反馈 · 仅带入一组验收记录");
    h.label("未回读");
    local_only(&mut h);
    h.click_text("手动交给 Agent");
    h.label("复制分析请求");
    h.click_text("关闭  ×");
    h.app
        .prompt_from_report("写入".into(), "写后回读".into(), "缺少验证".into());
    h.label("继续优化 Prompt");
    h.label("写后回读");
    h.label("缺少验证");
    local_only(&mut h);
    h.click_text("手动交给 Agent");
    h.label("复制分析请求");
    assert_eq!(h.app.nav.page, Page::Labs);
    assert_eq!(h.app.db.config()?, saved);
    Ok(())
}
