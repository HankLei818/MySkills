//! The sample owns a separate, disposable home, index, and replay state.
//! It never replaces App's workspace, even for a single frame.
use super::*;
use myskills::{
    i18n,
    logreaders::titles,
    replay_ui::{ReplayContext, SessionLabels},
};
use std::{collections::HashMap, fs, io::Write, path::Path, sync::mpsc::TryRecvError};
use tempfile::TempDir;

fn rows(path: &Path, values: &[V]) -> Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let mut file = fs::File::create_new(path)?;
    for row in values {
        writeln!(file, "{row}")?;
    }
    Ok(())
}

// Same fictional calls and receipts as scripts/demo.py. No commands are run.
fn codex(id: &str, start: i64, turns: &[(&str, &[&str], &str)]) -> Vec<V> {
    let mut log = vec![
        json!({"type":"session_meta","timestamp":start,"payload":{"id":id,"cwd":"Paper Kite"}}),
    ];
    for (i, (question, skills, answer)) in turns.iter().enumerate() {
        let mut stamp = start + (i as i64) * 60;
        log.extend([
            json!({"type":"event_msg","timestamp":stamp,"payload":{"type":"task_started"}}),
            json!({"type":"turn_context","payload":{"model":"demo-model"}}),
            json!({"type":"event_msg","payload":{"type":"user_message","message":question}}),
        ]);
        for skill in *skills {
            let call = format!("{}-{skill}", i + 1);
            let exit = i32::from(id == "shipping" && i == 1);
            log.push(json!({"type":"response_item","timestamp":stamp+1,"payload":{"type":"function_call","name":"skill","call_id":call,"arguments":{"name":skill}}}));
            log.push(json!({"type":"response_item","timestamp":stamp+2,"payload":{"type":"function_call_output","call_id":call,"output":format!("Process exited with code {exit}")}}));
            stamp += 2;
        }
        log.push(json!({"type":"event_msg","timestamp":stamp+8,"payload":{"type":"task_complete","last_agent_message":answer}}));
    }
    log
}

fn seed(home: &Path) -> Result<()> {
    let now = myskills::store::now();
    let codex_root = home.join(".codex");
    for (client, skill, description) in [
        (
            "codex",
            "checkout-audit",
            "Trace shipping costs and discounts.",
        ),
        (
            "codex",
            "cart-tests",
            "Check totals below, at and above a threshold.",
        ),
        (
            "codex",
            "receipt-copy",
            "Review the language on store receipts.",
        ),
        (
            "freehand",
            "checkout-audit",
            "Trace shipping costs and discounts.",
        ),
    ] {
        let dir = home.join(format!(".{client}/skills/{skill}"));
        fs::create_dir_all(&dir)?;
        fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: {skill}\ndescription: {description}\n---\n{description}\n"),
        )?;
    }
    rows(
        &codex_root.join("session_index.jsonl"),
        &[
            json!({"id":"shipping","thread_name":tr("修复满 50 美元免运费的规则")}),
            json!({"id":"receipt","thread_name":tr("礼品卡退款退到哪里？")}),
        ],
    )?;
    let shipping = codex(
        "shipping",
        now - 240,
        &[
            (
                tr("满 50 美元，为什么还收了 5 美元运费？"),
                &["checkout-audit"],
                tr("规则写成了 > 50，漏掉了正好 50 的订单。"),
            ),
            (
                tr("先测一下边界，再改规则。"),
                &["cart-tests"],
                tr("没能加载 cart-tests，测试没有运行。"),
            ),
            (
                tr("重试测试，再修复规则。"),
                &["cart-tests"],
                tr("已把 > 改成 >=，满 50 美元就免运费。"),
            ),
            (
                tr("49.99 和 50.01 美元的订单呢？"),
                &["cart-tests", "checkout-audit"],
                tr("三项都通过了。只有 49.99 美元的订单收 5 美元运费。"),
            ),
        ],
    );
    rows(&codex_root.join("sessions/shipping.jsonl"), &shipping)?;
    let receipt = codex(
        "receipt",
        now - 86400,
        &[(
            tr("退款会退到哪里？"),
            &["receipt-copy"],
            tr("12 美元会退回原来的礼品卡。"),
        )],
    );
    rows(&codex_root.join("sessions/receipt.jsonl"), &receipt)?;
    let guest = home.join(".freehand/sessions/guest");
    rows(
        &guest.join("session.json"),
        &[json!({"id":"guest","title":tr("游客结账能用优惠券吗？"),"cwd":"Paper Kite"})],
    )?;
    rows(
        &guest.join("log/journal.jsonl"),
        &[
            json!({"kind":"user","ts":now-3600,"text":tr("游客结账能用优惠券吗？")}),
            json!({"kind":"model_call","model":"demo-model"}),
            json!({"kind":"tool_call","ts":now-3590,"tool":"read","args":{"path":"~/.freehand/skills/checkout-audit/SKILL.md"}}),
            json!({"kind":"assistant","ts":now-3580,"text":tr("可以，只有使用账户余额才需要登录。")}),
        ],
    )
}

