use super::*;
use myskills::i18n::{self, Locale};

#[test]
fn welcome_defaults_to_english_and_remembers_the_language_before_setup() -> Result<()> {
    let mut h = Harness::first_launch(None, None)?;
    h.size = vec2(960., 660.);
    assert_eq!(i18n::current(), Locale::En);
    assert!(h.app.db.appearance()?["language"].is_null());
    h.label("Welcome to MySkills");
    h.click_text("English");
    for locale in Locale::ALL {
        let pos = h.label(locale.name());
        assert!(Rect::from_min_size(Pos2::ZERO, h.size).contains(pos));
    }
    h.click_text("한국어");
    assert_eq!(i18n::current(), Locale::Ko);
    assert_eq!(h.app.db.appearance()?["language"], "ko");
    h.restart()?;
    assert_eq!(i18n::current(), Locale::Ko);
    assert_eq!(h.app.db.setup_state()?, "new");
    h.label("한국어");
    h.label(i18n::tr("欢迎使用 MySkills"));
    Ok(())
}

#[test]
fn appearance_switches_all_languages_without_touching_other_preferences() -> Result<()> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    let db = h.app.db.clone();
    let saved = json!({"language":"zh-CN","mini":true,"compact":true,"theme":"dark","extra":7});
    db.set_appearance(&saved)?;
    let config = db.config()?;
    h.app.start_at("appearance", None);
    h.app.nav.filter = "有技能事件".into();
    let mut previous = Locale::Zh;
    for option in Locale::ALL {
        h.click_text(previous.name());
        h.click_text(option.name());
        assert_eq!(i18n::current(), option);
        h.label(i18n::tr("语言"));
        assert_eq!(h.app.nav.filter, "有技能事件");
        let mut expected = saved.clone();
        expected["language"] = json!(option.code());
        assert_eq!(db.appearance()?, expected);
        previous = option;
    }
    h.app.switch_theme(&h.ctx);
    h.settle();
    assert_eq!(db.appearance()?["language"], "ja");
    assert_eq!(db.config()?, config);
    i18n::activate(Locale::En);
    h.settle();
    assert_eq!(i18n::current(), Locale::Ja);
    Ok(())
}

#[test]
fn script_fallbacks_cover_language_names_and_share_font_collections() {
    let defs = app_fonts();
    for key in ["chinese", "heading-cjk", "japanese", "korean"] {
        if let Some(face) = defs.font_data.get(key) {
            assert!(matches!(face.font, std::borrow::Cow::Borrowed(_)));
        }
    }
    #[cfg(target_os = "macos")]
    {
        let fonts = egui::epaint::text::Fonts::new(2., 2048, defs);
        for family in [FontFamily::Proportional, medium()] {
            let face = FontId::new(14., family);
            for sample in [
                "简体中文",
                "한국어 설정",
                "日本語の設定",
                "Português (Brasil)",
                "Français",
            ] {
                assert!(
                    fonts.has_glyphs(&face, sample),
                    "missing glyphs for {sample}"
                );
            }
        }
    }
}

#[test]
fn compact_windows_keep_translated_navigation_and_actions_in_view() -> Result<()> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    let db = h.app.db.clone();
    for locale in Locale::ALL {
        db.set_appearance(&json!({"language":locale.code()}))?;
        h.app = App::new(&h.ctx, db.clone(), db.load()?, false);
        for (view, labels) in [
            ("home", &["重新扫描", "用 AI 分析"][..]),
            ("replay", &["会话复盘", "技能库", "备份同步"][..]),
            ("cleanup", &["恢复区"][..]),
        ] {
            h.app.start_at(view, None);
            let frame = h.settle();
            for &label in labels {
                let display = i18n::tr(label);
                let mut found = false;
                for shape in &frame.shapes {
                    if let Shape::Text(t) = &shape.shape
                        && t.galley.job.text == display
                    {
                        let ink = t.visual_bounding_rect();
                        let screen = Rect::from_min_size(Pos2::ZERO, h.size);
                        let area = screen.intersect(shape.clip_rect);
                        if area.intersects(ink) {
                            assert!(
                                ink.left() >= area.left() - 3. && ink.right() <= area.right() + 3.,
                                "{view} {locale:?}: {display}, ink {ink:?}, clip {area:?}"
                            );
                            found = true;
                        }
                    }
                }
                assert!(found, "missing {display} in {view} ({locale:?})");
            }
        }
    }
    Ok(())
}

#[test]
fn translated_labels_leave_room_for_adjacent_actions_and_values() -> Result<()> {
    fn separate(frame: FullOutput, a: &str, b: &str) {
        let find = |label| {
            frame
                .shapes
                .iter()
                .rev()
                .find_map(|s| {
                    if let Shape::Text(t) = &s.shape
                        && t.galley.text() == label
                    {
                        let ink = t.visual_bounding_rect();
                        if s.clip_rect.intersects(ink) {
                            return Some(ink);
                        }
                    }
                    None
                })
                .unwrap_or_else(|| panic!("missing {label}"))
        };
        assert!(!find(a).intersects(find(b)), "{a} overlaps {b}");
    }
    let mut h = Harness::new()?;
    for language in Locale::ALL {
        h.app.shell.language = language;
        h.size = vec2(960., 660.);
        h.app.go(Page::Replay);
        separate(h.settle(), tr("按会话归组"), tr("读取标题"));
        h.app.open(Dialog::Review("alpha".into()));
        separate(h.settle(), tr("未知"), tr("问题来源"));
        h.app.dialog = Dialog::None;
        h.size = vec2(1360., 868.);
        h.app.go(Page::Labs);
        separate(h.settle(), "A", tr("基准组"));
        separate(h.settle(), "B", tr("候选组"));
        h.app.go(Page::Compare);
        separate(h.settle(), tr("推断读取"), &msg!("{} 条事件", 1));
    }
    Ok(())
}
