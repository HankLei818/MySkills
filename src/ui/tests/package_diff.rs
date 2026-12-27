//! Compare independent files under a temporary home. Never execute a script.
use super::*;

fn packages(identical: bool) -> Result<Harness> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    let original = h.app.db.home.join(".agents/skills/alpha");
    let installed = h.app.db.home.join(".codex/skills/alpha");
    fs::create_dir_all(&installed)?;
    fs::copy(original.join("SKILL.md"), installed.join("SKILL.md"))?;
    fs::write(original.join("helper.sh"), "SYNTHETIC-A")?;
    fs::write(
        installed.join("helper.sh"),
        if identical {
            "SYNTHETIC-A"
        } else {
            "SYNTHETIC-B"
        },
    )?;
    h.app.db.inventory()?;
    h.app.reload();
    h.app.show_cleanup(if identical { 1 } else { 2 });
    Ok(h)
}

fn contains(frame: &FullOutput, text: &str) -> bool {
    frame
        .shapes
        .iter()
        .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text().contains(text)))
}

#[test]
fn same_size_script_edits_are_visible_without_rendering_file_bodies() -> Result<()> {
    let mut h = packages(false)?;
    let compare = h.wait_visible_label("比较版本");
    h.click(compare);
    h.wait_visible_label("SKILL.md 一致，其他文件或执行位有变化。");
    h.wait_visible_label("helper.sh");
    let frame = h.settle();
    assert!(contains(&frame, "修改  ·  11 B → 11 B"));
    assert!(!contains(&frame, "SYNTHETIC-"));
    h.click_text("关闭  ×");
    assert_eq!(h.app.nav.page, Page::Clean);
    assert_eq!(h.app.nav.tab, 2);
    assert_eq!(
        fs::read_to_string(h.app.db.home.join(".codex/skills/alpha/helper.sh"))?,
        "SYNTHETIC-B"
    );
    assert!(h.app.data.changes.is_empty());
    Ok(())
}

