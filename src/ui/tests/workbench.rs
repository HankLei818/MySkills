//! Open each dashboard list against the same on-disk snapshot. The log is
//! deliberately synthetic and all installation changes stay in a tempdir.
use super::*;
use myskills::{
    i18n::Locale,
    organize::workbench::{self, Kind},
    recovery,
};

const LABELS: [&str; 4] = ["待核对失败", "断链位置", "相同副本组", "同名异版组"];

fn fixture() -> Result<Harness> {
    let mut h = Harness::new()?;
    h.size = vec2(960., 660.);
    let home = &h.app.db.home;
    let skills = home.join(".codex/skills");
    for name in ["alpha", "beta"] {
        fs::create_dir_all(skills.join(name))?;
        fs::copy(
            home.join(".agents/skills").join(name).join("SKILL.md"),
            skills.join(name).join("SKILL.md"),
        )?;
    }
    fs::write(skills.join("beta/extra.txt"), "SYNTHETIC-INTERNAL")?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        home.join(".agents/skills/unavailable"),
        skills.join("unavailable"),
    )?;
    let logs = home.join(".codex/sessions");
    fs::create_dir_all(&logs)?;
    let events = [
        json!({"type":"session_meta","payload":{"id":"workbench","cwd": home.join("synthetic-project")}}),
        json!({"type":"event_msg","payload":{"type":"task_started"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"text":"SYNTHETIC-REQUEST"}]}}),
        json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command","call_id":"a","arguments":{"cmd":"cat ~/.codex/skills/alpha/SKILL.md"}}}),
        json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"a","output":"Process exited with code 1\nSYNTHETIC-RESULT"}}),
    ];
    fs::write(
        logs.join("example.jsonl"),
        events
            .iter()
            .map(V::to_string)
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )?;
    h.app.db.scan(Default::default())?;
    h.app.reload();
    h.app.go(Page::Home);
    assert_eq!(
        h.app.home.health_counts(),
        [1, usize::from(cfg!(unix)), 1, 1]
    );
    Ok(h)
}

fn click(h: &mut Harness, label: &str) {
    let pos = h.wait_visible_label(label);
    h.click(pos);
}

