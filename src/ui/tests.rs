use super::*;
use std::fs;

#[test]
fn mixed_script_visible_centers_match_at_native_and_scaled_sizes() {
    use eframe::egui::epaint::text::Fonts;
    for dpi in [1., 1.25, 1.5, 2.] {
        let fonts = Fonts::new(dpi, 2048, app_fonts());
        let has_chinese = fonts.has_glyphs(&FontId::proportional(14.), "用分析");
        #[cfg(target_os = "macos")]
        assert!(has_chinese, "missing system CJK face");
        if !has_chinese {
            return;
        }
        for family in [FontFamily::Proportional, medium()] {
            for size in [12., 13., 14., 15., 16., 18., 24., 27.] {
                let line = fonts.layout_no_wrap(
                    "用 AI 分析 48".into(),
                    FontId::new(size, family.clone()),
                    C::WHITE,
                );
                // Measure visible glyphs rather than the logical row / button rectangles.
                let mut centers = [0.; 3];
                for g in &line.rows[0].glyphs {
                    let (script, count) = match g.chr {
                        ' ' => continue,
                        'A' | 'I' => (1, 2.),
                        '4' | '8' => (2, 2.),
                        _ => (0, 3.),
                    };
                    let ink = g.pos.y + g.uv_rect.offset.y + g.uv_rect.size.y * 0.5;
                    centers[script] += (ink - line.rect.height() * 0.5) / count;
                }
                let limit = if cfg!(target_os = "macos") && size == 14. && dpi == 2. {
                    0.5
                } else {
                    1.05 / dpi + 0.5
                };
                for center in &centers[1..] {
                    assert!(
                        (center - centers[0]).abs() <= limit,
                        "size={size}, dpi={dpi}, font={family:?}, CJK/AI/numbers={centers:?}"
                    );
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn dock_artwork_matches_the_bundle_safe_area() {
    let image = icon();
    assert_eq!((image.width, image.height), (256, 256));
    let mut bounds = (256, 256, 0, 0);
    for (i, pixel) in image.rgba.chunks_exact(4).enumerate() {
        if pixel[3] >= 128 {
            let (x, y) = (i % 256, i / 256);
            bounds = (
                bounds.0.min(x),
                bounds.1.min(y),
                bounds.2.max(x),
                bounds.3.max(y),
            );
        }
    }
    // The 1024 px macOS artwork has 100 px of transparent space on each side.
    assert_eq!(bounds, (25, 25, 230, 230));
}

struct Harness {
    _root: tempfile::TempDir,
    ctx: Context,
    app: App,
    size: Vec2,
    time: f64,
}

impl Harness {
    fn new() -> Result<Self> {
        let root = tempfile::tempdir()?;
        let home = root.path().join("用户");
        let state = root.path().join("state");
        for name in [
            "alpha",
            "beta",
            "新建工作流-长名称测试-alpha-very-long-skill-name-many-characters",
        ] {
            let path = home.join(".agents/skills").join(name);
            fs::create_dir_all(&path)?;
            fs::write(
                path.join("SKILL.md"),
                format!("---\nname: {name}\ndescription: 这是一段简短的说明\n---\nRead"),
            )?;
        }
        let path = home.join(".freehand/sessions/test/log");
        fs::create_dir_all(&path)?;
        let events = [
            json!({"kind":"user","text":"REDACTED"}),
            json!({"kind":"model_call","model":"demo","input_tokens":10,"output_tokens":4}),
            json!({"kind":"tool_call","ts":myskills::store::now(),"tool":"bash","args":{"command":"cat ~/.agents/skills/alpha/SKILL.md"}}),
            json!({"kind":"tool_result","exit_code":0,"output":"REDACTED"}),
        ];
        fs::write(
            path.join("journal.jsonl"),
            events
                .iter()
                .map(V::to_string)
                .collect::<Vec<_>>()
                .join("\n")
                + "\n",
        )?;
        let db = Store::new(home, state)?;
        db.set_appearance(&json!({"language":"zh-CN"}))?;
        db.scan(Default::default())?;
        let data = db.load()?;
        assert_eq!(data.skills.len(), 3);
        assert_eq!(data.sessions.len(), 1);
        let ctx = Context::default();
        let app = App::new(&ctx, db, data, false);
        Ok(Self {
            _root: root,
            ctx,
            app,
            size: vec2(1280., 860.),
            time: 0.,
        })
    }
    fn draw(&mut self, events: Vec<Event>) -> FullOutput {
        self.time += 0.08;
        let modifiers = events
            .iter()
            .find_map(|e| match e {
                Event::Key { modifiers, .. } | Event::PointerButton { modifiers, .. } => {
                    Some(*modifiers)
                }
                _ => None,
            })
            .unwrap_or_default();
        self.ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                time: Some(self.time),
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| self.app.render(ctx),
        )
    }
    fn settle(&mut self) -> FullOutput {
        self.draw(vec![]);
        self.draw(vec![]);
        self.draw(vec![])
    }
    fn label(&mut self, label: &str) -> Pos2 {
        self.settle()
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.job.text == label => Some(t.pos + t.galley.size() * 0.5),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing label {label} on {:?}", self.app.nav.page))
    }
    fn click(&mut self, pos: Pos2) {
        self.pointer_click(pos, PointerButton::Primary, Modifiers::NONE);
    }
    fn pointer_click(&mut self, pos: Pos2, btn: PointerButton, modifiers: Modifiers) {
        let button = |pressed| Event::PointerButton {
            pos,
            button: btn,
            modifiers,
            pressed,
        };
        self.draw(vec![Event::PointerMoved(pos)]);
        self.draw(vec![Event::PointerMoved(pos), button(true)]);
        self.draw(vec![button(false)]);
        self.settle();
    }
    fn click_text(&mut self, label: &str) {
        let pos = self.label(label);
        self.click(pos)
    }
    fn scroll_main(&mut self) {
        self.draw(vec![
            Event::PointerMoved(pos2(self.size.x * 0.68, self.size.y * 0.75)),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., -650.),
                modifiers: Modifiers::NONE,
            },
        ]);
        self.settle();
    }
    fn key(&mut self, key: Key, modifiers: Modifiers) {
        let event = |pressed| Event::Key {
            key,
            pressed,
            repeat: false,
            physical_key: None,
            modifiers,
        };
        self.draw(vec![event(true)]);
        self.draw(vec![event(false)]);
    }
}

#[test]
fn opening_by_name_keeps_the_installed_skills_lab_history() -> Result<()> {
    let mut h = Harness::new()?;
    let mut data = h.app.db.load()?;
    let mut draft = data
        .skills
        .iter()
        .find(|s| s["slug"] == "alpha")
        .unwrap()
        .clone();
    let installed = draft["id"].clone();
    draft["id"] = json!("draft");
    draft["locations"][0]["scope"] = json!("草稿");
    data.skills.insert(0, draft);
    h.app.load(data);
    h.app.start_at("labs", Some("alpha"));
    assert_eq!(h.app.skill().unwrap()["id"], installed);
    Ok(())
}
#[test]
fn native_click_through_chart_review_and_return() -> Result<()> {
    let mut gui = Harness::new()?;
    gui.click_text("技能库");
    assert_eq!(gui.app.nav.page, Page::Library);
    gui.click_text("跨端对比  →");
    assert_eq!(gui.app.nav.page, Page::Compare);
    let mut bar = gui.label("FreeHand");
    bar.x = 600.;
    gui.click(bar);
    assert_eq!(gui.app.nav.agent, "FreeHand");
    gui.scroll_main();
    gui.click_text("待核验");
    assert_eq!(gui.app.nav.page, Page::Replay);
    assert_eq!(gui.app.nav.focus, "alpha");
    gui.click_text("人工复核");
    assert!(matches!(gui.app.dialog, Dialog::Review(_)));
    let pass = gui
        .settle()
        .shapes
        .into_iter()
        .rev()
        .find_map(|s| match s.shape {
            Shape::Text(t) if t.galley.job.text == "通过" => Some(t.pos + t.galley.size() * 0.5),
            _ => None,
        })
        .expect("final acceptance option");
    gui.click(pass);
    assert_eq!(gui.app.form.result, 1);
    gui.click_text("记录核验的交付物、结果或仍存在的问题");
    gui.draw(vec![Event::Text("检查过交付文件，符合验收规则。".into())]);
    gui.click_text("保存判定");
    assert_eq!(
        gui.app.db.load()?.sessions[0]["reviews"]["alpha"]["result"],
        "pass"
    );
    gui.key(Key::ArrowLeft, Modifiers::ALT);
    assert_eq!(gui.app.nav.page, Page::Compare);
    assert_eq!(gui.app.nav.agent, "FreeHand");
    assert_eq!(grade(&gui.app.data.sessions[0], "alpha"), 1);
    Ok(())
}

#[test]
fn shortcuts_open_search_filter_and_navigate_without_a_mouse() -> Result<()> {
    let mut gui = Harness::new()?;
    gui.settle();
    gui.key(Key::K, Modifiers::COMMAND);
    assert!(matches!(gui.app.dialog, Dialog::Search));
    gui.settle();
    gui.draw(vec![Event::Text("beta".into())]);
    assert_eq!(gui.app.form.name, "beta");
    gui.key(Key::Enter, Modifiers::NONE);
    assert!(matches!(gui.app.dialog, Dialog::None));
    assert_eq!(gui.app.skill().unwrap()["slug"], "beta");
    gui.key(Key::Num2, Modifiers::COMMAND);
    assert_eq!(gui.app.nav.page, Page::Replay);
    gui.key(Key::Num1, Modifiers::COMMAND);
    gui.app.nav.query = "this cannot match".into();
    gui.settle();
    assert!(gui.app.no_match);
    gui.click_text("清除筛选");
    assert!(!gui.app.no_match);
    Ok(())
}

#[test]
fn select_all_in_help_does_not_select_skills_behind_it() -> Result<()> {
    let seen = |out: &FullOutput, value: &str| {
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(text) if text.galley.text().contains(value)))
    };
    let mut h = Harness::new()?;
    h.app.go(Page::Library);
    h.app.shell.help = true;
    h.settle();
    h.key(Key::A, Modifiers::COMMAND);
    h.app.shell.help = false;
    assert!(!seen(&h.settle(), "已选 3 项"));
    h.key(Key::A, Modifiers::COMMAND);
    assert!(seen(&h.settle(), "已选 3 项"));
    Ok(())
}

