//! In-memory local triage. Supplemental material never enters an assistant
//! request, task review, usage log or the shared recommendation editor.
use super::*;
use dialogs::Check;
use myskills::i18n::{msg, tr};
mod examples;
mod layers;

#[derive(Default)]
pub(super) struct Health {
    basis: Weak<Dataset>,
    report: Check<V>,
    disabled: bool,
    limit: usize,
    focus: Option<usize>,
    open: Section,
    gap: usize,
    detail: layers::Detail,
    extras: examples::Examples,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Section {
    #[default]
    Closed,
    Reasons,
    Layers,
    Examples,
}

enum Command {
    Refresh,
    Review(String),
    Description(String, String),
    Prompt(String),
    Lookup(String),
    Draft(String),
}

impl App {
    pub(in crate::ui) fn local_health(&mut self, ui: &mut Ui) {
        let disabled = self.picks_disabled();
        let state = &mut self.advice.health;
        let basis = Arc::downgrade(&self.data);
        if !state.basis.ptr_eq(&basis) || state.disabled != disabled {
            *state = Health {
                basis,
                limit: 24,
                disabled,
                ..Default::default()
            };
        }
        let action = state.draw(ui, &self.db, &self.data);
        ui.add_space(16.);
        match action {
            None => {}
            Some(Command::Refresh) => {
                state.report = Check::Idle;
                ui.ctx().request_repaint();
            }
            Some(Command::Review(id)) => {
                if let Some(task) = self.data.tasks.items.iter().find(|t| t.id == id) {
                    self.task_review = Some(task_review::Review::new(&self.data, task));
                } else {
                    self.note(tr("任务范围已更新，请重新体检"));
                }
            }
            Some(Command::Description(task, slug)) => self.start_change(&task, &slug),
            Some(Command::Draft(topic)) => {
                self.open(Dialog::Edit(false));
                self.form.text = msg!(
                    "---\nname: \ndescription: {}\n---\n\n## 适用条件\n\n## 执行步骤\n\n## 验收与反例\n",
                    json!(topic)
                );
            }
            Some(Command::Prompt(topic)) => self.health_topic(&topic, true),
            Some(Command::Lookup(topic)) => self.health_topic(&topic, false),
        }
    }

    fn health_topic(&mut self, topic: &str, prompt: bool) {
        self.nav.tab = if prompt { 3 } else { 1 };
        if !self.advice.task.trim().is_empty() || !self.advice.prompt.trim().is_empty() {
            self.note(msg!(
                "已保留编辑中的内容。体检主题为「{}」。",
                truncate(topic, 32)
            ));
            return;
        }
        self.advice.task = truncate(topic, 2000);
        self.advice.results = None;
        if prompt {
            self.advice.replace_prompt(msg!(
                "任务：{topic}\n输入与范围：\n执行步骤：\n验收标准：\n例外情况：",
                topic
            ));
        } else {
            self.advice.match_due = Some(Instant::now());
        }
    }
}

impl Health {
    fn draw(&mut self, ui: &mut Ui, db: &Store, ds: &Arc<Dataset>) -> Option<Command> {
        if matches!(self.report, Check::Idle) {
            let (ds, extras, limit, focus) =
                (ds.clone(), self.extras.rows.clone(), self.limit, self.focus);
            let disabled = self.disabled;
            self.report.start(move || {
                Ok(if disabled {
                    myskills::health::coverage(&ds, limit, focus)
                } else {
                    myskills::health::supplement(&ds, &extras, limit, focus)
                })
            });
        }
        let report = match self.report.poll(ui.ctx()) {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    muted(ui, tr("正在本机汇总任务与验收结果…"));
                });
                return None;
            }
            Some(Err(e)) => {
                ui.colored_label(pal().warn, msg!("体检未完成 · {e}", e));
                return link(ui, tr("重新体检")).then_some(Command::Refresh);
            }
            Some(Ok(r)) => r,
        };
        let next = (!self.disabled)
            .then_some(&report["next"])
            .filter(|g| g.is_object());
        let mut command = overview(ui, report, next, self.disabled, &mut self.open);
        match self.open {
            Section::Closed => {}
            Section::Reasons if next.is_some() => {
                let gaps = list(&report["gaps"]);
                self.gap = self.gap.min(gaps.len() - 1);
                ui.add_space(8.);
                ui.horizontal_wrapped(|ui| {
                    if gaps.len() > 1 {
                        for i in 0..gaps.len() {
                            if small_btn(ui, &msg!("线索 {}", i + 1), self.gap == i) {
                                self.gap = i;
                            }
                        }
                    }
                    muted(ui, tr("优先核对触发偏差和返工，再看组合与抽取。"));
                });
                let gap = &gaps[self.gap];
                if self.gap != 0 {
                    ui.add(Label::new(em(truncate(text(&gap["title"]), 60), 16.)).wrap())
                        .on_hover_text(truncate(text(&gap["title"]), 180));
                    muted(ui, text(&gap["reason"]));
                    if let Some(c) = action(ui, gap, report) {
                        command = Some(c);
                    }
                }
                muted(
                    ui,
                    msg!(
                        "全量支持 {} 项　反例 {} 项　补充任务 {} 条",
                        gap["support"],
                        gap["against"],
                        gap["extras"]
                    ),
                );
                paragraph(ui, text(&gap["caution"]), 14., 21.);
                for (field, label, total) in [
                    ("examples", tr("支持样例"), "support"),
                    ("counterexamples", tr("反例"), "against"),
                    ("tagExamples", tr("仅有标签的样例"), "tagged"),
                ] {
                    if gap[total] == 0 {
                        if field == "counterexamples" {
                            muted(ui, tr("未发现符合相同条件的反例，不能据此证明有效。"));
                        }
                        continue;
                    }
                    ui.strong(label);
                    let examples = list(&gap[field]);
                    if examples.is_empty() {
                        muted(ui, tr("本次样本未覆盖，可在「分层与遗漏」增加入样范围。"));
                    }
                    for item in examples {
                        if let Some(sample) = item
                            .as_u64()
                            .and_then(|i| list(&report["samples"]).get(i as usize))
                            && let Some(c) = layers::sample(ui, sample, false)
                        {
                            command = Some(c);
                        }
                    }
                }
                if gap["kind"] == "extract" && link(ui, tr("已核对现有技能，起草独立副本"))
                {
                    command = Some(Command::Draft(text(&gap["topic"]).to_owned()));
                }
            }
            Section::Layers => {
                if let Some(c) = self
                    .detail
                    .draw(ui, report, &mut self.limit, &mut self.focus)
                {
                    command = Some(c);
                }
            }
            Section::Examples if !self.disabled => {
                if self.extras.draw(ui, db, ds) {
                    self.gap = 0;
                    command = Some(Command::Refresh);
                }
            }
            _ => self.open = Section::Closed,
        }
        command
    }
}

