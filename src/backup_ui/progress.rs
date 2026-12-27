//! Existing receipts are observations. Opening this page never retries a Git
//! operation, starts a scan, installs a skill, or rolls an installation back.
use super::*;
use crate::store::Store;

impl BackupUi {
    /// A preview invalidates the displayed receipts. Wait for the confirmation
    /// dialog and any installation task to finish before reading them again.
    pub fn resume_progress(&mut self) {
        if self.progress.as_ref().is_some_and(Board::empty)
            && let Some(store) = self.target_inspection.store.as_ref()
        {
            self.progress = Some(Board::read(store));
        }
    }

    pub(super) fn show_progress(&mut self, ui: &mut egui::Ui) {
        let mut read = self.restricted && self.progress.is_none();
        let mut action = None;
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(title(ui, tr("换机进度"), 24.));
            if !self.restricted && ui.button(tr("返回备份同步")).clicked() {
                close = true;
            }
            if self.target_inspection.store.is_some()
                && ui
                    .add_enabled(
                        self.progress.as_ref().is_none_or(|b| b.reading.is_none()),
                        egui::Button::new(tr("核对本机回执")),
                    )
                    .clicked()
            {
                read = true;
            }
        });
        if close {
            self.progress = None;
            self.target_inspection.clear();
            return;
        }
        if read && let Some(store) = self.target_inspection.store.as_ref() {
            self.progress = Some(Board::read(store));
            self.target_inspection.clear();
        }
        let restricted = self.restricted;
        let board = self.progress.as_mut();
        egui::ScrollArea::vertical()
            .id_salt("transfer-progress")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add_space(6.);
                if restricted && source_prompt(ui) {
                    action = Some(MigrationAction::Sources);
                }
                if !restricted && board.as_ref().is_none_or(|b| b.empty()) {
                    hint(
                        ui,
                        tr("核对后只显示本机记录。继续部署或回退都需要另行确认。"),
                    );
                }
                if let Some(board) = board {
                    board.poll(ui);
                    if let Some(report) = &board.snapshot {
                        let blocked = restricted || report.report["restricted"] != false;
                        if blocked && !restricted && source_prompt(ui) {
                            action = Some(MigrationAction::Sources);
                        }
                        summary(ui, &report.report);
                        if let Some(next) =
                            board
                                .list
                                .show(ui, report, &mut self.target_inspection, blocked)
                        {
                            action = Some(next);
                        }
                    }
                }
            });
        if let Some(action) = action {
            self.migration_action = Some(action);
            self.target_inspection.clear();
            self.progress = Some(Board::default());
        }
    }
}

fn source_prompt(ui: &mut egui::Ui) -> bool {
    ui.colored_label(
        pal().warn,
        tr("恢复副本已暂停读取和同步。请先确认这台电脑可读取的目录。"),
    );
    ui.add_space(4.);
    ui.button(tr("前往读取范围")).clicked()
}

fn summary(ui: &mut egui::Ui, report: &Value) {
    ui.add_space(8.);
    egui::Frame::new()
        .fill(pal().soft)
        .corner_radius(10)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.strong(msg!(
                "本机复核 {} 条 · 实验报告 {} 份",
                report["reviews"],
                report["experiments"]
            ));
            hint(
                ui,
                &msg!(
                    "任务复核 {} · 技能笔记 {} · 实验计划 {}",
                    report["taskReviews"],
                    report["notes"],
                    report["plans"]
                ),
            );
            let source = &report["workspace"];
            if source.is_object() {
                ui.label(msg!(
                    "恢复时 · 复核 {} 条 · 实验报告 {} 份",
                    source["reviews"],
                    source["experiments"]
                ));
                if source["verified"] == true {
                    hint(ui, tr("恢复时与快照数量一致。后续新增的记录单独计入本机。"));
                } else {
                    ui.colored_label(pal().warn, tr("恢复时的数量尚未核实，请检查原快照。"));
                }
            }
        });
}

#[derive(Default)]
pub(super) struct Board {
    reading: Option<move_plan::Reading>,
    snapshot: Option<Snapshot>,
    list: List,
    error: Option<String>,
}

impl Board {
    pub(super) fn read(store: &Store) -> Self {
        let db = store.clone();
        Self {
            reading: Some(move_plan::read(move || {
                repository::migration::progress(&db)
            })),
            ..Default::default()
        }
    }
    fn empty(&self) -> bool {
        self.snapshot.is_none() && self.reading.is_none() && self.error.is_none()
    }

