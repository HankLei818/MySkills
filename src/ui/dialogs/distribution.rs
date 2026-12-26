use super::*;
use manage::DistributionPreview;
use myskills::i18n::{msg, tr};

#[derive(Default)]
pub(super) struct Panel {
    dataset: std::sync::Weak<Dataset>,
    selected: HashSet<String>,
    extra: BTreeSet<String>,
    targets: Vec<String>,
    preview: Check<DistributionPreview>,
    retry: String,
}

pub(super) enum Action {
    Submit(DistributionPreview),
    Undo(V),
}

pub(super) fn progress(ui: &mut Ui, p: &Progress) {
    let total = p.total.load(Ordering::Acquire);
    let done = p.done.load(Ordering::Acquire);
    if total == 0 || done >= total {
        return;
    }
    ui.add(ProgressBar::new(done as f32 / total as f32).text(format!("{done} / {total}")));
    ui.horizontal_wrapped(|ui| {
        if p.stop.load(Ordering::Acquire) {
            muted(ui, tr("正在核对当前项，余下目标不会写入。"));
        } else {
            let paused = p.paused.load(Ordering::Acquire);
            if link(ui, if paused { tr("继续") } else { tr("暂停") }) {
                p.paused.store(!paused, Ordering::Release);
            }
            if link(ui, tr("停止后续分发")) {
                p.stop.store(true, Ordering::Release);
            }
            muted(ui, tr("已完成的安装会保留，可逐端回退。"));
        }
    });
}

impl Panel {
    pub(super) fn choose(
        &mut self,
        ui: &mut Ui,
        db: &Store,
        data: &Arc<Dataset>,
        selected: &HashSet<String>,
        agent: &str,
        choices: &[&str],
    ) -> Option<DistributionPreview> {
        if choices.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                muted(ui, tr("同时分发至"));
                for &name in choices.iter().filter(|a| **a != agent) {
                    let mut active = self.extra.contains(name);
                    if ui.checkbox(&mut active, name).changed() {
                        if active {
                            self.extra.insert(name.into());
                        } else {
                            self.extra.remove(name);
                        }
                    }
                }
            });
        }
        let targets = std::iter::once(agent.to_owned())
            .chain(
                self.extra
                    .iter()
                    .filter(|a| choices.contains(&a.as_str()))
                    .cloned(),
            )
            .collect::<Vec<_>>();
        if self.targets != targets
            || self.selected != *selected
            || !self.dataset.ptr_eq(&Arc::downgrade(data))
            || matches!(self.preview, Check::Idle)
        {
            // Rapidly checking multiple agents must not spawn concurrent full
            // reads of the same package. Discard a stale result before repaint.
            if matches!(self.preview, Check::Checking(_)) && self.preview.poll(ui.ctx()).is_none() {
                muted(ui, tr("正在核对来源，随后将按最新选择刷新…"));
                return None;
            }
            self.targets = targets.clone();
            self.selected = selected.clone();
            self.dataset = Arc::downgrade(data);
            let (db, data, selected) = (db.clone(), data.clone(), selected.clone());
            self.preview.start(move || {
                let skills = data
                    .skills
                    .iter()
                    .filter(|s| selected.contains(text(&s["id"])))
                    .cloned()
                    .collect::<Vec<_>>();
                anyhow::ensure!(
                    skills.len() == selected.len(),
                    "{}",
                    tr("选择已变化，请回到技能库重新选择")
                );
                manage::preview_distribution(&db, &skills, &targets)
            });
        }
        self.confirm(ui, db)
    }

    fn confirm(&mut self, ui: &mut Ui, db: &Store) -> Option<DistributionPreview> {
        let retry = !self.retry.is_empty();
        let preview = match self.preview.poll(ui.ctx()) {
            None => {
                muted(ui, tr("正在核对来源、目标与完整包指纹…"));
                return None;
            }
            Some(Err(e)) => {
                ui.colored_label(pal().bad, e.to_string());
                if link(ui, tr("重新预览")) {
                    self.preview = Check::Idle;
                }
                return None;
            }
            Some(Ok(preview)) => preview,
        };
        let n = preview.ready();
        if ui
            .horizontal_wrapped(|ui| {
                ui.strong(msg!(
                    "可{} {n} 项   ·   跳过 {} 项",
                    if retry { tr("重试") } else { tr("安装") },
                    n,
                    preview.rows().len() - n
                ));
                link(ui, tr("重新核对"))
            })
            .inner
        {
            self.preview = Check::Idle;
            ui.ctx().request_repaint();
            return None;
        }
        ui.push_id((&self.targets, &self.retry), |ui| {
            for row in page(ui, "preview", preview.rows(), 12) {
                row_view(ui, db, row, true);
            }
        });
        muted(
            ui,
            if retry {
                tr("仅重试本批次的失败项。成功、已回退和已跳过的目标均保持原样。")
            } else {
                tr("逐端复制并核验整包，不覆盖同名位置。请只部署可信来源，可按端回退。")
            },
        );
        if n > 0
            && primary(
                ui,
                &msg!(
                    "确认{} {n} 项",
                    if retry { tr("重试") } else { tr("部署") },
                    n
                ),
            )
            && let Check::Checked(Ok(plan)) = std::mem::take(&mut self.preview)
        {
            return Some(plan);
        }
        None
    }

    pub(super) fn history(
        &mut self,
        ui: &mut Ui,
        db: &Store,
        history: &History,
        changes: &[V],
    ) -> Option<Action> {
        let batches = match &history.batches {
            Ok(b) if b.is_empty() => return None,
            Ok(b) => b,
            Err(e) => {
                ui.colored_label(pal().warn, msg!("分发记录读取失败 · {e}", e));
                return None;
            }
        };
        let mut action = None;
        if !self.retry.is_empty() {
            ui.horizontal(|ui| {
                ui.strong(tr("重新核对失败项"));
                if link(ui, tr("取消重试")) {
                    *self = Self::default();
                }
            });
            if !self.retry.is_empty() {
                if matches!(self.preview, Check::Idle) {
                    let (id, db) = (self.retry.clone(), db.clone());
                    self.preview
                        .start(move || manage::retry_distribution(&db, &id));
                }
                return self.confirm(ui, db).map(Action::Submit);
            }
        }
        ui.strong(tr("分发记录"));
        for batch in page(ui, ("batches", text(&batches[0]["id"])), batches, 8) {
            let id = text(&batch["id"]);
            let summary = format!("{}    {}", shown(&batch["time"]), summary(batch));
            CollapsingHeader::new(summary)
                .id_salt(id)
                .default_open(batch["id"] == batches[0]["id"])
                .show(ui, |ui| {
                    if batch["historical"] == true {
                        muted(
                            ui,
                            tr("恢复前的分发记录，只供查阅。如需部署，请新建分发计划。"),
                        );
                    } else if count(batch, "failed") > 0 && link(ui, tr("预览重试失败项")) {
                        self.retry = id.to_owned();
                        self.preview = Check::Idle;
                        ui.ctx().request_repaint();
                    }
                    for row in page(ui, "rows", list(&batch["rows"]), 12) {
                        row_view(ui, db, row, false);
                        if batch["historical"] != true
                            && row["status"] == "installed"
                            && let Some(&index) = history.active.get(text(&row["op"]))
                            && let Some(op) = changes.get(index)
                            && op["op"] == row["op"]
                            && link(ui, &msg!("预览回退 · {}", text(&row["agent"])))
                        {
                            action = Some(Action::Undo(op.clone()));
                        }
                    }
                });
        }
        ui.separator();
        ui.strong(tr("逐端快照"));
        action
    }
}