struct Story {
    replay: ReplayUi,
    db: Store,
    data: Arc<Dataset>,
    titles: HashMap<String, String>,
    selected: usize,
    // Drop the reader and its cancellation handles before removing the files.
    _root: TempDir,
}

impl Story {
    fn load() -> Result<Self> {
        let root = tempfile::Builder::new()
            .prefix("myskills-sample-")
            .tempdir()?;
        let home = root.path().join("home");
        seed(&home)?;
        let db = Store::new(home, root.path().join("index"))?;
        db.scan(Default::default())?;
        let mut data = db.load()?;
        let ids = ["Codex/shipping", "Codex/receipt", "FreeHand/guest"].map(catalog::key);
        data.sessions
            .sort_by_key(|r| ids.iter().position(|id| r["id"] == *id));
        anyhow::ensure!(
            data.sessions.len() == ids.len()
                && data
                    .sessions
                    .iter()
                    .zip(ids)
                    .all(|(row, id)| row["id"] == id)
                && data
                    .sessions
                    .iter()
                    .map(|r| r["events"].as_array().map_or(0, Vec::len))
                    .sum::<usize>()
                    == 7,
            "Incomplete shop fixture"
        );
        let titles = titles::read(&db, &data)?;
        let mut story = Self {
            replay: ReplayUi::default(),
            db,
            data: Arc::new(data),
            titles,
            selected: 0,
            _root: root,
        };
        story.go(0, 2);
        Ok(story)
    }

    fn go(&mut self, page: usize, turn: usize) {
        self.selected = page;
        let row = &self.data.sessions[page];
        let id = text(&row["id"]);
        // Return to the dialogue without discarding an already loaded page.
        self.replay.set_read_only(true);
        self.replay.read_selected(id);
        self.replay.focus_turn(id, turn);
    }

    fn show(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding = vec2(10., 7.);
            for (i, label) in [tr("免运费规则"), tr("礼品卡退款"), tr("游客结账")]
                .iter()
                .enumerate()
            {
                if small_btn(ui, label, self.selected == i) && self.selected != i {
                    self.go(i, if i == 0 { 2 } else { 1 });
                }
            }
            let id = text(&self.data.sessions[self.selected]["id"]);
            let (turn, label, hint) =
                match (self.selected, self.replay.selected_turn(id).unwrap_or(2)) {
                    (0, 2) => (
                        3,
                        tr("查看第 3 轮重试"),
                        tr("第 2 轮加载失败，测试没能运行。"),
                    ),
                    (0, 3) => (
                        4,
                        tr("查看第 4 轮结果"),
                        tr("第 3 轮已加载 cart-tests。接着看三笔订单的测试结果。"),
                    ),
                    (0, 4) => (
                        2,
                        tr("查看第 2 轮失败"),
                        tr("回答说测试通过了。要确认交付，还需查看测试输出。"),
                    ),
                    _ => (2, tr("查看第 2 轮失败"), ""),
                };
            ui.add_space(7.);
            if primary(ui, label) {
                self.go(0, turn);
                ui.ctx().request_repaint();
            } else if !hint.is_empty() {
                muted(ui, hint);
            }
        });
        ui.add_space(7.);
        ui.separator();
        ui.add_space(7.);
        let row = &self.data.sessions[self.selected];
        let action = self.replay.show_named(
            ui,
            Some(row),
            vec![],
            "",
            ReplayContext {
                labels: SessionLabels {
                    titles: &self.titles,
                    widths: &HashMap::new(),
                    skill: None,
                },
                source: Some((&self.db, &self.data)),
                root: None,
            },
        );
        // Never dispatch actions to the personal workspace.
        if let Some(Action::Pick(id)) = action
            && let Some(i) = self.data.sessions.iter().position(|r| r["id"] == id)
        {
            self.go(i, 1);
        }
    }
}

pub(super) struct Sample {
    loading: Option<Receiver<Result<Story>>>,
    story: Option<Story>,
}

impl Sample {
    /// Wait for the selected reply, or for a visible error if opening failed.
    pub(super) fn ready(&self) -> bool {
        self.loading.is_none()
            && self
                .story
                .as_ref()
                .is_none_or(|s| s.replay.answers_settled())
    }

    fn open() -> Self {
        let (tx, rx) = channel();
        let locale = i18n::current();
        let _ = std::thread::Builder::new()
            .name("shop-example".into())
            .spawn(move || {
                let _ = tx.send(i18n::in_locale(locale, Story::load));
            });
        Self {
            loading: Some(rx),
            story: None,
        }
    }