fn assert_action_fits(h: &mut Harness, name: &str) {
    let frame = h.settle();
    let bounds = Rect::from_min_size(Pos2::ZERO, h.size);
    let (area, clip) = frame
        .shapes
        .iter()
        .rev()
        .find_map(|shape| match &shape.shape {
            Shape::Text(t) if t.galley.text() == name => Some((
                Rect::from_min_size(t.pos, t.galley.size()),
                shape.clip_rect.intersect(bounds),
            )),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing action {name}"));
    assert!(
        clip.expand(1.).contains_rect(area),
        "{name} {area:?} outside {clip:?}"
    );
}

#[test]
fn health_opens_the_failure_without_displaying_bodies_in_the_workbench() -> Result<()> {
    let mut h = fixture()?;
    let ds = h.app.data.clone();
    let (i, j) = workbench::inspect(&ds)
        .iter()
        .find(|item| item.kind == Kind::Failure)
        .unwrap()
        .event
        .unwrap();
    let sid = text(&ds.sessions[i]["id"]);
    click(&mut h, LABELS[0]);
    h.wait_visible_label("技能健康");
    for shape in h.settle().shapes {
        if let Shape::Text(t) = shape.shape {
            assert!(!t.galley.text().contains("SYNTHETIC-"));
        }
    }
    click(&mut h, "查看原轮次");
    assert_eq!(h.app.nav.page, Page::Replay);
    assert_eq!(h.app.nav.sid, sid);
    assert_eq!(h.app.nav.focus, "alpha");
    assert_eq!(
        h.app.replay.selected_turn(sid),
        ds.sessions[i]["events"][j]["turn"]
            .as_u64()
            .map(|n| n as usize)
    );
    assert!(h.app.replay.answers_open());
    Ok(())
}

#[test]
fn a_missing_entry_opens_the_installation_for_the_failing_client() -> Result<()> {
    let mut h = fixture()?;
    h.size = vec2(1360., 950.);
    let home = &h.app.db.home;
    fs::rename(home.join(".codex/skills/alpha"), home.join("moved"))?;
    h.app.db.inventory()?;
    h.app.reload();
    h.app.go(Page::Home);
    click(&mut h, LABELS[0]);
    click(&mut h, "查看原轮次");
    h.wait_idle();
    click(&mut h, "检查安装");
    assert_eq!(h.app.form.name, "Codex");
    assert!(matches!(&h.app.dialog, Dialog::Capabilities(r) if r["skill"] == "alpha"));
    assert!(!h.app.db.home.join(".codex/skills/alpha").exists());
    Ok(())
}

#[test]
fn keeping_one_problem_leaves_the_other_units_intact_and_is_reversible() -> Result<()> {
    let mut h = fixture()?;
    let before = h.app.home.health_counts();
    let key = workbench::inspect(&h.app.data)
        .into_iter()
        .find(|i| i.kind == Kind::Identical)
        .unwrap()
        .id;
    click(&mut h, LABELS[2]);
    h.wait_visible_label("同名记录不能确定实际使用了哪一份。");
    click(&mut h, "保留");
    h.wait_idle();
    h.wait_visible_label("该类没有待处理项");
    assert_eq!(recovery::kept(&h.app.db)?, HashSet::from([key]));
    let mut after = before;
    after[2] = 0;
    assert_eq!(h.app.home.health_counts(), after);
    click(&mut h, "关闭");
    h.app.reload();
    assert_eq!(h.app.home.health_counts(), after);
    click(&mut h, LABELS[2]);
    assert_action_fits(&mut h, "取消保留");
    click(&mut h, "取消保留");
    h.wait_idle();
    assert_eq!(h.app.home.health_counts(), before);
    assert!(recovery::kept(&h.app.db)?.is_empty());
    assert!(h.app.db.home.join(".codex/skills/alpha/SKILL.md").is_file());
    Ok(())
}

#[test]
fn each_installation_action_selects_the_exact_cleanup_group() -> Result<()> {
    let mut h = fixture()?;
    for (tab, kind) in [Kind::Broken, Kind::Identical, Kind::Divergent]
        .into_iter()
        .enumerate()
    {
        if tab == 0 && !cfg!(unix) {
            continue;
        }
        let item = workbench::inspect(&h.app.data)
            .into_iter()
            .find(|i| i.kind == kind)
            .unwrap();
        click(&mut h, LABELS[tab + 1]);
        click(&mut h, "处理此项");
        assert_eq!(h.app.nav.page, Page::Clean);
        assert_eq!(h.app.nav.tab, tab);
        assert_eq!(h.app.nav.focus, item.id);
        h.wait_visible_label("标记为待复查");
        click(&mut h, "显示全部建议");
        assert!(h.app.nav.focus.is_empty());
        h.app.prev();
        assert_eq!(h.app.nav.page, Page::Home);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn repairing_one_broken_link_and_rechecking_keeps_all_three_other_categories() -> Result<()> {
    let mut h = fixture()?;
    click(&mut h, LABELS[1]);
    click(&mut h, "处理此项");
    h.wait_visible_label("标记为待复查");
    let target = h.app.db.home.join(".agents/skills/unavailable");
    fs::create_dir_all(&target)?;
    fs::write(
        target.join("SKILL.md"),
        "---\nname: unavailable\n---\nSynthetic",
    )?;
    click(&mut h, "标记为待复查");
    h.wait_idle();
    h.wait_visible_label("待复查");
    assert_eq!(h.app.home.health_counts(), [1, 1, 1, 1]);
    click(&mut h, "复查原位置");
    h.wait_idle();
    h.wait_visible_label("已解决");
    h.app.go(Page::Home);
    assert_eq!(h.app.home.health_counts(), [1, 0, 1, 1]);
    for index in [0, 2, 3] {
        click(&mut h, LABELS[index]);
        let label = if index == 0 {
            "查看原轮次"
        } else {
            "处理此项"
        };
        h.wait_visible_label(label);
        assert_action_fits(&mut h, label);
        click(&mut h, "关闭");
    }
    Ok(())
}

#[test]
fn four_health_labels_fit_the_minimum_window_in_each_language() -> Result<()> {
    let mut h = fixture()?;
    for locale in Locale::ALL {
        h.app.shell.language = locale;
        let output = h.settle();
        let mut end = 0.;
        for key in LABELS {
            let label = tr(key);
            let bounds = output
                .shapes
                .iter()
                .find_map(|s| {
                    let Shape::Text(t) = &s.shape else {
                        return None;
                    };
                    if t.galley.text() != label {
                        return None;
                    }
                    let area = Rect::from_min_size(t.pos, t.galley.size());
                    assert!(
                        !t.galley.elided && s.clip_rect.expand(2.).contains_rect(area),
                        "{label} {locale:?}"
                    );
                    Some(area)
                })
                .unwrap_or_else(|| panic!("missing {label} at {locale:?}"));
            assert!(
                bounds.left() > end && bounds.right() < h.size.x,
                "{label} {locale:?}"
            );
            end = bounds.right();
        }
    }
    Ok(())
}

#[test]
fn keeping_a_failure_updates_both_the_list_and_the_home_shortcut() -> Result<()> {
    let mut h = fixture()?;
    assert_eq!(h.app.home.failed.len(), 1);
    click(&mut h, LABELS[0]);
    click(&mut h, "保留");
    h.wait_idle();
    h.wait_visible_label("该类没有待处理项");
    click(&mut h, "关闭");
    for _ in 0..2 {
        assert_eq!(h.app.home.health_counts()[0], 0);
        assert!(h.app.home.failed.is_empty());
        assert!(
            !h.settle()
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text()=="有失败待核对"))
        );
        h.app.reload();
    }
    click(&mut h, LABELS[0]);
    click(&mut h, "取消保留");
    h.wait_idle();
    assert_eq!(h.app.home.failed.len(), 1);
    assert_eq!(h.app.home.health_counts()[0], 1);
    Ok(())
}
