//! One foreground schedule. It never starts an OS service. Loading the page
//! reads local connection metadata only; a remote preview needs its own click.
use super::*;
use myskills::i18n::{msg, tr};
use myskills::{backup_schedule as plan, repository, store::now};
use std::sync::mpsc::TryRecvError;

enum Finished {
    Listed(Vec<V>),
    Reviewed(plan::Review),
    Ran(V),
}
pub(super) struct Schedule {
    visible: bool,
    enabled: bool,
    saved: V,
    options: Vec<V>,
    repo: String,
    days: u64,
    automatic: bool,
    preview: Option<plan::Review>,
    pending: Option<Receiver<Result<Finished>>>,
    error: String,
    busy: bool,
}
impl Schedule {
    pub(super) fn new(db: &Store, enabled: bool) -> Self {
        Self {
            visible: false,
            enabled,
            saved: plan::load(db).unwrap_or_default(),
            options: vec![],
            repo: String::new(),
            days: 7,
            automatic: false,
            preview: None,
            pending: None,
            error: String::new(),
            busy: false,
        }
    }
    pub(super) fn visible(&self) -> bool {
        self.visible
    }
    fn start(
        &mut self,
        db: &Store,
        ctx: &Context,
        job: impl FnOnce(&Store) -> Result<Finished> + Send + 'static,
    ) {
        let (tx, rx) = channel();
        self.pending = Some(rx);
        self.error.clear();
        let db = db.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job(&db));
            ctx.request_repaint();
        });
    }
    fn refresh(&mut self, db: &Store, ctx: &Context) {
        self.saved = plan::load(db).unwrap_or_default();
        self.options.clear();
        self.preview = None;
        self.repo = text(&self.saved["repo"]).into();
        self.days = self.saved["days"].as_u64().unwrap_or(7);
        self.automatic = self.saved["automatic"] == true;
        self.start(db, ctx, |db| Ok(Finished::Listed(plan::connections(db)?)));
    }
    pub(super) fn open(&mut self, db: &Store, ctx: &Context) {
        self.visible = true;
        if self.pending.is_none() {
            self.refresh(db, ctx);
        }
    }
    pub(super) fn tick(&mut self, db: &Store, ctx: &Context, idle: bool) {
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(150));
                    return;
                }
                Err(_) => Err(anyhow::anyhow!("{}", tr("操作未确认，请先手动核对"))),
            };
            self.pending = None;
            let was_running = self.busy;
            self.busy = false;
            match result {
                Ok(Finished::Listed(list)) => {
                    self.options = list;
                    if !self.options.iter().any(|r| r["id"] == self.repo) {
                        self.repo = self
                            .options
                            .iter()
                            .find(|r| repository::rehearsed(r))
                            .or(self.options.first())
                            .map(|r| text(&r["id"]).into())
                            .unwrap_or_default();
                    }
                }
                Ok(Finished::Reviewed(review)) => {
                    if self.visible {
                        self.preview = Some(review);
                    }
                }
                Ok(Finished::Ran(v)) => self.saved = v,
                Err(e) => {
                    self.saved = plan::load(db).unwrap_or_default();
                    self.error = e.to_string();
                    // Do not spin on a transient database or worker failure.
                    if was_running {
                        self.enabled = false;
                    }
                }
            }
            if was_running && self.visible {
                self.refresh(db, ctx);
            }
        }
        if self.saved["paused"] != false {
            return;
        }
        let time = now();
        if !plan::due(&self.saved, time) {
            if let Some(next) = self.saved["next"].as_i64().filter(|n| *n > time) {
                ctx.request_repaint_after(Duration::from_secs((next - time).min(3600) as u64));
            }
            return;
        }
        if self.enabled
            && self.saved["automatic"] == true
            && idle
            && !self.visible
            && self.pending.is_none()
        {
            let state = self.saved.clone();
            self.busy = true;
            self.start(db, ctx, move |db| {
                Ok(Finished::Ran(plan::run_due(db, &state)?))
            });
        }
    }
    pub(super) fn banner(&mut self, db: &Store, ui: &mut Ui) {
        if self.saved.is_null() {
            return;
        }
        let label = if self.busy {
            tr("正在回读备份，等待核对结果")
        } else if self.saved["paused"] == true {
            tr("备份计划已暂停")
        } else if plan::due(&self.saved, now()) && self.saved["automatic"] == false {
            tr("到了核对技能备份的时间")
        } else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(pal().warn, label);
            if link(ui, tr("查看计划")) {
                self.open(db, ui.ctx());
            }
        });
    }
    fn update(&mut self, result: Result<V>) {
        self.preview = None;
        match result {
            Ok(v) => {
                self.saved = v;
                self.error.clear();
            }
            Err(e) => self.error = e.to_string(),
        }
    }
    fn current(&mut self, ui: &mut Ui, db: &Store) {
        if self.saved.is_null() {
            return;
        }
        let mode = if self.saved["automatic"] == true {
            tr("自动备份")
        } else {
            tr("仅提醒")
        };
        let paused = self.saved["paused"] == true;
        let next = if paused {
            tr("已暂停").into()
        } else {
            msg!("下次 {}", shown(&self.saved["next"]))
        };
        sub(
            ui,
            &format!("{} · {mode} · {next}", text(&self.saved["name"])),
        );
        muted(ui, text(&self.saved["message"]));
        if self.saved["lastChecked"].is_number() {
            muted(
                ui,
                msg!(
                    "上次核对 {} · 提交 {}",
                    shown(&self.saved["lastChecked"]),
                    short(&self.saved["head"])
                ),
            );
        }
        ui.horizontal_wrapped(|ui| {
            if !paused && outline(ui, tr("暂停计划")) {
                self.update(plan::pause(db, &self.saved));
            }
            if self.saved["automatic"] == false
                && plan::due(&self.saved, now())
                && outline(ui, tr("下次再提醒"))
            {
                self.update(plan::postpone(db, &self.saved));
            }
            if link(ui, tr("关闭计划")) {
                self.update(plan::turn_off(db, &self.saved));
            }
        });
        ui.separator();
    }
    fn content(&mut self, ui: &mut Ui, db: &Store) {
        if self.pending.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                muted(
                    ui,
                    if self.busy {
                        tr("本次已开始，请等待回读后再更改计划。")
                    } else {
                        tr("正在核对备份范围…")
                    },
                );
            });
            return;
        }
        self.current(ui, db);
        if self.options.is_empty() {
            sub(ui, tr("先完成一次手动恢复"));
            muted(
                ui,
                tr(
                    "连接私有仓库，备份后取回一份独立草稿，核对内容与执行权限。随后可在这里开启提醒或定时备份。",
                ),
            );
            return;
        }
        if let Some(review) = &self.preview {
            let state = review.state();
            let automatic = state["automatic"] == true;
            sub(
                ui,
                if automatic {
                    tr("确认定时写入以下私库")
                } else {
                    tr("确认本机提醒")
                },
            );
            muted(
                ui,
                msg!(
                    "{} · {} / {} · 每 {} 天 · 首次 {}",
                    text(&state["name"]),
                    text(&state["branch"]),
                    text(&state["path"]),
                    state["days"],
                    shown(&state["next"])
                ),
            );
            if let Some(packages) = review.files.as_object() {
                ui.colored_label(
                    pal().warn,
                    tr("开启后，以下文件的内容变化会自动推送。请先确认其中没有私人信息。"),
                );
                for (name, entry) in packages {
                    ui.collapsing(
                        msg!(
                            "{name} · {} · {} 个文件",
                            name,
                            text(&entry["agent"]),
                            list(&entry["files"]).len()
                        ),
                        |ui| {
                            for f in list(&entry["files"]) {
                                ui.label(format!(
                                    "{}{}",
                                    text(f),
                                    if list(&entry["executable"]).contains(f) {
                                        tr(" · 可执行")
                                    } else {
                                        ""
                                    }
                                ));
                            }
                        },
                    );
                }
            }
            if self.saved.is_object() {
                muted(ui, tr("确认后替换当前计划。"));
            }
            ui.horizontal_wrapped(|ui| {
                if primary(
                    ui,
                    if automatic {
                        tr("确认启用自动备份")
                    } else {
                        tr("确认启用提醒")
                    },
                ) {
                    let result = self.preview.take().unwrap().confirm(db);
                    self.update(result);
                }
                if link(ui, tr("返回调整")) {
                    self.preview = None;
                }
            });
            return;
        }
        sub(
            ui,
            if self.saved.is_null() {
                tr("选择仓库和频率")
            } else {
                tr("重新设置")
            },
        );
        for r in &self.options {
            let ok = repository::rehearsed(r);
            ui.radio_value(
                &mut self.repo,
                text(&r["id"]).to_owned(),
                format!(
                    "{} · {} / {} · {}",
                    text(&r["name"]),
                    text(&r["branch"]),
                    text(&r["path"]),
                    if ok {
                        tr("已演练恢复")
                    } else {
                        tr("待手动恢复")
                    }
                ),
            );
        }
        let ready = self
            .options
            .iter()
            .find(|r| r["id"] == self.repo)
            .is_some_and(repository::rehearsed);
        if !ready {
            ui.colored_label(pal().warn, tr("请先从这个仓库取回独立草稿并检查恢复结果。"));
        }
        ui.horizontal_wrapped(|ui| {
            for (days, name) in [(1, tr("每天")), (7, tr("每 7 天")), (30, tr("每 30 天"))] {
                ui.selectable_value(&mut self.days, days, name);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut self.automatic, false, tr("仅提醒我"));
            ui.radio_value(&mut self.automatic, true, tr("自动备份"));
        });
        muted(
            ui,
            if self.automatic {
                tr(
                    "只备份已核对私库中原有文件的内容，不上传分类和标签。新增、删除、权限变化、远端更新或发现排除项时暂停，等待手动预览。",
                )
            } else {
                tr("到期后在工作台提示。提醒不会访问远端。")
            },
        );
        if ui
            .add_enabled_ui(ready, |ui| {
                primary(
                    ui,
                    if self.automatic {
                        tr("连接私库并预览文件")
                    } else {
                        tr("预览提醒")
                    },
                )
            })
            .inner
        {
            let (days, automatic, id) = (self.days, self.automatic, self.repo.clone());
            self.start(db, ui.ctx(), move |db| {
                Ok(Finished::Reviewed(plan::review(db, &id, days, automatic)?))
            });
        }
    }
    pub(super) fn show(&mut self, ctx: &Context, db: &Store) {
        if !self.visible {
            return;
        }
        let mut close = false;
        let m = Modal::new(Id::new("backup-schedule"))
            .frame(
                Frame::new()
                    .fill(pal().panel)
                    .corner_radius(15)
                    .inner_margin(24),
            )
            .show(ctx, |ui| {
                ui.set_width(564.);
                page_header(ui, |ui| {
                    heading(ui, tr("备份计划"), 21.);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = link(ui, tr("关闭  ×"))
                    });
                });
                muted(
                    ui,
                    tr("默认关闭。仅在应用打开时检查到期时间，退出后不在后台运行。"),
                );
                if !self.enabled {
                    muted(
                        ui,
                        tr("当前启动未开启自动执行。请正常重启应用再使用定时备份。"),
                    );
                }
                ui.add_space(10.);
                ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .max_height(ctx.screen_rect().height() - 258.)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 10.;
                        self.content(ui, db);
                        if !self.error.is_empty() {
                            ui.colored_label(pal().bad, tr(&self.error));
                        }
                    });
            });
        if m.should_close() || close {
            self.visible = false;
            self.preview = None;
        }
    }
}
