use super::*;
use myskills::suggestions::{Action as FeedbackAction, Feedback};

#[test]
fn clearing_in_another_window_during_startup_never_rebuilds_the_index() -> Result<()> {
    for sessions_only in [true, false] {
        let mut h = Harness::new()?;
        let db = h.app.db.clone();
        h.app = App::new(&h.ctx, db.clone(), db.load()?, true);
        h.app.start_at("", None);
        assert!(!h.app.data.sessions.is_empty());
        if sessions_only {
            use myskills::privacy::{Scope, clear, preview};
            let check = preview(
                &db,
                Scope {
                    sessions: true,
                    feedback: false,
                },
            )?;
            clear(&db, check)?;
        } else {
            db.clear_index()?;
        }
        h.wait_idle();
        assert!(h.app.data.sessions.is_empty());
        if sessions_only {
            assert_eq!(db.config()?["days"], 0);
            assert_eq!(h.app.settings["days"], 0);
        } else {
            assert_eq!(db.setup_state()?, "cleared");
            assert!(db.load()?.skills.is_empty());
        }
        h.restart()?;
        assert!(h.app.data.sessions.is_empty());
    }
    Ok(())
}

fn settings(dark: bool) -> Result<Harness> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    if dark {
        h.app.switch_theme(&h.ctx);
    }
    let skill = h
        .app
        .data
        .skills
        .iter()
        .find(|s| s["slug"] == "alpha")
        .unwrap();
    let mut settings = Feedback::read(&h.app.db)?;
    settings.settings(&h.app.db, false, true)?;
    settings.record(&h.app.db, "first", skill, "FreeHand", FeedbackAction::Adopt)?;
    h.app.load_picks();
    h.app.go(Page::Replay);
    h.app.nav.query = "temp-session-selection".into();
    h.app.go(Page::Settings);
    h.app.nav.tab = 1;
    h.settle();
    Ok(h)
}

// Use the actual painted + clipped bounds, including after popup height changes.
fn target(h: &mut Harness, label: &str) -> Pos2 {
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        let frame = h.settle();
        let mut seen = Vec::new();
        for shape in frame.shapes.iter().rev() {
            if let Shape::Text(t) = &shape.shape {
                let text = &t.galley.job.text;
                let rect = Rect::from_min_size(t.pos, t.galley.size());
                if text == label
                    && shape.clip_rect.expand(2.).contains_rect(rect)
                    && Rect::from_min_size(Pos2::ZERO, h.size).contains_rect(rect)
                {
                    return rect.center();
                }
                seen.push((
                    text.chars().take(42).collect::<String>(),
                    rect,
                    shape.clip_rect,
                ));
            }
        }
        assert!(
            Instant::now() < deadline,
            "missing or clipped {label} · {:?}",
            &seen[..seen.len().min(26)]
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn click(h: &mut Harness, label: &str) {
    let p = target(h, label);
    h.click(p);
}

#[test]
fn diagnostics_and_cancellation_leave_both_scopes_unchanged_in_both_themes() -> Result<()> {
    for dark in [false, true] {
        let mut h = settings(dark)?;
        click(&mut h, "管理隐私");
        assert!(h.app.privacy_busy());
        h.key(Key::Num2, Modifiers::COMMAND);
        assert_eq!(h.app.nav.page, Page::Settings);
        click(&mut h, "预览诊断摘要");
        target(&mut h, "导出 JSON");
        let output = h.settle();
        let report = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.job.text.starts_with("{\n") => Some(&t.galley.job.text),
                _ => None,
            })
            .expect("diagnostic preflight");
        assert!(!report.contains("alpha") && !report.contains("FreeHand"));
        assert_eq!(serde_json::from_str::<V>(report)?["counts"]["sessions"], 1);
        click(&mut h, "返回");
        click(&mut h, "会话索引与读取记录");
        click(&mut h, "推荐反馈记录");
        click(&mut h, "预览清除");
        target(&mut h, "1 场会话 · 1 条日志索引");
        target(&mut h, "1 条推荐反馈");
        target(&mut h, "确认清除所选");
        click(&mut h, "调整范围");
        click(&mut h, "预览清除");
        target(&mut h, "1 条推荐反馈");
        click(&mut h, "取消");
        assert!(!h.app.privacy_busy());
        assert_eq!(h.app.db.load()?.sessions.len(), 1);
        assert_eq!(Feedback::read(&h.app.db)?.rows().len(), 1);
        assert_eq!(h.app.db.config()?["days"], 30);
    }
    Ok(())
}

