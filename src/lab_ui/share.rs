//! Offline report inspection is independent of the inventory, lab database,
//! conversation index, runners and installation actions.
use super::{caption, heading, link, primary, rule, secondary};
use crate::{
    i18n::{msg, tr},
    palette::pal,
    share as format,
};
use eframe::egui::{self, Ui};
use std::{path::PathBuf, sync::mpsc, time::Duration};

mod details;
mod publish;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Offline {
    pub(super) active: bool,
    reading: Option<mpsc::Receiver<format::Review>>,
    document: Option<Document>,
    draft: Option<publish::Draft>,
    error: Option<&'static str>,
    notice: Option<&'static str>,
}

struct Document {
    review: format::Review,
    example: bool,
    focus: Option<u16>,
    show_body: bool,
    issues_page: usize,
    page: usize,
}

impl Document {
    fn new(review: format::Review, example: bool) -> Self {
        Self {
            review,
            example,
            focus: None,
            show_body: false,
            issues_page: 0,
            page: 0,
        }
    }
}

impl Offline {
    fn clear(&mut self) {
        *self = Self {
            active: self.active,
            ..Default::default()
        };
    }
    fn open(&mut self, path: PathBuf) {
        self.clear();
        let (tx, rx) = mpsc::sync_channel(1);
        if std::thread::Builder::new()
            .name("read-case-package".into())
            .spawn(move || {
                let result = format::read_file(&path)
                    .map(|bytes| format::inspect(&bytes))
                    .unwrap_or_else(format::Review::rejected);
                let _ = tx.send(result);
            })
            .is_ok()
        {
            self.reading = Some(rx);
        } else {
            self.error = Some("无法读取用例包。请检查文件大小和读取权限。");
        }
    }
    fn poll(&mut self, ui: &mut Ui) {
        let Some(rx) = &self.reading else { return };
        match rx.try_recv() {
            Ok(review) => {
                self.document = Some(Document::new(review, false));
                self.reading = None;
            }
            Err(mpsc::TryRecvError::Empty) => {
                ui.ctx().request_repaint_after(Duration::from_millis(75));
            }
            _ => {
                self.error = Some("无法读取用例包。请检查文件大小和读取权限。");
                self.reading = None;
            }
        }
    }
    pub(super) fn show(&mut self, ui: &mut Ui, can_return: bool) {
        if let Some(draft) = &mut self.draft {
            if draft.show(ui) {
                if self.document.is_some() {
                    self.draft = None;
                } else {
                    *self = Self::default();
                }
            } else if let Some((number, review)) = draft.take_focus() {
                let doc = self
                    .document
                    .get_or_insert_with(|| Document::new(review, false));
                doc.focus(Some(number));
                self.draft = None;
            }
            return;
        }
        self.poll(ui);
        let filter = self
            .document
            .as_ref()
            .map(|d| (d.focus, d.page, d.issues_page));
        egui::ScrollArea::vertical()
            .id_salt(("offline-package", filter))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(heading(ui, tr("离线核对"), 23.));
                    if can_return && link(ui, tr("返回对照实验")) {
                        *self = Self::default();
                    } else if !can_return
                        && (self.document.is_some()
                            || self.reading.is_some()
                            || self.error.is_some())
                        && link(ui, tr("关闭"))
                    {
                        self.clear();
                    }
                });
                caption(
                    ui,
                    tr("只核对文件里的记录。不运行脚本，不调用模型，不修改工作区。"),
                );
                ui.horizontal_wrapped(|ui| {
                    if primary(ui, tr("打开用例包"))
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("JSON", &["json"])
                            .pick_file()
                    {
                        self.open(path);
                    }
                    if secondary(ui, tr("体验三题示例")) {
                        self.clear();
                        self.document = Some(details::example());
                    }
                });
                if self.reading.is_some() {
                    ui.spinner();
                }
                if let Some(error) = self.error {
                    ui.colored_label(pal().bad, tr(error));
                }
                if let Some(notice) = self.notice {
                    ui.colored_label(pal().accent, tr(notice));
                }
                if self.document.is_none() && self.reading.is_none() && self.error.is_none() {
                    self.document = details::preview(ui);
                } else if let Some(doc) = &mut self.document {
                    if doc.example {
                        ui.horizontal_wrapped(|ui| {
                            caption(ui, tr("示例中的题目和结果均为虚构。"));
                            if link(ui, tr("保存示例用例包"))
                                && let Some(path) = rfd::FileDialog::new()
                                    .set_file_name("myskills-example.json")
                                    .add_filter("JSON", &["json"])
                                    .save_file()
                            {
                                self.notice = None;
                                self.error = None;
                                if format::write_new(&path, format::sample().as_bytes()).is_ok() {
                                    self.notice = Some("已保存用例包。");
                                } else {
                                    self.error =
                                        Some("无法保存。请换一个未使用的文件名，并检查写入权限。");
                                }
                            }
                        });
                    }
                    if link(ui, tr("预览 Markdown")) {
                        doc.show_body = false;
                        self.draft = Some(publish::Draft::markdown(doc.review.clone()));
                        return;
                    }
                    doc.show(ui);
                }
            });
    }
}

fn pages(ui: &mut Ui, page: &mut usize, count: usize, size: usize) {
    let total = count.div_ceil(size).max(1);
    *page = (*page).min(total - 1);
    if total == 1 {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        if *page > 0 && link(ui, tr("上一页")) {
            *page -= 1;
        }
        caption(ui, format!("{} / {total}", *page + 1));
        if *page + 1 < total && link(ui, tr("下一页")) {
            *page += 1;
        }
    });
}
