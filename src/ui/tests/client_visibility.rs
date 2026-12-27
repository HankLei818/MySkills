//! All evidence is synthetic; these tests never run a client or read a user log.
use super::*;

fn fixture() -> Result<Harness> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    let mut ds = h.app.db.load()?;
    ds.status["readable"]["skills|Codex"] = json!(["source"]);
    ds.status["readable"]["logs|Codex"] = json!(["log"]);
    let alpha = ds.skills.iter_mut().find(|s| s["slug"] == "alpha").unwrap();
    alpha["locations"] = json!([{
        "agent":"Codex", "scope":"个人", "path":h.app.db.home.join(".codex").join("skills").join("alpha"),
        "entryName":"Skill.MD", "link":false
    }]);
    ds.sessions = vec![json!({
        "id":"testing-only", "agent":"Codex", "project":"synthetic", "turns":3,
        "stats":{"removed-skill":{"count":2}},
        "events":[
            {"skill":"removed-skill","kind":"requested","failed":true,"turn":1,"time":1_710_000_000},
            {"skill":"removed-skill","kind":"read","turn":2,"time":1_710_000_010},
            {"skill":"other","kind":"loaded","turn":3,"time":1_710_000_015}
        ]
    })];
    h.app.load(ds);
    h.app.start_at("compare", Some("alpha"));
    Ok(h)
}

fn visible(frame: &FullOutput, label: &str) -> bool {
    frame.shapes.iter().any(|s| {
        matches!(&s.shape, Shape::Text(t) if t.galley.text() == label
            && s.clip_rect.expand(2.).contains_rect(Rect::from_min_size(t.pos, t.galley.size())))
    })
}

fn click_modal(h: &mut Harness, label: &str) {
    let center = h
        .settle()
        .shapes
        .iter()
        .rev()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing {label}"));
    h.click(center);
}

#[test]
fn visible_directory_uses_the_indexed_entry_name_and_does_not_claim_a_load() -> Result<()> {
    let mut h = fixture()?;
    let folder = PathBuf::from("~")
        .join(".codex")
        .join("skills")
        .join("alpha");
    for size in [vec2(960., 660.), vec2(1360., 868.)] {
        h.size = size;
        h.app.switch_theme(&h.ctx);
        h.click_text("各端能力");
        let frame = h.settle();
        for label in [
            "安装位置",
            "客户端可见性",
            "历史调用",
            "个人 · Skill.MD",
            &folder.to_string_lossy(),
            "未知",
            "在可读日志中未见此技能。",
        ] {
            assert!(visible(&frame, label), "{label} not visible at {size:?}");
        }
        assert!(!visible(&frame, "曾加载"));
        let label = |name: &str| {
            frame
                .shapes
                .iter()
                .rev()
                .find_map(|s| {
                    let Shape::Text(t) = &s.shape else {
                        return None;
                    };
                    (t.galley.text() == name).then(|| t.visual_bounding_rect())
                })
                .unwrap_or_else(|| panic!("missing {name}"))
        };
        let title = label("各端能力");
        let close = label("关闭  ×");
        assert!((title.center().y - close.center().y).abs() < 6.);
        let span = close.right() - title.left();
        assert!(label("完整包").left() > title.left() + span * 0.8);
        h.click_text("关闭  ×");
    }
    Ok(())
}

#[test]
fn selecting_an_uninstalled_name_opens_the_exact_historical_call() -> Result<()> {
    let mut h = fixture()?;
    h.click_text("各端能力");
    click_modal(&mut h, "alpha");
    h.click_text("搜索技能名称");
    h.draw(vec![Event::Text("removed".into())]);
    assert_eq!(h.app.form.text, "removed");
    h.click_text("removed-skill");
    assert!(
        matches!(&h.app.dialog,Dialog::Capabilities(report) if report["skill"]=="removed-skill")
    );
    let frame = h.settle();
    for label in ["读取入口 1", "请求失败 1", "读取入口 · 第 2 轮", "未见该项"] {
        assert!(visible(&frame, label), "{label} missing");
    }
    assert!(!visible(&frame, "明确加载 1"));
    h.click_text("读取入口 · 第 2 轮");
    assert_eq!(h.app.nav.page, Page::Replay);
    assert_eq!(h.app.nav.sid, "testing-only");
    assert_eq!(h.app.replay.selected_turn("testing-only"), Some(2));
    h.app.prev();
    assert_eq!(h.app.nav.page, Page::Compare);
    Ok(())
}

#[test]
fn disabled_logs_and_retained_events_cannot_open_a_transcript() -> Result<()> {
    let mut h = fixture()?;
    for retained in [true, false] {
        let mut ds = h.app.db.load()?;
        ds.sessions = h.app.data.sessions.clone();
        ds.status["readable"]["logs|Codex"] = json!(["log"]);
        if retained {
            ds.retained.insert("testing-only".into());
        } else {
            ds.config["noLogs"] = json!(["Codex"]);
        }
        h.app.load(ds);
        h.app.open_capabilities_for("removed-skill");
        h.app.form.name = "Codex".into();
        let frame = h.settle();
        assert!(!visible(&frame, "从未使用"));
        if retained {
            assert!(visible(&frame, "含上次扫描保留的记录。"));
            h.click_text("读取入口 · 第 2 轮");
            assert!(matches!(h.app.dialog, Dialog::Capabilities(_)));
        } else {
            assert!(visible(&frame, "日志已停用，无法核对历史调用。"));
            assert!(!visible(&frame, "读取入口 · 第 2 轮"));
            assert!(!visible(&frame, "请求失败 1"));
        }
        h.click_text("关闭  ×");
    }
    Ok(())
}

#[test]
fn all_languages_keep_the_three_questions_and_connection_action_visible() -> Result<()> {
    let mut h = fixture()?;
    h.app.open_capabilities_for("removed-skill");
    for locale in myskills::i18n::Locale::ALL {
        h.app.shell.language = locale;
        let frame = h.settle();
        for label in [
            "安装位置",
            "客户端可见性",
            "历史调用",
            "检查连接",
            "关闭  ×",
        ] {
            assert!(visible(&frame, tr(label)), "{locale:?} clips {label}");
        }
    }
    Ok(())
}

#[test]
fn deep_link_resolves_a_missing_installation_and_refresh_drops_its_snapshot() -> Result<()> {
    let mut h = fixture()?;
    h.app.start_at("capabilities", Some("removed-skill"));
    assert!(matches!(&h.app.dialog, Dialog::Capabilities(v) if v["skill"] == "removed-skill"));
    let mut ds = h.app.db.load()?;
    ds.config["noLogs"] = json!(["Codex"]);
    h.app.load(ds);
    assert!(matches!(h.app.dialog, Dialog::None));
    assert!(!visible(&h.settle(), "读取入口 · 第 2 轮"));
    Ok(())
}
