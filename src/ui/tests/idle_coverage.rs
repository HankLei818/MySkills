//! Coverage is tested against isolated local indexes. No scan grants access
//! and the paused task has no worker capable of reading or writing a file.
use super::*;
use myskills::organize::idle::{Decision, inspect};
use myskills::store::now;

fn snapshot(h: &Harness, days: i64) -> Result<Dataset> {
    let mut ds = h.app.db.load()?;
    let old = now() - 120 * 86400;
    ds.config = json!({"days":days,"skills":true});
    ds.skills = vec![json!({
        "id":"single","name":"alpha","slug":"alpha","version":"a","observedSince":old,
        "locations":[{"agent":"Codex","scope":"个人","path":"~/alpha","broken":false,"blocked":false,"link":false}]
    })];
    ds.versions
        .insert("single".to_owned(), vec![("a".to_owned(), old)]);
    ds.sessions =
        vec![json!({"id":"old","agent":"Codex","time":old,"activitySource":"event","events":[]})];
    ds.status = json!({
        "finished":now(),"paused":false,"scanDays":days,"readable":{"logs|Codex":["logs"],"skills|Codex":["skills"]},
        "coverage":{"Codex":{"indexed":1}}
    });
    Ok(ds)
}

fn open(h: &mut Harness, ds: Dataset) {
    h.size = vec2(960., 660.);
    h.app.load(ds);
    h.app.show_cleanup(3);
}

fn shown_on(frame: &FullOutput, label: &str) -> bool {
    frame.shapes.iter().any(|s|matches!(&s.shape,Shape::Text(t) if t.galley.text()==label && s.clip_rect.intersects(t.visual_bounding_rect())))
}

fn click_visible(h: &mut Harness, label: &str) {
    let pos = h.wait_visible_label(label);
    h.click(pos);
}

#[test]
fn reducing_scan_days_withdraws_the_suggestion_and_shows_the_missing_dates() -> Result<()> {
    let mut h = Harness::new()?;
    let ds = snapshot(&h, 365)?;
    open(&mut h, ds);
    h.wait_visible_label("归档");
    click_visible(&mut h, "覆盖详情");
    h.wait_visible_label("Codex");
    h.wait_visible_label("重新扫描");
    click_visible(&mut h, "关闭  ×");
    let ds = snapshot(&h, 30)?;
    let report = inspect(&ds, 90);
    assert_eq!(report[0].decision, Decision::Unknown);
    let (start, end) = report[0].clients[0].missing.expect("known scan window");
    let expected = format!("缺少时段  {start} – {end}");
    open(&mut h, ds);
    h.wait_visible_label("查看 1 项待核对");
    let collapsed = h.settle();
    assert!(!shown_on(&collapsed, "覆盖详情"));
    assert!(!shown_on(&collapsed, "归档"));
    click_visible(&mut h, "查看 1 项待核对");
    h.wait_visible_label("覆盖详情");
    let rows = h.settle();
    for action in ["归档", "选择本页", "查看范围", "保留"] {
        assert!(
            !shown_on(&rows, action),
            "{action} must not be offered on incomplete evidence"
        );
    }
    click_visible(&mut h, "覆盖详情");
    h.wait_visible_label(&expected);
    click_visible(&mut h, "数据源");
    assert_eq!(h.app.nav.page, Page::Settings);
    assert_eq!(h.app.data.config["days"], 30);
    assert!(h.app.data.changes.is_empty());
    Ok(())
}

#[test]
fn paused_or_inflight_scans_do_not_offer_a_cached_archival_action() -> Result<()> {
    let mut h = Harness::new()?;
    let ds = snapshot(&h, 365)?;
    open(&mut h, ds);
    h.wait_visible_label("归档");
    click_visible(&mut h, "覆盖详情");
    let (tx, rx) = channel();
    let progress = Arc::new(Progress::default());
    progress.paused.store(true, Ordering::Release);
    h.app.task = Some(Task {
        title: "扫描本机".into(),
        rx,
        original: Arc::downgrade(&h.app.data),
        progress: progress.clone(),
        resume_answers: None,
    });
    h.wait_visible_label("扫描已暂停，恢复并完成扫描后再核对。");
    assert!(!h.app.cleanup.modal_open());
    for paused in [true, false] {
        progress.paused.store(paused, Ordering::Release);
        let frame = h.settle();
        assert!(!shown_on(&frame, "归档"));
        assert!(!shown_on(&frame, "覆盖详情"));
    }
    h.app.task = None;
    drop(tx);
    h.wait_visible_label("归档");
    Ok(())
}

#[test]
fn incomplete_sources_offer_the_relevant_reason_for_each_gap() -> Result<()> {
    let mut h = Harness::new()?;
    for case in ["paused", "damaged", "recent", "undated"] {
        let mut ds = snapshot(&h, 365)?;
        match case {
            "paused" => ds.status["paused"] = json!(true),
            "damaged" => ds.status["coverage"]["Codex"]["damaged"] = json!(1),
            "recent" => ds.skills[0]["observedSince"] = json!(now() - 86400),
            _ => ds.sessions[0]["events"] = json!([{"skill":"alpha","time":null,"kind":"read"}]),
        }
        let report = inspect(&ds, 90);
        assert_eq!(report[0].decision, Decision::Unknown, "{case}");
        open(&mut h, ds);
        click_visible(&mut h, "查看 1 项待核对");
        click_visible(&mut h, "覆盖详情");
        let frame = h.settle();
        let reasons = report[0]
            .reasons
            .iter()
            .chain(report[0].clients.iter().flat_map(|c| &c.reasons));
        assert!(
            reasons.into_iter().any(|r| shown_on(&frame, tr(r.label()))),
            "{case}"
        );
        click_visible(&mut h, "关闭  ×");
        click_visible(&mut h, "返回建议");
    }
    Ok(())
}

#[test]
fn compact_coverage_actions_stay_visible_across_locales() -> Result<()> {
    let mut h = Harness::new()?;
    let ds = snapshot(&h, 365)?;
    open(&mut h, ds);
    h.wait_visible_label("覆盖详情");
    for locale in myskills::i18n::Locale::ALL {
        h.app.shell.language = locale;
        let frame = h.settle();
        let mut rects = vec![];
        for name in ["归档", "覆盖详情", "保留", "查看"] {
            let rect = frame
                .shapes
                .iter()
                .rev()
                .find_map(|s| {
                    let Shape::Text(t) = &s.shape else {
                        return None;
                    };
                    let rect = Rect::from_min_size(t.pos, t.galley.size());
                    (t.galley.text() == tr(name)
                        && s.clip_rect.expand(2.).contains_rect(rect)
                        && Rect::from_min_size(Pos2::ZERO, h.size).contains_rect(rect))
                    .then_some(rect)
                })
                .unwrap_or_else(|| panic!("{locale:?} clips {name}"));
            assert!(
                !rects.iter().any(|r| rect.intersects(*r)),
                "{locale:?} overlaps {name}"
            );
            rects.push(rect);
        }
    }
    Ok(())
}
