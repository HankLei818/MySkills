//! Start with one source. Building this form must not probe any directories.
use super::*;
use myskills::logreaders::READERS;

pub(super) struct Quick {
    agent: Option<&'static str>,
    days: i64,
    skills: bool,
    origin: Option<Stage>,
}

impl Default for Quick {
    fn default() -> Self {
        Self {
            agent: None,
            days: 30,
            skills: false,
            origin: None,
        }
    }
}

impl Quick {
    fn scope(&self) -> Option<V> {
        let chosen = self.agent?;
        let no_logs: Vec<_> = READERS.iter().copied().filter(|&a| a != chosen).collect();
        let no_dirs: Vec<_> = catalog::ROOTS
            .iter()
            .map(|&(a, _)| a)
            .chain(["共享目录", "源码库", "自定义"])
            .filter(|&a| a != chosen)
            .collect();
        Some(json!({"days":self.days, "noLogs":no_logs, "noDirs":no_dirs,
            "skills":self.skills, "project":false, "roots":[], "assistant":"", "quick":false}))
    }
}

impl App {
    pub(in crate::ui) fn connect_session_source(&mut self) {
        if self.task.is_some() {
            self.note(tr("请等待当前操作完成"));
            return;
        }
        if !matches!(self.setup.state.as_str(), "new" | "skipped") {
            // A quick start must not replace a returning user's existing access choices.
            self.go(Page::Settings);
            self.nav.tab = 0;
            return;
        }
        self.access.stop_check();
        self.setup.quick = Quick {
            origin: self.setup.stage,
            ..Default::default()
        };
        self.setup.stage = Some(Stage::Connect);
    }

    fn leave_quick(&mut self) {
        self.settings = self.setup.original.clone();
        self.setup.stage = self.setup.quick.origin;
        self.setup.quick = Quick::default();
        self.access.stop_check();
        self.setup.checked = false;
    }

    pub(super) fn quick_page(&mut self, ui: &mut Ui) {
        self.guide_top(ui);
        let r = ui.max_rect();
        let width = (r.width() - 64.).clamp(300., 710.);
        let top = ((r.height() - 490.) / 2.).max(63.);
        let rect = Rect::from_min_max(
            pos2(r.center().x - width / 2., r.top() + top),
            pos2(r.center().x + width / 2., r.bottom() - 24.),
        );
        let mut back = ui.input(|i| i.key_pressed(Key::Escape));
        let mut scan = false;
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            ScrollArea::vertical()
                .id_salt("quick-sources")
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(10., 10.);
                    let quick = &mut self.setup.quick;
                    heading(ui, tr("复盘我的会话"), 28.);
                    muted(
                        ui,
                        tr("选择一个客户端。确认后才读取日志，问答只在点开会话后显示。"),
                    );
                    ui.add_space(10.);
                    let cols = if ui.available_width() >= 650. { 4 } else { 2 };
                    let width = (ui.available_width() - 10. * (cols as f32 - 1.)) / cols as f32;
                    for row in READERS.chunks(cols) {
                        ui.horizontal(|ui| {
                            for &agent in row {
                                let selected = quick.agent == Some(agent);
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(width, 54.), Sense::click());
                                resp.widget_info(|| {
                                    WidgetInfo::selected(
                                        WidgetType::RadioButton,
                                        true,
                                        selected,
                                        agent,
                                    )
                                });
                                let t = pal();
                                let edge = if selected || resp.has_focus() {
                                    t.accent
                                } else {
                                    t.line
                                };
                                let bg = if selected {
                                    t.tint
                                } else if resp.hovered() {
                                    t.hover
                                } else {
                                    t.panel
                                };
                                ui.painter().rect(
                                    r,
                                    9.,
                                    bg,
                                    Stroke::new(1., edge),
                                    StrokeKind::Inside,
                                );
                                let center = r.left_center() + vec2(20., 0.);
                                myskills::marks::agent_badge(ui.painter(), center, agent);
                                let galley = clipped(
                                    ui.painter(),
                                    agent,
                                    FontId::new(13., medium()),
                                    if selected { t.accent } else { t.text },
                                    width - 43.,
                                );
                                ui.painter().galley(
                                    pos2(center.x + 16., center.y - galley.size().y / 2.),
                                    galley,
                                    t.text,
                                );
                                if resp
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(agent)
                                    .clicked()
                                {
                                    quick.agent = Some(agent);
                                }
                            }
                        });
                    }
                    ui.add_space(10.);
                    sub(ui, tr("时间范围"));
                    ui.horizontal_wrapped(|ui| {
                        for (days, label) in [
                            (7, tr("近 7 天")),
                            (30, tr("近 30 天")),
                            (90, tr("近 90 天")),
                            (-1, tr("全部历史")),
                        ] {
                            if small_btn(ui, label, quick.days == days) {
                                quick.days = days;
                            }
                        }
                    });
                    ui.add_space(6.);
                    ui.checkbox(&mut quick.skills, tr("同时读取所选客户端的技能目录"));
                    muted(ui, tr("其他来源和分析助手可稍后在设置中添加。"));
                    ui.add_space(8.);
                    section(ui);
                    ui.horizontal(|ui| {
                        back |= outline(ui, tr("返回"));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            scan = ui
                                .add_enabled_ui(quick.agent.is_some(), |ui| {
                                    primary(ui, tr("确认并扫描"))
                                })
                                .inner;
                        });
                    });
                });
        });
        if back {
            self.leave_quick();
        } else if scan && let Some(scope) = self.setup.quick.scope() {
            self.settings = scope;
            self.run_scope(true, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use myskills::access::enabled;
    #[test]
    fn every_quick_scope_is_explicit_and_limited_to_one_reader() {
        assert!(Quick::default().scope().is_none());
        for &chosen in READERS {
            for skills in [true, false] {
                let q = Quick {
                    agent: Some(chosen),
                    days: 7,
                    skills,
                    ..Default::default()
                };
                let cfg = q.scope().unwrap();
                for &name in READERS {
                    assert_eq!(enabled(&cfg, &format!("logs|{name}")), chosen == name);
                }
                for name in
                    catalog::ROOTS
                        .iter()
                        .map(|v| v.0)
                        .chain(["共享目录", "源码库", "自定义"])
                {
                    assert_eq!(
                        enabled(&cfg, &format!("skills|{name}")),
                        skills && chosen == name
                    );
                }
                assert!(!enabled(&cfg, "project"));
                assert_eq!(cfg["assistant"], "");
            }
        }
    }
}