fn count(batch: &V, state: &str) -> usize {
    batch["counts"][state].as_u64().unwrap_or(0) as usize
}
fn summary(batch: &V) -> String {
    [
        ("installed", tr("已安装")),
        ("failed", tr("失败")),
        ("interrupted", tr("待处理")),
        ("skipped", tr("跳过")),
        ("undone", tr("已回退")),
    ]
    .iter()
    .filter_map(|(state, label)| {
        let n = count(batch, state);
        (n > 0).then(|| format!("{label} {n}"))
    })
    .collect::<Vec<_>>()
    .join("   ·   ")
}

fn row_view(ui: &mut Ui, db: &Store, row: &V, preview: bool) {
    let (label, tint) = match text(&row["status"]) {
        "ready" => (tr("可安装"), pal().accent),
        "installed" => (tr("已安装"), pal().accent),
        "undone" => (tr("已回退"), pal().muted),
        "interrupted" => (tr("待处理"), pal().warn),
        "failed" => (tr("失败"), pal().bad),
        _ => (tr("跳过"), pal().warn),
    };
    ui.add_space(4.);
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(tint, label);
        ui.strong(text(&row["agent"]));
        ui.label(text(&row["slug"]));
        muted(ui, short(&row["version"]));
        if !preview && !list(&row["attempts"]).is_empty() {
            muted(ui, msg!("已重试 {} 次", list(&row["attempts"]).len()));
        }
    });
    let path = display_path(db, text(&row["path"]));
    let details = if preview {
        format!("{}  →  {path}", display_path(db, text(&row["source"])))
    } else {
        path
    };
    ui.add(Label::new(RichText::new(&details).size(13.).color(pal().muted)).truncate())
        .on_hover_text(details);
    if !text(&row["reason"]).is_empty() {
        ui.colored_label(tint, text(&row["reason"]));
    }
}

impl App {
    pub(super) fn submit_distribution(&mut self, preview: DistributionPreview) {
        self.selected.clear();
        self.lib.clear_selection();
        self.open(Dialog::History);
        self.task("逐端分发", move |db, progress| {
            let batch = manage::distribute(&db, &preview, &progress)?;
            progress.total.store(0, Ordering::Release);
            let status = summary(&batch);
            if let Err(e) = db.inventory() {
                return Ok(msg!("{status}。刷新索引失败，请重新扫描 · {e}", status, e));
            }
            Ok(status)
        });
    }
}
