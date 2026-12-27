use super::super::tests::{Screen, has};
use super::*;
use egui::{Event, FullOutput, OutputCommand};
use std::fs;

fn view(kind: Kind) -> Screen {
    let mut screen = Screen::new();
    let mut review = format::inspect(format::sample().as_bytes());
    let body = review.cases[1].body.as_mut().unwrap();
    body.task = "person@example.test /Users/demo/private-task".into();
    body.rule = "NEVER-SHARE-UNLESS-CHOSEN".into();
    screen.lab.offline.active = true;
    screen.lab.offline.draft = Some(Draft::new(kind, review).unwrap());
    screen
}
fn payload(output: &FullOutput) -> Option<&str> {
    output
        .platform_output
        .commands
        .iter()
        .find_map(|cmd| match cmd {
            OutputCommand::CopyText(text) => Some(text.as_str()),
            _ => None,
        })
}

fn preview(screen: &mut Screen) -> &mut Preview {
    screen
        .lab
        .offline
        .draft
        .as_mut()
        .unwrap()
        .preview
        .as_mut()
        .unwrap()
}

#[test]
fn public_view_is_not_a_collapsed_private_report_and_cancel_has_no_output() {
    let mut screen = view(Kind::Summary);
    let frame = screen.show();
    for marker in [
        "shipping",
        "example.test",
        "/Users/",
        "NEVER-SHARE",
        "49.99",
    ] {
        assert!(!has(&frame, marker));
        assert!(!preview(&mut screen).raw.contains(marker));
    }
    assert!(screen.lab.offline.draft.as_ref().unwrap().package.is_none());
    assert_eq!(payload(&screen.frame(vec![Event::Copy])), None);
    let output = screen.click("取消");
    assert_eq!(payload(&output), None);
    assert!(screen.lab.offline.draft.is_none());
    assert_eq!(fs::read_dir(screen.dir.path()).unwrap().count(), 0);
}

#[test]
fn a_body_is_shared_only_after_reading_it_and_approving_that_specific_number() {
    let mut screen = view(Kind::Package);
    let initial = screen.show();
    assert!(!has(&initial, "shipping") && !has(&initial, "example.test"));
    screen.click("预览用例包");
    let review = format::inspect(preview(&mut screen).raw.as_bytes());
    assert_eq!(review.cases.len(), 3);
    assert!(review.cases.iter().all(|c| c.body.is_none()));
    screen.click("返回选择");
    screen.click("查看题面和验收规则");
    let shown = screen.show();
    assert!(has(&shown, "shipping") && !has(&shown, "example.test"));
    assert!(
        screen
            .lab
            .offline
            .draft
            .as_ref()
            .unwrap()
            .approved
            .is_empty()
    );
    screen.click("允许附上第 1 题的正文");
    screen.click("预览用例包");
    let previewed = preview(&mut screen).raw.clone();
    let result = format::inspect(previewed.as_bytes());
    assert_eq!(
        result
            .cases
            .iter()
            .filter(|c| c.body.is_some())
            .map(|c| c.number)
            .collect::<Vec<_>>(),
        [1]
    );
    assert!(!previewed.contains("example.test") && !previewed.contains("NEVER-SHARE"));
    let output = screen.click("复制用例包");
    assert_eq!(payload(&output), Some(previewed.as_str()));
    assert!(!has(&screen.show(), "取消"));
    screen.click("完成");
    assert!(screen.lab.offline.draft.is_none());
    assert_eq!(fs::read_dir(screen.dir.path()).unwrap().count(), 0);
}

#[test]
fn a_preview_writes_exactly_what_was_copied_and_never_replaces_a_file() {
    let mut screen = view(Kind::Summary);
    let target = screen.dir.path().join("summary.json");
    let copied = screen.click("复制公开摘要");
    let body = payload(&copied).unwrap();
    let draft = preview(&mut screen);
    assert_eq!(draft.raw, body);
    draft.save_at(&target);
    assert!(draft.error.is_none());
    assert_eq!(fs::read_to_string(&target).unwrap(), body);
    fs::write(&target, "other work").unwrap();
    draft.save_at(&target);
    assert!(draft.error.is_some());
    assert_eq!(fs::read_to_string(&target).unwrap(), "other work");
}

