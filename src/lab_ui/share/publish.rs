//! The text displayed in the preview is the exact string saved or copied.
//! Never use a report, title, file path or evidence as a fallback.
use super::*;
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Summary,
    Package,
    Markdown,
}

struct Preview {
    kind: Kind,
    raw: String,
    starts: Vec<usize>,
    page: usize,
    error: Option<&'static str>,
    notice: Option<&'static str>,
    exported: bool,
}

impl Preview {
    fn json(kind: Kind, value: &Value) -> Result<Self, format::Problem> {
        let mut raw = serde_json::to_string_pretty(value).map_err(|_| format::Problem::Format)?;
        if raw.len() > format::MAX_BYTES {
            raw = value.to_string();
        }
        if raw.len() > format::MAX_BYTES {
            return Err(format::Problem::TooLarge);
        }
        Ok(Self::new(kind, raw))
    }
    fn new(kind: Kind, raw: String) -> Self {
        let starts = raw
            .char_indices()
            .step_by(3000)
            .map(|(index, _)| index)
            .collect();
        Self {
            kind,
            raw,
            starts,
            page: 0,
            error: None,
            notice: None,
            exported: false,
        }
    }
    fn save_at(&mut self, path: &Path) {
        self.error = None;
        self.notice = None;
        if format::write_new(path, self.raw.as_bytes()).is_ok() {
            self.exported = true;
            self.notice = Some("文件已保存。");
        } else {
            self.error = Some("无法保存。请换一个未使用的文件名，并检查写入权限。");
        }
    }
    fn header(&mut self, ui: &mut Ui, counts: Option<format::Counts>) -> bool {
        let (title, copy, filename) = match self.kind {
            Kind::Summary => (tr("公开摘要"), tr("复制公开摘要"), "myskills-summary.json"),
            Kind::Package => (tr("用例包"), tr("复制用例包"), "myskills-cases.json"),
            Kind::Markdown => (
                tr("Markdown 摘要"),
                tr("复制 Markdown"),
                "myskills-review.md",
            ),
        };
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(heading(ui, title, 21.));
            caption(ui, msg!("{} 字节", self.raw.len()));
            close = link(
                ui,
                if self.exported {
                    tr("完成")
                } else {
                    tr("取消")
                },
            );
        });
        caption(
            ui,
            match self.kind {
                Kind::Summary | Kind::Markdown => {
                    tr("仅含编号和统计，不含题面、批注、路径和回答。")
                }
                Kind::Package => tr("未勾选的题只保留编号和结果。请核对下方完整内容。"),
            },
        );
        if let Some(c) = counts {
            super::details::totals(ui, c);
        }
        ui.horizontal_wrapped(|ui| {
            if primary(ui, copy) {
                ui.ctx().copy_text(self.raw.clone());
                self.error = None;
                self.exported = true;
                self.notice = Some("已复制预览内容。");
            }
            if secondary(ui, tr("另存为文件"))
                && let Some(path) = rfd::FileDialog::new()
                    .set_file_name(filename)
                    .add_filter(
                        if self.kind == Kind::Markdown {
                            "Markdown"
                        } else {
                            "JSON"
                        },
                        &[if self.kind == Kind::Markdown {
                            "md"
                        } else {
                            "json"
                        }],
                    )
                    .save_file()
            {
                self.save_at(&path);
            }
        });
        if let Some(error) = self.error {
            ui.colored_label(pal().bad, tr(error));
        }
        if let Some(note) = self.notice {
            ui.colored_label(pal().accent, tr(note));
        }
        close
    }

    fn contents(&mut self, ui: &mut Ui) {
        pages(ui, &mut self.page, self.starts.len(), 1);
        let start = self.starts[self.page];
        let end = self
            .starts
            .get(self.page + 1)
            .copied()
            .unwrap_or(self.raw.len());
        egui::Frame::new()
            .inner_margin(12)
            .corner_radius(8)
            .fill(pal().soft)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .id_salt(("share-preview", self.page))
                    .max_height((ui.ctx().screen_rect().height() * 0.45).clamp(120., 440.))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&self.raw[start..end])
                                    .monospace()
                                    .size(13.),
                            )
                            .wrap()
                            .selectable(false),
                        );
                    });
            });
    }
}

fn case_links(ui: &mut Ui, review: &format::Review) -> Option<u16> {
    use format::Status;
    let mut focus = None;
    rule(ui);
    caption(ui, tr("选择题号查看对应的两侧结果。"));
    ui.push_id("markdown-case-links", |ui| {
        ui.horizontal_wrapped(|ui| {
            for status in [
                Status::Regression,
                Status::Incomplete,
                Status::Invalid,
                Status::Improved,
                Status::Same,
            ] {
                let numbers = review.numbers(status);
                if numbers.is_empty() {
                    continue;
                }
                ui.label(heading(ui, tr(status.label()), 14.));
                for n in numbers {
                    // Keep every button in the wrapping layout. Each add gets a
                    // fresh automatic ID, even if another status uses this number.
                    if link(ui, &format!("#{n}")) {
                        focus = Some(n);
                    }
                }
            }
        });
    });
    focus
}

#[derive(Default)]
pub(super) struct Draft {
    counts: Option<format::Counts>,
    package: Option<format::Review>,
    index: Option<format::Review>,
    focus: Option<u16>,
    // Bound to both the displayed number and the exact strings reviewed.
    // Never persist this selection or apply it to another export.
    approved: BTreeMap<u16, format::Body>,
    open: Option<u16>,
    page: usize,
    preview: Option<Preview>,
    error: Option<&'static str>,
}