#[test]
fn closing_a_window_preserves_draft_until_explicit_discard() -> Result<()> {
    use myskills::i18n::Locale;

    fn request_close(h: &mut Harness) -> bool {
        h.time += 0.08;
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, h.size)),
            time: Some(h.time),
            ..Default::default()
        };
        raw.viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .events
            .push(ViewportEvent::Close);
        let out = h.ctx.run(raw, |ctx| h.app.render(ctx));
        out.viewport_output[&ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::CancelClose)
    }

    for language in Locale::ALL {
        let mut h = Harness::new()?;
        h.app.shell.language = language;
        h.size = vec2(960., 660.);
        h.settle();
        assert!(!request_close(&mut h));
        h.app.new_skill_draft();
        h.app.form.text = "example".into();
        h.settle();
        for escape in [true, false] {
            assert!(request_close(&mut h));
            h.settle();
            assert!(!h.app.navigation_available(&h.ctx));
            if escape {
                h.key(Key::Escape, Modifiers::NONE);
            } else {
                h.click_text(tr("继续编辑"));
            }
            assert!(h.app.close_request == dialogs::CloseRequest::Idle);
            assert!(matches!(h.app.dialog, Dialog::Edit(false)));
            assert_eq!(h.app.form.text, "example");
        }
        assert!(request_close(&mut h));
        h.click_text(tr("放弃修改"));
        assert!(h.app.close_request == dialogs::CloseRequest::Discard);
        assert!(!request_close(&mut h));
    }
    Ok(())
}

#[test]
fn organize_from_sidebar_and_undo_with_keyboard_input() -> Result<()> {
    let mut gui = Harness::new()?;
    gui.size = vec2(960., 660.);
    gui.click_text("智能优化");
    assert_eq!(gui.app.nav.page, Page::Organize);
    gui.click_text("技能库");
    let row = gui.label("我的分类");
    gui.click(pos2(157., row.y));
    assert!(matches!(
        gui.app.dialog,
        Dialog::Organize(organizer::Action::Create)
    ));
    gui.draw(vec![Event::Text("办公协作".into())]);
    gui.click_text("保存");
    assert!(
        gui.app
            .db
            .load()?
            .categories
            .values()
            .any(|s| s == "办公协作")
    );
    gui.click_text("撤销");
    assert!(gui.app.db.load()?.categories.is_empty());
    gui.click_text("选择");
    assert_eq!(gui.app.nav.page, Page::Library);
    gui.click_text("全选当前列表");
    gui.label("已选择 3 项技能");
    gui.click_text("归档");
    assert!(
        gui.app
            .db
            .load()?
            .skills
            .iter()
            .all(|s| s["archived"] == true)
    );
    gui.click_text("撤销");
    assert!(
        gui.app
            .db
            .load()?
            .skills
            .iter()
            .all(|s| s["archived"] != true)
    );
    Ok(())
}

