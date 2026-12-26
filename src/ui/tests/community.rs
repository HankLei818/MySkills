//! Public lookup is collapsed by default and remains offline after opt-in.
use super::*;

fn visible(h: &mut Harness, phrase: &str) -> bool {
    h.settle().shapes.iter().any(|s|matches!(&s.shape, Shape::Text(t) if t.galley.text().contains(phrase) && t.pos.y>=0. && t.pos.y<h.size.y))
}
fn reveal(h: &mut Harness, phrase: &str) {
    for _ in 0..5 {
        if visible(h, phrase) {
            return;
        }
        h.scroll_main();
    }
    assert!(visible(h, phrase), "missing text {phrase}");
}
#[test]
fn community_opt_in_is_separate_from_local_recommendation_and_never_auto_queries() -> Result<()> {
    let mut h = Harness::new()?;
    h.app.go(Page::Organize);
    h.app.nav.tab = 1;
    let title = "从公开仓库找社区技能";
    let enable = "本次启用公开仓库来源";
    reveal(&mut h, title);
    assert!(!visible(&mut h, enable));
    h.click_text(title);
    reveal(&mut h, enable);
    assert!(!visible(&mut h, "查询公开仓库"));
    h.click_text(enable);
    reveal(&mut h, "查询公开仓库");
    h.click_text("https://github.com/所有者/仓库");
    h.draw(vec![Event::Paste(
        "https://github.com/example/skills".into(),
    )]);
    for _ in 0..8 {
        assert!(!visible(&mut h, "正在匿名读取"));
    }
    assert!(visible(&mut h, "https://github.com/example/skills"));
    h.click_text(enable);
    assert!(!visible(&mut h, "查询公开仓库"));
    h.click_text(enable);
    reveal(&mut h, "查询公开仓库");
    assert!(!visible(&mut h, "https://github.com/example/skills"));
    assert!(h.app.task.is_none());
    assert_eq!(h.app.data.skills.len(), 3);
    assert!(!h.app.db.data.join("drafts").exists());
    Ok(())
}
