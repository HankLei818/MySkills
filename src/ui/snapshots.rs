//! Local data snapshots are separate from skill repositories. Selection and
//! confirmation use the same paths and manifest, including in recovery mode.
use super::{dialogs::Check, *};
use myskills::i18n::{self, Locale, msg, tr};
use myskills::migration;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Snapshots {
    pub(super) open: bool,
    pub(super) source: Option<PathBuf>,
    pub(super) destination: Option<PathBuf>,
    pub(super) check: Check<V>,
    reveal: bool,
    message: String,
}
fn child(parent: &Path, label: &str) -> PathBuf {
    parent.join(format!(
        "MySkills {label} {}",
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    ))
}
fn picker(title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).pick_folder()
}
fn location(ui: &mut Ui, path: &Path) {
    ui.add(Label::new(path.to_string_lossy()).wrap().selectable(true));
}

impl Snapshots {
    pub(super) fn busy(&self) -> bool {
        matches!(self.check, Check::Checking(_))
    }
    pub(super) fn verify(&mut self, path: PathBuf) {
        self.source = Some(path.clone());
        self.destination = None;
        self.message.clear();
        self.check.start(move || migration::verify(&path));
    }
    pub(super) fn poll(&mut self, ctx: &Context) {
        self.check.poll(ctx);
    }
    pub(super) fn recovery_panel(&mut self, ui: &mut Ui, home: &Path) {
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            sub(ui, tr("使用已有快照"));
            muted(ui, tr("先检查完整性，再恢复到新目录。原目录会保留。"));
            self.show(ui, home, None, false);
        });
    }
    fn show(&mut self, ui: &mut Ui, home: &Path, data: Option<&Path>, disabled: bool) {
        self.poll(ui.ctx());
        if self.destination.is_none() && std::mem::take(&mut self.reveal) {
            ui.scroll_to_cursor(Some(Align::Center));
        }
        if self.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                muted(ui, tr("正在核对数据和文件，请保持窗口打开。"));
            });
            return;
        }
        if disabled {
            muted(ui, tr("请先保存或撤销设置，并等待当前任务完成。"));
        }
        ui.add_enabled_ui(!disabled, |ui| self.controls(ui, home, data));
    }

    pub(super) fn select(&mut self, parent: &Path, restore: bool) {
        if !restore {
            self.source = None;
            self.check = Check::Idle;
        }
        self.message.clear();
        self.destination = Some(child(parent, if restore { tr("恢复") } else { tr("快照") }));
        self.reveal = true;
    }
    fn controls(&mut self, ui: &mut Ui, home: &Path, data: Option<&Path>) {
        if self.destination.is_none() {
            ui.horizontal_wrapped(|ui| {
                if data.is_some()
                    && outline(ui, tr("创建快照"))
                    && let Some(parent) = picker(tr("选择存放快照的位置"))
                {
                    self.select(&parent, false);
                }
                if outline(ui, tr("选择快照核验"))
                    && let Some(path) = picker(tr("选择含 myskills-snapshot.json 的快照目录"))
                {
                    self.verify(path);
                }
            });
        }
        if let Check::Checked(Err(err)) = &self.check {
            ui.colored_label(
                pal().warn,
                msg!("未完成 · {err:#}", format_args!("{err:#}")),
            );
            if let Some(path) = self.source.clone()
                && link(ui, tr("重新核验"))
            {
                self.verify(path);
            }
        }
        if let Check::Checked(Ok(receipt)) = &self.check {
            let restored = receipt["action"] == "restore";
            let created = receipt["action"] == "snapshot";
            let label = if restored {
                tr("已恢复独立副本")
            } else if created {
                tr("已保存本机快照")
            } else {
                tr("完整性核验和恢复预演通过")
            };
            ui.add_space(7.);
            sub(ui, label);
            let hash = text(&receipt["digest"]);
            let files = &receipt["files"];
            let mib = receipt["bytes"].as_f64().unwrap_or(0.) / 1048576.;
            muted(
                ui,
                msg!(
                    "{files} 个文件 · {mib:.2} MiB · SHA-256 {}",
                    files,
                    format_args!("{mib:.2}"),
                    truncate(hash, 16)
                ),
            );
            let path = Path::new(text(&receipt["path"]));
            location(ui, path);
            ui.collapsing(tr("查看完整摘要和范围"), |ui| {
                ui.add(Label::new(hash).wrap().selectable(true));
                if link(ui, tr("复制摘要")) {
                    ui.ctx().copy_text(hash.into());
                }
                for note in list(&receipt["notes"]) {
                    muted(ui, text(note));
                }
            });
            if restored {
                muted(
                    ui,
                    tr("新副本已暂停读取来源和备份计划。检查旧记录后，再选择要启用的目录。"),
                );
                if primary(ui, tr("打开恢复副本")) {
                    self.message = match open_copy(path, home) {
                        Ok(()) => tr("已请求在新窗口打开副本。").into(),
                        Err(err) => msg!("未能打开，请用 --data 指定上面的路径。{err}", err),
                    }
                }
            } else if created {
                if outline(ui, tr("核验此快照")) {
                    self.verify(path.to_owned());
                }
            } else {
                muted(
                    ui,
                    tr("仅恢复来自可信来源的快照。文件一致不能证明来源可信。"),
                );
                if self.destination.is_none()
                    && outline(ui, tr("选择恢复位置"))
                    && let Some(parent) = picker(tr("选择存放独立副本的位置"))
                {
                    self.select(&parent, true);
                }
            }
        }
        if let Some(dest) = self.destination.clone() {
            self.confirm(ui, data, dest);
        }
        if !self.message.is_empty() {
            muted(ui, &self.message);
        }
    }
    fn confirm(&mut self, ui: &mut Ui, data: Option<&Path>, dest: PathBuf) {
        let restoring = self.source.is_some();
        ui.add_space(6.);
        sub(
            ui,
            if restoring {
                tr("新建恢复目录")
            } else {
                tr("新建快照目录")
            },
        );
        location(ui, &dest);
        if restoring {
            muted(ui, tr("不覆盖已有目录。原位还原或回滚可能仍需原目录。"));
        } else {
            muted(
                ui,
                tr("含会话索引、复核、实验和草稿。请退出其他窗口，选择本人专用的目录。"),
            );
        }
        let buttons = ui.horizontal_wrapped(|ui| {
            if primary(
                ui,
                if restoring {
                    tr("恢复为独立副本")
                } else {
                    tr("确认保存快照")
                },
            ) {
                if let (Some(src), Check::Checked(Ok(receipt))) = (self.source.clone(), &self.check)
                {
                    let hash = text(&receipt["digest"]).to_owned();
                    self.check
                        .start(move || migration::restore_checked(&src, &dest, &hash));
                } else if !restoring && let Some(dir) = data {
                    let data = dir.to_owned();
                    self.check.start(move || migration::snapshot(&data, &dest));
                }
                self.destination = None;
            }
            if link(ui, tr("取消")) {
                self.destination = None;
            }
        });
        if self.destination.is_none() {
            self.reveal = true;
        } else if std::mem::take(&mut self.reveal) {
            buttons.response.scroll_to_me(Some(Align::Center));
        }
    }
}