#[test]
fn compact_view_preserves_actions_and_status_with_long_names() -> Result<()> {
    let mut gui = Harness::new()?;
    gui.size = vec2(960., 660.);
    let long = "项目代号及资料归档和验收记录".repeat(9);
    let data = Arc::get_mut(&mut gui.app.data).unwrap();
    data.sessions[0]["project"] = json!(long);
    data.sessions[0]["model"] = json!(long);
    // Comparison counts only events that actually match the chosen model.
    let mut event = data.sessions[0]["events"][0].clone();
    event["model"] = json!(long);
    data.sessions[0]["events"] = V::Array(vec![event; 1234]);
    data.sessions[0]["stats"]["alpha"]["count"] = json!(1234);
    gui.click_text("技能库");
    gui.click_text("文件");
    gui.settle();
    gui.app.file = format!("{long}/SKILL.md");
    let edit = gui.label("编辑为草稿");
    assert!(edit.x < gui.size.x - 52.);
    gui.app.go(Page::Compare);
    gui.app.nav.model = long.clone();
    gui.app.nav.project = long;
    let run = gui
        .settle()
        .shapes
        .into_iter()
        .find_map(|s| match s.shape {
            Shape::Text(t) if t.galley.job.text == "对照实验" && t.pos.x > gui.size.x / 2. => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            _ => None,
        })
        .expect("visible comparison action");
    assert!(run.x < gui.size.x - 52.);
    gui.scroll_main();
    let out = gui.settle();
    let mut event_count = None;
    let mut status = None;
    for s in out.shapes {
        if let Shape::Text(t) = s.shape {
            let value = &t.galley.job.text;
            if value == "1234 条事件" {
                event_count = Some(t.pos.x + t.galley.size().x);
            } else if value == "待核验" {
                status = Some(t.pos.x);
            }
        }
    }
    assert!(event_count.expect("event count") + 10. < status.expect("status"));
    Ok(())
}

#[test]
fn production_views_and_dialogs_render_at_compact_and_desktop_sizes() -> Result<()> {
    let mut gui = Harness::new()?;
    for size in [vec2(960., 660.), vec2(1480., 940.)] {
        gui.size = size;
        for (page, count) in [
            (Page::Home, 1),
            (Page::Library, 5),
            (Page::Matrix, 3),
            (Page::Replay, 1),
            (Page::Compare, 1),
            (Page::Settings, 6),
            (Page::Organize, 4),
            (Page::Collection, 1),
            (Page::Archived, 1),
            (Page::Bin, 1),
            (Page::Clean, 4),
            (Page::Backup, 1),
            (Page::Labs, 1),
        ] {
            gui.app.go(page);
            for tab in 0..count {
                gui.app.nav.tab = tab;
                let out = gui.settle();
                assert!(out.shapes.len() > 18);
                for s in out.shapes {
                    if let Shape::Text(t) = s.shape {
                        assert!(t.pos.is_finite() && t.galley.size().is_finite());
                        if t.pos.y < size.y && s.clip_rect.contains(t.pos) {
                            assert!(
                                t.pos.x <= size.x,
                                "{:?} {:?} {}",
                                page,
                                t.pos,
                                t.galley.job.text
                            );
                        }
                    }
                }
            }
        }
        gui.app.go(Page::Library);
        for d in [
            Dialog::Index,
            Dialog::Search,
            Dialog::Filter,
            Dialog::Edit(false),
            Dialog::Review("alpha".into()),
            Dialog::Install,
            Dialog::History,
            Dialog::Rule,
            Dialog::Organize(organizer::Action::Manage),
            Dialog::Organize(organizer::Action::Create),
            Dialog::Organize(organizer::Action::Scope),
            Dialog::Organize(organizer::Action::Suggest),
            Dialog::Upstream,
        ] {
            gui.app.open(d);
            let button = gui.label("关闭  ×");
            assert!(Rect::from_min_size(Pos2::ZERO, size).contains(button));
            gui.click(button);
            assert!(matches!(gui.app.dialog, Dialog::None));
        }
    }
    Ok(())
}

#[test]
fn library_context_menu_and_shift_drag_respect_selection_and_undo() -> Result<()> {
    use myskills::organize::Change;
    let mut gui = Harness::new()?;
    gui.app.db.organize(Change::Create("办公协作"))?;
    gui.app.reload();
    gui.click_text("技能库");
    let beta = gui.label("beta");
    gui.pointer_click(beta, PointerButton::Secondary, Modifiers::NONE);
    gui.click_text("收藏");
    let records = gui.app.db.load()?;
    assert_eq!(
        records
            .skills
            .iter()
            .filter(|s| s["starred"] == true)
            .count(),
        1
    );
    assert!(
        records
            .skills
            .iter()
            .any(|s| s["slug"] == "beta" && s["starred"] == true)
    );
    gui.click_text("我的收藏");
    gui.label("beta");
    gui.click_text("技能库");
    gui.click_text("alpha");
    let beta = gui.label("beta");
    gui.pointer_click(beta, PointerButton::Primary, Modifiers::SHIFT);
    gui.label("已选择 2 项技能");
    let from = gui.label("alpha");
    let to = gui.label("办公协作");
    let drag = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
        pressed,
    };
    gui.draw(vec![Event::PointerMoved(from)]);
    gui.draw(vec![drag(from, true)]);
    gui.draw(vec![Event::PointerMoved(from + vec2(-18., 0.))]);
    gui.draw(vec![Event::PointerMoved(to)]);
    gui.draw(vec![drag(to, false)]);
    gui.settle();
    let after = gui.app.db.load()?;
    assert_eq!(
        after
            .skills
            .iter()
            .filter(|s| s["group"] == "办公协作")
            .count(),
        2
    );
    gui.click_text("撤销");
    let undone = gui.app.db.load()?;
    assert!(undone.skills.iter().all(|s| text(&s["group"]).is_empty()));
    assert!(
        undone
            .skills
            .iter()
            .any(|s| s["slug"] == "beta" && s["starred"] == true)
    );
    Ok(())
}

#[test]
fn native_theme_switch_persists_and_retains_library_navigation() -> Result<()> {
    let mut gui = Harness::new()?;
    gui.click_text("技能库");
    gui.click_text("文件");
    let selected = gui.app.nav.id.clone();
    let old = pal().bg;
    for _ in 0..2 {
        let previous = pal().bg;
        gui.app.switch_theme(&gui.ctx);
        gui.settle();
        assert_ne!(pal().bg, previous);
        assert_eq!(
            gui.app.db.appearance()?["theme"],
            if gui.ctx.style().visuals.dark_mode {
                "dark"
            } else {
                "light"
            }
        );
        assert_eq!(gui.app.nav.id, selected);
        assert_eq!(gui.app.nav.tab, 1);
        for size in [vec2(960., 660.), vec2(1360., 869.)] {
            gui.size = size;
            for title in ["AI 分析", "编辑为草稿", "验收规则"] {
                let center = gui.label(title);
                assert!(
                    Rect::from_min_size(Pos2::ZERO, size).contains(center),
                    "{title} out of frame at {center:?}"
                );
            }
        }
    }
    assert_eq!(pal().bg, old);
    Ok(())
}

