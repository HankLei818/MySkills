use super::*;
use myskills::i18n::{msg, tr};
use std::collections::BTreeSet;
use std::sync::mpsc::TryRecvError;

mod diff;
mod distribution;
mod packages;

#[derive(Default)]
pub(super) struct Deployment {
    choices: Option<Vec<&'static str>>,
    diff: diff::Comparison,
    packages: Option<packages::Compare>,
    distribution: distribution::Panel,
}

pub(super) struct History {
    pending: Vec<V>,
    batches: Result<Vec<V>>,
    active: BTreeMap<String, usize>,
}

pub(super) type UpgradeHistory = Check<History>;

fn page<'a, T>(ui: &mut Ui, key: impl std::hash::Hash, items: &'a [T], size: usize) -> &'a [T] {
    if items.len() <= size {
        return items;
    }
    let id = ui.make_persistent_id(key);
    let max = items.len().div_ceil(size);
    let mut current = ui
        .data(|d| d.get_temp::<usize>(id))
        .unwrap_or(0)
        .min(max - 1);
    ui.horizontal(|ui| {
        if ui
            .add_enabled(current > 0, Button::new(tr("上一页")))
            .clicked()
        {
            current -= 1;
        }
        muted(
            ui,
            msg!("{} / {max}  ·  共 {} 项", current + 1, max, items.len()),
        );
        if ui
            .add_enabled(current + 1 < max, Button::new(tr("下一页")))
            .clicked()
        {
            current += 1;
        }
    });
    ui.data_mut(|d| d.insert_temp(id, current));
    &items[current * size..items.len().min((current + 1) * size)]
}

#[derive(Default)]
pub(super) enum Check<T> {
    #[default]
    Idle,
    Checking(Receiver<Result<T>>),
    Checked(Result<T>),
}

impl<T: Send + 'static> Check<T> {
    pub(super) fn start(&mut self, read: impl FnOnce() -> Result<T> + Send + 'static) {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(read());
        });
        *self = Self::Checking(rx);
    }
    pub(super) fn poll(&mut self, ctx: &Context) -> Option<&Result<T>> {
        if let Self::Checking(rx) = self {
            *self = Self::Checked(match rx.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(50));
                    return None;
                }
                Err(TryRecvError::Disconnected) => {
                    Err(anyhow::anyhow!("{}", tr("核验中断，请重试")))
                }
            })
        }
        match self {
            Self::Checked(result) => Some(result),
            _ => None,
        }
    }
}
const RESULTS: [&str; 3] = ["", "pass", "fail"];
const STEPS: [&str; 4] = ["未知", "完整", "遗漏", "违反"];
const CAUSES: [&str; 7] = [
    "未定位",
    "选择",
    "指令",
    "工具或权限",
    "数据",
    "执行",
    "无异常",
];
fn choose(ui: &mut Ui, k: &str, v: &mut usize, options: &[&str]) {
    ui.label(k);
    bounded_combo(ui, k, options[*v], ui.available_width(), |ui| {
        for (i, o) in options.iter().enumerate() {
            ui.selectable_value(v, i, *o);
        }
    });
}
fn edit(ui: &mut Ui, s: &mut String, label: &str) {
    ui.label(label);
    ui.add(TextEdit::singleline(s).desired_width(f32::INFINITY));
}

#[derive(Default, PartialEq, Eq)]
pub(super) enum CloseRequest {
    #[default]
    Idle,
    Confirm,
    Discard,
}

impl App {
    pub(super) fn handle_close(&mut self, ctx: &Context) {
        // Stay on the normal update loop. A nested system alert can destroy
        // the host window while the current frame still owns its view.
        if ctx.input(|i| i.viewport().close_requested()) {
            if self
                .task
                .as_ref()
                .is_some_and(|t| t.progress.committing.load(Ordering::Acquire))
            {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.note(tr("等待本机事务完成，请勿退出。"));
                return;
            }
            if self.close_request == CloseRequest::Discard {
                return;
            }
            if self.dirty()
                || matches!(
                    self.dialog,
                    Dialog::Edit(_) | Dialog::Review(_) | Dialog::Label | Dialog::Rule
                )
                || self.advice.unsaved_revision()
                || self.task_review.as_ref().is_some_and(|r| r.dirty())
            {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.close_request = CloseRequest::Confirm;
            }
        }
        if self.close_request != CloseRequest::Confirm {
            return;
        }
        let response = Modal::new(Id::new("confirm-close"))
            .frame(
                Frame::popup(&ctx.style())
                    .inner_margin(22)
                    .corner_radius(14),
            )
            .show(ctx, |ui| {
                ui.set_width(420.);
                heading(ui, tr("关闭窗口"), 20.);
                paragraph(ui, tr("当前修改尚未保存，关闭后会丢失。"), 14., 23.);
                ui.add_space(8.);
                ui.horizontal_wrapped(|ui| {
                    if primary(ui, tr("继续编辑")) {
                        self.close_request = CloseRequest::Idle;
                    }
                    if outline(ui, tr("放弃修改")) {
                        self.close_request = CloseRequest::Discard;
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                        ctx.request_repaint();
                    }
                });
            });
        if response.should_close() {
            self.close_request = CloseRequest::Idle;
        }
    }

