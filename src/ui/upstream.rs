use super::*;
use myskills::i18n::{msg, tr};
use myskills::repository::upstream::{self, Preview};
#[derive(Default)]
pub(super) struct SourceUi {
    skill: V,
    url: String,
    branch: String,
    folder: String,
    busy: Option<Receiver<Result<Preview>>>,
    plan: Option<Preview>,
    bound: bool,
}
impl App {
    pub(super) fn open_upstream(&mut self) {
        let Some(s) = self.skill().cloned() else {
            return;
        };
        match upstream::binding(&self.db, text(&s["id"])) {
            Ok(b) => {
                self.upstream = SourceUi {
                    skill: s,
                    url: text(&b["url"]).into(),
                    branch: b["branch"].as_str().unwrap_or("main").into(),
                    folder: text(&b["path"]).into(),
                    bound: !b.is_null(),
                    ..Default::default()
                };
                self.open(Dialog::Upstream);
            }
            Err(e) => self.note(e.to_string()),
        }
    }
    pub(super) fn upstream_dialog(&mut self, ui: &mut Ui) -> bool {
        let src = &mut self.upstream;
        sub(
            ui,
            &msg!("检查发布来源  ·  {}", truncate(title(&src.skill), 32)),
        );
        muted(
            ui,
            tr("请使用技能作者的仓库。检查成功后记住这个来源，个人备份连接保持不变。"),
        );
        let old = (src.url.clone(), src.branch.clone(), src.folder.clone());
        ui.add_enabled_ui(src.busy.is_none(), |ui| {
            for (label, field, hint) in [
                (
                    tr("仓库地址"),
                    &mut src.url,
                    tr("HTTPS 或 git@ 地址，不含令牌"),
                ),
                (tr("分支"), &mut src.branch, "main"),
                (
                    tr("技能目录"),
                    &mut src.folder,
                    tr("仓库根目录留空，例如 skills/my-skill"),
                ),
            ] {
                ui.label(label);
                ui.add(
                    TextEdit::singleline(field)
                        .desired_width(f32::INFINITY)
                        .hint_text(hint),
                );
            }
        });
        if old.0 != src.url || old.1 != src.branch || old.2 != src.folder {
            src.plan = None;
            self.notice = None
        }
        if let Some(rx) = &src.busy {
            match rx.try_recv() {
                Ok(Ok(plan)) => {
                    src.plan = Some(plan);
                    src.bound = true;
                    src.busy = None
                }
                Ok(Err(e)) => {
                    src.busy = None;
                    self.note(format!("{e:#}"));
                    return false;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    src.busy = None;
                    self.note(tr("检查中断"));
                    return false;
                }
                Err(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        muted(ui, tr("只读取指定分支，不签出或执行仓库代码"));
                    });
                    ui.ctx().request_repaint_after(Duration::from_millis(160));
                    return false;
                }
            }
        }
        let mut unbind = false;
        ui.horizontal(|ui| {
            if primary(ui, tr("检查并记住来源")) {
                let (tx, rx) = channel();
                src.busy = Some(rx);
                src.plan = None;
                self.notice = None;
                let (db, skill, url, branch, folder) = (
                    self.db.clone(),
                    src.skill.clone(),
                    src.url.clone(),
                    src.branch.clone(),
                    src.folder.clone(),
                );
                std::thread::spawn(move || {
                    let _ = tx.send(upstream::check(
                        &db,
                        &skill,
                        url.trim(),
                        branch.trim(),
                        folder.trim(),
                    ));
                });
            }
            if src.bound {
                unbind = link(ui, tr("解除绑定"))
            }
        });
        if unbind {
            match upstream::unbind(&self.db, text(&src.skill["id"])) {
                Ok(()) => {
                    self.note(tr("已解除发布来源绑定"));
                    return true;
                }
                Err(e) => self.note(e.to_string()),
            }
            return false;
        }
        if let Some(plan) = &src.plan {
            section(ui);
            sub(
                ui,
                &msg!(
                    "提交 {}   ·   {} 项差异",
                    &plan.commit[..10],
                    plan.changes.len()
                ),
            );
            for name in &plan.changes {
                ui.label(name);
            }
            if !plan.skipped.is_empty() {
                ui.colored_label(
                    pal().warn,
                    msg!("有 {} 个本地项目未参与比较。", plan.skipped.len()),
                );
            }
            if plan.scripts > 0 {
                ui.colored_label(
                    pal().warn,
                    msg!("含 {} 个脚本或可执行文件，试用前请核对。", plan.scripts),
                );
            }
            if !plan.changes.is_empty() {
                ui.collapsing(tr("对照入口文件"), |ui| {
                    for (k, body) in [(tr("本机"), &plan.local), (tr("上游"), &plan.incoming)] {
                        sub(ui, k);
                        ui.add(Label::new(RichText::new(truncate(body, 6000)).monospace()).wrap());
                    }
                });
                muted(
                    ui,
                    tr("只生成独立草稿。差异不代表版本更优，建议先做对照实验。"),
                );
                if self.task.is_none() && primary(ui, tr("取回这个版本为草稿")) {
                    let plan = src.plan.take().unwrap();
                    let skill = src.skill.clone();
                    self.task(tr("取回草稿"), move |db, _| {
                        let id = plan.save(&db, &skill)?;
                        db.inventory()?;
                        Ok(format!("draft:{id}"))
                    });
                    return true;
                }
            }
        }
        false
    }
}
