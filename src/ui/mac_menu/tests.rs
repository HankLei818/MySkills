use super::*;

#[test]
fn zoom_never_shrinks_the_layout_below_the_compact_window() {
    assert_eq!(zoom_limit(vec2(960., 660.), 1.), 1.);
    assert_eq!(zoom_limit(vec2(1360., 868.), 1.), 1.3);
    assert_eq!(zoom_limit(vec2(800., 550.), 1.2), 1.);
    assert_eq!(zoom_limit(vec2(960., 660.), 1.2), 1.2);
}

#[test]
fn localized_menus_have_unique_shortcuts_and_fit_the_native_mask() {
    for language in Locale::ALL {
        i18n::in_locale(language, || {
            for compact in [false, true] {
                let groups = groups(Presentation {
                    language,
                    mini: compact,
                    fullscreen: compact,
                });
                let titles = groups.each_ref().map(|g| g.0);
                assert_eq!(titles[0], "MySkills");
                assert_eq!(titles.into_iter().collect::<HashSet<_>>().len(), 6);
                if language == Locale::Zh {
                    assert_eq!(titles, ["MySkills", "文件", "编辑", "视图", "窗口", "帮助"]);
                } else if language == Locale::En {
                    assert_eq!(
                        titles,
                        ["MySkills", "File", "Edit", "View", "Window", "Help"]
                    );
                }
                let mut keys = HashSet::new();
                let mut count = 0;
                for (_, _, items) in groups {
                    for (title, key, cmd) in items {
                        assert_eq!(title.is_empty(), cmd == Command::System("separator"));
                        if !key.is_empty() {
                            assert!(keys.insert(key), "duplicate shortcut {key}");
                        }
                        if !matches!(cmd, Command::System(_)) {
                            count += 1;
                        }
                    }
                }
                assert!((1..=64).contains(&count));
            }
            let ctx = Context::default();
            Command::Guide.apply(None, &ctx, &mut RawInput::default(), String::new());
            let output = ctx.run(RawInput::default(), |_| {});
            let [OutputCommand::OpenUrl(link)] = &*output.platform_output.commands else {
                panic!("missing guide link");
            };
            let path = link
                .url
                .strip_prefix("https://github.com/HankLei818/MySkills/blob/main/docs/")
                .unwrap();
            assert!(std::path::Path::new("docs").join(path).is_file(), "{path}");
        });
    }
}

#[test]
fn editing_routes_each_action_once_and_discards_unfocused_input() {
    use Command::{Copy, Cut, Paste, Redo, SelectAll, Undo};
    let ctx = Context::default();
    MENU.set(Some(Menu {
        presentation: Presentation {
            language: Locale::En,
            mini: false,
            fullscreen: false,
        },
        commands: vec![SelectAll, Copy, Cut, Paste, Undo, Redo, Paste],
        pending: vec![],
        enabled: 0b111111,
        checked: 0,
        ctx: ctx.clone(),
    }));
    let mut time = 0.;
    let mut edit = |text: &mut String, index, focused| {
        time += 1.;
        let mut raw = RawInput {
            focused,
            time: Some(time),
            ..Default::default()
        };
        enqueue(index, c"résumé\r\n確認".as_ptr());
        dispatch(None, &ctx, &mut raw);
        let output = ctx.run(raw, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui.text_edit_multiline(text).request_focus();
            });
        });
        output.platform_output
    };
    let mut value = String::from("example");
    edit(&mut value, 100, true);
    let out = edit(&mut value, 0, true);
    assert!(out.ime.is_some());
    for i in [1, 2] {
        assert_eq!(
            edit(&mut value, i, true).commands,
            [OutputCommand::CopyText("example".into())]
        );
    }
    assert!(value.is_empty());
    edit(&mut value, 3, true);
    assert_eq!(value, "résumé\n確認");
    edit(&mut value, 4, true);
    assert!(value.is_empty());
    edit(&mut value, 5, true);
    assert_eq!(value, "résumé\n確認");
    edit(&mut value, 3, false);
    edit(&mut value, 6, true);
    assert_eq!(value, "résumé\n確認");
    MENU.set(None);
}

#[test]
fn page_actions_respect_modal_dialogs_and_the_setup_screen() -> Result<()> {
    let root = tempfile::tempdir()?;
    let home = root.path().join("home");
    std::fs::create_dir(&home)?;
    let db = Store::new(home, root.path().join("data"))?;
    let ctx = Context::default();
    let mut app = App::new(&ctx, db.clone(), db.load()?, false);
    let run = |app: &mut App, command: Command| {
        command.apply(Some(app), &ctx, &mut RawInput::default(), String::new());
    };
    assert!(!Command::Back.enabled(Some(&app), false));
    run(&mut app, Command::Page(Page::Replay));
    assert_eq!(app.nav.page, Page::Replay);
    run(&mut app, Command::Find);
    assert!(app.search_next);
    run(&mut app, Command::NewDraft);
    assert!(matches!(app.dialog, Dialog::Edit(false)));
    assert!(app.form.text.contains("description:"));
    run(&mut app, Command::Back);
    assert_eq!(app.nav.page, Page::Replay);
    app.dialog = Dialog::None;
    run(&mut app, Command::Back);
    assert_eq!(app.nav.page, Page::Home);
    run(&mut app, Command::Forward);
    assert_eq!(app.nav.page, Page::Replay);
    app.start_at("welcome", None);
    run(&mut app, Command::Page(Page::Library));
    assert_eq!(app.nav.page, Page::Replay);
    assert!(!Command::Scan.enabled(None, false));
    assert!(!Command::Paste.enabled(None, false));
    assert!(Command::Paste.enabled(None, true));
    Ok(())
}