fn package(screen: &mut Screen) -> &mut Draft {
    screen.lab.offline.draft.as_mut().unwrap()
}

fn approve_first(screen: &mut Screen) {
    screen.click(tr("查看题面和验收规则"));
    screen.click(&msg!("允许附上第 {} 题的正文", 1));
    screen.click(tr("预览用例包"));
}

#[test]
fn a_prompt_approval_binds_the_exact_task_rewrite_and_rule_not_just_the_number() {
    for field in ["task", "rewrite", "rule"] {
        let mut screen = view(Kind::Package);
        let review = package(&mut screen).package.as_mut().unwrap();
        review.comparison = "prompt";
        for case in &mut review.cases {
            case.body.as_mut().unwrap().candidate_task =
                Some(format!("Candidate wording {}", case.number));
        }
        screen.click(tr("查看题面和验收规则"));
        let visible = screen.show();
        assert!(has(&visible, "Candidate wording 1"));
        assert!(!has(&visible, "Candidate wording 2"));
        assert!(payload(&screen.frame(vec![Event::Copy])).is_none());
        screen.click(&msg!("允许附上第 {} 题的正文", 1));
        screen.click(tr("预览用例包"));
        let shown = preview(&mut screen).raw.clone();
        assert!(shown.contains("Candidate wording 1"));
        assert!(!shown.contains("Candidate wording 2"));
        let body = package(&mut screen).package.as_mut().unwrap().cases[0]
            .body
            .as_mut()
            .unwrap();
        match field {
            "task" => body.task = "CHANGED TEXT".into(),
            "rule" => body.rule = "CHANGED TEXT".into(),
            _ => body.candidate_task = Some("CHANGED TEXT".into()),
        }
        let invalidated = screen.show();
        assert!(has(&invalidated, tr("正文已变化，请重新核对。")));
        assert!(!has(&invalidated, "CHANGED TEXT") && !has(&invalidated, tr("复制用例包")));
        assert!(package(&mut screen).preview.is_none());
        assert!(package(&mut screen).approved.is_empty());
        screen.click(tr("预览用例包"));
        assert!(!preview(&mut screen).raw.contains("CHANGED TEXT"));
    }
}

#[test]
fn cancelling_reopening_or_finishing_an_export_never_approves_the_next_package() {
    let mut screen = view(Kind::Package);
    approve_first(&mut screen);
    let review = package(&mut screen).package.as_ref().unwrap().clone();
    let copied = screen.click(tr("复制用例包"));
    assert!(payload(&copied).unwrap().contains("shipping"));
    screen.click(tr("返回选择"));
    assert!(package(&mut screen).approved.is_empty());
    assert!(!has(&screen.show(), "shipping"));
    screen.click(tr("预览用例包"));
    assert!(!preview(&mut screen).raw.contains("shipping"));
    screen.click(tr("返回选择"));
    approve_first(&mut screen);
    screen.click(tr("取消"));
    assert!(screen.lab.offline.draft.is_none());
    screen.lab.offline.draft = Some(Draft::new(Kind::Package, review.clone()).unwrap());
    assert!(package(&mut screen).approved.is_empty());
    approve_first(&mut screen);
    screen.lab.open_report("another-skill", "same-numbers");
    assert!(screen.lab.offline.draft.is_none());
    assert!(screen.lab.offline.document.is_none());
    let public = Draft::new(Kind::Summary, review).unwrap();
    assert!(public.package.is_none() && public.approved.is_empty());
    assert!(!public.preview.as_ref().unwrap().raw.contains("shipping"));
}

#[test]
fn unchecking_a_body_withdraws_it_before_copy_or_save() {
    let mut screen = view(Kind::Package);
    approve_first(&mut screen);
    screen.click(tr("返回选择"));
    screen.click(&msg!("允许附上第 {} 题的正文", 1));
    screen.click(tr("预览用例包"));
    let target = screen.dir.path().join("review.json");
    let output = screen.click(tr("复制用例包"));
    let copied = payload(&output).unwrap();
    preview(&mut screen).save_at(&target);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), copied);
    let reviewed = format::inspect(copied.as_bytes());
    assert_eq!(reviewed.cases.len(), 3);
    assert!(reviewed.cases.iter().all(|c| c.body.is_none()));
}