    pub(super) fn review_record(&self, slug: &str) -> &V {
        self.data
            .sessions
            .iter()
            .find(|r| r["id"] == self.nav.sid)
            .map(|r| &r["reviews"][slug])
            .unwrap_or(&V::Null)
    }
    pub(super) fn review(&mut self, slug: String) {
        let note = self.review_record(&slug).clone();
        self.open(Dialog::Review(slug));
        let pos =
            |arr: &[&str], key: &str| arr.iter().position(|x| *x == text(&note[key])).unwrap_or(0);
        self.form.rev = note["rev"].as_i64().unwrap_or_default();
        self.form.text = text(&note["note"]).into();
        self.form.result = pos(&RESULTS, "result");
        self.form.first = pos(&RESULTS, "first");
        self.form.cause = pos(&CAUSES, "cause");
        self.form.step = pos(&STEPS, "step")
    }
    pub(super) fn install_dialog(&mut self) {
        self.tracking.deployment = None;
        self.trial = Default::default();
        self.open(Dialog::Install);
        let choices = manage::destinations_for(&self.db, &self.data.config);
        self.form.name = choices.first().unwrap_or(&"").to_string();
        self.form.deployment.choices = Some(choices);
    }
    pub(super) fn label_dialog(&mut self, s: &V) {
        self.open(Dialog::Label);
        self.form.name = text(&s["alias"]).into();
        self.form.group = text(&s["group"]).into()
    }
    pub(super) fn edit(&mut self, s: &V) {
        match catalog::preview(s, "SKILL.md") {
            Ok(v) => {
                self.open(Dialog::Edit(true));
                self.form.name = text(&s["slug"]).into();
                self.form.text = v
            }
            Err(e) => self.note(e.to_string()),
        }
    }
    fn save(&mut self, result: Result<()>) {
        match result {
            Ok(()) => {
                self.dialog = Dialog::None;
                self.reload();
                self.note(tr("已保存到本机"))
            }
            Err(e) => self.note(e.to_string()),
        }
    }
    fn options(&mut self, ui: &mut Ui) {
        let skill = self.nav.page == Page::Library;
        sub(
            ui,
            if skill {
                tr("筛选技能")
            } else {
                tr("筛选会话")
            },
        );
        selector(
            ui,
            "agent",
            &mut self.nav.agent,
            tr("全部 Agent"),
            self.agents.clone(),
        );
        let options = if skill {
            vec![
                "跨端有记录",
                "有失败回执",
                "草稿",
                "断链",
                "受限",
                "待检查",
                "已归档",
            ]
        } else {
            vec!["有技能事件", "有失败回执", "待核验", "补录预期", "主会话"]
        };
        selector(
            ui,
            "filter",
            &mut self.nav.filter,
            tr("全部状态"),
            options.into_iter().map(str::to_string),
        );
        let (a, b) = if skill {
            (
                self.data
                    .skills
                    .iter()
                    .filter_map(|s| s["group"].as_str().map(str::to_string))
                    .collect::<BTreeSet<_>>(),
                self.data
                    .skills
                    .iter()
                    .flat_map(|s| list(&s["locations"]))
                    .map(|l| text(&l["scope"]).into())
                    .collect::<BTreeSet<_>>(),
            )
        } else {
            let mut projects = BTreeSet::new();
            let mut models = BTreeSet::new();
            for row in &self.data.sessions {
                if let Some(p) = row["project"].as_str().filter(|p| !p.is_empty()) {
                    projects.insert(p.to_string());
                }
                for e in myskills::evidence::events(row) {
                    models.insert(myskills::evidence::model(row, e).to_string());
                }
            }
            (projects, models)
        };
        if skill {
            self.category_picker(ui);
            if !self.nav.filter.is_empty()
                || !self.nav.model.is_empty()
                || !self.nav.agent.is_empty()
            {
                self.nav.personal = false;
            }
        } else {
            selector(ui, "scope", &mut self.nav.project, tr("全部项目"), a);
        }
        selector(
            ui,
            if skill { "lib-source" } else { "groups" },
            &mut self.nav.model,
            if skill {
                tr("全部来源")
            } else {
                tr("全部事件模型")
            },
            b,
        );
        ui.horizontal(|ui| {
            if outline(ui, tr("重置")) {
                self.go(self.nav.page)
            }
            if primary(ui, tr("完成")) {
                self.dialog = Dialog::None
            }
        });
    }
    pub(super) fn dialog_view(&mut self, ctx: &Context) {
        if matches!(self.dialog, Dialog::None) {
            return;
        }

        let mut close = false;
        let active = self.dialog.clone();
        let modal = Modal::new(Id::new("workspace-dialog"))
            .backdrop_color(C::from_rgba_unmultiplied(12, 32, 25, 72))
            .frame(
                Frame::window(&ctx.style())
                    .inner_margin(24)
                    .corner_radius(15),
            )
            .show(ctx, |ui| {
                ui.set_max_height(ctx.screen_rect().height() * 0.78 + 40.);
                ui.set_width(if matches!(active, Dialog::Capabilities(_)) {
                    (ctx.screen_rect().width() - 104.).min(888.)
                } else if matches!(
                    active,
                    Dialog::Edit(_)
                        | Dialog::Diff(_)
                        | Dialog::Upstream
                        | Dialog::Organize(_)
                        | Dialog::Install
                        | Dialog::History
                ) {
                    650.
                } else {
                    490.
                });
                ui.horizontal(|ui| {
                    if matches!(active, Dialog::Capabilities(_)) {
                        heading(ui, tr("各端能力"), 21.);
                    } else if matches!(active, Dialog::Diff(_)) {
                        heading(ui, tr("整包差异"), 21.);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if link(ui, tr("关闭  ×")) {
                            close = true
                        }
                    });
                });
                // Keep the centered dialog anchored while independent checks
                // replace the loading hint with actions under the pointer.
                let pending_results = matches!(
                    active,
                    Dialog::Organize(organizer::Action::Related)
                        | Dialog::Install
                        | Dialog::History
                        | Dialog::Diff(_)
                );
                let mut max_height = ctx.screen_rect().height() * 0.69;
                if matches!(active, Dialog::Diff(_)) && self.form.deployment.packages.is_some() {
                    max_height = max_height.min(440.);
                }
                ScrollArea::vertical()
                    .id_salt((std::mem::discriminant(&active), pending_results))
                    .max_height(max_height)
                    .auto_shrink([false, !pending_results])
                    .show(ui, |ui| {
                        close |= self.dialog_body(ui, active);
                    });
                if let Some((msg, _)) = &self.notice {
                    if matches!(self.dialog, Dialog::History) {
                        muted(ui, msg);
                    } else {
                        ui.colored_label(pal().bad, msg);
                    }
                }
            });
        if close || modal.should_close() {
            self.dialog = Dialog::None
        }
    }

    fn search_dialog(&mut self, ui: &mut Ui, active: Dialog) -> bool {
        let choose = matches!(active, Dialog::Choose);
        let add = matches!(active, Dialog::Add);
        let global = !choose && !add;
        sub(
            ui,
            if add {
                tr("补录预期技能")
            } else if choose {
                tr("切换技能")
            } else {
                tr("全局搜索")
            },
        );
        let search_id = ui.id().with("search-input");
        if self.form.focus_search && !ui.is_sizing_pass() {
            ui.memory_mut(|mem| mem.request_focus(search_id));
            self.form.focus_search = false;
        }
        let search = ui.add(
            TextEdit::singleline(&mut self.form.name)
                .id(search_id)
                .margin(Margin::symmetric(12, 10))
                .hint_text(if global {
                    tr("页面、技能名、项目或会话编号")
                } else {
                    tr("技能名或别名")
                })
                .desired_width(f32::INFINITY),
        );
        let query = self.form.name.trim().to_lowercase();
        let data = self.data.clone();
        let mut found = data
            .skills
            .iter()
            .filter(|item| {
                [title(item), text(&item["slug"]), text(&item["group"])]
                    .iter()
                    .any(|v| v.to_lowercase().contains(&query))
            })
            .collect::<Vec<_>>();
        if choose {
            found.sort_by_cached_key(|item| {
                std::cmp::Reverse(
                    self.ids(text(&item["slug"]))
                        .iter()
                        .map(|&i| text(&data.sessions[i]["agent"]))
                        .collect::<BTreeSet<_>>()
                        .len(),
                )
            });
        }
        let mut items = found
            .into_iter()
            .take(if global { 7 } else { 500 })
            .map(|item| (true, item))
            .collect::<Vec<_>>();
        let scope = Nav {
            query: query.clone(),
            ..Default::default()
        };
        if global {
            items.extend(
                data.sessions
                    .iter()
                    .filter(|r| self.global_match(r, &scope))
                    .take(12)
                    .map(|r| (false, r)),
            );
        }
        let commands = shell::commands()
            .filter(|(_, name, _)| global && name.to_lowercase().contains(&query))
            .take(if query.is_empty() { 4 } else { 11 })
            .collect::<Vec<_>>();
        let count = items.len() + commands.len();
        if count == 0 {
            muted(ui, tr("没有匹配的记录，试试更短的关键词。"));
            return false;
        }
        let (up, down, enter) = ui.input(|i| {
            (
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::Enter),
            )
        });
        if search.changed() {
            self.form.cursor = 0;
        }
        let cursor = &mut self.form.cursor;
        *cursor = if up {
            cursor.saturating_sub(1)
        } else {
            (*cursor + usize::from(down)).min(count - 1)
        };
        let current = *cursor;
        let mut picked = None;
        let mut previous = None;
        let area = ScrollArea::vertical()
            .id_salt(("quick-search", &query))
            .max_height((ui.ctx().screen_rect().height() * 0.69 - 145.).max(130.))
            .auto_shrink([false, true]);
        area.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.;
            if !commands.is_empty() {
                muted(ui, tr("前往页面"));
            }
            for (i, (_, name, icon)) in commands.iter().enumerate() {
                let (r, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width() - 6., 36.), Sense::click());
                if i == current && (up || down || search.changed()) {
                    resp.scroll_to_me(None)
                }
                let p = ui.painter();
                if resp.hovered() || i == current {
                    p.rect_filled(r, 7, pal().tint);
                }
                glyph(p, r.left_center() + vec2(21., 0.), *icon, pal().accent);
                p.text(
                    r.left_center() + vec2(43., 0.),
                    Align2::LEFT_CENTER,
                    *name,
                    FontId::proportional(14.),
                    pal().text,
                );
                glyph(
                    p,
                    r.right_center() - vec2(18., 0.),
                    Glyph::Arrow,
                    pal().muted,
                );
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    picked = Some(i);
                }
            }
            for (idx, (skill, item)) in items.iter().copied().enumerate() {
                let i = idx + commands.len();
                if previous != Some(skill) {
                    ui.add_space(6.);
                    muted(
                        ui,
                        if skill {
                            tr("技能")
                        } else {
                            tr("会话与线程")
                        },
                    );
                    previous = Some(skill);
                }
                let (r, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width() - 6., 38.), Sense::click());
                if i == current && (up || down || search.changed()) {
                    resp.scroll_to_me(None);
                }
                if !ui.is_rect_visible(r) {
                    continue;
                }
                let p = ui.painter();
                if resp.hovered() || i == current {
                    p.rect_filled(
                        r,
                        7,
                        if resp.hovered() {
                            pal().tint
                        } else {
                            pal().soft
                        },
                    );
                }
                let c = r.left_center() + vec2(21., 0.);
                let (name, desc) = if skill {
                    tile(
                        p,
                        Rect::from_center_size(c, vec2(26., 26.)),
                        text(&item["slug"]),
                    );
                    (
                        title(item).to_owned(),
                        msg!(
                            "{}   ·   {} 条记录",
                            text(&item["locations"][0]["agent"]),
                            self.ids(text(&item["slug"])).len()
                        ),
                    )
                } else {
                    agent_badge(p, c, text(&item["agent"]));
                    let labels = myskills::replay_ui::SessionLabels {
                        titles: &self.names.titles,
                        widths: &self.threads.widths,
                        skill: None,
                    };
                    (
                        format!("{}   ·   {}", labels.name(item), labels.reference(item)),
                        self.search_reason(item, &scope).unwrap_or_else(|| {
                            format!("{}    {}", text(&item["agent"]), shown(&item["time"]))
                        }),
                    )
                };
                let caption = clipped(
                    p,
                    &desc,
                    FontId::proportional(12.5),
                    pal().muted,
                    r.width() * 0.4,
                );
                let caption_x = r.right() - 10. - caption.size().x;
                p.galley(
                    pos2(caption_x, r.center().y - caption.size().y / 2.),
                    caption,
                    pal().muted,
                );
                let main = clipped(
                    p,
                    &name,
                    FontId::new(14.5, medium()),
                    pal().text,
                    (caption_x - r.left() - 58.).max(65.),
                );
                p.galley(
                    r.left_center() + vec2(43., -main.size().y / 2.),
                    main,
                    pal().text,
                );
                if resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(name)
                    .clicked()
                {
                    picked = Some(i);
                }
            }
        });
        muted(ui, tr("↑ ↓  选择      Enter  打开      Esc  关闭"));
        if let Some(i) = picked.or_else(|| enter.then_some(current)) {
            if let Some(&(page, _, _)) = commands.get(i) {
                self.open_page(page);
                return true;
            }
            let (skill, item) = items[i - commands.len()];
            if !skill {
                self.open_search_hit(item, scope);
                return true;
            }
            if add {
                self.review(text(&item["slug"]).to_string());
                return false;
            }
            if !(choose && self.nav.page == Page::Organize) {
                self.go(if choose { self.nav.page } else { Page::Library });
            }
            self.nav.id = text(&item["id"]).into();
            if item["archived"] == true {
                self.nav.filter = "已归档".into();
            }
            return true;
        }
        false
    }

    pub(super) fn change_history(&mut self, ui: &mut Ui) {
        sub(ui, tr("变更与回退"));
        if let Some(task) = &self.task {
            muted(ui, msg!("正在{}，完成后将自动刷新。", tr(&task.title)));
            if task.title == "逐端分发" {
                distribution::progress(ui, &task.progress);
            }
            return;
        }
        if matches!(self.history, Check::Idle) {
            let db = self.db.clone();
            let data = self.data.clone();
            self.history.start(move || {
                let pending = manage::interrupted(&db)?;
                // Only the newest active snapshot of a path may be rolled back.
                // Build this once across the full ledger, independent of paging.
                let mut blocked = pending
                    .iter()
                    .map(|item| text(&item["path"]))
                    .collect::<HashSet<_>>();
                let mut active = BTreeMap::new();
                for (i, op) in data.changes.iter().enumerate() {
                    if op["undone"] == false
                        && blocked.insert(text(&op["path"]))
                        && op["action"] != "接管快照"
                    {
                        active.insert(text(&op["op"]).to_owned(), i);
                    }
                }
                Ok(History {
                    active,
                    pending,
                    batches: manage::distribution_history(&db),
                })
            });
        }
        let history = match self.history.poll(ui.ctx()) {
            None => {
                muted(ui, tr("正在核对本机快照…"));
                return;
            }
            Some(Err(e)) => {
                ui.colored_label(pal().warn, msg!("无法核对本机快照 · {e}", e));
                if link(ui, tr("重新核对")) {
                    self.open(Dialog::History);
                }
                return;
            }
            Some(Ok(items)) => items,
        };
        let pending = &history.pending;
        if pending.is_empty()
            && self.data.changes.is_empty()
            && history.batches.as_ref().is_ok_and(Vec::is_empty)
        {
            muted(ui, tr("尚无本机部署变更。"));
        }
        for item in pending {
            ui.colored_label(
                pal().warn,
                format!(
                    "{}  ·  {}  ·  {}",
                    text(&item["slug"]),
                    text(&item["agent"]),
                    text(&item["action"])
                ),
            );
            muted(ui, display_path(&self.db, text(&item["path"])));
            muted(ui, text(&item["reason"]));
            let action = if item["installation"] == true {
                if item["recoverable"] == true {
                    tr("查看并继续")
                } else {
                    tr("查看处理方式")
                }
            } else {
                tr("预览恢复")
            };
            if (item["recoverable"] == true || item["installation"] == true) && link(ui, action) {
                let preview = item.clone();
                self.open(Dialog::Resume(preview));
                return;
            }
            ui.separator();
        }
        match self
            .form
            .deployment
            .distribution
            .history(ui, &self.db, history, &self.data.changes)
        {
            Some(distribution::Action::Submit(plan)) => {
                self.submit_distribution(plan);
                return;
            }
            Some(distribution::Action::Undo(op)) => {
                self.open(Dialog::Undo(op));
                return;
            }
            None => {}
        }
        for op in page(ui, ("ops", self.data.changes.len()), &self.data.changes, 30) {
            ui.label(format!(
                "{}  ·  {}    {}    {}",
                text(&op["slug"]),
                text(&op["agent"]),
                text(&op["action"]),
                shown(&op["time"])
            ));
            if op["historical"] == true {
                muted(ui, tr("恢复前的只读记录。需要管理原副本时请重新接管。"));
            } else if op["action"] == "接管快照" {
                muted(
                    ui,
                    msg!("原始备份 · {}", display_path(&self.db, text(&op["backup"]))),
                );
            } else if op["undone"] == true {
                muted(ui, tr("已回退"))
            } else if history.active.contains_key(text(&op["op"])) && link(ui, tr("预览回退")) {
                self.open(Dialog::Undo(op.clone()));
                return;
            }
        }
    }

    fn dialog_body(&mut self, ui: &mut Ui, active: Dialog) -> bool {
        if let Dialog::Organize(ref action) = active {
            return self.organize_dialog(ui, action);
        }
        if matches!(active, Dialog::Upstream) {
            return self.upstream_dialog(ui);
        }
        let data = self.data.clone();
        let s = self.skill().cloned().unwrap_or_default();
        let mut close = false;
        match active {
            Dialog::None | Dialog::Organize(_) | Dialog::Upstream => {}
            Dialog::Capabilities(ref evidence) => self.agent_capabilities(ui, evidence),
            Dialog::LabBaseline(id, index) => self.choose_lab_baseline(ui, &id, &index),
            Dialog::Filter => self.options(ui),
            Dialog::Index => {
                heading(ui, tr("本机数据"), 22.);
                muted(
                    ui,
                    msg!(
                        "{} 更新  ·  {} 个会话来源",
                        shown(&data.status["finished"]),
                        self.home.sources
                    ),
                );
                ui.add_space(6.);
                let events: usize = data.sessions.iter().map(|r| list(&r["events"]).len()).sum();
                for (key, value, page) in [
                    (tr("技能名"), self.home.visible, Page::Library),
                    (tr("技能来源"), data.skills.len(), Page::Matrix),
                    (tr("会话与线程"), data.sessions.len(), Page::Replay),
                    (tr("含技能事件的会话"), self.home.active.len(), Page::Replay),
                    (tr("技能事件"), events, Page::Replay),
                    (tr("失败信号待复核"), self.home.failed.len(), Page::Organize),
                ] {
                    ui.horizontal(|ui| {
                        if link(ui, key) {
                            self.open_page(page);
                            if key == tr("会话与线程") {
                                self.nav.filter.clear();
                            }
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            heading(ui, &value.to_string(), 15.)
                        });
                    });
                }
                section(ui);
                if data.status["paused"] == true {
                    ui.colored_label(
                        pal().warn,
                        tr("上次扫描已暂停。再次扫描会复用已完成的文件。"),
                    );
                }
                if !list(&data.status["problems"]).is_empty() {
                    ui.colored_label(
                        pal().warn,
                        tr("部分来源未能完整读取，请到数据源中查看详情。"),
                    );
                }
                muted(
                    ui,
                    tr("扫描读取已保存的数据源，保留人工复核和实验。不会执行技能脚本。"),
                );
                ui.horizontal_wrapped(|ui| {
                    if self.task.is_none() {
                        if primary(ui, tr("重新扫描")) {
                            self.scan();
                            close = true;
                        }
                    } else {
                        ui.spinner();
                        muted(ui, tr("正在更新"));
                    }
                    if outline(ui, tr("管理数据源")) {
                        self.go(Page::Settings);
                        self.nav.tab = 0
                    }
                    if link(ui, tr("变更与回退")) {
                        self.open(Dialog::History)
                    }
                });
            }
            Dialog::Choose | Dialog::Search | Dialog::Add => {
                close = self.search_dialog(ui, active);
            }
            Dialog::Review(slug) => {
                sub(ui, &msg!("人工复核  ·  {slug}", slug));
                if let Some(rule) = data
                    .skills
                    .iter()
                    .find(|v| v["slug"] == slug && v["rule"].is_string())
                {
                    muted(ui, text(&rule["rule"]))
                }
                ui.add_space(7.);
                for (k, x) in [
                    (tr("首次验收"), &mut self.form.first),
                    (tr("最终验收"), &mut self.form.result),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(em(k, 14.));
                        ui.add_space(17.);
                        for (i, t) in [tr("待核验"), tr("通过"), tr("未通过")].iter().enumerate()
                        {
                            if small_btn(ui, t, *x == i) {
                                *x = i;
                            }
                        }
                    });
                }
                ui.add_space(5.);
                ui.columns(2, |cols| {
                    choose(
                        &mut cols[0],
                        tr("步骤遵循"),
                        &mut self.form.step,
                        &STEPS.map(tr),
                    );
                    choose(
                        &mut cols[1],
                        tr("问题来源"),
                        &mut self.form.cause,
                        &CAUSES.map(tr),
                    );
                });
                ui.add_space(7.);
                ui.label(tr("复核依据"));
                ui.add(
                    TextEdit::multiline(&mut self.form.text)
                        .margin(Margin::same(10))
                        .hint_text(tr("记录核验的交付物、结果或仍存在的问题"))
                        .char_limit(800)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY),
                );
                if primary(ui, tr("保存判定")) {
                    let review = json!({
                        "first":RESULTS[self.form.first],
                        "result":RESULTS[self.form.result],
                        "step":STEPS[self.form.step],
                        "cause":CAUSES[self.form.cause],
                        "note":self.form.text
                    });
                    self.save(
                        self.db
                            .review(&self.nav.sid, &slug, self.form.rev, Some(review)),
                    )
                }
            }
            Dialog::Edit(copy) => {
                sub(
                    ui,
                    if copy {
                        tr("编辑为独立草稿")
                    } else {
                        tr("新建技能")
                    },
                );
                edit(ui, &mut self.form.name, tr("技能目录名"));
                ui.label("SKILL.md");
                ui.add(
                    TextEdit::multiline(&mut self.form.text)
                        .desired_width(f32::INFINITY)
                        .desired_rows(14)
                        .code_editor(),
                );
                muted(ui, tr("只生成独立草稿。原始安装位置保持不变。"));
                if primary(ui, tr("保存草稿")) && self.task.is_none() {
                    let (name, body) = (self.form.name.clone(), self.form.text.clone());
                    self.task(tr("保存草稿"), move |db, _| {
                        let id = manage::draft(
                            &db,
                            &name,
                            &body.replace("name: \n", &format!("name: {name}\n")),
                            copy.then_some(&s),
                        )?;
                        db.inventory()?;
                        Ok(format!("draft:{id}"))
                    });
                    close = true
                }
            }
            Dialog::Label => {
                sub(ui, tr("名称与分类"));
                edit(ui, &mut self.form.name, tr("别名"));
                edit(ui, &mut self.form.group, tr("分类名称"));
                ui.horizontal_wrapped(|ui| {
                    if link(ui, tr("未分类")) {
                        self.form.group.clear()
                    }
                    for name in data.categories.values() {
                        if link(ui, name) {
                            self.form.group.clone_from(name)
                        }
                    }
                });
                if primary(ui, tr("保存")) {
                    self.save(self.db.label(
                        &self.nav.id,
                        &json!({"alias":self.form.name,"group":self.form.group}),
                    ))
                }
            }
            Dialog::Rule => {
                sub(ui, tr("验收规则"));
                ui.add(
                    TextEdit::multiline(&mut self.form.text)
                        .desired_width(f32::INFINITY)
                        .desired_rows(8),
                );
                if primary(ui, tr("保存规则")) {
                    self.save(self.db.label(
                        &self.nav.id,
                        &json!({"rule":catalog::redact(&self.form.text)}),
                    ))
                }
            }
            Dialog::Install => {
                sub(ui, tr("预览部署"));
                self.trial.context(ui);
                let choices = self
                    .form
                    .deployment
                    .choices
                    .get_or_insert_with(|| manage::destinations_for(&self.db, &self.data.config))
                    .clone();
                if choices.is_empty() {
                    muted(ui, tr("暂无可部署的目标。请检查 Agent 目录和读取权限。"));
                    return false;
                }
                let previous = self.form.name.clone();
                ComboBox::from_label(tr("目标 Agent"))
                    .selected_text(&self.form.name)
                    .show_ui(ui, |ui| {
                        for &a in &choices {
                            ui.selectable_value(&mut self.form.name, a.into(), a);
                        }
                    });
                if previous != self.form.name {
                    self.form.deployment = Default::default();
                }
                if !choices.contains(&self.form.name.as_str()) {
                    muted(ui, tr("此目标已停用或目录不可用，请重新选择。"));
                    return false;
                }
                let ready = self.task.is_none();
                let diff = &mut self.form.deployment.diff;
                if let Some(plan) = self.trial.show_with_diff(
                    ui,
                    &self.db,
                    &self.data,
                    &self.selected,
                    &self.form.name,
                    |ui, pair| {
                        pair.is_none_or(|(original, candidate)| {
                            diff.inline(ui, &self.db, original, candidate)
                        }) && ready
                    },
                ) {
                    let tracked = self.tracking.deployment.take();
                    self.task(tr("升级与回读"), move |db, p| {
                        let op = manage::upgrade_with_progress(&db, &plan, &p)?;
                        db.inventory()?;
                        if let Some(item) = tracked {
                            if let Err(e) =
                                changes::update(&db, &item, "trial", json!({"op":op["op"]}))
                            {
                                return Ok(msg!("升级已完成。请在改进跟踪核对回执。{e}", e));
                            }
                            return Ok(tr("已核对试用版本。可在工作台查看观察结果或回退。").into());
                        }
                        Ok(tr("已完成升级，旧版已保留，可在变更与回退中恢复。").into())
                    });
                    self.selected.clear();
                    self.lib.clear_selection();
                    return true;
                }
                if let Some(preview) = self.trial.take_adoption() {
                    self.task(tr("核对原始备份"), move |db, _| {
                        manage::adopt(&db, &preview)?;
                        db.inventory()?;
                        Ok(tr("已核对原始备份。检查差异后可切换版本。").into())
                    });
                    return false;
                }
                if self.trial.available() {
                    return false;
                }
                if !ready {
                    muted(ui, tr("请等待当前操作结束后再预览分发。"));
                    return false;
                }
                if let Some(plan) = self.form.deployment.distribution.choose(
                    ui,
                    &self.db,
                    &data,
                    &self.selected,
                    &self.form.name,
                    &choices,
                ) {
                    self.submit_distribution(plan);
                }
            }
            Dialog::History => self.change_history(ui),
            Dialog::Resume(item) => {
                let installing = item["installation"] == true;
                let dismiss = installing && item["recoverable"] == false;
                let (heading, confirm, result) = if dismiss {
                    (
                        tr("关闭本次安装记录？"),
                        tr("仅关闭记录"),
                        tr("已关闭安装记录，文件保持原样。"),
                    )
                } else if installing && item["installed"] == true {
                    (
                        tr("补记安装回执？"),
                        tr("确认补记"),
                        tr("已补记回执，可在变更记录中回退。"),
                    )
                } else if installing {
                    (
                        tr("继续安装已核验的副本？"),
                        tr("继续安装"),
                        tr("安装已完成，可在变更记录中回退。"),
                    )
                } else {
                    (
                        tr("恢复到中断操作之前？"),
                        tr("确认恢复"),
                        tr("已恢复到中断操作前的版本，另一份快照已保留。"),
                    )
                };
                sub(ui, heading);
                ui.label(format!(
                    "{}  ·  {}  ·  {}",
                    text(&item["slug"]),
                    text(&item["agent"]),
                    short(&item["version"])
                ));
                muted(ui, display_path(&self.db, text(&item["path"])));
                muted(ui, text(&item["reason"]));
                if dismiss {
                    muted(
                        ui,
                        tr(
                            "可先返回并检查权限和文件。关闭后将无法续装或补记回执，实际文件和暂存目录均会保留。",
                        ),
                    );
                    muted(
                        ui,
                        msg!(
                            "暂存目录位于目标同级 · .myskills-install-{}",
                            text(&item["op"])
                        ),
                    );
                } else if !installing {
                    muted(ui, tr("另一份快照会保留。文件或位置有变动时将停止恢复。"));
                }
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    if primary(ui, confirm) && self.task.is_none() {
                        self.task(confirm, move |db, _| {
                            if dismiss {
                                manage::dismiss_install(&db, &item)?;
                            } else {
                                manage::recover_interrupted(&db, &item)?;
                                db.inventory()?;
                            }
                            Ok(result.into())
                        });
                        self.open(Dialog::History);
                    }
                    if outline(ui, tr("返回")) {
                        self.open(Dialog::History);
                    }
                });
            }
            Dialog::Undo(op) => {
                let upgrade = op["action"] == "升级快照";
                sub(
                    ui,
                    if upgrade {
                        tr("恢复升级前的快照？当前版本也会保留。")
                    } else {
                        tr("将以下受管副本移至恢复区？")
                    },
                );
                ui.label(display_path(&self.db, text(&op["path"])));
                muted(
                    ui,
                    tr("目标指纹和目录身份必须与安装回执一致，手动修改过的副本将保留。"),
                );
                let tracked = self
                    .tracking
                    .items
                    .iter()
                    .find(|v| {
                        op["op"].is_string()
                            && v["op"] == op["op"]
                            && matches!(text(&v["stage"]), "trial" | "kept")
                    })
                    .cloned();
                if let Some(item) = &tracked {
                    sub(ui, text(&item["summary"]));
                    muted(
                        ui,
                        tr("理由选填，最多 400 字。仅保存在本机，不会发送给模型。"),
                    );
                    ui.add(
                        TextEdit::multiline(&mut self.form.text)
                            .id(Id::new(("undo-trial", text(&item["id"]))))
                            .desired_width(f32::INFINITY)
                            .desired_rows(2)
                            .char_limit(400),
                    );
                }
                if primary(ui, tr("确认回退")) && self.task.is_none() {
                    let reason = self.form.text.clone();
                    self.task(tr("回退副本"), move |db, _| {
                        if let Some(receipt) = op["migration"].as_str() {
                            myskills::repository::migration::rollback(
                                &db,
                                receipt,
                                text(&op["op"]),
                            )?;
                        } else {
                            manage::undo(&db, &op)?;
                        }
                        db.inventory()?;
                        if let Some(item) = tracked
                            && let Err(e) =
                                myskills::changes::decide(&db, &data, &item, "revert", &reason)
                        {
                            return Ok(msg!("已回退。请在改进跟踪核对撤回结果。{e}", e));
                        }
                        Ok(if upgrade {
                            tr("已还原升级前的版本")
                        } else {
                            tr("已移至本机恢复区")
                        }
                        .into())
                    });
                    close = true
                }
            }
            Dialog::Diff(i) => {
                if let Some(check) = &mut self.form.deployment.packages {
                    check.show(ui, &self.db, &data);
                } else if let Some(other) = data.skills.get(i) {
                    self.form.deployment.diff.show(ui, &self.db, &s, other);
                } else {
                    muted(ui, tr("另一个版本已不在索引中，请重新选择。"));
                }
            }
        }
        close
    }
}
