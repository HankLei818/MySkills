use super::*;
use dialogs::Check;
use myskills::i18n::{msg, tr};
use myskills::privacy::{self, Preview, Report, Scope};

#[derive(Default, Clone, Copy, PartialEq)]
enum Step {
    #[default]
    Closed,
    Choose,
    Review,
    Diagnostics,
    Clearing,
}

#[derive(Default)]
pub(super) struct Privacy {
    step: Step,
    scope: Scope,
    pub(super) preview: Check<Preview>,
    report: Check<Report>,
    commit: Check<Option<Result<Dataset>>>,
    error: Option<&'static str>,
}

impl App {
    pub(super) fn privacy_busy(&self) -> bool {
        self.privacy.step != Step::Closed
    }
    pub(super) fn poll_privacy(&mut self, ctx: &Context) {
        if self.privacy.step == Step::Clearing && self.privacy.commit.poll(ctx).is_some() {
            let Check::Checked(result) = std::mem::take(&mut self.privacy.commit) else {
                return;
            };
            match result {
                Ok(data) => {
                    self.privacy = Privacy::default();
                    let message = match data {
                        Some(Ok(ds)) => {
                            self.replace_session_data(ds);
                            tr("已清除所选数据并停用会话读取")
                        }
                        Some(Err(_)) => {
                            self.empty_session_data();
                            tr("已清除所选数据，其他索引未能加载。请检查诊断摘要。")
                        }
                        None => {
                            self.load_picks();
                            tr("已清除推荐反馈，保留推荐偏好")
                        }
                    };
                    self.note(message);
                }
                Err(_) => {
                    self.privacy.step = Step::Choose;
                    self.privacy.error = Some(tr("数据已变化或暂时无法写入，请重新预览。"));
                }
            }
        }
        if self.privacy.step != Step::Closed {
            self.privacy_dialog(ctx);
        }
    }

    pub(super) fn open_privacy_sessions(&mut self) {
        if self.privacy.step == Step::Closed {
            self.privacy.scope.sessions = true;
            self.preview_privacy();
        }
    }

    pub(super) fn after_privacy_clear(&mut self) {
        match self.db.load() {
            Ok(ds) => self.replace_session_data(ds),
            Err(_) => self.empty_session_data(),
        }
    }
    fn empty_session_data(&mut self) {
        let mut config = self.settings.clone();
        config["days"] = json!(0);
        self.replace_session_data(Dataset {
            config,
            ..Default::default()
        });
    }
    fn replace_session_data(&mut self, ds: Dataset) {
        // Reset view-local caches before loading the fresh snapshot. Keep
        // editors, trial plans, recovery records and saved preferences intact.
        self.startup = false;
        self.access.stop_check();
        self.setup = setup::Setup::new(&self.db);
        self.advice.forget_sessions();
        self.form = Default::default();
        self.task_review = None;
        self.home = Default::default();
        self.cleanup = Default::default();
        self.replay = Default::default();
        self.names.reset(false);
        self.comparison = Default::default();
        self.lib = Default::default();
        self.nav = Nav {
            page: Page::Settings,
            tab: 1,
            id: std::mem::take(&mut self.nav.id),
            ..Default::default()
        };
        self.back.clear();
        self.forward.clear();
        self.settings = V::Null;
        self.load(ds);
    }

    pub(super) fn privacy_blocked(&self) -> bool {
        self.task.is_some()
            || self.dirty()
            || self.advice.job_running()
            || self.snapshots.busy()
            || self.access.checking()
    }
    fn preview_privacy(&mut self) {
        if self.privacy_blocked() {
            self.privacy.step = Step::Choose;
            self.privacy.error = Some(tr("请先保存或撤销设置更改，并等待扫描或分析完成。"));
            return;
        }
        let store = self.db.clone();
        let scope = self.privacy.scope;
        self.privacy.step = Step::Review;
        self.privacy.error = None;
        self.privacy
            .preview
            .start(move || privacy::preview(&store, scope));
    }

    fn clear_privacy(&mut self) {
        if self.privacy_blocked() {
            self.privacy.step = Step::Choose;
            self.privacy.error = Some(tr("当前有未完成的操作，请稍后重新预览。"));
            self.privacy.preview = Check::Idle;
            return;
        }
        let Check::Checked(Ok(preview)) = std::mem::take(&mut self.privacy.preview) else {
            return;
        };
        let store = self.db.clone();
        let sessions = self.privacy.scope.sessions;
        self.privacy.step = Step::Clearing;
        self.privacy.commit.start(move || {
            privacy::clear(&store, preview)?;
            Ok(sessions.then(|| store.load()))
        });
    }

    pub(super) fn privacy_panel(&mut self, ui: &mut Ui) {
        if Self::local_data_row(
            ui,
            tr("隐私与诊断"),
            tr("按范围清除本机记录，或导出脱敏诊断摘要。"),
            tr("管理隐私"),
        ) && self.privacy.step == Step::Closed
        {
            self.privacy.step = Step::Choose;
        }
        ui.add_space(5.);
    }
}