#[test]
fn large_json_pages_split_on_text_boundaries_and_keep_every_byte() {
    let raw = serde_json::json!({"body":"文🙂".repeat(4250)}).to_string();
    let preview = Preview::new(Kind::Package, raw.clone());
    let mut joined = String::new();
    let mut start = 0;
    for end in preview.starts.iter().copied().skip(1).chain([raw.len()]) {
        let segment = &preview.raw[start..end];
        assert!(segment.chars().count() <= 3000);
        joined.push_str(segment);
        start = end;
    }
    assert_eq!(joined, raw);
}

#[test]
fn markdown_and_clipboard_only_have_safe_numbers_and_clicking_one_filters_the_matching_pair() {
    use super::super::tests::bounds;
    use crate::i18n::{Locale, in_locale};
    let mut screen = view(Kind::Markdown);
    let review = format::inspect(format::sample().as_bytes());
    let expected = review.markdown();
    let counts = review.counts;
    let draft = screen.lab.offline.draft.as_ref().unwrap();
    assert!(
        draft
            .index
            .as_ref()
            .unwrap()
            .cases
            .iter()
            .all(|c| c.body.is_none())
    );
    assert!(draft.package.is_none());
    assert_eq!(draft.counts, Some(counts));
    for locale in Locale::ALL {
        in_locale(locale, || {
            let output = screen.show();
            assert!(has(&output, &msg!("缺少 {} 条单侧结果。", counts.missing)));
            let affected = bounds(&output, "#2");
            let missing = bounds(&output, "#3");
            let copy = bounds(&output, tr("复制 Markdown"));
            let save = bounds(&output, tr("另存为文件"));
            assert!(copy.bottom().max(save.bottom()) < affected.top());
            assert!(!affected.intersects(missing));
            assert!(affected.bottom() < missing.top() || affected.right() < missing.left());
            let hover = screen.frame(vec![Event::PointerMoved(affected.center())]);
            for marker in [
                "example.test",
                "/Users/",
                "NEVER-SHARE",
                "shipping",
                "49.99",
            ] {
                assert!(
                    !has(&output, marker) && !has(&hover, marker) && !expected.contains(marker)
                );
            }
            assert!(hover.platform_output.commands.is_empty());
            let copied = screen.click(tr("复制 Markdown"));
            assert_eq!(payload(&copied), Some(expected.as_str()));
        });
    }
    screen.click("#2");
    let result = screen.show();
    let doc = screen.lab.offline.document.as_ref().unwrap();
    assert_eq!(doc.focus, Some(2));
    assert!(has(&result, "退步"));
    assert!(!has(&result, "/Users/") && !has(&result, "NEVER-SHARE"));
    assert!(!has(&result, "查看题面和验收规则"));
}

#[test]
fn leaving_a_preview_keeps_the_offline_source_and_selecting_a_case_does_not_expand_its_body() {
    let mut screen = Screen::new();
    screen.click("体验三题示例");
    screen.click("预览 Markdown");
    screen.click("取消");
    assert!(screen.lab.offline.document.as_ref().unwrap().example);
    screen.click("预览 Markdown");
    screen.click("#3");
    let doc = screen.lab.offline.document.as_ref().unwrap();
    assert_eq!(doc.focus, Some(3));
    assert!(!doc.show_body);
    let filtered = screen.show();
    assert!(has(&filtered, "缺少该侧结果"));
    assert!(!has(&filtered, "shipping"));
    assert_eq!(fs::read_dir(screen.dir.path()).unwrap().count(), 0);
}

#[test]
fn entering_markdown_closes_open_private_text_even_when_returning_to_the_same_case() {
    let mut screen = Screen::new();
    screen.click(tr("体验三题示例"));
    screen.click("#2");
    screen.click(tr("查看题面和验收规则"));
    assert!(has(&screen.show(), "49.99"));
    let entering = screen.click(tr("预览 Markdown"));
    assert!(!has(&entering, "49.99"));
    assert!(!has(&screen.show(), "49.99"));
    let copied = screen.click(tr("复制 Markdown"));
    assert!(!payload(&copied).unwrap().contains("49.99"));
    screen.click(tr("完成"));
    let back = screen.show();
    assert!(!has(&back, "49.99"));
    assert!(has(&back, tr("查看题面和验收规则")));
}