    fn show(&mut self, ctx: &Context) -> bool {
        let mut exit = !ctx.memory(|m| m.any_popup_open())
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(pal().bg)
                    .inner_margin(Margin::symmetric(20, 7)),
            )
            .show(ctx, |ui| {
                #[cfg(target_os = "macos")]
                let bar = mac_menu::titlebar(ctx);
                #[cfg(not(target_os = "macos"))]
                let bar = Vec2::ZERO;
                ui.horizontal(|ui| {
                    ui.set_min_height((bar.y - 12.).max(38.));
                    #[cfg(target_os = "macos")]
                    mac_menu::titlebar_space(ui, bar.y);
                    ui.add_space(bar.x);
                    heading(ui, tr("离线示例"), 18.);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        exit |= outline(ui, tr("退出示例"));
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(
                                Label::new(
                                    RichText::new(tr("3 场会话 · 7 条技能记录 · 退出后自动清除"))
                                        .size(13.)
                                        .color(pal().muted),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
                ui.add_space(5.);
                if let Some(rx) = &self.loading {
                    match rx.try_recv() {
                        Err(TryRecvError::Empty) => {
                            ui.spinner();
                            ctx.request_repaint_after(Duration::from_millis(20));
                            return;
                        }
                        result => {
                            self.story = result.ok().and_then(Result::ok);
                            self.loading = None;
                        }
                    }
                }
                if let Some(story) = &mut self.story {
                    ui.push_id("shop-example", |ui| story.show(ui));
                } else {
                    muted(ui, tr("离线示例打不开，请检查临时目录是否可写。"));
                }
            });
        exit
    }
}

impl App {
    pub(super) fn open_sample(&mut self) {
        if self.sample.is_none() {
            self.sample = Some(Sample::open());
        }
    }

    pub(super) fn sample_screen(&mut self, ctx: &Context) -> bool {
        let Some(sample) = &mut self.sample else {
            return false;
        };
        if sample.show(ctx) {
            self.sample = None;
            ctx.request_repaint();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use myskills::{i18n::Locale, logreaders::dialog::read_turns};

    #[test]
    fn shop_uses_the_native_readers_in_each_language_and_removes_its_index() -> Result<()> {
        let original = i18n::current();
        for locale in Locale::ALL {
            i18n::in_locale(locale, || -> Result<()> {
                let story = Story::load()?;
                let root = story._root.path().canonicalize()?;
                assert!(story.db.home.starts_with(&root) && story.db.data.starts_with(&root));
                let sessions = &story.data.sessions;
                let id = text(&sessions[0]["id"]);
                assert_eq!(story.titles[id], tr("修复满 50 美元免运费的规则"));
                assert_eq!(sessions[0]["events"][1]["failed"], true);
                assert_eq!(sessions[0]["events"][1]["turn"], 2);
                assert_eq!(sessions[0]["events"][2]["kind"], "loaded");
                assert_eq!(sessions[0]["events"][2]["turn"], 3);
                assert_eq!(sessions[2]["events"][0]["kind"], "inferred");
                let turns =
                    read_turns(&story.db, &story.data, id, &[2, 3, 4], &Default::default())?;
                assert_eq!(turns[&2].question, tr("先测一下边界，再改规则。"));
                assert_eq!(turns[&2].answer, tr("没能加载 cart-tests，测试没有运行。"));
                assert_eq!(turns[&3].answer, tr("已把 > 改成 >=，满 50 美元就免运费。"));
                assert_eq!(
                    turns[&4].answer,
                    tr("三项都通过了。只有 49.99 美元的订单收 5 美元运费。")
                );
                for row in &sessions[1..] {
                    let turns = read_turns(
                        &story.db,
                        &story.data,
                        text(&row["id"]),
                        &[1],
                        &Default::default(),
                    )?;
                    assert!(!turns[&1].question.is_empty() && !turns[&1].answer.is_empty());
                }
                drop(story);
                assert!(!root.exists());
                Ok(())
            })?;
            assert_eq!(i18n::current(), original);
        }
        Ok(())
    }

    fn draw(ctx: &Context, app: &mut App, events: Vec<Event>) -> FullOutput {
        let modifiers = events
            .iter()
            .find_map(|event| match event {
                Event::Key { modifiers, .. } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or_default();
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., 720.))),
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| app.render(ctx),
        )
    }

    fn visible_answer(ctx: &Context, app: &mut App, answer: &str) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let frame = draw(ctx, app, vec![]);
            let visible: Vec<_> = frame
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    Shape::Text(t)
                        if shape
                            .clip_rect
                            .intersects(Rect::from_min_size(t.pos, t.galley.size())) =>
                    {
                        Some(t.galley.job.text.as_str())
                    }
                    _ => None,
                })
                .collect();
            for label in [
                "分析会话",
                "任务验收",
                "重新读取会话",
                "人工复核",
                "+ 补录预期技能",
                "转为用例",
                "跨端对比",
            ] {
                assert!(
                    !visible.contains(&tr(label)),
                    "Unexpected workspace action {label}"
                );
            }
            if app.sample.as_ref().is_some_and(Sample::ready)
                && visible.iter().any(|text| text.contains(answer))
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "Couldn't see {answer} in {visible:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn click(ctx: &Context, app: &mut App, label: &str) {
        let output = draw(ctx, app, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.job.text == label => Some(t.pos + t.galley.size() * 0.5),
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing sample control {label}"));
        draw(ctx, app, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            draw(
                ctx,
                app,
                vec![Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
        if app.sample.is_some() {
            draw(ctx, app, vec![]);
        }
    }

    #[test]
    fn guide_starts_at_failure_and_never_enters_the_personal_workspace() -> Result<()> {
        for locale in Locale::ALL {
            i18n::in_locale(locale, || guide_in(locale))?;
        }
        Ok(())
    }

    fn guide_in(locale: Locale) -> Result<()> {
        let root = tempfile::tempdir()?;
        let home = root.path().join("empty");
        fs::create_dir(&home)?;
        let personal = Store::new(home, root.path().join("personal"))?;
        personal.clear()?;
        personal.set_appearance(&json!({"language":locale.code()}))?;
        let before = personal.load()?;
        let appearance = personal.appearance()?;
        let ctx = Context::default();
        let mut app = App::new(&ctx, personal.clone(), personal.load()?, false);
        assert_eq!(i18n::current(), locale);
        let original_data = Arc::clone(&app.data);
        app.open_sample();
        assert!(!app.sample.as_ref().unwrap().ready());
        // The sample creates a real, isolated database on a worker. Under a
        // concurrent Windows test run its first disk access can take seconds.
        let deadline = Instant::now() + Duration::from_secs(30);
        while app.sample.as_ref().unwrap().loading.is_some() {
            draw(&ctx, &mut app, vec![]);
            if app.sample.as_ref().unwrap().loading.is_some() {
                assert!(
                    Instant::now() < deadline,
                    "sample did not load ({locale:?})"
                );
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        let selected = |app: &App| {
            let story = app.sample.as_ref().unwrap().story.as_ref().unwrap();
            let sid = text(&story.data.sessions[story.selected]["id"]);
            assert!(story.replay.answers_open());
            (story.selected, story.replay.selected_turn(sid))
        };
        assert_eq!(selected(&app), (0, Some(2)));
        draw(
            &ctx,
            &mut app,
            vec![Event::Key {
                key: Key::K,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            }],
        );
        assert!(matches!(app.dialog, Dialog::None));
        assert_eq!(selected(&app), (0, Some(2)));
        visible_answer(&ctx, &mut app, tr("没能加载 cart-tests，测试没有运行。"));
        for (label, session, turn, answer) in [
            (
                tr("查看第 3 轮重试"),
                0,
                3,
                tr("已把 > 改成 >=，满 50 美元就免运费。"),
            ),
            (
                tr("查看第 4 轮结果"),
                0,
                4,
                tr("三项都通过了。只有 49.99 美元的订单收 5 美元运费。"),
            ),
            (tr("礼品卡退款"), 1, 1, tr("12 美元会退回原来的礼品卡。")),
            (
                tr("游客结账"),
                2,
                1,
                tr("可以，只有使用账户余额才需要登录。"),
            ),
            (
                tr("查看第 2 轮失败"),
                0,
                2,
                tr("没能加载 cart-tests，测试没有运行。"),
            ),
        ] {
            click(&ctx, &mut app, label);
            visible_answer(&ctx, &mut app, answer);
            assert_eq!(selected(&app), (session, Some(turn)));
            if turn == 4 {
                visible_answer(
                    &ctx,
                    &mut app,
                    tr("回答说测试通过了。要确认交付，还需查看测试输出。"),
                );
            }
        }
        click(&ctx, &mut app, tr("退出示例"));
        assert!(app.sample.is_none());
        app.open_sample();
        draw(
            &ctx,
            &mut app,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(app.sample.is_none());
        assert!(Arc::ptr_eq(&app.data, &original_data));
        let after = personal.load()?;
        assert_eq!(before.config, after.config);
        assert_eq!(before.scope_revision, after.scope_revision);
        assert_eq!(before.status, after.status);
        assert!(after.sessions.is_empty() && after.skills.is_empty());
        assert_eq!(personal.appearance()?, appearance);
        assert_eq!(personal.home.read_dir()?.count(), 0);
        Ok(())
    }
}
