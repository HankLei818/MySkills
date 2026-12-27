//! All interactions are native egui events. File dialogs are left to the OS;
//! their hand-off uses explicit, disposable fixtures and no configured client.
use super::*;
use crate::{
    i18n::{Locale, in_locale},
    lab_ui::LabUi,
};
use egui::{
    CentralPanel, Context, Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect,
    Shape, vec2,
};
use std::{fs, time::Instant};

pub(super) struct Screen {
    ctx: Context,
    pub(super) lab: LabUi,
    pub(super) dir: tempfile::TempDir,
    width: f32,
}

impl Screen {
    pub(super) fn new() -> Self {
        Self {
            ctx: Context::default(),
            lab: LabUi::default(),
            dir: tempfile::tempdir().unwrap(),
            width: 480.,
        }
    }
    pub(super) fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let input = RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.width, 1500.))),
            ..Default::default()
        };
        let out = self.ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                self.lab
                    .show(ui, &self.dir.path().join("absent-workspace"), &[], "");
            });
        });
        assert!(!self.dir.path().join("absent-workspace").exists());
        assert!(self.lab.error.is_empty() && self.lab.status.is_null());
        out
    }
    pub(super) fn show(&mut self) -> FullOutput {
        self.frame(vec![]);
        self.frame(vec![])
    }
    pub(super) fn click(&mut self, name: &str) -> FullOutput {
        let pos = bounds(&self.show(), name).center();
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)])
    }
    fn read(&mut self, bytes: &[u8]) -> FullOutput {
        let file = self.dir.path().join("CONFIDENTIAL-source-name.json");
        fs::write(&file, bytes).unwrap();
        self.lab.offline.open(file.clone());
        let start = Instant::now();
        while self.lab.offline.reading.is_some() {
            assert!(start.elapsed() < Duration::from_secs(5));
            self.frame(vec![]);
            std::thread::yield_now();
        }
        assert_eq!(fs::read(file).unwrap(), bytes);
        assert_eq!(fs::read_dir(self.dir.path()).unwrap().count(), 1);
        let output = self.show();
        assert!(!has(&output, "CONFIDENTIAL"));
        output
    }
}

pub(super) fn bounds(output: &FullOutput, name: &str) -> Rect {
    for shape in &output.shapes {
        if let Shape::Text(t) = &shape.shape
            && t.galley.text() == name
        {
            let rect = t.visual_bounding_rect();
            assert!(
                !t.galley.elided && shape.clip_rect.expand(2.).contains_rect(rect),
                "{name}: {rect:?} {:?}",
                shape.clip_rect
            );
            return rect;
        }
    }
    panic!("missing {name}");
}

pub(super) fn has(output: &FullOutput, needle: &str) -> bool {
    output
        .shapes
        .iter()
        .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text().contains(needle)))
}

#[test]
fn a_sample_link_opens_just_that_question_in_each_language() {
    for locale in Locale::ALL {
        in_locale(locale, || {
            let mut screen = Screen::new();
            for (i, label) in [
                "订单刚好满 50 美元",
                "订单金额为 49.99 美元",
                "55 美元的订单用掉 10 美元优惠券",
            ]
            .into_iter()
            .enumerate()
            {
                screen.click(tr(label));
                let shown = screen.show();
                let doc = screen.lab.offline.document.as_ref().unwrap();
                assert!(doc.example && doc.show_body);
                assert_eq!(doc.focus, Some((i + 1) as u16));
                for (n, c) in doc.review.cases.iter().enumerate() {
                    assert_eq!(has(&shown, &c.body.as_ref().unwrap().task), n == i);
                }
                screen.click(tr("关闭"));
            }
        });
    }
}