#[test]
fn feedback_only_keeps_visible_sessions_and_settings() -> Result<()> {
    let mut h = settings(false)?;
    let before = h.app.nav.sid.clone();
    click(&mut h, "管理隐私");
    click(&mut h, "推荐反馈记录");
    click(&mut h, "预览清除");
    target(&mut h, "1 条推荐反馈");
    click(&mut h, "确认清除所选");
    wait_for_close(&mut h);
    let feedback = Feedback::read(&h.app.db)?;
    assert!(feedback.rows().is_empty() && feedback.personal());
    assert_eq!(h.app.nav.sid, before);
    assert_eq!(h.app.data.sessions.len(), 1);
    assert_eq!(h.app.db.config()?["days"], 30);
    Ok(())
}

fn wait_for_close(h: &mut Harness) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while h.app.privacy_busy() {
        h.settle();
        assert!(Instant::now() < deadline, "privacy action did not complete");
        std::thread::sleep(Duration::from_millis(5));
    }
    h.settle();
}

#[test]
fn late_privacy_preview_keeps_cancel_and_confirm_at_their_painted_positions() -> Result<()> {
    use dialogs::Check;
    let mut h = settings(true)?;
    for language in myskills::i18n::Locale::ALL {
        h.app.shell.language = language;
        h.settle();
        h.app.open_privacy_sessions();
        // Hold the real result until the loading layout is on screen.
        let (tx, rx) = std::sync::mpsc::channel();
        let Check::Checking(result) =
            std::mem::replace(&mut h.app.privacy.preview, Check::Checking(rx))
        else {
            panic!("preview did not start");
        };
        let cancel = target(&mut h, tr("取消"));
        let adjust = target(&mut h, tr("调整范围"));
        let plan = result.recv_timeout(Duration::from_secs(4))??;
        assert!(tx.send(Ok(plan)).is_ok());
        let confirm = h
            .draw(vec![])
            .shapes
            .into_iter()
            .find_map(|s| match s.shape {
                Shape::Text(t) if t.galley.text() == tr("确认清除所选") => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect("preview should show the confirmation button");
        assert_eq!(confirm, target(&mut h, tr("确认清除所选")));
        assert_eq!(adjust, target(&mut h, tr("调整范围")));
        assert_eq!(cancel, target(&mut h, tr("取消")));
        let warning = target(&mut h, tr("本次清除无法撤销。独立快照和备份仍保留原内容。"));
        assert!(warning.y < confirm.y);
        h.click(cancel);
        assert!(!h.app.privacy_busy());
        assert_eq!(h.app.db.load()?.sessions.len(), 1);
    }
    Ok(())
}

#[test]
fn session_shortcut_previews_and_clears_transient_state_without_rescanning() -> Result<()> {
    let mut h = settings(true)?;
    h.app.form.text = "temporary review".into();
    h.scroll_main();
    click(&mut h, "清除会话索引");
    target(&mut h, "1 场会话 · 1 条日志索引");
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.app.privacy_busy());
    assert_eq!(h.app.data.sessions.len(), 1);
    click(&mut h, "清除会话索引");
    click(&mut h, "确认清除所选");
    wait_for_close(&mut h);
    assert!(h.app.data.sessions.is_empty() && h.app.lookup.is_empty());
    assert!(h.app.data.tasks.items.is_empty() && h.app.data.retained.is_empty());
    assert!(h.app.form.text.is_empty() && h.app.nav.sid.is_empty());
    assert!(h.app.back.is_empty() && h.app.forward.is_empty());
    assert_eq!(h.app.data.skills.len(), 3);
    assert!(!h.app.dirty());
    assert_eq!(h.app.settings["days"], 0);
    assert_eq!(h.app.db.config()?["days"], 0);
    assert_eq!(Feedback::read(&h.app.db)?.rows().len(), 1);
    assert!(h.app.task.is_none() && !h.app.startup);
    assert!(
        h.app
            .db
            .home
            .join(".freehand/sessions/test/log/journal.jsonl")
            .exists()
    );
    h.app.go(Page::Replay);
    h.settle();
    assert!(h.app.data.sessions.is_empty());
    Ok(())
}

#[test]
fn changed_rows_invalidate_confirmation_and_require_a_fresh_preview() -> Result<()> {
    let mut h = settings(false)?;
    click(&mut h, "管理隐私");
    click(&mut h, "会话索引与读取记录");
    click(&mut h, "推荐反馈记录");
    click(&mut h, "预览清除");
    target(&mut h, "1 条推荐反馈");
    Feedback::read(&h.app.db)?.settings(&h.app.db, true, false)?;
    click(&mut h, "确认清除所选");
    target(&mut h, "数据已变化或暂时无法写入，请重新预览。");
    assert_eq!(h.app.db.load()?.sessions.len(), 1);
    assert_eq!(Feedback::read(&h.app.db)?.rows().len(), 1);
    click(&mut h, "预览清除");
    click(&mut h, "确认清除所选");
    wait_for_close(&mut h);
    assert!(h.app.data.sessions.is_empty());
    assert!(Feedback::read(&h.app.db)?.rows().is_empty());
    assert!(h.app.picks_disabled());
    Ok(())
}

#[test]
fn pending_preferences_block_clear_but_do_not_block_diagnostics() -> Result<()> {
    let mut h = settings(false)?;
    h.app.settings["days"] = json!(90);
    assert!(h.app.dirty());
    click(&mut h, "管理隐私");
    click(&mut h, "会话索引与读取记录");
    click(&mut h, "预览清除");
    target(&mut h, "请先保存或撤销设置更改，并等待扫描或分析完成。");
    click(&mut h, "预览诊断摘要");
    target(&mut h, "索引结构检查通过");
    click(&mut h, "取消");
    assert!(h.app.dirty());
    assert_eq!(h.app.settings["days"], 90);
    assert_eq!(h.app.db.config()?["days"], 30);
    assert_eq!(h.app.db.load()?.sessions.len(), 1);
    Ok(())
}

#[test]
fn a_failed_reload_cannot_leave_cleared_sessions_on_screen() -> Result<()> {
    let mut h = settings(false)?;
    rusqlite::Connection::open(h.app.db.data.join("index.sqlite3"))?
        .execute("UPDATE meta SET data='bad-data' WHERE key='catalog'", [])?;
    click(&mut h, "管理隐私");
    click(&mut h, "会话索引与读取记录");
    click(&mut h, "预览清除");
    click(&mut h, "确认清除所选");
    wait_for_close(&mut h);
    assert!(h.app.data.sessions.is_empty() && h.app.lookup.is_empty());
    assert!(h.app.nav.sid.is_empty() && h.app.data.tasks.items.is_empty());
    assert_eq!(h.app.db.config()?["days"], 0);
    assert_eq!(Feedback::read(&h.app.db)?.rows().len(), 1);
    click(&mut h, "管理隐私");
    click(&mut h, "预览诊断摘要");
    target(&mut h, "索引或设置损坏。请保留原目录并核对已有快照。");
    click(&mut h, "取消");
    Ok(())
}

#[test]
fn local_data_descriptions_wrap_before_their_actions() -> Result<()> {
    use myskills::i18n::{self, Locale};
    let mut h = Harness::new()?;
    h.app.nav.tab = 1;
    for locale in Locale::ALL {
        i18n::activate(locale);
        // A narrow text column reproduces wide-font wrapping even with compact system fonts.
        for (width, expanded) in [(540., false), (720., true), (832., true)] {
            h.app.snapshots.open = expanded;
            style::apply(&h.ctx, expanded, width < 800.);
            let out = h.ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 1500.))),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| h.app.settings_view(ui));
                },
            );
            let bounds = |label: &str| {
                let translated = i18n::tr(label);
                out.shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text() == translated => {
                            let r = Rect::from_min_size(t.pos, t.galley.size());
                            assert!(
                                !t.galley.elided && s.clip_rect.expand(1.).contains_rect(r),
                                "{translated}: {r:?} clipped by {:?}",
                                s.clip_rect
                            );
                            Some(r)
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {translated}"))
            };
            for (description, action) in [
                ("按范围清除本机记录，或导出脱敏诊断摘要。", "管理隐私"),
                (
                    "升级前保存本机记录，恢复时写入新目录。",
                    if expanded {
                        "收起快照"
                    } else {
                        "快照与恢复"
                    },
                ),
                (
                    "单独清除会话索引并停用日志读取，保留技能目录。",
                    "清除会话索引",
                ),
            ] {
                let text = bounds(description);
                let button = bounds(action);
                assert!(
                    text.right() + 8. <= button.left(),
                    "{locale:?} width {width}: {action} {button:?} overlaps description {text:?}"
                );
            }
        }
    }
    Ok(())
}
