//! UI tests use only a temporary, synthetic snapshot. All twenty sessions
//! have the same project and time, and their short IDs share a prefix.
use super::*;

fn row(i: usize) -> V {
    let time = 1_700_000_000;
    let mut row = json!({
        "id":format!("shop00{i:02}"), "agent":"Codex", "parent":"",
        "time":time, "project":"paper-kite", "turns":4, "scheduledOnly":i<12,
        "events":[
            {"skill":"tax","kind":"read","time":time,"turn":1,"model":"synthetic"},
            {"skill":"cart-tests","kind":"requested","turn":2,"time":time,"line":5,"model":"alpha-2","failed":i==2||i==8,"resultLine":6},
            {"skill":"cart-tests","kind":"loaded","turn":3,"time":time,"line":7,"model":"alpha-2"}
        ]
    });
    if i >= 18 {
        row.as_object_mut().unwrap().remove("scheduledOnly");
    }
    row
}

fn harness() -> Result<Harness> {
    let mut h = Harness::new()?;
    let mut ds = h.app.db.load()?;
    ds.sessions = (0..20).map(row).collect();
    h.app.load(ds);
    h.app.go(Page::Replay);
    h.app.nav.sid = "shop0002".into();
    Ok(h)
}

fn contains(frame: &FullOutput, label: &str) -> bool {
    frame.shapes.iter().any(|s| {
        matches!(&s.shape, Shape::Text(t) if t.galley.text().contains(label) && s.clip_rect.intersects(t.visual_bounding_rect()))
    })
}

#[test]
fn collapse_twelve_checks_preserves_both_failures_and_an_appended_question_reappears() -> Result<()>
{
    let mut h = harness()?;
    assert!(contains(&h.settle(), "20 / 20"));
    h.click_text("收起纯巡检");
    let folded = h.settle();
    assert!(contains(&folded, "8 / 20"));
    assert!(contains(&folded, "12 场巡检，2 场有失败"));
    assert_eq!(h.app.nav.sid, "shop0012");
    h.click_text("12 场巡检，2 场有失败");
    assert_eq!(h.app.nav.sid, "shop0002");
    assert_eq!(h.app.replay.selected_turn("shop0002"), Some(2));
    assert!(contains(&h.settle(), "20 / 20"));
    h.click_text("收起纯巡检");
    let mut ds = h.app.db.load()?;
    ds.sessions = h.app.data.sessions.clone();
    ds.sessions[2]["scheduledOnly"] = json!(false);
    h.app.load(ds);
    let changed = h.settle();
    assert!(contains(&changed, "9 / 20"));
    assert!(contains(&changed, "11 场巡检，1 场有失败"));
    h.app.nav.query = "#shop0002".into();
    assert!(contains(&h.settle(), "1 / 20"));
    assert_eq!(h.app.nav.sid, "shop0002");
    Ok(())
}

#[test]
fn a_mixed_family_and_retained_or_unlinked_threads_stay_visible_even_with_a_filter() -> Result<()> {
    let mut h = harness()?;
    let mut ds = h.app.db.load()?;
    ds.sessions = h.app.data.sessions.clone();
    ds.sessions[2]["parent"] = json!("shop0012");
    ds.sessions[14]["parent"] = json!("shop0003");
    ds.sessions[5]["parent"] = json!("missing");
    ds.sessions[6]["parent"] = json!("shop0007");
    ds.retained.insert("shop0004".into());
    h.app.load(ds);
    h.app.nav.fold_scheduled = true;
    h.app.nav.flat_threads = true;
    let folded = h.settle();
    assert!(contains(&folded, "12 / 20"));
    assert!(contains(&folded, "8 场巡检，1 场有失败"));
    for index in [2, 3, 4, 5, 12, 14, 18, 19] {
        h.app.nav.query = format!("#shop00{index:02}");
        assert!(contains(&h.settle(), "1 / 20"), "index {index}");
    }
    h.app.nav.query = "#shop0008".into();
    assert!(contains(&h.settle(), "1 场巡检，1 场有失败"));
    h.click_text("1 场巡检，1 场有失败");
    assert_eq!(h.app.nav.sid, "shop0008");
    assert_eq!(h.app.replay.selected_turn("shop0008"), Some(2));
    Ok(())
}

#[test]
fn match_explanations_follow_authorized_fields_and_jump_to_the_skill_failure() -> Result<()> {
    let mut h = harness()?;
    h.size = vec2(960., 660.);
    h.app
        .set_titles([("shop0002".to_owned(), "修复免运费规则".into())].into());
    let stamp = shown(&h.app.data.sessions[2]["time"]);
    for (query, expected) in [
        ("#shop0002", "命中会话编号"),
        ("paper-kite", "命中项目"),
        (stamp.as_str(), "命中时间"),
        ("codex", "命中客户端"),
        ("alpha-2", "命中模型"),
        ("cart-tests", "命中技能 · cart-tests"),
        ("免运费", "命中标题"),
    ] {
        h.app.nav.query = query.into();
        let frame = h.settle();
        assert!(contains(&frame, expected), "{query} missing {expected}");
        if query == "cart-tests" {
            assert!(contains(&frame, "1 次请求失败"));
            assert_eq!(h.app.replay.selected_turn("shop0002"), Some(2));
        }
    }
    h.click_text("隐藏标题");
    let hidden = h.settle();
    assert!(h.app.no_match);
    assert!(!contains(&hidden, "命中标题"));
    assert!(!contains(&hidden, "修复免运费规则"));
    h.app.nav.filter = "有失败回执".into();
    h.app.nav.query = "tax".into();
    h.settle();
    assert!(h.app.no_match, "a different skill failed");
    h.app.nav.query = "cart-tests".into();
    assert!(contains(&h.settle(), "2 / 20"));
    Ok(())
}

#[test]
fn a_demo_and_back_navigation_restore_the_filtered_session_list_scroll() -> Result<()> {
    let mut h = harness()?;
    h.app.nav.query = "paper".into();
    h.app.nav.agent = "Codex".into();
    let pos = h.label("收起纯巡检") + vec2(0., 180.);
    h.draw(vec![
        Event::PointerMoved(pos),
        Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., -458.),
            modifiers: Modifiers::NONE,
        },
    ]);
    h.settle();
    h.settle();
    let (sid, y) = h.app.nav.session_scroll.clone().unwrap();
    assert!(y > 100.);
    h.app.open_sample();
    h.settle();
    h.key(Key::Escape, Modifiers::NONE);
    h.settle();
    assert!(h.app.sample.is_none());
    h.app.go(Page::Home);
    h.app.prev();
    h.settle();
    assert_eq!(h.app.nav.sid, sid);
    assert_eq!(h.app.nav.query, "paper");
    assert_eq!(h.app.nav.agent, "Codex");
    let offset = h.app.nav.session_scroll.as_ref().unwrap().1;
    assert!((offset - y).abs() < 2., "{y} changed to {offset}");
    Ok(())
}