#[test]
fn both_search_icons_stay_left_of_placeholder_and_query() -> Result<()> {
    let mut gui = Harness::new()?;
    for size in [vec2(960., 660.), vec2(1360., 869.)] {
        gui.size = size;
        for (page, hint) in [
            (Page::Library, "搜索技能或版本"),
            (Page::Replay, "搜索标题、项目、技能、模型"),
        ] {
            gui.app.go(page);
            for phrase in [hint, "未匹配的关键词"] {
                gui.app.nav.query = if phrase == hint {
                    String::new()
                } else {
                    phrase.into()
                };
                let frame = gui.settle();
                let label = frame
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.job.text == phrase => {
                            Some(Rect::from_min_size(t.pos, t.galley.size()))
                        }
                        _ => None,
                    })
                    .expect("search text");
                let icon = frame
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Circle(c)
                            if (c.radius - 5.8).abs() < 0.1
                                && (c.center.y - label.center().y).abs() < 4.
                                && (c.center.x - label.left()).abs() < 36. =>
                        {
                            Some(c)
                        }
                        _ => None,
                    })
                    .expect("search icon near field");
                let space = label.left() - icon.center.x - icon.radius;
                assert!(
                    (8.0..=14.).contains(&space),
                    "{page:?} {phrase}: {space} px"
                );
            }
        }
        gui.app.switch_theme(&gui.ctx);
    }
    Ok(())
}

#[test]
fn library_filter_popup_allows_selecting_a_nested_choice() -> Result<()> {
    let mut gui = Harness::new()?;
    gui.click_text("技能库");
    let row = gui.label("搜索技能或版本");
    gui.click(pos2(487., row.y));
    gui.click_text("全部状态");
    gui.click_text("已收藏");
    assert_eq!(gui.app.nav.filter, "已收藏");
    assert!(gui.app.no_match);
    gui.click_text("重置");
    gui.click_text("完成");
    assert!(!gui.app.no_match);
    assert!(gui.app.nav.filter.is_empty());
    Ok(())
}

#[test]
fn categorize_same_name_once_and_undo_only_the_proposed_sources() -> Result<()> {
    let mut gui = Harness::new()?;
    for location in [".codex/skills/git-review", ".claude/skills/git-review"] {
        let path = gui.app.db.home.join(location);
        fs::create_dir_all(&path)?;
        fs::write(path.join("SKILL.md"), "Review")?;
    }
    gui.app.db.inventory()?;
    gui.app.reload();
    gui.click_text("技能库");
    gui.app.suggest_groups();
    gui.click_text("采纳 1 项");
    let records = gui.app.db.load()?;
    assert_eq!(
        records
            .skills
            .iter()
            .filter(|s| !text(&s["category"]).is_empty())
            .count(),
        2
    );
    assert!(
        records
            .skills
            .iter()
            .filter(|s| s["slug"] == "git-review")
            .all(|s| !text(&s["category"]).is_empty())
    );
    gui.click_text("撤销");
    assert!(gui.app.db.load()?.categories.is_empty());
    Ok(())
}

#[test]
fn pasting_a_fingerprint_opens_version_evidence_instead_of_name_history() -> Result<()> {
    let mut gui = Harness::new()?;
    gui.click_text("技能库");
    let target = gui
        .app
        .data
        .skills
        .iter()
        .find(|s| s["slug"] == "beta")
        .unwrap()
        .clone();
    gui.click_text("搜索技能或版本");
    gui.draw(vec![Event::Text(short(&target["version"]).to_uppercase())]);
    gui.settle();
    assert_eq!(gui.app.nav.id, target["id"]);
    assert_eq!(gui.app.nav.focus, gui.app.nav.id);
    gui.label("版本验证");
    gui.click_text("查看同名历史");
    assert!(gui.app.nav.focus.is_empty());
    Ok(())
}

#[test]
fn workbench_drills_into_real_events_and_remembers_navigation() -> Result<()> {
    let mut gui = Harness::new()?;
    gui.size = vec2(1360., 868.);
    gui.settle();
    assert_eq!(gui.app.nav.page, Page::Home);
    gui.click_text("7 天");
    gui.click_text("技能事件");
    let pt = gui.label("技能活动");
    gui.click(pt + vec2(200., 170.));
    gui.click_text("关闭");
    gui.click_text("查看全部 1 个技能  →");
    gui.click_text("查看事件");
    gui.label("近 7 天 · 1 场会话 · 1 条事件");
    gui.click_text("全部排行");
    gui.click_text("alpha    ·    1 场会话");
    assert_eq!(gui.app.nav.page, Page::Library);
    assert_eq!(gui.app.skill().unwrap()["slug"], "alpha");
    gui.key(Key::ArrowLeft, Modifiers::ALT);
    assert_eq!(gui.app.nav.page, Page::Home);
    gui.key(Key::ArrowRight, Modifiers::ALT);
    assert_eq!(gui.app.nav.page, Page::Library);
    gui.key(Key::K, Modifiers::COMMAND);
    gui.draw(vec![Event::Text("对照实验".into())]);
    assert_eq!(gui.app.form.name, "对照实验");
    gui.key(Key::Enter, Modifiers::NONE);
    assert_eq!(gui.app.nav.page, Page::Labs);
    Ok(())
}
#[test]
fn workbench_unknown_event_opens_the_exact_evidence_in_both_themes() -> Result<()> {
    for (width, height) in [(960., 660.), (1360., 868.)] {
        let mut gui = Harness::new()?;
        gui.size = vec2(width, height);
        let mut ds = gui.app.db.load()?;
        let now = ds.status["finished"].as_i64().unwrap();
        ds.sessions[0]["events"] = json!([
            {"skill":"alpha","kind":"requested","failed":true,"turn":1,"line":7,"time":now-40*86400},
            {"skill":"alpha","kind":"read","turn":1,"line":9,"time":null}
        ]);
        ds.sessions[0]["stats"]["expected"] = json!({"manual":true,"count":0});
        gui.app.load(ds);
        if width < 1000. {
            gui.app.switch_theme(&gui.ctx);
        }
        gui.click_text("7 天");
        gui.click_text("技能事件");
        gui.label("期间没有带日期的技能事件");
        gui.click_text("时间未知 1 条  →");
        gui.label("时间未知的技能事件");
        gui.click_text("alpha");
        assert_eq!(gui.app.nav.page, Page::Replay);
        assert_eq!(gui.app.nav.focus, "alpha");
        gui.key(Key::ArrowLeft, Modifiers::ALT);
        assert_eq!(gui.app.nav.page, Page::Home);
        gui.click_text("活跃会话");
        gui.label("会话最近活动日");
    }
    Ok(())
}

