//! A suggested next check is local to one event in one snapshot. Dismissing
//! it does not write a review, start a run or change any installed files.
use super::*;
use crate::changes::{self, Route, Triage};
use std::sync::Weak;

#[derive(Default)]
pub(super) struct Advice {
    snapshot: Weak<Dataset>,
    sid: String,
    index: usize,
    suggestion: Option<Triage>,
    paused: bool,
    pub(super) verifying: bool,
}

pub(super) enum Next {
    Inspect(Action),
    Verify,
    Stay,
    Shown,
}

impl Advice {
    fn resolve(&mut self, ds: &Arc<Dataset>, sid: &str, index: usize) -> Option<Triage> {
        if self.snapshot.as_ptr() != Arc::as_ptr(ds) || self.sid != sid || self.index != index {
            *self = Self {
                snapshot: Arc::downgrade(ds),
                sid: sid.to_owned(),
                index,
                suggestion: changes::triage(ds, sid, index),
                ..Default::default()
            };
        }
        self.suggestion
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        ds: &Arc<Dataset>,
        sid: &str,
        index: usize,
        e: &Value,
    ) -> Option<Next> {
        let suggestion = self.resolve(ds, sid, index)?;
        if self.paused {
            if link(ui, tr("查看建议")) {
                self.paused = false;
                return Some(Next::Stay);
            }
            return None;
        }
        let label = match suggestion.route {
            Route::Install => tr("检查安装"),
            Route::Draft => tr("修改草稿"),
            Route::Verify => tr("验证工具"),
        };
        ui.add(egui::Label::new(rt(tr(suggestion.reason.label()), 14., pal().text)).wrap());
        let mut next = Some(Next::Shown);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(9., 4.);
            let button = egui::Button::new(em(ui, label, 14., pal().accent))
                .corner_radius(6)
                .fill(pal().tint)
                .min_size(vec2(0., 29.));
            if ui.add(button).clicked() {
                let name = s(&e["skill"]);
                next = Some(match suggestion.route {
                    Route::Install => Next::Inspect(Action::InspectInstall(name.into(), index)),
                    Route::Draft => {
                        Next::Inspect(Action::Improve(name.into(), turn(e).max(1), Some(index)))
                    }
                    Route::Verify => {
                        self.verifying = true;
                        Next::Verify
                    }
                });
            }
            if ui
                .add(egui::Button::new(rt(tr("暂不判断"), 13., pal().muted)).frame(false))
                .clicked()
            {
                self.paused = true;
                next = Some(Next::Stay);
            }
        });
        next
    }
}

#[cfg(test)]
mod tests;