#[derive(Clone, Copy)]
enum Click {
    Cancel,
    Choose,
    Preview,
    Clear,
    Diagnose,
    Export,
}

impl App {
    fn privacy_dialog(&mut self, ctx: &Context) {
        let mut click = None;
        let step = self.privacy.step;
        let response = Modal::new("privacy-actions".into())
            .frame(
                Frame::popup(&ctx.style())
                    .inner_margin(23)
                    .corner_radius(16),
            )
            .show(ctx, |ui| {
                ui.set_width(580_f32.min(ctx.screen_rect().width() - 82.));
                let title = match step {
                    Step::Choose => tr("隐私与诊断"),
                    Step::Review => tr("清除预览"),
                    Step::Diagnostics => tr("脱敏诊断摘要"),
                    Step::Clearing => tr("正在清除所选记录"),
                    Step::Closed => return,
                };
                ui.horizontal(|ui| {
                    heading(ui, title, 20.);
                    if step != Step::Clearing {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("×").clicked() {
                                click = Some(Click::Cancel);
                            }
                        });
                    }
                });
                ui.add_space(8.);
                // A centered popup would move its actions under the pointer
                // when the background check replaces its one-line spinner.
                let available = (ctx.screen_rect().height() - 236.).max(130.);
                let body = match step {
                    Step::Review if self.privacy.scope.sessions && self.privacy.scope.feedback => {
                        300.
                    }
                    Step::Review => 212.,
                    Step::Diagnostics => 520.,
                    _ => available,
                };
                ScrollArea::vertical()
                    .id_salt(("privacy", step as u8))
                    .max_height(available.min(body))
                    .auto_shrink([false, !matches!(step, Step::Review | Step::Diagnostics)])
                    .show(ui, |ui| {
                        match step {
                            Step::Choose => self.privacy.choose(ui, &mut click),
                            Step::Review => self.privacy.review(ui),
                            Step::Diagnostics => self.privacy.diagnostic(ui),
                            Step::Clearing => waiting(ui, tr("等待本机事务完成，请勿退出。")),
                            Step::Closed => (),
                        }
                        if let Some(error) = self.privacy.error {
                            ui.add_space(5.);
                            ui.colored_label(pal().warn, error);
                        }
                    });
                if step != Step::Clearing {
                    ui.add_space(8.);
                    ui.separator();
                    self.privacy.footer(ui, &mut click);
                }
            });
        if response.should_close() && step != Step::Clearing {
            click = Some(Click::Cancel);
        }
        match click {
            Some(Click::Cancel) => self.privacy = Default::default(),
            Some(Click::Choose) => {
                self.privacy = Privacy {
                    scope: self.privacy.scope,
                    step: Step::Choose,
                    ..Default::default()
                }
            }
            Some(Click::Preview) => self.preview_privacy(),
            Some(Click::Clear) => self.clear_privacy(),
            Some(Click::Diagnose) => {
                self.privacy.step = Step::Diagnostics;
                self.privacy.error = None;
                let store = self.db.clone();
                self.privacy.report.start(move || Report::read(&store));
            }
            Some(Click::Export) => {
                let Check::Checked(Ok(report)) = &self.privacy.report else {
                    return;
                };
                if let Some(path) = rfd::FileDialog::new()
                    .set_title(tr("另存脱敏诊断摘要"))
                    .set_file_name("MySkills-diagnostics.json")
                    .add_filter("JSON", &["json"])
                    .save_file()
                {
                    match report.save(&path) {
                        Ok(()) => {
                            self.privacy = Privacy::default();
                            self.note(tr("诊断摘要已保存到所选文件"));
                        }
                        Err(_) => {
                            self.privacy.error =
                                Some(tr("未写入文件。请使用新的 JSON 文件名和可写位置。"))
                        }
                    }
                }
            }
            None => (),
        }
    }
}

