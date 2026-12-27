use super::*;
use myskills::i18n::{msg, tr};

const TABS: [(usize, &str, Glyph, &str); 4] = [
    (
        0,
        "权限与数据源",
        Glyph::Settings,
        "决定哪些目录可以被读取。更改范围后，重新扫描会更新本机索引。",
    ),
    (
        4,
        "分析助手",
        Glyph::Spark,
        "管理用于分析的本机 Agent，目录读取权限可以单独调整。",
    ),
    (5, "外观", Glyph::Sun, "选择适合当前环境的主题与间距。"),
    (
        1,
        "本机数据",
        Glyph::Archive,
        "查看索引范围，管理已保存的数据和首次设置。",
    ),
];
fn tab_meta(n: usize) -> (usize, &'static str, Glyph, &'static str) {
    let (i, title, g, desc) = TABS.iter().find(|t| t.0 == n).copied().unwrap_or(TABS[3]);
    (i, tr(title), g, tr(desc))
}

impl App {
    pub(in crate::ui) fn settings_chrome(&mut self, ctx: &Context) {
        let t = pal();
        let width = if ctx.screen_rect().width() <= 1050. {
            196.
        } else {
            224.
        };
        SidePanel::left("settings-rail")
            .exact_width(width)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(t.side)
                    .inner_margin(Margin::symmetric(13, 0)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 1.;
                let b = ui.max_rect();
                ui.painter()
                    .vline(b.right() + 12.5, b.y_range(), Stroke::new(1_f32, t.line));
                let area = ui.allocate_exact_size(vec2(ui.available_width(), 86.), Sense::click());
                let center = area.0.left_center() + vec2(24., -7.);
                ui.painter().image(
                    self.brand.id(),
                    Rect::from_center_size(center, Vec2::splat(31.)),
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    C::WHITE,
                );
                let r = ui.painter().text(
                    center + vec2(24., 0.),
                    Align2::LEFT_CENTER,
                    "MySkills",
                    FontId::new(18., medium()),
                    t.text,
                );
                ui.painter().text(
                    r.right_center() + vec2(7., 1.),
                    Align2::LEFT_CENTER,
                    env!("CARGO_PKG_VERSION"),
                    FontId::proportional(12.),
                    t.muted,
                );
                if area.1.on_hover_cursor(CursorIcon::PointingHand).clicked()
                    || shell::navrow(ui, false, 43., Glyph::Home, tr("工作台"), 0, false).clicked()
                {
                    self.go(Page::Home)
                }
                ui.add_space(21.);
                ui.horizontal(|ui| {
                    ui.add_space(12.);
                    ui.label(RichText::new(tr("设置")).color(t.muted).size(12.));
                });
                ui.add_space(6.);
                for (i, title, ic, _) in TABS {
                    let title = tr(title);
                    let resp = shell::navrow(ui, false, 45., ic, title, 0, self.nav.tab == i);
                    if i == 0
                        && self
                            .access
                            .report
                            .as_ref()
                            .is_some_and(|r| r.issues().next().is_some())
                    {
                        ui.painter().circle_filled(
                            resp.rect.right_center() - vec2(16., 0.),
                            3.,
                            t.warn,
                        );
                    }
                    if resp.clicked() {
                        self.nav.tab = i;
                    }
                }
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.add_space(14.);
                    if shell::navrow(ui, false, 42., Glyph::Rewind, tr("重新查看引导"), 0, false)
                        .clicked()
                    {
                        self.begin_guide()
                    }
                });
            });
        TopBottomPanel::top("preferences-top")
            .exact_height(59.)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(t.bg)
                    .inner_margin(Margin::symmetric(30, 0)),
            )
            .show(ctx, |ui| {
                let b = ui.max_rect();
                ui.painter().hline(
                    b.expand(30.).x_range(),
                    b.bottom() - 0.5,
                    Stroke::new(1_f32, t.line),
                );
                ui.horizontal_centered(|ui| {
                    if link(ui, tr("设置")) {
                        self.nav.tab = 0
                    }
                    muted(ui, "›");
                    ui.label(em(tab_meta(self.nav.tab).1, 13.));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if shell::icon_button(
                            ui,
                            if self.shell.dark(ctx) {
                                Glyph::Sun
                            } else {
                                Glyph::Moon
                            },
                            tr("切换深浅主题"),
                            true,
                            36.,
                        ) {
                            self.switch_theme(ctx)
                        }
                    });
                });
            });
        let dirty = self.dirty();
        let empty = self.data.skills.is_empty() && self.data.sessions.is_empty();
        let pending = self.access.checking() || self.task.is_some();
        if dirty || self.nav.tab == 0 || self.setup.needs_refresh {
            TopBottomPanel::bottom("preferences-footer")
                .exact_height(69.)
                .show_separator_line(false)
                .frame(
                    Frame::new()
                        .fill(t.bg)
                        .inner_margin(Margin::symmetric(20, 0)),
                )
                .show(ctx, |ui| {
                    let b = ui.max_rect();
                    ui.painter().hline(
                        b.expand(20.).x_range(),
                        b.top() + 0.5,
                        Stroke::new(1_f32, t.line),
                    );
                    let w = b.width().min(832.);
                    ui.scope_builder(
                        UiBuilder::new()
                            .max_rect(Rect::from_center_size(b.center(), vec2(w, b.height()))),
                        |ui| {
                            ui.horizontal_centered(|ui| {
                                let hint = if dirty {
                                    tr("更改尚未保存").into()
                                } else if self.setup.needs_refresh {
                                    tr("保留上次索引").into()
                                } else if empty {
                                    tr("尚未建立索引").into()
                                } else {
                                    msg!("上次扫描于 {}", shown(&self.data.status["finished"]))
                                };
                                muted(ui, hint);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if dirty {
                                        let name =
                                            if changed_scope(&self.settings, &self.setup.original)
                                                && !no_sources(&self.settings)
                                            {
                                                tr("保存并扫描")
                                            } else {
                                                tr("保存设置")
                                            };
                                        if ui.add_enabled_ui(!pending, |ui| primary(ui, name)).inner
                                        {
                                            self.save_scope()
                                        }
                                        if link(ui, tr("撤销更改")) {
                                            self.restore_draft();
                                            self.note(tr("已撤销未保存的更改"))
                                        }
                                    } else {
                                        if (empty || self.setup.needs_refresh)
                                            && !no_sources(&self.settings)
                                            && ui
                                                .add_enabled_ui(!pending, |ui| {
                                                    primary(
                                                        ui,
                                                        if empty {
                                                            tr("开始扫描")
                                                        } else {
                                                            tr("更新索引")
                                                        },
                                                    )
                                                })
                                                .inner
                                        {
                                            self.save_scope()
                                        }
                                        if ui
                                            .add_enabled_ui(!pending, |ui| {
                                                outline(
                                                    ui,
                                                    if pending {
                                                        tr("正在检查…")
                                                    } else {
                                                        tr("检查状态")
                                                    },
                                                )
                                            })
                                            .inner
                                        {
                                            self.request_check()
                                        }
                                    }
                                });
                            });
                        },
                    );
                });
        }
    }
    pub(in crate::ui) fn settings_view(&mut self, ui: &mut Ui) {
        let (_, title, _, sub) = tab_meta(self.nav.tab);
        let b = ui.available_rect_before_wrap();
        let w = b.width().min(832.);
        ui.scope_builder(UiBuilder::new().max_rect(Rect::from_center_size(b.center(),vec2(w,b.height()))),|ui|{
            ScrollArea::vertical().id_salt(("preferences",self.nav.tab)).auto_shrink([false;2]).show(ui,|ui|{
                ui.add_space(if ui.ctx().screen_rect().height()>770.{16.}else{0.});
                heading(ui,title,27.);
                paragraph(ui,sub,14.,23.);
                ui.add_space(11.);
                match self.nav.tab{
                    5=>self.appearance_ui(ui),
                    4=>self.guide_agents(ui,true),
                    0=>{
                        if self.setup.needs_refresh {
                            ui.colored_label(pal().warn,tr("保留着上次索引。可恢复访问后扫描，或在「本机数据」中清除索引。"));
                            ui.add_space(6.);
                        }
                        self.access_panel(ui);
                        self.source_health(ui);
                    }
                    _=>self.local_preferences(ui),
                }
            });
        });
    }
    pub(in crate::ui) fn local_data_row(
        ui: &mut Ui,
        title: &str,
        description: &str,
        action: &str,
    ) -> bool {
        ui.separator();
        ui.add_space(4.);
        // Lay out the translated button first so the description wraps in the remaining width.
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 36.),
            Layout::right_to_left(Align::Center),
            |ui| {
                let clicked = outline(ui, action);
                ui.vertical(|ui| {
                    heading(ui, title, 16.);
                    muted(ui, description);
                });
                clicked
            },
        )
        .inner
    }

    fn local_preferences(&mut self, ui: &mut Ui) {
        self.privacy_panel(ui);
        self.snapshot_panel(ui);
        let indexed = !self.data.sessions.is_empty() || !self.data.skills.is_empty();
        let desc = if indexed {
            msg!(
                "{} 个技能 · {} 条会话 · {}",
                self.home.visible,
                self.data.sessions.len(),
                shown(&self.data.status["finished"])
            )
        } else {
            tr("还没有建立索引").into()
        };
        for (i, (title, sub, action)) in [
            (
                tr("本机索引"),
                desc.as_str(),
                if indexed {
                    tr("清除索引")
                } else {
                    tr("选择来源")
                },
            ),
            (
                tr("首次启动引导"),
                tr("重新检查权限和助手。取消时保留已保存的设置。"),
                tr("重新查看"),
            ),
            (
                tr("数据使用说明"),
                tr("了解本机索引、AI 分析和仓库同步的边界。"),
                tr("了解详情"),
            ),
            (
                tr("备份与同步"),
                tr("仅按确认的范围同步技能。可检查或暂停备份计划。"),
                tr("查看授权"),
            ),
            (
                tr("安装与回退"),
                tr("查看由工作台安装的副本，核对后可移至本机恢复区。"),
                tr("变更与回退"),
            ),
            (
                tr("会话索引"),
                tr("单独清除会话索引并停用日志读取，保留技能目录。"),
                tr("清除会话索引"),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if Self::local_data_row(ui, title, sub, action) {
                match i {
                    0 if !indexed => self.nav.tab = 0,
                    0 | 5 if self.privacy_blocked() => {
                        self.note(tr("请先保存或撤销更改，等待当前操作完成"))
                    }
                    0 => self.setup.prompt = Some(Prompt::Purge),
                    1 => self.begin_guide(),
                    2 => self.setup.prompt = Some(Prompt::Privacy),
                    3 => self.setup.prompt = Some(Prompt::Git),
                    4 => self.open(Dialog::History),
                    _ => self.open_privacy_sessions(),
                }
            }
            ui.add_space(5.);
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let path = self.db.data.display().to_string();
            muted(ui, &path);
            if link(ui, tr("复制路径")) {
                ui.ctx().copy_text(path);
                self.note(tr("已复制数据目录"))
            }
        });
        muted(
            ui,
            format!(
                "MySkills {}    ·    Rust    ·    {} / {}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH
            ),
        );
    }
    pub(super) fn setup_prompt(&mut self, ctx: &Context, what: Prompt) {
        let (title, body, ok) = match what {
            Prompt::Privacy => (tr("你的数据由你决定"), "", tr("知道了")),
            Prompt::Discard(_) | Prompt::QuitGuide => (
                tr("放弃未保存的设置？"),
                tr("已修改的读取范围和助手偏好尚未应用。系统访问状态不受影响。"),
                tr("放弃并离开"),
            ),
            Prompt::Restart => (
                tr("重新查看引导？"),
                tr("放弃未保存的更改，使用已保存的范围开始。"),
                tr("重新查看"),
            ),
            Prompt::CancelScan => (
                tr("取消本次扫描？"),
                tr("本次扫描结果不会保存。已选范围会保留，方便继续调整。"),
                tr("取消扫描"),
            ),
            Prompt::Replace => (
                tr("更新索引会移除部分旧统计"),
                tr("此前收录的来源已失去访问权限。仅扫描当前范围会替换旧快照，原文件不受影响。"),
                tr("仅扫描可用来源"),
            ),
            Prompt::Empty => (
                tr("停用所有可用来源？"),
                tr("保存后将清除旧索引，技能文件、会话日志和人工复核都会保留。"),
                tr("停用并清除"),
            ),
            Prompt::Purge => (
                tr("清除本机索引？"),
                tr(
                    "技能和会话原文件、权限设置、复核、历史版本及远程备份都会保留。之后手动扫描可恢复统计。",
                ),
                tr("确认清除"),
            ),
            Prompt::Git => (
                tr("仓库访问权限"),
                tr(
                    "读取备份需要读取仓库，推送需要目标仓库的写入权限。沿用本机 Git 凭据。若登录失效，请先在 GitHub 或 GitLab 重新登录，再到备份页检查连接。",
                ),
                tr("前往备份同步"),
            ),
        };
        let (mut yes, mut no) = (false, false);
        let response=Modal::new("setup-confirm".into()).frame(Frame::popup(&ctx.style()).inner_margin(23).corner_radius(16)).show(ctx,|ui|{
            ui.set_width(470.);
            ui.horizontal(|ui|{
                heading(ui,title,20.);
                ui.with_layout(Layout::right_to_left(Align::Center),|ui|no=ui.button("×").clicked());
            });
            ui.add_space(5.);
            ScrollArea::vertical().max_height((ctx.screen_rect().height()-205.).max(120.)).show(ui,|ui|{
                if what==Prompt::Privacy{
                    for (label,desc) in [
                        (tr("本机读取"),tr("扫描所选技能目录与会话日志，在本机建立索引。保存技能需要单独确认，不会在扫描时执行技能脚本。")),
                        (tr("按需分析"),tr("确认分析后，所选内容将交给本机 Agent。它可能访问云端模型，沿用该 Agent 的工具和权限。")),
                        (tr("随时调整"),tr("在「权限与数据源」中停用来源，或在「本机数据」清除索引。清除索引会保留原文件。")),
                    ]{heading(ui,label,16.);paragraph(ui,desc,14.,23.);ui.add_space(6.);}
                }else{paragraph(ui,body,14.,24.);}
                if what==Prompt::Replace&&let Some(r)=&self.access.report{
                    ui.add_space(8.);
                    if let Some(n)=r.cached_sessions{
                        heading(ui,&msg!("会话记录    {} → {n}", self.data.sessions.len(), n),16.);
                    }else{
                        heading(ui,&msg!("上次索引 {} 场会话，本次可读取 {} 份日志文件", self.data.sessions.len(), r.sessions),16.);
                    }
                    heading(ui,&msg!("预计技能    {} → {}", self.home.visible, r.skills),16.);
                    muted(ui,tr("取消可保留旧快照，恢复访问后再扫描。"));
                }
            });
            ui.add_space(4.);
            ui.separator();
            ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                yes=primary(ui,ok);
                if what!=Prompt::Privacy&&outline(ui,if what==Prompt::CancelScan{tr("返回")}else{tr("取消")}){no=true}
            });
        });
        if yes {
            self.setup.prompt = None;
            match what {
                Prompt::Discard(destination) => {
                    self.restore_draft();
                    match destination {
                        Destination::Page(page) => self.go(page),
                        Destination::Back => self.prev(),
                        Destination::Forward => self.next(),
                    }
                }
                Prompt::QuitGuide => self.close_guide(),
                Prompt::Restart => {
                    self.restore_draft();
                    self.begin_guide()
                }
                Prompt::CancelScan => {
                    if let Some(t) = &self.task {
                        t.progress.stop.store(true, Ordering::Release);
                        t.progress.paused.store(false, Ordering::Release)
                    }
                }
                Prompt::Replace | Prompt::Empty => self.run_scope(true, true),
                Prompt::Git => self.go(Page::Backup),
                Prompt::Purge if self.privacy_blocked() => {
                    self.note(tr("请先保存或撤销更改，等待当前操作完成"))
                }
                Prompt::Purge => match self.db.clear_index_from(Some(&self.data)) {
                    Ok(()) => {
                        self.after_privacy_clear();
                        self.setup.state = "cleared".into();
                        self.setup.needs_refresh = false;
                        self.setup.upgrade = false;
                        self.note(tr("本机索引已清除"))
                    }
                    Err(e) => self.note(e.to_string()),
                },
                Prompt::Privacy => {}
            }
        } else if no || response.should_close() {
            self.setup.prompt = None;
            if what == Prompt::CancelScan
                && let Some(t) = &self.task
            {
                t.progress
                    .paused
                    .store(self.setup.clicked_pause, Ordering::Release)
            }
        }
    }
    pub(in crate::ui) fn workspace_notice(&mut self, ui: &mut Ui, pad: f32) {
        let restricted = list(&self.data.status["restricted"]).len();
        let (title, desc, action, warn) = if self.setup.state == "restored" {
            (
                tr("已恢复本机副本"),
                tr("正在查看快照。扫描和备份计划已暂停，请先核对来源。"),
                "检查设置",
                false,
            )
        } else if self.data.status["pendingInstalls"]
            .as_u64()
            .unwrap_or_default()
            > 0
        {
            (
                tr("有安装尚未完成"),
                tr("原位置已保留。核对目标和版本后，可继续安装或结束处理。"),
                "变更与回退",
                true,
            )
        } else if self.setup.needs_refresh {
            (
                tr("部分目录的访问状态已变化"),
                tr("当前显示上次索引。恢复权限或调整来源后，可重新扫描。"),
                "检查权限",
                true,
            )
        } else if self.data.status["retained"].as_u64().unwrap_or_default() > 0 {
            (
                tr("部分会话未能更新"),
                tr("已保留上次可用的记录，重新扫描时会再次尝试。"),
                "查看详情",
                true,
            )
        } else if self.data.status["failures"]
            .as_object()
            .is_some_and(|m| !m.is_empty())
        {
            (
                tr("部分日志未能解析"),
                tr("查看来源状态，区分格式未知、文件损坏与暂时不可读。"),
                "查看详情",
                true,
            )
        } else if restricted > 0 {
            (
                tr("部分来源未能读取"),
                tr("本次扫描跳过了受限来源，可在设置中处理。"),
                "查看详情",
                true,
            )
        } else if self.setup.upgrade {
            (
                tr("已沿用 0.4 的设置"),
                tr("保留了历史索引和分析助手。可随时缩小读取范围。"),
                "检查设置",
                false,
            )
        } else if self.setup.state == "skipped" {
            (
                tr("已跳过首次设置"),
                tr("尚未读取任何目录。准备好后，可从引导继续。"),
                "开始设置",
                false,
            )
        } else if self.setup.state == "cleared" {
            (
                tr("已清除本机索引"),
                tr("仍保留你的读取范围，手动扫描即可恢复统计。"),
                "重新扫描",
                false,
            )
        } else {
            return;
        };
        let t = pal();
        let col = if warn { t.warn } else { t.accent };
        let (b, _) = ui.allocate_exact_size(vec2(ui.available_width(), 85.), Sense::hover());
        let area = Rect::from_min_max(b.min + vec2(pad, 17.), b.max - vec2(pad, 0.));
        ui.painter()
            .rect_filled(area, 11, if warn { t.blend(col, 0.085) } else { t.tint });
        glyph(
            ui.painter(),
            area.left_center() + vec2(25., 0.),
            if warn { Glyph::Filter } else { Glyph::Help },
            col,
        );
        for (label, dy, size) in [(title, -11., 14.), (desc, 11., 13.)] {
            ui.painter().text(
                area.left_center() + vec2(46., dy),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(size),
                col,
            );
        }
        ui.scope_builder(
            UiBuilder::new().max_rect(Rect::from_center_size(
                area.right_center() - vec2(65., 0.),
                vec2(99., 36.),
            )),
            |ui| {
                if outline(ui, tr(action)) {
                    self.setup.upgrade = false;
                    match action {
                        "变更与回退" => self.open(Dialog::History),
                        "开始设置" => self.begin_guide(),
                        "重新扫描" => self.scan(),
                        _ => self.go(Page::Settings),
                    }
                }
            },
        );
    }
}