#[test]
fn a_new_check_with_stale_fingerprints_cannot_reuse_an_identical_verdict() -> Result<()> {
    let mut h = packages(true)?;
    let compare = h.wait_visible_label("比较整包");
    h.click(compare);
    h.wait_visible_label("内容相同的独立副本");
    fs::write(
        h.app.db.home.join(".codex/skills/alpha/helper.sh"),
        "SYNTHETIC-B",
    )?;
    h.click_text("重新核对差异");
    let start = Instant::now();
    loop {
        let frame = h.settle();
        assert!(!contains(&frame, "内容相同的独立副本"));
        if contains(&frame, "无法完成整包比较") {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(6));
        std::thread::sleep(Duration::from_millis(10));
    }
    h.app.db.inventory()?;
    h.app.reload();
    h.wait_visible_label("技能库已刷新，请重新打开以核对最新证据。");
    assert!(!contains(&h.settle(), "整包一致"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn linked_locations_open_one_read_only_install_from_the_versions_tab() -> Result<()> {
    let mut h = Harness::new()?;
    let location = h.app.db.home.join(".codex/skills/alpha");
    fs::create_dir_all(location.parent().unwrap())?;
    std::os::unix::fs::symlink(h.app.db.home.join(".agents/skills/alpha"), &location)?;
    h.app.db.inventory()?;
    h.app.reload();
    h.app.open_skill("alpha", Page::Library);
    h.app.nav.tab = 2;
    let compare = h.wait_visible_label("比较整包");
    h.click(compare);
    h.wait_visible_label("多个位置指向同一份安装");
    assert!(!contains(&h.settle(), "内容相同的独立副本"));
    assert!(location.is_symlink());
    Ok(())
}

#[test]
fn compact_cleanup_rows_keep_comparison_and_review_actions_visible() -> Result<()> {
    let mut h = packages(true)?;
    h.wait_visible_label("比较整包");
    for locale in myskills::i18n::Locale::ALL {
        h.app.shell.language = locale;
        let frame = h.settle();
        for label in ["比较整包", "查看范围", "保留"] {
            let visible = frame.shapes.iter().any(|s| {
                let Shape::Text(t) = &s.shape else {
                    return false;
                };
                let rect = Rect::from_min_size(t.pos, t.galley.size());
                t.galley.text() == tr(label)
                    && s.clip_rect.expand(2.).contains_rect(rect)
                    && Rect::from_min_size(Pos2::ZERO, h.size).contains_rect(rect)
            });
            if !visible {
                let labels = frame
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text() == tr(label) => {
                            Some((t.pos, t.galley.size(), s.clip_rect))
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                panic!("{locale:?} clips {label} {labels:?}");
            }
        }
    }
    Ok(())
}

#[test]
fn both_pickers_can_choose_the_third_package_and_show_the_complete_relative_name() -> Result<()> {
    let mut h = packages(false)?;
    let home = h.app.db.home.clone();
    let paths = [
        ".agents/skills/alpha",
        ".codex/skills/alpha",
        ".pi/agent/skills/alpha",
    ]
    .map(|p| home.join(p));
    fs::create_dir_all(&paths[2])?;
    for name in ["SKILL.md", "helper.sh"] {
        fs::copy(paths[0].join(name), paths[2].join(name))?;
    }
    let long = format!("{}end.txt", "part-".repeat(22));
    fs::write(paths[2].join(&long), "NEVER_SHOW_THIS_BODY")?;
    h.app.db.inventory()?;
    h.app.reload();
    let ids = paths.map(|path| {
        h.app
            .data
            .skills
            .iter()
            .position(|s| {
                std::path::Path::new(text(&s["locations"][0]["path"]))
                    .ends_with(path.strip_prefix(&home).unwrap())
            })
            .unwrap()
    });
    let captions = ids.map(|i| {
        let s = &h.app.data.skills[i];
        let l = &s["locations"][0];
        let label = format!("{} · {}", tr(text(&l["agent"])), short(&s["version"]));
        let option = format!("{label}\n{}", display_path(&h.app.db, text(&l["path"])));
        (label, option)
    });
    h.app.compare_installs(&ids, Some((ids[0], ids[1])));
    h.wait_visible_label("helper.sh");
    for (current, target) in [(0, 2), (1, 0)] {
        let picker = h.wait_visible_label(&captions[current].0);
        h.click(picker);
        let option = h.wait_visible_label(&captions[target].1);
        h.click(option);
        h.wait_visible_label(&long);
        let frame = h.settle();
        assert!(!contains(&frame, "NEVER_SHOW_THIS_BODY"));
        assert_eq!(contains(&frame, "helper.sh"), current == 0);
    }
    Ok(())
}

#[test]
fn compact_comparison_titles_and_pickers_stay_separate_in_every_locale() -> Result<()> {
    let mut h = packages(true)?;
    let control = h.wait_visible_label("比较整包");
    h.click(control);
    h.wait_visible_label("内容相同的独立副本");
    for locale in myskills::i18n::Locale::ALL {
        h.app.shell.language = locale;
        let frame = h.settle();
        let mut occupied = vec![];
        for label in [
            "整包差异",
            "关闭  ×",
            "原包",
            "对照包",
            "只核对可分发文件的内容、大小和执行位，不展示正文。",
        ] {
            let rect = frame
                .shapes
                .iter()
                .rev()
                .find_map(|s| {
                    let Shape::Text(t) = &s.shape else {
                        return None;
                    };
                    let rect = Rect::from_min_size(t.pos, t.galley.size());
                    (t.galley.text() == tr(label)
                        && s.clip_rect.expand(2.).contains_rect(rect)
                        && Rect::from_min_size(Pos2::ZERO, h.size).contains_rect(rect))
                    .then_some(rect)
                })
                .unwrap_or_else(|| panic!("{locale:?} clips {label}"));
            assert!(
                !occupied.iter().any(|r| rect.intersects(*r)),
                "{locale:?} overlaps {label}"
            );
            occupied.push(rect);
        }
    }
    Ok(())
}