#[test]
fn no_workspace_is_needed_to_read_the_example_and_focus_the_second_case() {
    let mut screen = Screen::new();
    for locale in Locale::ALL {
        in_locale(locale, || {
            let initial = screen.show();
            let file = bounds(&initial, tr("打开用例包"));
            let example = bounds(&initial, tr("体验三题示例"));
            assert!(!file.intersects(example));
            screen.click(tr("体验三题示例"));
            let shown = screen.show();
            for n in 1..=3 {
                bounds(&shown, &format!("#{n}"));
            }
            bounds(&shown, tr("记录不全"));
            assert!(has(&shown, tr("退步")) && has(&shown, tr("缺少该侧结果")));
            assert!(!has(&shown, "shipping"));
            screen.click("#2");
            screen.click(tr("查看题面和验收规则"));
            let single = screen.show();
            assert!(has(&single, "49.99") && !has(&single, "$55"));
            assert!(!has(&single, tr("缺少该侧结果")));
            screen.click("#3");
            let missing = screen.show();
            assert!(!has(&missing, "49.99") && has(&missing, tr("缺少该侧结果")));
            screen.click(tr("关闭"));
            assert!(screen.lab.offline.document.is_none());
        });
    }
    assert_eq!(fs::read_dir(screen.dir.path()).unwrap().count(), 0);
}

#[test]
fn a_duplicate_a_foreign_record_and_a_gap_are_all_visible_without_echoing_payloads() {
    let mut screen = Screen::new();
    let mut json: serde_json::Value = serde_json::from_str(format::sample()).unwrap();
    let rows = json["results"].as_array_mut().unwrap();
    rows.push(rows[0].clone());
    let mut extra = rows[1].clone();
    extra["number"] = serde_json::json!(888);
    rows.push(extra);
    let result = screen.read(&serde_json::to_vec(&json).unwrap());
    for problem in [
        format::Problem::DuplicateResult,
        format::Problem::OutOfPlan,
        format::Problem::Missing,
    ] {
        assert!(has(&result, problem.label()), "{problem:?}");
    }
    bounds(&result, "格式错误");
    let malformed = screen.read(br#"{"format":"CONFIDENTIAL","script":"CONFIDENTIAL"}"#);
    assert!(has(&malformed, "格式错误"));
    assert!(!has(&malformed, "#1"));
    assert!(matches!(
        screen
            .lab
            .offline
            .document
            .as_ref()
            .map(|d| d.review.exit_code()),
        Some(3)
    ));
}

#[test]
fn passing_the_regression_check_does_not_hide_a_pair_with_two_failures() {
    let mut screen = Screen::new();
    let mut json: serde_json::Value = serde_json::from_str(format::sample()).unwrap();
    json["cases"].as_array_mut().unwrap().truncate(1);
    json["results"].as_array_mut().unwrap().truncate(2);
    json["results"][1]["outcome"] = serde_json::json!("fail");
    let result = screen.read(&serde_json::to_vec(&json).unwrap());
    bounds(&result, "未发现退步");
    assert!(has(&result, "1 组两边都未通过"));
    assert_eq!(
        screen
            .lab
            .offline
            .document
            .as_ref()
            .unwrap()
            .review
            .exit_code(),
        0
    );
}

#[test]
fn desktop_and_command_line_agree_on_the_same_bytes_for_all_four_states() {
    let mut screen = Screen::new();
    let mut report: serde_json::Value = serde_json::from_str(format::sample()).unwrap();
    for (count, code, label) in [
        (3, 2, "记录不全"),
        (2, 1, "退步"),
        (1, 0, "未发现退步"),
        (0, 3, "格式错误"),
    ] {
        report["cases"].as_array_mut().unwrap().truncate(count);
        report["results"]
            .as_array_mut()
            .unwrap()
            .truncate(count * 2);
        let data = serde_json::to_vec(&report).unwrap();
        let check = format::inspect(&data);
        assert_eq!(check.exit_code(), code);
        let shown = screen.read(&data);
        bounds(&shown, label);
        bounds(&shown, &msg!("命令行退出码 {}", check.exit_code()));
        if count == 3 {
            assert!(has(&shown, "缺少 1 条单侧结果。") && has(&shown, "退步 1"));
        }
    }
}