impl Draft {
    fn new(kind: Kind, review: format::Review) -> Result<Self, format::Problem> {
        let mut draft = Self {
            counts: Some(review.counts),
            ..Self::default()
        };
        match kind {
            Kind::Summary => draft.preview = Some(Preview::json(kind, &review.summary())?),
            Kind::Package => draft.package = Some(review),
            Kind::Markdown => return Ok(Self::markdown(review)),
        }
        Ok(draft)
    }
    pub(super) fn markdown(mut review: format::Review) -> Self {
        // Keep only safe numeric coordinates. Never attach user-supplied
        // strings, file links or tooltips to the Markdown preview.
        for case in &mut review.cases {
            case.body = None;
        }
        let raw = review.markdown();
        Self {
            counts: Some(review.counts),
            preview: Some(Preview::new(Kind::Markdown, raw)),
            index: Some(review),
            ..Default::default()
        }
    }
    pub(super) fn take_focus(&mut self) -> Option<(u16, format::Review)> {
        Some((self.focus.take()?, self.index.take()?))
    }
    fn validate_approvals(&mut self) {
        if self.approved.is_empty() {
            return;
        }
        let count = self.approved.len();
        self.approved.retain(|number, body| {
            let approved: &format::Body = body;
            self.package
                .as_ref()
                .and_then(|review| review.cases.iter().find(|c| c.number == *number))
                .and_then(|case| case.body.as_ref())
                == Some(approved)
        });
        if self.approved.len() != count {
            self.preview = None;
            self.open = None;
            self.error = Some("正文已变化，请重新核对。");
        }
    }

    fn preview_package(&mut self) {
        let Some(review) = self.package.as_ref() else {
            return;
        };
        let approved = self.approved.keys().copied().collect::<Vec<_>>();
        match review
            .package(&approved)
            .and_then(|bundle| Preview::json(Kind::Package, &bundle))
        {
            Ok(preview) => {
                self.error = None;
                self.preview = Some(preview);
            }
            Err(problem) => self.error = Some(problem.label()),
        }
    }
    pub(super) fn show(&mut self, ui: &mut Ui) -> bool {
        self.validate_approvals();
        let mut close = false;
        egui::ScrollArea::vertical()
            .id_salt(("share-export", self.preview.is_some(), self.page))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some(preview) = &mut self.preview {
                    close = preview.header(ui, self.counts);
                    if let Some(review) = &self.index
                        && !review.rows.is_empty()
                    {
                        self.focus = case_links(ui, review);
                    }
                    if self.package.is_some() && link(ui, tr("返回选择")) {
                        if preview.exported {
                            self.approved.clear();
                            self.open = None;
                        }
                        self.preview = None;
                    } else {
                        preview.contents(ui);
                    }
                    return;
                }
                let Some(review) = &self.package else {
                    close = true;
                    return;
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(heading(ui, tr("选择用例正文"), 21.));
                    close = link(ui, tr("取消"));
                });
                caption(
                    ui,
                    tr("默认只分享编号和结果。展开题目核对内容后，可逐题允许附上正文。"),
                );
                let mut preview = false;
                ui.horizontal_wrapped(|ui| {
                    preview = primary(ui, tr("预览用例包"));
                    caption(
                        ui,
                        msg!(
                            "已批准正文 {} / {} 题",
                            self.approved.len(),
                            review.cases.len()
                        ),
                    );
                });
                if let Some(error) = self.error {
                    ui.colored_label(pal().bad, tr(error));
                }
                let page = self.page;
                pages(ui, &mut self.page, review.cases.len(), 8);
                if self.page != page {
                    self.open = None;
                }
                for case in review.cases.iter().skip(self.page * 8).take(8) {
                    let n = case.number;
                    ui.push_id(n, |ui| {
                        rule(ui);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(heading(ui, format!("#{n}"), 15.));
                            if self.approved.contains_key(&n) {
                                ui.colored_label(pal().accent, tr("已允许正文"));
                            }
                            if case.body.is_none() {
                                caption(ui, tr("此题未附正文。"));
                            } else if link(
                                ui,
                                if self.open == Some(n) {
                                    tr("收起")
                                } else {
                                    tr("查看题面和验收规则")
                                },
                            ) {
                                self.open = (self.open != Some(n)).then_some(n);
                            }
                        });
                        if let Some(body) = case.body.as_ref().filter(|_| self.open == Some(n)) {
                            details::body(ui, body, false);
                            let mut include = self.approved.contains_key(&n);
                            if ui
                                .checkbox(&mut include, msg!("允许附上第 {} 题的正文", n))
                                .changed()
                            {
                                if include {
                                    self.approved.insert(n, body.clone());
                                } else {
                                    self.approved.remove(&n);
                                }
                            }
                        }
                    });
                }
                if preview {
                    self.preview_package();
                }
            });
        close
    }
}

impl Offline {
    pub(in crate::lab_ui) fn report_actions(
        &mut self,
        ui: &mut Ui,
        report: &Value,
    ) -> anyhow::Result<bool> {
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if link(ui, tr("预览公开摘要")) {
                action = Some(Kind::Summary);
            }
            if link(ui, tr("选择用例正文")) {
                action = Some(Kind::Package);
            }
            if link(ui, tr("预览 Markdown")) {
                action = Some(Kind::Markdown);
            }
        });
        let Some(kind) = action else { return Ok(false) };
        self.clear();
        self.draft = Some(Draft::new(kind, format::from_report(report)?)?);
        self.active = true;
        Ok(true)
    }
}