fn overview(
    ui: &mut Ui,
    report: &V,
    next: Option<&V>,
    disabled: bool,
    open: &mut Section,
) -> Option<Command> {
    let t = pal();
    let mut command = None;
    Frame::new()
        .inner_margin(15)
        .corner_radius(12)
        .fill(t.blend(t.sea, 0.05))
        .stroke(Stroke::new(1_f32, t.blend(t.sea, 0.28)))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(em(tr("本机体检"), 14.).color(t.accent));
                let counts = msg!(
                    "全部任务 {}　入样 {}　未入样 {}",
                    report["total"],
                    report["sampled"],
                    report["omitted"]
                );
                muted(ui, counts);
                if report["extras"] != 0 {
                    muted(ui, msg!("另补充 {} 条", report["extras"]));
                }
            });
            ui.add_space(3.);
            if let Some(gap) = next {
                ui.add(Label::new(em(truncate(text(&gap["title"]), 48), 18.)).wrap())
                    .on_hover_text(truncate(text(&gap["title"]), 180));
                paragraph(ui, text(&gap["reason"]), 14., 22.);
            } else if disabled {
                heading(ui, tr("能力建议已关闭"), 18.);
                muted(ui, tr("仍可查看本机分层与样例。可在「技能推荐」恢复建议。"));
            } else if report["eligible"] == 0 {
                heading(ui, tr("先补充可核对的任务"), 18.);
                muted(
                    ui,
                    tr("可以先添加脱敏样例，也可以扫描本机后为交付结果补充验收记录。"),
                );
            } else {
                heading(ui, tr("先核对任务和验收结果"), 18.);
                let count = &report["reviewed"];
                muted(
                    ui,
                    msg!(
                        "有验收依据的任务共 {count} 项，暂未发现重复的改进线索。",
                        count
                    ),
                );
            }
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| {
                if let Some(gap) = next {
                    command = action(ui, gap, report);
                    toggle(ui, open, Section::Reasons, tr("依据与反例"));
                } else if let Some(id) = report["reviewTask"].as_str()
                    && primary(ui, tr("核对一个任务"))
                {
                    command = Some(Command::Review(id.to_owned()));
                }
                toggle(ui, open, Section::Layers, tr("分层与遗漏"));
                if !disabled {
                    toggle(ui, open, Section::Examples, tr("补充脱敏任务"));
                }
            });
        });
    command
}

fn action(ui: &mut Ui, gap: &V, report: &V) -> Option<Command> {
    let topic = text(&gap["topic"]);
    match text(&gap["kind"]) {
        "description" => {
            let id = gap["examples"][0]
                .as_u64()
                .and_then(|i| report["samples"][i as usize]["task"].as_str());
            if let Some(id) = id {
                return primary(ui, tr("核对改进目标"))
                    .then(|| Command::Description(id.into(), topic.into()));
            }
            primary(ui, tr("查找关联技能")).then(|| Command::Lookup(topic.into()))
        }
        "prompt" => primary(ui, tr("整理 Prompt")).then(|| Command::Prompt(topic.into())),
        "combine" => primary(ui, tr("查看组合技能")).then(|| Command::Lookup(topic.into())),
        _ => primary(ui, tr("先查现有技能")).then(|| Command::Lookup(topic.into())),
    }
}

fn toggle(ui: &mut Ui, current: &mut Section, target: Section, title: &str) {
    if small_btn(ui, title, *current == target) {
        *current = if *current == target {
            Section::Closed
        } else {
            target
        };
    }
}

fn page(ui: &mut Ui, page: &mut usize, total: usize) -> std::ops::Range<usize> {
    const SIZE: usize = 6;
    let pages = total.div_ceil(SIZE).max(1);
    *page = (*page).min(pages - 1);
    if pages > 1 {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(*page > 0, Button::new(tr("上一页")))
                .clicked()
            {
                *page -= 1;
            }
            muted(ui, format!("{} / {pages}", *page + 1));
            if ui
                .add_enabled(*page + 1 < pages, Button::new(tr("下一页")))
                .clicked()
            {
                *page += 1;
            }
        });
    }
    *page * SIZE..total.min((*page + 1) * SIZE)
}
