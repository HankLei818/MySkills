//! Manual repairs and reversible moves remain pending until the selected
//! original location is checked. Every path is under the harness tempdir.
use super::*;
use myskills::recovery::recheck;

fn click(h: &mut Harness, label: &str) {
    let pos = h.wait_visible_label(label);
    h.click(pos);
}

#[cfg(unix)]
fn broken_link() -> Result<(Harness, PathBuf, PathBuf)> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    let alias = h.app.db.home.join(".codex/skills/cart-check");
    let target = h.app.db.home.join(".agents/skills/cart-check");
    fs::create_dir_all(alias.parent().unwrap())?;
    std::os::unix::fs::symlink(&target, &alias)?;
    h.app.db.inventory()?;
    h.app.reload();
    h.app.show_cleanup(0);
    Ok((h, alias, target))
}

#[cfg(unix)]
#[test]
fn a_manual_link_repair_is_only_resolved_after_explicit_recheck() -> Result<()> {
    let (mut h, alias, target) = broken_link()?;
    h.wait_visible_label("标记为待复查");
    fs::create_dir_all(&target)?;
    fs::write(
        target.join("SKILL.md"),
        "---\nname: cart-check\n---\nSynthetic",
    )?;
    click(&mut h, "标记为待复查");
    h.wait_idle();
    h.wait_visible_label("待复查");
    let initial = recheck::list(&h.app.db)?;
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0]["manual"], true);
    assert_eq!(initial[0]["check"]["state"], "pending");
    h.app.reload();
    h.wait_visible_label("待复查");
    click(&mut h, "复查原位置");
    h.wait_idle();
    h.wait_visible_label("已解决");
    let results = recheck::list(&h.app.db)?;
    assert_eq!(results[0]["op"], initial[0]["op"]);
    assert_eq!(results[0]["path"], initial[0]["path"]);
    assert_eq!(results[0]["check"]["after"], "repaired");
    assert_eq!(fs::read_link(alias)?, target);
    Ok(())
}

#[test]
fn canceling_the_location_picker_records_nothing_and_unchanged_copies_stay_open() -> Result<()> {
    let mut h = Harness::new()?;
    let path = h.app.db.home.join(".codex/skills/alpha");
    fs::create_dir_all(&path)?;
    fs::copy(
        h.app.db.home.join(".agents/skills/alpha/SKILL.md"),
        path.join("SKILL.md"),
    )?;
    h.app.db.inventory()?;
    h.app.reload();
    h.app.show_cleanup(1);
    click(&mut h, "标记为待复查");
    h.wait_visible_label("选择原位置");
    click(&mut h, "取消");
    assert!(recheck::list(&h.app.db)?.is_empty());
    click(&mut h, "标记为待复查");
    let source = h
        .app
        .data
        .skills
        .iter()
        .find(|s| s["slug"] == "alpha" && s["locations"][0]["agent"] == "Codex")
        .unwrap();
    let label = format!(
        "Codex  ·  alpha\n{}",
        display_path(&h.app.db, text(&source["locations"][0]["path"]))
    );
    click(&mut h, &label);
    click(&mut h, "标记为待复查");
    h.wait_idle();
    let pending = recheck::list(&h.app.db)?;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0]["agent"], "Codex");
    assert_eq!(pending[0]["check"]["state"], "pending");
    click(&mut h, "复查原位置");
    h.wait_idle();
    h.wait_visible_label("仍需处理");
    assert_eq!(recheck::list(&h.app.db)?[0]["check"]["after"], "unchanged");
    assert!(path.join("SKILL.md").is_file());
    Ok(())
}

#[cfg(unix)]
#[test]
fn moving_an_alias_creates_a_pending_recovery_receipt_before_a_targeted_check() -> Result<()> {
    let (mut h, alias, _) = broken_link()?;
    click(&mut h, "查看范围");
    h.wait_visible_label("移入恢复区  1");
    click(&mut h, "取消");
    assert!(alias.is_symlink());
    assert!(recheck::list(&h.app.db)?.is_empty());
    click(&mut h, "查看范围");
    click(&mut h, "移入恢复区  1");
    h.wait_idle();
    assert_eq!(h.app.nav.page, Page::Bin);
    h.wait_visible_label("待复查");
    assert!(!alias.is_symlink());
    let before = myskills::recovery::entries(&h.app.db)?;
    assert_eq!(before[0]["check"]["state"], "pending");
    click(&mut h, "复查原位置");
    h.wait_idle();
    h.wait_visible_label("已解决");
    let after = myskills::recovery::entries(&h.app.db)?;
    assert_eq!(after[0]["op"], before[0]["op"]);
    assert_eq!(after[0]["check"]["after"], "missing");
    assert_eq!(after[0]["check"]["state"], "resolved");
    Ok(())
}

#[test]
fn recheck_tab_and_manual_registration_fit_a_compact_window() -> Result<()> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    let second = h.app.db.home.join(".codex/skills/alpha");
    fs::create_dir_all(&second)?;
    fs::copy(
        h.app.db.home.join(".agents/skills/alpha/SKILL.md"),
        second.join("SKILL.md"),
    )?;
    h.app.db.inventory()?;
    h.app.reload();
    h.app.show_cleanup(1);
    h.wait_visible_label("标记为待复查");
    for locale in myskills::i18n::Locale::ALL {
        h.app.shell.language = locale;
        let frame = h.settle();
        let mut placed = vec![];
        for label in [
            msg!("复查记录  {}", 0),
            tr("标记为待复查").to_owned(),
            tr("比较整包").to_owned(),
            tr("查看范围").to_owned(),
        ] {
            let rect = frame
                .shapes
                .iter()
                .find_map(|s| {
                    let Shape::Text(t) = &s.shape else {
                        return None;
                    };
                    let rect = Rect::from_min_size(t.pos, t.galley.size());
                    (t.galley.text() == label
                        && !t.galley.elided
                        && s.clip_rect.expand(2.).contains_rect(rect)
                        && Rect::from_min_size(Pos2::ZERO, h.size).contains_rect(rect))
                    .then_some(rect)
                })
                .unwrap_or_else(|| panic!("{locale:?} clips {label}"));
            assert!(
                !placed.iter().any(|r| rect.intersects(*r)),
                "{locale:?} overlaps {label}"
            );
            placed.push(rect);
        }
    }
    Ok(())
}