#[test]
fn agent_default_is_separate_from_appearance_and_scan_preferences() -> Result<()> {
    use myskills::advisor::discovery;
    let mut gui = Harness::new()?;
    let config = gui.app.db.config()?;
    assert!(!discovery::quick_mode(&gui.app.db)?);
    discovery::set_quick_mode(&gui.app.db, true)?;
    gui.app.switch_theme(&gui.ctx);
    assert!(discovery::quick_mode(&gui.app.db)?);
    assert_eq!(gui.app.db.config()?, config);
    Ok(())
}
impl Harness {
    fn unconfigured(home: Option<PathBuf>) -> Result<Self> {
        Self::first_launch(home, Some("zh-CN"))
    }
    fn first_launch(home: Option<PathBuf>, language: Option<&str>) -> Result<Self> {
        let root = tempfile::tempdir()?;
        let home = match home {
            Some(p) => p,
            None => {
                let p = root.path().join("home");
                let dir = p.join(".agents/skills/audit");
                fs::create_dir_all(&dir)?;
                fs::write(dir.join("SKILL.md"), "---\nname: audit\n---\nCheck")?;
                let log = p.join(".freehand/sessions/scenario/log");
                fs::create_dir_all(&log)?;
                fs::write(
                    log.join("journal.jsonl"),
                    "{\"kind\":\"user\",\"text\":\"not stored\"}\n{\"kind\":\"model_call\",\"model\":\"demo\"}\n",
                )?;
                p
            }
        };
        let db = Store::new(home, root.path().join("isolated"))?;
        if let Some(code) = language {
            db.set_appearance(&json!({"language":code}))?;
        }
        let ctx = Context::default();
        let mut app = App::new(&ctx, db.clone(), db.load()?, true);
        app.start_at("", None);
        Ok(Self {
            _root: root,
            ctx,
            app,
            size: vec2(1360., 868.),
            time: 0.,
        })
    }
    fn wait_idle(&mut self) {
        let start = Instant::now();
        loop {
            self.draw(vec![]);
            if self.app.task.is_none() && !self.app.access.checking() {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(300),
                "background operation did not return"
            );
            std::thread::sleep(Duration::from_millis(18));
        }
        self.settle();
    }
    fn restart(&mut self) -> Result<()> {
        let db = self.app.db.clone();
        self.ctx = Context::default();
        self.app = App::new(&self.ctx, db.clone(), db.load()?, true);
        self.app.start_at("", None);
        self.wait_idle();
        Ok(())
    }
}
#[test]
fn quick_replay_starts_with_no_access_and_only_scans_the_confirmed_client() -> Result<()> {
    let mut h = Harness::unconfigured(None)?;
    h.size = vec2(960., 660.);
    let home = &h.app.db.home;
    let logs = home.join(".codex/sessions");
    fs::create_dir_all(&logs)?;
    fs::write(
        logs.join("hidden.jsonl"),
        r#"{"type":"session_meta","payload":{"id":"hidden"}}"#,
    )?;
    let folder = home.join(".freehand/skills/visible");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("SKILL.md"), "---\nname: visible\n---\nsample")?;
    let before = h.app.db.config()?;
    h.click_text("复盘我的会话");
    h.click_text("确认并扫描");
    assert!(!h.app.access.checking() && h.app.task.is_none());
    h.click_text("FreeHand");
    h.click_text("近 7 天");
    h.click_text("返回");
    assert_eq!(h.app.db.setup_state()?, "new");
    assert_eq!(h.app.db.config()?, before);
    h.click_text("复盘我的会话");
    h.click_text("FreeHand");
    h.click_text("近 7 天");
    h.click_text("确认并扫描");
    h.wait_idle();
    let cfg = h.app.db.config()?;
    assert_eq!(cfg["days"], 7);
    assert_eq!(cfg["assistant"], "");
    assert_eq!(cfg["skills"], false);
    assert_eq!(h.app.nav.page, Page::Home);
    assert!(h.app.data.skills.is_empty());
    assert_eq!(h.app.data.sessions.len(), 1);
    assert_eq!(h.app.data.sessions[0]["agent"], "FreeHand");
    assert_eq!(h.app.data.status["total"], 1);
    assert!(h.app.last_replay().is_none());
    h.click_text("查看全部轮次");
    h.wait_idle();
    assert_eq!(h.app.nav.page, Page::Replay);
    assert!(h.app.replay.answers_open());
    let sid = h.app.nav.sid.clone();
    assert_eq!(h.app.last_replay(), Some((sid.clone(), 1)));
    h.restart()?;
    assert_eq!(h.app.nav.page, Page::Home);
    assert_eq!(h.app.last_replay(), Some((sid, 1)));
    assert!(!h.app.replay.answers_open());
    assert_eq!(h.app.db.config()?, cfg);
    let old = h.app.data.clone();
    h.app.db.clear_index()?;
    assert!(h.app.db.replay_position()?.is_none());
    assert!(
        h.app
            .db
            .save_replay_position(&old, &h.app.nav.sid, 1)
            .is_err()
    );
    Ok(())
}

#[test]
fn sample_can_reopen_from_help_without_changing_an_existing_workspace() -> Result<()> {
    let mut h = Harness::new()?;
    let before = h.app.data.sessions.clone();
    let prefs = h.app.db.appearance()?;
    let scope = h.app.db.config()?;
    h.app.shell.help = true;
    h.click_text("先体验示例");
    assert!(h.app.sample.is_some() && !h.app.shell.help);
    h.key(Key::Num2, Modifiers::COMMAND);
    assert_eq!(h.app.nav.page, Page::Home);
    h.click_text("退出示例");
    assert!(h.app.sample.is_none());
    assert_eq!(h.app.data.sessions, before);
    assert_eq!(h.app.db.config()?, scope);
    assert_eq!(h.app.db.appearance()?, prefs);
    assert_eq!(h.app.db.replay_position()?, None);
    Ok(())
}

#[test]
fn planning_a_private_move_opens_snapshot_settings_without_creating_anything() -> Result<()> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    let config = h.app.db.config()?;
    let skills = h.app.data.skills.clone();
    h.app.go(Page::Backup);
    let started = Instant::now();
    loop {
        h.click_text("换机清单");
        let panel = h.settle();
        if panel
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text()=="返回备份同步"))
        {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "migration view did not open"
        );
        std::thread::yield_now();
    }
    h.click_text("任务复核");
    h.click_text("核对换机清单");
    let pos = h.wait_visible_label("前往工作区快照");
    h.click(pos);
    h.wait_visible_label("收起快照");
    assert_eq!(h.app.nav.page, Page::Settings);
    assert_eq!(h.app.nav.tab, 1);
    assert!(h.app.snapshots.open && !h.app.snapshots.busy());
    assert!(h.app.task.is_none());
    assert_eq!(h.app.db.config()?, config);
    assert_eq!(h.app.data.skills, skills);
    Ok(())
}