    fn poll(&mut self, ui: &mut egui::Ui) {
        if let Some(response) = move_plan::poll(ui, &mut self.reading) {
            match response {
                Ok(report) => {
                    let snapshot = Snapshot::new(report);
                    self.list.pending_only = !snapshot.pending.is_empty();
                    self.snapshot = Some(snapshot);
                }
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(e) = &self.error {
            ui.colored_label(pal().bad, tr(e));
        }
    }
}

struct Snapshot {
    report: Value,
    pending: Vec<usize>,
    ready: usize,
    deployed: usize,
    reverted: usize,
}

impl Snapshot {
    fn new(report: Value) -> Self {
        let mut data = Self {
            report,
            pending: vec![],
            ready: 0,
            deployed: 0,
            reverted: 0,
        };
        for (i, r) in list(&data.report["receipts"]).iter().enumerate() {
            match field(r, "stage") {
                "retrieved" => {
                    data.pending.push(i);
                    data.ready += 1;
                }
                "changed" => data.pending.push(i),
                "deployed" => data.deployed += 1,
                "reverted" => data.reverted += 1,
                _ => {}
            }
        }
        data
    }
}

#[derive(Default)]
struct List {
    pending_only: bool,
    page: usize,
    active: Option<usize>,
}

impl List {
    fn show(
        &mut self,
        ui: &mut egui::Ui,
        data: &Snapshot,
        inspector: &mut targets::Inspector,
        blocked: bool,
    ) -> Option<MigrationAction> {
        let receipts = list(&data.report["receipts"]);
        if receipts.is_empty() {
            ui.label(tr("本机暂无换机回执。"));
            return None;
        }
        ui.add_space(10.);
        ui.strong(msg!(
            "待部署 {} · 已部署 {} · 已回退 {}",
            data.ready,
            data.deployed,
            data.reverted
        ));
        if data.pending.len() > data.ready {
            ui.colored_label(
                pal().warn,
                msg!(
                    "另有 {} 项文件已变化，请重新核对。",
                    data.pending.len() - data.ready
                ),
            );
        }
        if !data.pending.is_empty()
            && data.pending.len() != receipts.len()
            && ui
                .checkbox(&mut self.pending_only, tr("仅看未完成"))
                .changed()
        {
            self.page = 0;
            self.active = None;
            inspector.clear();
        }
        let total = if self.pending_only {
            data.pending.len()
        } else {
            receipts.len()
        };
        for pos in move_plan::page_range(ui, total, &mut self.page) {
            let i = if self.pending_only {
                data.pending[pos]
            } else {
                pos
            };
            let r = &receipts[i];
            let identity = (field(r, "op"), field(r, "agent"), field(r, "undoOp"), i);
            if let Some(action) = ui
                .push_id(identity, |ui| self.row(ui, r, i, inspector, blocked))
                .inner
            {
                return Some(action);
            }
        }
        None
    }

    fn row(
        &mut self,
        ui: &mut egui::Ui,
        r: &Value,
        i: usize,
        inspector: &mut targets::Inspector,
        blocked: bool,
    ) -> Option<MigrationAction> {
        ui.separator();
        let stage = field(r, "stage");
        let status = match stage {
            "retrieved" => tr("草稿就绪"),
            "deployed" => tr("已部署"),
            "reverted" => tr("已回退"),
            "historical" => tr("恢复前的只读记录"),
            _ => tr("需重新核对"),
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong(field(r, "slug"));
            if !field(r, "agent").is_empty() {
                ui.label(field(r, "agent"));
            }
            ui.colored_label(
                if matches!(stage, "deployed" | "reverted") {
                    pal().accent
                } else {
                    pal().muted
                },
                status,
            );
            if let Some(stamp) = r["time"].as_i64().filter(|t| *t > 0)
                && let Some(time) = chrono::DateTime::from_timestamp(stamp, 0)
            {
                ui.weak(
                    time.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M")
                        .to_string(),
                );
            }
            if !field(r, "op").is_empty() {
                ui.weak(short(&r["op"]));
            }
        });
        if blocked {
            return None;
        }
        let op = field(r, "op");
        match stage {
            "retrieved"
                if !field(r, "draftId").is_empty()
                    && r["item"]["id"] == r["draftId"]
                    && !op.is_empty() =>
            {
                if ui
                    .button(if self.active == Some(i) {
                        tr("收起")
                    } else {
                        tr("继续核对目标")
                    })
                    .clicked()
                {
                    self.active = (self.active != Some(i)).then_some(i);
                    inspector.clear();
                }
                if self.active == Some(i) {
                    return inspector.show(ui, std::slice::from_ref(&r["item"]), None);
                }
            }
            "deployed" if !op.is_empty() && !field(r, "undoOp").is_empty() => {
                if ui.button(tr("预览回退")).clicked() {
                    return Some(MigrationAction::Undo {
                        receipt: op.into(),
                        op: field(r, "undoOp").into(),
                    });
                }
            }
            "historical" | "reverted" => {}
            _ => hint(ui, tr("当前记录无法继续，请核对文件和本机权限。")),
        }
        None
    }
}

#[cfg(test)]
mod tests;