fn open_copy(path: &Path, home: &Path) -> Result<()> {
    anyhow::ensure!(path.join("index.sqlite3").is_file(), "{}", tr("副本已移动"));
    let mut cmd = std::process::Command::new(std::env::current_exe()?);
    cmd.arg("--home").arg(home);
    let mut child = cmd
        .arg("--data")
        .arg(path)
        .arg("--no-scan")
        .env_remove("MYSKILLS_CAPTURE")
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

impl App {
    pub(super) fn snapshot_panel(&mut self, ui: &mut Ui) {
        let disabled =
            self.task.is_some() || self.dirty() || self.advice.job_running() || self.privacy_busy();
        if Self::local_data_row(
            ui,
            tr("本机快照"),
            tr("升级前保存本机记录，恢复时写入新目录。"),
            if self.snapshots.open {
                tr("收起快照")
            } else {
                tr("快照与恢复")
            },
        ) {
            self.snapshots.open = !self.snapshots.open;
        }
        if self.snapshots.open {
            panel().show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.snapshots
                    .show(ui, &self.db.home, Some(&self.db.data), disabled);
            });
        }
        ui.add_space(5.);
    }
}

/// Last-resort native screen. No Store is needed, and the broken index is
/// never rebuilt or moved implicitly.
pub(crate) struct Recovery {
    language: Locale,
    home: PathBuf,
    copied: bool,
    data: PathBuf,
    error: String,
    diagnostics: Check<V>,
    snapshots: Snapshots,
    dark: bool,
}
impl Recovery {
    pub(crate) fn new(ctx: &Context, home: PathBuf, data: PathBuf, error: anyhow::Error) -> Self {
        // Recovery must be usable without reading or writing preferences in a broken index.
        let language = Locale::default();
        i18n::activate(language);
        style::setup(ctx);
        let dark = std::env::var("MYSKILLS_THEME")
            .map_or_else(|_| ctx.system_theme() == Some(Theme::Dark), |s| s == "dark");
        style::apply(ctx, dark, false);
        let path = data.clone();
        let mut diagnostics = Check::Idle;
        diagnostics.start(move || myskills::privacy::diagnostics_at(&path));
        Self {
            language,
            home,
            copied: false,
            data,
            error: format!("{error:#}"),
            diagnostics,
            snapshots: Default::default(),
            dark,
        }
    }
    fn summary(&mut self, ui: &mut Ui) {
        sub(ui, tr("本机诊断"));
        match self.diagnostics.poll(ui.ctx()) {
            Some(Ok(report)) => {
                let status = match text(&report["index"]) {
                    "ok" => tr("可读"),
                    "missing" => tr("未找到"),
                    "busy" => tr("正在使用"),
                    "damaged" => tr("文件损坏"),
                    "incomplete" => tr("结构不完整"),
                    _ => tr("无法确认"),
                };
                muted(
                    ui,
                    msg!(
                        "数据库检查 · {status}    {} / {}",
                        status,
                        std::env::consts::OS,
                        std::env::consts::ARCH
                    ),
                );
                if link(ui, tr("复制脱敏诊断")) {
                    ui.ctx().copy_text(report.to_string());
                    self.copied = true;
                }
                if self.copied {
                    muted(ui, tr("已复制版本、系统和检查结果。"));
                }
            }
            Some(Err(_)) => muted(ui, tr("请检查当前账号是否有读取权限。")),
            None => {
                ui.spinner();
            }
        }
        ui.collapsing(tr("查看路径与错误详情（仅本机）"), |ui| {
            location(ui, &self.data);
            ui.add(Label::new(&self.error).wrap().selectable(true));
        });
    }
    fn content(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            muted(
                ui,
                msg!("MySkills  {}    /    本机数据", env!("CARGO_PKG_VERSION")),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let language = shell::select_language(ui, self.language);
                if language != self.language {
                    shell::change_language(ui.ctx(), &mut self.language, language);
                }
            });
        });
        ui.add_space(14.);
        heading(ui, tr("暂时无法打开工作台"), 26.);
        muted(
            ui,
            tr("请检查数据目录的权限、剩余空间和占用情况，修复后重新打开。不会自动重建旧索引。"),
        );
        ui.add_space(14.);
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            self.summary(ui);
        });
        ui.add_space(14.);
        self.snapshots.recovery_panel(ui, &self.home);
        ui.add_space(12.);
        if outline(ui, tr("关闭窗口")) {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
    }
    pub(super) fn draw(&mut self, ctx: &Context) {
        i18n::activate(self.language);
        myskills::palette::activate(self.dark);
        CentralPanel::default()
            .frame(Frame::new().fill(pal().bg).inner_margin(30))
            .show(ctx, |ui| {
                #[cfg(target_os = "macos")]
                mac_menu::titlebar_space(ui, mac_menu::titlebar(ctx).y);
                let bounds = ui.max_rect();
                let size = vec2(bounds.width().min(760.), bounds.height());
                let area = Rect::from_center_size(bounds.center(), size);
                ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
                    ScrollArea::vertical().show(ui, |ui| self.content(ui));
                });
            });
    }
}
impl eframe::App for Recovery {
    #[cfg(target_os = "macos")]
    fn raw_input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        mac_menu::dispatch(None, ctx, input);
    }

    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.draw(ctx);
        #[cfg(target_os = "macos")]
        mac_menu::sync(None, ctx);
        style::capture(ctx);
    }
}