#[test]
fn offline_review_works_from_the_sidebar_without_enabling_a_source() -> Result<()> {
    let mut h = Harness::unconfigured(None)?;
    h.size = vec2(960., 660.);
    h.click_text("先看看工作台");
    h.wait_idle();
    let config = h.app.db.config()?;
    h.click_text("对照实验");
    h.click_text("体验三题示例");
    h.wait_visible_label("记录不全");
    h.click_text("#2");
    h.click_text("查看题面和验收规则");
    h.wait_visible_label("Check shipping for a $49.99 order.");
    h.click_text("关闭");
    assert_eq!(h.app.db.config()?, config);
    assert_eq!(h.app.db.setup_state()?, "skipped");
    assert!(h.app.data.skills.is_empty() && h.app.data.sessions.is_empty());
    Ok(())
}

#[test]
fn onboarding_skip_is_durable_and_can_be_revisited() -> Result<()> {
    let mut h = Harness::unconfigured(None)?;
    h.size = vec2(960., 660.);
    h.click_text("先看看工作台");
    h.wait_idle();
    assert_eq!(h.app.db.setup_state()?, "skipped");
    assert!(h.app.data.skills.is_empty());
    h.restart()?;
    assert!(h.app.data.skills.is_empty() && h.app.data.sessions.is_empty());
    h.click_text("开始设置");
    h.click_text("检查当前设置");
    h.wait_idle();
    h.click_text("下一步");
    h.click_text("暂不启用");
    h.click_text("保存并扫描");
    h.wait_idle();
    assert_eq!(h.app.db.setup_state()?, "ready");
    assert_eq!(h.app.data.skills.len(), 1);
    assert_eq!(h.app.db.config()?["assistant"], "");
    h.restart()?;
    assert_eq!(h.app.data.skills.len(), 1);
    assert_eq!(h.app.nav.page, Page::Home);
    Ok(())
}
#[test]
fn onboarding_scope_revisions_and_reset_preserve_files() -> Result<()> {
    let mut h = Harness::unconfigured(None)?;
    h.click_text("自定义设置");
    h.wait_idle();
    assert!(h.app.db.load()?.skills.is_empty());
    h.click_text("近 7 天");
    h.wait_idle();
    h.click_text("下一步");
    h.click_text("上一步");
    assert_eq!(h.app.settings["days"], 7);
    h.click_text("下一步");
    h.click_text("暂不启用");
    h.click_text("开始扫描");
    h.wait_idle();
    assert_eq!(h.app.db.config()?["days"], 7);
    assert_eq!(h.app.db.config()?["project"], false);
    h.app.go(Page::Settings);
    h.wait_idle();
    h.click_text("近 90 天");
    h.wait_idle();
    h.click_text("工作台");
    h.click_text("放弃并离开");
    assert_eq!(h.app.db.config()?["days"], 7);
    h.app.go(Page::Settings);
    h.wait_idle();
    h.click_text("本机数据");
    h.click_text("清除索引");
    h.click_text("确认清除");
    h.restart()?;
    assert_eq!(h.app.db.setup_state()?, "cleared");
    assert!(h.app.data.skills.is_empty());
    assert!(
        h.app
            .db
            .home
            .join(".agents/skills/audit/SKILL.md")
            .is_file()
    );
    Ok(())
}
#[test]
fn onboarding_source_loss_guards_snapshot_until_recovery() -> Result<()> {
    let mut h = Harness::unconfigured(None)?;
    h.click_text("自定义设置");
    h.wait_idle();
    h.click_text("下一步");
    h.click_text("暂不启用");
    h.click_text("开始扫描");
    h.wait_idle();
    assert_eq!(h.app.data.sessions.len(), 1);

    let logs = h.app.db.home.join(".freehand/sessions");
    let moved = h.app.db.home.join("moved");
    fs::rename(&logs, &moved)?;
    h.restart()?;
    h.label("部分目录的访问状态已变化");
    h.click_text("重新扫描");
    h.label("更新索引会移除部分旧统计");
    h.click_text("取消");
    assert_eq!(h.app.db.load()?.sessions.len(), 1);

    h.click_text("检查权限");
    h.wait_idle();
    fs::rename(&moved, &logs)?;
    h.click_text("检查状态");
    h.wait_idle();
    assert!(!h.app.access.report.as_ref().unwrap().stale());
    h.click_text("更新索引");
    h.wait_idle();
    assert_eq!(h.app.nav.page, Page::Home);
    assert_eq!(h.app.data.sessions.len(), 1);
    Ok(())
}
#[test]
#[ignore = "requires an explicitly supplied, disposable session fixture"]
fn local_replay_from_welcome_to_resumed_turn() -> Result<()> {
    let home =
        PathBuf::from(std::env::var_os("MYSKILLS_TEST_HOME").expect("supply a fixture home"));
    assert!(home.is_absolute() && home.is_dir());
    let mut h = Harness::unconfigured(Some(home))?;
    h.size = vec2(960., 660.);
    h.click_text("先体验示例");
    let start = Instant::now();
    while h.app.sample.as_ref().is_some_and(|s| !s.ready()) {
        h.draw(vec![]);
        assert!(start.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(12));
    }
    h.click_text("查看第 3 轮重试");
    h.click_text("退出示例");
    assert_eq!(h.app.db.setup_state()?, "new");
    assert!(h.app.db.load()?.sessions.is_empty());
    h.click_text("复盘我的会话");
    h.click_text("Codex");
    h.click_text("全部历史");
    h.click_text("确认并扫描");
    h.wait_idle();
    assert!(!h.app.data.sessions.is_empty());
    assert!(
        h.app
            .data
            .sessions
            .iter()
            .all(|r| r["agent"] == "Codex" && r["model"] != "demo-model")
    );
    assert!(h.app.data.skills.is_empty());
    assert_eq!(h.app.nav.page, Page::Home);
    h.click_text("有失败待核对");
    h.wait_idle();
    let start = Instant::now();
    while !h.app.replay.answers_settled() {
        h.draw(vec![]);
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(15));
    }
    let remembered = h.app.last_replay().expect("selected session");
    let row = &h.app.data.sessions[h.app.threads.get(&remembered.0).unwrap()];
    assert!(
        list(&row["events"])
            .iter()
            .any(|e| e["turn"] == remembered.1 && e["failed"] == true)
    );
    h.restart()?;
    assert_eq!(h.app.nav.page, Page::Home);
    h.click_text("继续上次复盘");
    h.wait_idle();
    assert!(h.app.nav.sid == remembered.0);
    assert_eq!(
        h.app.replay.selected_turn(&h.app.nav.sid),
        Some(remembered.1)
    );
    assert!(h.app.replay.answers_open());
    Ok(())
}