#[test]
fn an_invalid_input_produces_no_case_links_or_copied_source_text() {
    let mut screen = Screen::new();
    let invalid = format::inspect(br#"{"wrong":"[task](file:///PRIVATE-INPUT)"}"#);
    assert_eq!(invalid.exit_code(), 3);
    screen.lab.offline.draft = Some(Draft::markdown(invalid));
    let output = screen.show();
    assert!(!has(&output, tr("选择题号查看对应的两侧结果。")));
    assert!(!has(&output, "PRIVATE-INPUT"));
    let copied = screen.click(tr("复制 Markdown"));
    let text = payload(&copied).unwrap();
    assert!(!text.contains("PRIVATE-INPUT") && !text.contains("file:"));
    screen.click(tr("完成"));
    assert_eq!(fs::read_dir(screen.dir.path()).unwrap().count(), 0);
}

#[test]
fn saving_markdown_preserves_the_reviewed_bytes_and_rejects_mixed_formats() {
    let mut screen = view(Kind::Markdown);
    let wrong = screen.dir.path().join("review.json");
    let target = screen.dir.path().join("review.md");
    let original = format::inspect(format::sample().as_bytes()).markdown();
    preview(&mut screen).save_at(&wrong);
    assert!(!wrong.exists());
    assert!(preview(&mut screen).error.is_some());
    assert!(!preview(&mut screen).exported);
    let copied = screen.click(tr("复制 Markdown"));
    assert_eq!(payload(&copied), Some(original.as_str()));
    preview(&mut screen).save_at(&target);
    assert!(preview(&mut screen).error.is_none());
    assert_eq!(fs::read(&target).unwrap(), original.as_bytes());
    fs::write(&target, b"existing report").unwrap();
    preview(&mut screen).save_at(&target);
    assert!(preview(&mut screen).error.is_some());
    assert_eq!(fs::read(&target).unwrap(), b"existing report");
    let mut summary = view(Kind::Summary);
    let wrong = summary.dir.path().join("summary.md");
    preview(&mut summary).save_at(&wrong);
    assert!(preview(&mut summary).error.is_some());
    assert!(!wrong.exists());
}

#[test]
fn all_forty_case_links_wrap_and_the_last_one_opens_the_requested_result() {
    use super::super::tests::bounds;
    let mut screen = Screen::new();
    let mut review = format::inspect(format::sample().as_bytes());
    let case = review.cases[1].clone();
    let row = review.rows[1];
    review.cases.clear();
    review.rows.clear();
    review.issues.clear();
    for number in 1..=40 {
        let mut item = case.clone();
        item.number = number;
        review.cases.push(item);
        let mut result = row;
        result.number = number;
        review.rows.push(result);
    }
    review.counts = format::Counts {
        cases: 40,
        pairs: 40,
        regressions: 40,
        ..Default::default()
    };
    screen.lab.offline.draft = Some(Draft::markdown(review));
    let frame = screen.show();
    let mut visible = Vec::<egui::Rect>::new();
    for n in 1..=40 {
        let rect = bounds(&frame, &format!("#{n}"));
        assert!(visible.iter().all(|prev| !prev.intersects(rect)));
        visible.push(rect);
    }
    assert!(visible[0].bottom() < visible[39].top());
    screen.click("#40");
    assert_eq!(
        screen.lab.offline.document.as_ref().unwrap().focus,
        Some(40)
    );
}

#[test]
fn both_json_formats_keep_actions_above_large_payloads() {
    use super::super::tests::bounds;
    use crate::i18n::{Locale, in_locale};
    for locale in Locale::ALL {
        in_locale(locale, || {
            for (kind, label) in [
                (Kind::Summary, "复制公开摘要"),
                (Kind::Package, "复制用例包"),
            ] {
                let mut screen = view(kind);
                if kind == Kind::Package {
                    screen.click(tr("预览用例包"));
                }
                let output = screen.show();
                let copy = bounds(&output, tr(label));
                let save = bounds(&output, tr("另存为文件"));
                assert!(!copy.intersects(save));
                assert!(copy.bottom().max(save.bottom()) < 320.);
                assert!(payload(&output).is_none());
            }
        });
    }
}