fn waiting(ui: &mut Ui, label: &str) {
    ui.horizontal(|ui| {
        ui.spinner();
        muted(ui, label);
    });
}
impl Privacy {
    fn choose(&mut self, ui: &mut Ui, click: &mut Option<Click>) {
        ui.horizontal(|ui| {
            heading(ui, tr("本机诊断"), 16.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if outline(ui, tr("预览诊断摘要")) {
                    *click = Some(Click::Diagnose);
                }
            });
        });
        muted(ui, tr("仅含应用版本、平台和汇总计数。不会发送到网络。"));
        ui.add_space(7.);
        ui.separator();
        ui.add_space(6.);
        heading(ui, tr("选择清除范围"), 16.);
        ui.add_space(4.);
        ui.checkbox(&mut self.scope.sessions, tr("会话索引与读取记录"));
        muted(ui, tr("移除会话和事件索引，停用日志读取。原始日志保留。"));
        ui.add_space(6.);
        ui.checkbox(&mut self.scope.feedback, tr("推荐反馈记录"));
        muted(
            ui,
            tr("移除点击、采纳和隐藏记录。推荐开关与个性化偏好保留。"),
        );
    }
    fn review(&mut self, ui: &mut Ui) {
        let plan = match self.preview.poll(ui.ctx()) {
            Some(Ok(plan)) => plan,
            None => return waiting(ui, tr("正在核对本机索引…")),
            Some(Err(_)) => {
                ui.colored_label(pal().warn, tr("无法核对清除范围。请返回并检查诊断摘要。"));
                return;
            }
        };
        if self.scope.sessions {
            heading(
                ui,
                &msg!("{} 场会话 · {} 条日志索引", plan.sessions(), plan.logs()),
                16.,
            );
            paragraph(
                ui,
                tr("停用会话读取，清空相关回放、筛选与临时分析。重新启用后可从原始日志重建索引。"),
                14.,
                22.,
            );
            ui.add_space(6.);
        }
        if self.scope.feedback {
            heading(ui, &msg!("{} 条推荐反馈", plan.feedback()), 16.);
            paragraph(
                ui,
                tr("清除点击、采纳、忽略、暂缓和不适用记录。保留推荐设置。"),
                14.,
                22.,
            );
            ui.add_space(6.);
        }
        ui.separator();
        ui.add_space(4.);
        heading(ui, tr("继续保留"), 15.);
        paragraph(
            ui,
            tr(
                "未勾选的数据、原始文件、技能与草稿、标注和正式验收、实验、恢复历史、凭据及远端内容。",
            ),
            14.,
            22.,
        );
        if !plan.has_changes() {
            muted(ui, tr("所选范围没有需要清除的数据。"));
        }
    }
    fn diagnostic(&mut self, ui: &mut Ui) {
        paragraph(
            ui,
            tr(
                "下方是完整导出内容，不含路径、会话原文、技能名称、命令或凭据。只在你选择的位置新建文件。",
            ),
            14.,
            22.,
        );
        ui.add_space(5.);
        match self.report.poll(ui.ctx()) {
            Some(Ok(report)) => {
                let code = report.index();
                let (color, hint) = match code {
                    "ok" => (pal().accent, tr("索引结构检查通过")),
                    "damaged" => (
                        pal().warn,
                        tr("索引或设置损坏。请保留原目录并核对已有快照。"),
                    ),
                    "busy" => (pal().warn, tr("索引正在使用中，请稍后重试。")),
                    "missing" => (pal().muted, tr("尚未找到本机索引。")),
                    "incomplete" => (pal().warn, tr("索引结构不完整，请核对来源版本。")),
                    _ => (pal().warn, tr("无法读取索引，请检查本机目录权限。")),
                };
                ui.colored_label(color, hint);
                ui.add_space(5.);
                Frame::new()
                    .fill(pal().soft)
                    .inner_margin(12)
                    .corner_radius(9)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.monospace(report.text().trim_end());
                    });
            }
            None => waiting(ui, tr("正在只读检查索引…")),
            Some(Err(_)) => {
                ui.colored_label(pal().warn, tr("诊断中断，请返回重试。"));
            }
        }
    }

    fn footer(&self, ui: &mut Ui, click: &mut Option<Click>) {
        // Keep the irreversible-action warning with the confirmation, outside
        // the scroll area. Reserve both slots while the preview is pending.
        let ready = matches!(&self.preview, Check::Checked(Ok(p)) if p.has_changes());
        if self.step == Step::Review {
            let warning = tr("本次清除无法撤销。独立快照和备份仍保留原内容。");
            ui.add_visible(
                ready,
                Label::new(RichText::new(warning).color(pal().warn)).wrap(),
            );
            ui.add_space(4.);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            match self.step {
                Step::Choose => {
                    let selected = self.scope.sessions || self.scope.feedback;
                    if ui
                        .add_enabled_ui(selected, |ui| primary(ui, tr("预览清除")))
                        .inner
                    {
                        *click = Some(Click::Preview);
                    }
                }
                Step::Review => {
                    if ui
                        .add_visible(
                            ready,
                            Button::new(
                                RichText::new(tr("确认清除所选")).size(14.).color(pal().bad),
                            )
                            .fill(pal().panel)
                            .stroke(Stroke::new(1_f32, pal().bad))
                            .min_size(vec2(105., 36.)),
                        )
                        .clicked()
                    {
                        *click = Some(Click::Clear);
                    }
                    if outline(ui, tr("调整范围")) {
                        *click = Some(Click::Choose);
                    }
                }
                Step::Diagnostics => {
                    if ui
                        .scope(|ui| {
                            if !matches!(&self.report, Check::Checked(Ok(_))) {
                                ui.set_invisible();
                            }
                            primary(ui, tr("导出 JSON"))
                        })
                        .inner
                    {
                        *click = Some(Click::Export);
                    }
                    if outline(ui, tr("返回")) {
                        *click = Some(Click::Choose);
                    }
                }
                _ => (),
            }
            if outline(ui, tr("取消")) {
                *click = Some(Click::Cancel);
            }
        });
    }
}