#[test]
#[ignore = "Explicit local opt-in: read installed skills and recent logs into a temporary database"]
fn onboarding_real_local_scan_and_restart() -> Result<()> {
    let mut h = Harness::unconfigured(Some(std::env::home_dir().unwrap()))?;
    assert_eq!(h.app.db.setup_state()?, "new");
    h.click_text("自定义设置");
    h.wait_idle();
    let report = h.app.access.report.as_ref().unwrap();
    println!(
        "planned skills={} files={} issues={}",
        report.skills,
        report.sessions,
        report.issues().count()
    );
    h.click_text("下一步");
    for _ in 0..100 {
        if h.app.settings["assistant"].is_string() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
        h.draw(vec![]);
    }
    assert!(h.app.settings["assistant"].is_string());
    h.click_text("开始扫描");
    h.click_text("暂停");
    h.click_text("继续扫描");
    h.wait_idle();
    let d = &h.app.data;
    assert_eq!(h.app.nav.page, Page::Home);
    assert!(!d.skills.is_empty() && !d.sessions.is_empty());
    println!(
        "completed names={} copies={} sessions={} events={} agent={} failures={}",
        h.app.home.visible,
        d.skills.len(),
        d.sessions.len(),
        d.sessions
            .iter()
            .map(|r| list(&r["events"]).len())
            .sum::<usize>(),
        d.config["assistant"],
        d.status["failures"]
    );
    let prior = d.config.clone();
    h.restart()?;
    assert_eq!(prior, h.app.data.config);
    assert_eq!(h.app.db.setup_state()?, "ready");
    println!(
        "reopened sessions={} reused={} files={}",
        h.app.data.sessions.len(),
        h.app.data.status["cached"],
        h.app.data.status["total"]
    );
    h.app.go(Page::Settings);
    h.wait_idle();
    h.click_text("近 7 天");
    h.wait_idle();
    h.click_text("保存并扫描");
    h.wait_idle();
    assert_eq!(h.app.db.config()?["days"], 7);
    println!(
        "7d sessions={} reused={}",
        h.app.data.sessions.len(),
        h.app.data.status["cached"]
    );
    Ok(())
}

#[test]
fn interrupted_install_from_home_recovers_exactly_one_receipt_after_restart() -> Result<()> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    let store = h.app.db.clone();
    fs::create_dir_all(store.home.join(".codex"))?;
    let source = h
        .app
        .data
        .skills
        .iter()
        .find(|s| s["slug"] == "alpha")
        .unwrap();
    let dest = manage::plan(&store, source, "Codex")?;
    let db = rusqlite::Connection::open(store.data.join("index.sqlite3"))?;
    db.execute_batch(
        "CREATE TRIGGER deny BEFORE INSERT ON ops BEGIN SELECT RAISE(ABORT,'unavailable'); END;",
    )?;
    assert!(manage::install(&store, source, "Codex").is_err());
    db.execute_batch("DROP TRIGGER deny")?;
    let version = catalog::fingerprint(&dest);
    assert_eq!(version, source["version"]);
    h.restart()?;
    assert_eq!(h.app.data.status["pendingInstalls"], 1);
    h.label("有安装尚未完成");
    h.click_text("变更与回退");
    assert!(matches!(h.app.dialog, Dialog::History));
    let start = Instant::now();
    while !matches!(h.app.history, dialogs::UpgradeHistory::Checked(_)) {
        assert!(start.elapsed() < Duration::from_secs(15));
        h.draw(vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    h.click_text("查看并继续");
    assert!(matches!(h.app.dialog, Dialog::Resume(_)));
    h.click_text("确认补记");
    h.wait_idle();
    assert_eq!(h.app.data.changes.len(), 1);
    assert_eq!(h.app.data.changes[0]["version"], version);
    assert_eq!(catalog::fingerprint(&dest), version);
    assert_eq!(h.app.data.status["pendingInstalls"], 0);
    assert!(manage::interrupted(&store)?.is_empty());
    Ok(())
}

mod community;
mod delivery;
mod health;
mod locale;
mod manual_exchange;
mod performance;
mod picks;
mod privacy;
mod quality;

#[test]
fn moved_skill_prompts_then_restores_history_only_after_confirmation() -> Result<()> {
    let mut h = Harness::new()?;
    let db = h.app.db.clone();
    let original = h
        .app
        .data
        .skills
        .iter()
        .find(|s| s["slug"] == "alpha")
        .unwrap()
        .clone();
    db.label(text(&original["id"]), &json!({"alias":"旧位置备注"}))?;
    let root = db.home.join(".agents/skills");
    fs::rename(root.join("alpha"), root.join("new-place"))?;
    db.inventory()?;
    h.app.load(db.load()?);
    h.app.go(Page::Library);
    let current = h
        .app
        .data
        .skills
        .iter()
        .find(|s| s["slug"] == "alpha")
        .unwrap()
        .clone();
    h.app.nav.id = text(&current["id"]).to_owned();
    h.size = vec2(960., 660.);
    h.click_text("核对位置");
    assert_eq!(h.app.nav.tab, 3);
    h.click_text("核对这个位置");
    h.click_text("取消");
    let lookup = || -> Result<V> {
        Ok(db
            .load()?
            .skills
            .into_iter()
            .find(|s| s["slug"] == "alpha")
            .unwrap())
    };
    assert_eq!(lookup()?["instanceId"], current["instanceId"]);
    h.size = vec2(1280., 860.);
    h.click_text("核对这个位置");
    h.click_text("确认是同一次安装");
    h.wait_idle();
    assert_eq!(lookup()?["alias"], "旧位置备注");
    assert_eq!(lookup()?["instanceId"], original["instanceId"]);
    h.click_text("技能身份与来源");
    h.label(text(&original["assetId"]));
    h.label(text(&original["id"]));
    Ok(())
}

impl Harness {
    fn wait_visible_label(&mut self, needle: &str) -> Pos2 {
        let start = Instant::now();
        loop {
            let out = self.settle();
            let labels = out
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    Shape::Text(t) => Some((
                        &t.galley.job.text,
                        t.pos + t.galley.size() * 0.5,
                        shape.clip_rect,
                    )),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if let Some((_, pos, _)) = labels
                .iter()
                .rev()
                .find(|(s, pos, rect)| s.as_str() == needle && rect.contains(*pos))
            {
                assert!(Rect::from_min_size(Pos2::ZERO, self.size).contains(*pos));
                return *pos;
            }
            assert!(
                start.elapsed() < Duration::from_secs(6),
                "找不到 {needle} · {:?}",
                labels.iter().rev().take(26).collect::<Vec<_>>()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
fn late_deployment_results_keep_actions_stationary() -> Result<()> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    h.app.open(Dialog::History);
    let (tx, rx) = std::sync::mpsc::channel();
    h.app.history = dialogs::Check::Checking(rx);
    let close = h.label("关闭  ×");
    tx.send(Err(anyhow::anyhow!("核对超时，保留安装记录。".repeat(24))))
        .unwrap();
    let first = h.draw(vec![]);
    let retry = first
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.job.text == "重新核对" => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
        .expect("failed preview should be retryable");
    assert_eq!(close, h.label("关闭  ×"));
    h.click(retry);
    h.wait_visible_label("尚无本机部署变更。");
    Ok(())
}

#[test]
fn deployment_at_minimum_width_previews_targets_retries_failure_and_undoes_one() -> Result<()> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    let db = h.app.db.clone();
    fs::create_dir_all(db.home.join(".codex"))?;
    fs::create_dir_all(db.home.join(".pi/agent"))?;
    let skill = h
        .app
        .data
        .skills
        .iter()
        .find(|s| s["slug"] == "alpha")
        .unwrap()
        .clone();
    let codex = manage::plan(&db, &skill, "Codex")?;
    let pi = manage::plan(&db, &skill, "Pi")?;
    h.app.selected = HashSet::from([text(&skill["id"]).to_owned()]);
    h.app.install_dialog();
    assert_eq!(h.app.form.name, "Codex");
    let pi_choice = h.wait_visible_label("Pi");
    h.click(pi_choice);
    let confirm = h.wait_visible_label("确认部署 2 项");
    assert!(!codex.exists() && !pi.exists());
    fs::create_dir_all(&pi)?;
    fs::write(pi.join("outside"), "外部修改")?;
    h.click(confirm);
    h.wait_idle();
    assert!(matches!(h.app.dialog, Dialog::History));
    assert!(h.app.selected.is_empty());
    assert_eq!(fs::read_to_string(pi.join("outside"))?, "外部修改");
    assert_eq!(catalog::fingerprint(&codex), skill["version"]);
    h.restart()?;
    h.app.open(Dialog::History);
    fs::rename(&pi, pi.with_file_name("已有目录"))?;
    let retry = h.wait_visible_label("预览重试失败项");
    h.click(retry);
    let confirm = h.wait_visible_label("确认重试 1 项");
    assert!(!pi.exists());
    h.click(confirm);
    h.wait_idle();
    assert_eq!(catalog::fingerprint(&pi), skill["version"]);
    assert_eq!(h.app.data.changes.len(), 2);
    let rollback = h.wait_visible_label("预览回退 · Codex");
    h.click(rollback);
    assert!(matches!(h.app.dialog, Dialog::Undo(_)));
    h.click_text("确认回退");
    h.wait_idle();
    assert!(!codex.exists());
    assert_eq!(catalog::fingerprint(&pi), skill["version"]);
    assert!(!db.home.join(".freehand/skills/alpha").exists());
    Ok(())
}

#[test]
fn deployment_whole_package_diff_is_shared_by_skill_detail_and_upgrade() -> Result<()> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    let db = h.app.db.clone();
    fs::create_dir_all(db.home.join(".codex"))?;
    let original = h
        .app
        .data
        .skills
        .iter()
        .find(|s| s["slug"] == "alpha")
        .unwrap()
        .clone();
    let op = manage::install(&db, &original, "Codex")?;
    let id = manage::draft(&db, "alpha", "改动入口", Some(&original))?;
    let draft = db.inventory()?.into_iter().find(|s| s["id"] == id).unwrap();
    fs::write(
        PathBuf::from(text(&draft["locations"][0]["path"])).join("变更.txt"),
        "脚本内容",
    )?;
    db.inventory()?;
    h.app.reload();
    h.app.go(Page::Library);
    h.app.nav.id = text(&original["id"]).to_owned();
    let index = h
        .app
        .data
        .skills
        .iter()
        .position(|s| s["id"] == id)
        .unwrap();
    h.app.open(Dialog::Diff(index));
    h.wait_visible_label("新增  ·  文本    变更.txt");
    h.click_text("关闭  ×");
    h.app.selected = HashSet::from([id]);
    h.app.install_dialog();
    h.click_text("比较整包差异");
    h.wait_visible_label("修改  ·  文本    SKILL.md");
    h.wait_visible_label("新增  ·  文本    变更.txt");
    h.wait_visible_label("收起整包差异");
    assert_eq!(
        catalog::fingerprint(&PathBuf::from(text(&op["path"]))),
        original["version"]
    );
    assert_eq!(h.app.data.changes.len(), 1);
    Ok(())
}

#[test]
fn migration_opens_a_single_target_preview_only_for_an_available_draft() -> Result<()> {
    use myskills::backup_ui::MigrationAction;
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    let db = h.app.db.clone();
    fs::create_dir_all(db.home.join(".codex"))?;
    fs::create_dir_all(db.home.join(".pi/agent"))?;
    let id = manage::draft(&db, "moving-sample", "test draft", None)?;
    db.inventory()?;
    h.app.load(db.load()?);
    h.app.go(Page::Backup);
    let original = h
        .app
        .data
        .skills
        .iter()
        .find(|skill| skill["slug"] == "alpha")
        .unwrap();
    let old = text(&original["id"]).to_owned();
    h.app.selected = HashSet::from([old.clone()]);
    for (ids, agent) in [
        (vec![id.clone(), old.clone()], "Pi"),
        (vec![old.clone()], "Pi"),
        (vec![String::from("missing")], "Pi"),
        (vec![id.clone()], "not-installed"),
    ] {
        h.app.handle_migration_action(MigrationAction::Deploy {
            draft_ids: ids,
            agent: agent.into(),
        });
        assert!(matches!(h.app.dialog, Dialog::None));
        assert!(h.app.selected.contains(&old));
    }
    h.app.handle_migration_action(MigrationAction::Deploy {
        draft_ids: vec![id.clone()],
        agent: "Pi".into(),
    });
    assert!(matches!(h.app.dialog, Dialog::Install));
    assert_eq!(h.app.form.name, "Pi");
    assert_eq!(h.app.selected, HashSet::from([id]));
    h.wait_visible_label("确认部署 1 项");
    assert!(!db.home.join(".codex/skills/moving-sample").exists());
    assert!(!db.home.join(".pi/agent/skills/moving-sample").exists());
    assert!(h.app.data.changes.is_empty());
    Ok(())
}

mod cleanup_rechecks;
mod client_visibility;
mod idle_coverage;
mod package_diff;
mod replay_identity;
mod replay_list;
mod workbench;
