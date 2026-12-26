//! Community lookup is a secondary, opt-in action. Search terms stay in this
//! view. The worker receives only the explicitly selected source and branch.
use super::*;
use myskills::i18n::{msg, tr};
use myskills::repository::community::{self as registry, Catalog, Inspection, Source};
use std::sync::OnceLock;
mod details;

enum Response {
    Results(Arc<Catalog>),
    Review(Box<Inspection>),
}
struct Worker {
    rx: Receiver<Result<Response>>,
    stop: Arc<AtomicBool>,
    label: &'static str,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
#[derive(Default)]
pub(super) struct Community {
    enabled: bool,
    url: String,
    branch: String,
    keyword: String,
    catalog: Option<Arc<Catalog>>,
    filtered: Vec<usize>,
    review: Option<Box<Inspection>>,
    basis: Weak<Dataset>,
    file: String,
    excerpt: String,
    confirmed: bool,
    worker: Option<Worker>,
    error: String,
    last_saved: Arc<OnceLock<String>>,
    saving: Weak<Progress>,
}
enum Next {
    Retrieve,
    Open(String, Page),
}

impl Drop for Community {
    fn drop(&mut self) {
        if let Some(progress) = self.saving.upgrade() {
            progress.stop.store(true, Ordering::Relaxed);
        }
        if let Some(worker) = self.worker.take() {
            worker.stop.store(true, Ordering::Relaxed);
            let _ = worker.rx.recv_timeout(Duration::from_millis(400));
        }
    }
}
impl Community {
    fn clear(&mut self) {
        self.worker = None;
        if let Some(progress) = self.saving.upgrade() {
            progress.stop.store(true, Ordering::Relaxed);
        }
        self.saving = Weak::new();
        self.confirmed = false;
        self.file.clear();
        self.excerpt.clear();
        self.error.clear();
        self.filtered.clear();
        let old = (self.catalog.take(), self.review.take());
        if old.0.is_some() || old.1.is_some() {
            std::thread::spawn(move || drop(old));
        }
    }
    fn start(
        &mut self,
        ctx: &Context,
        label: &'static str,
        f: impl FnOnce(&AtomicBool) -> Result<Response> + Send + 'static,
    ) {
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.worker = Some(Worker {
            rx,
            stop: stop.clone(),
            label,
        });
        self.error.clear();
        self.confirmed = false;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f(&stop));
            ctx.request_repaint();
        });
    }
    fn poll(&mut self, ctx: &Context) {
        let Some(worker) = &self.worker else { return };
        let result = match worker.rx.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(160));
                return;
            }
            Err(_) => Err(anyhow::anyhow!("{}", tr("读取中断，请重新查询"))),
            Ok(value) => value,
        };
        self.worker = None;
        match result {
            Ok(Response::Results(catalog)) => {
                self.filtered = catalog.search(&self.keyword);
                self.catalog = Some(catalog);
            }
            Ok(Response::Review(plan)) => {
                self.file = "SKILL.md".into();
                self.excerpt = plan.excerpt(&self.file).unwrap_or_default();
                self.review = Some(plan);
            }
            Err(error) => self.error = format!("{error:#}"),
        }
    }
    fn source(&self) -> Result<Source> {
        Source::new(self.enabled, &self.url, &self.branch)
    }
    fn render(&mut self, ui: &mut Ui, ds: &Arc<Dataset>, can_save: bool) -> Option<Next> {
        if ui
            .checkbox(&mut self.enabled, tr("本次启用公开仓库来源"))
            .changed()
        {
            self.clear();
            if !self.enabled {
                self.url.clear();
                self.branch.clear();
                self.keyword.clear();
                self.last_saved = Arc::new(OnceLock::new());
            } else {
                self.branch = "main".into();
            }
        }
        if !self.enabled {
            muted(
                ui,
                tr("默认关闭。开启后仍需手动查询，任务、会话和本机筛选词不会发送。"),
            );
            return None;
        }
        muted(
            ui,
            tr(
                "只读取指定 GitHub 或 GitLab 公开分支，不使用登录凭据。查询会下载该分支的浅副本，关闭来源后清理临时内容。",
            ),
        );
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            let width = ui.available_width();
            changed |= ui
                .add(
                    TextEdit::singleline(&mut self.url)
                        .desired_width((width - 162.).max(180.))
                        .char_limit(512)
                        .hint_text(tr("https://github.com/所有者/仓库")),
                )
                .changed();
            ui.label(tr("分支"));
            changed |= ui
                .add(
                    TextEdit::singleline(&mut self.branch)
                        .desired_width(93.)
                        .char_limit(180)
                        .hint_text("main"),
                )
                .changed();
        });
        if changed {
            self.clear();
        }
        if self.review.is_some() && !self.basis.ptr_eq(&Arc::downgrade(ds)) {
            self.review = None;
            self.confirmed = false;
            self.excerpt.clear();
            self.error = tr("本机技能或读取范围已变化，请重新检视重合情况。").into();
        }
        let source = self.source();
        if !self.url.is_empty()
            && let Err(error) = &source
        {
            ui.colored_label(pal().warn, error.to_string());
        }
        let mut next = None;
        if let Some(id) = self.last_saved.get()
            && let Some(s) = ds.skills.iter().find(|s| {
                s["id"] == *id && s["locations"][0]["scope"] == "草稿" && s["archived"] != true
            })
        {
            ui.horizontal_wrapped(|ui| {
                muted(ui, msg!("已取回 · {}", truncate(title(s), 25)));
                if link(ui, tr("检查草稿文件")) {
                    next = Some(Next::Open(id.clone(), Page::Library));
                }
                if link(ui, tr("用草稿新建实验")) {
                    next = Some(Next::Open(id.clone(), Page::Labs));
                }
            });
        }
        if let Some(job) = &self.worker {
            let label = job.label;
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                muted(ui, label);
                if link(ui, tr("取消读取")) {
                    self.worker = None;
                }
            });
            return next;
        }
        if let Some(progress) = self.saving.upgrade() {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                muted(ui, tr("正在复核远端提交与草稿权限"));
                if link(ui, tr("取消取回")) {
                    progress.stop.store(true, Ordering::Relaxed);
                }
            });
            return next;
        }
        if !self.error.is_empty() {
            ui.colored_label(pal().warn, tr(&self.error));
            muted(ui, tr("本机推荐仍然可用。"));
        }
        if let Some(plan) = &self.review {
            let mut back = false;
            ui.horizontal_wrapped(|ui| {
                back = link(ui, tr("← 返回候选"));
                heading(ui, &truncate(text(&plan.details()["slug"]), 36), 16.);
            });
            if back {
                self.review = None;
                self.confirmed = false;
                self.excerpt.clear();
                return next;
            }
            details::show(ui, plan, &mut self.file, &mut self.excerpt);
            ui.checkbox(
                &mut self.confirmed,
                tr("已核对出处、许可、文件和风险，只保存独立草稿"),
            );
            muted(
                ui,
                tr("确认后重新核对分支并在本机记录出处与摘要。不会安装、运行脚本或调用模型。"),
            );
            if ui
                .add_enabled_ui(can_save && self.confirmed && source.is_ok(), |ui| {
                    primary(ui, tr("确认取回并检查草稿"))
                })
                .inner
            {
                return Some(Next::Retrieve);
            }
            return next;
        }
        if ui
            .add_enabled_ui(source.is_ok(), |ui| {
                outline(
                    ui,
                    if self.catalog.is_some() {
                        tr("重新查询公开仓库")
                    } else {
                        tr("查询公开仓库")
                    },
                )
            })
            .inner
            && let Ok(source) = source
        {
            self.clear();
            self.start(ui.ctx(), tr("正在匿名读取公开分支"), move |stop| {
                Ok(Response::Results(Arc::new(registry::query(&source, stop)?)))
            });
            return next;
        }
        if let Some(catalog) = self.catalog.clone() {
            self.results(ui, catalog, ds);
        }
        next
    }
    fn results(&mut self, ui: &mut Ui, catalog: Arc<Catalog>, ds: &Arc<Dataset>) {
        if ui
            .add(
                TextEdit::singleline(&mut self.keyword)
                    .desired_width(f32::INFINITY)
                    .char_limit(160)
                    .hint_text(tr("仅在本机按名称、说明或目录筛选")),
            )
            .changed()
        {
            self.filtered = catalog.search(&self.keyword);
        }
        let rows = catalog.rows();
        muted(
            ui,
            msg!(
                "匹配 {} / {} 项 · 提交 {}",
                self.filtered.len(),
                rows.len(),
                &catalog.commit()[..10]
            ),
        );
        if catalog.omitted() > 0 {
            ui.colored_label(
                pal().warn,
                msg!(
                    "另有 {} 个入口因路径、大小、敏感内容或数量限制未展示。",
                    catalog.omitted()
                ),
            );
        }
        if self.filtered.is_empty() {
            muted(
                ui,
                if rows.is_empty() {
                    tr("这个分支未发现可安全检视的 SKILL.md。")
                } else {
                    tr("没有匹配项，可尝试更短的词。")
                },
            );
            return;
        }
        let mut chosen = None;
        ScrollArea::vertical()
            .id_salt(("community-results", catalog.commit(), &self.keyword))
            .max_height(234.)
            .auto_shrink([false, true])
            .show_rows(ui, 54., self.filtered.len(), |ui, range| {
                for i in range {
                    let index = self.filtered[i];
                    let row = &rows[index];
                    ui.push_id(index, |ui| {
                        ui.horizontal(|ui| {
                            if outline(ui, tr("检视")) {
                                chosen = Some(index);
                            }
                            ui.vertical(|ui| {
                                ui.set_max_width(ui.available_width());
                                ui.add(Label::new(em(text(&row["slug"]), 15.)).truncate())
                                    .on_hover_text(text(&row["path"]));
                                ui.add(
                                    Label::new(
                                        RichText::new(text(&row["description"]))
                                            .color(pal().muted)
                                            .size(13.),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(text(&row["description"]));
                            });
                        });
                    });
                }
            });
        if let Some(index) = chosen {
            self.basis = Arc::downgrade(ds);
            let data = ds.clone();
            self.start(
                ui.ctx(),
                tr("正在本机分析文件、依赖和能力重合"),
                move |stop| {
                    Ok(Response::Review(Box::new(catalog.inspect(
                        index,
                        &data.skills,
                        stop,
                    )?)))
                },
            );
        }
    }
}
impl App {
    pub(super) fn community_body(&mut self, ui: &mut Ui) {
        let state = &mut self.advice.community;
        state.poll(ui.ctx());
        let response = ui.collapsing(tr("从公开仓库找社区技能"), |ui| {
            state.render(ui, &self.data, self.task.is_none())
        });
        match response.body_returned.flatten() {
            Some(Next::Open(id, page)) => {
                self.go(page);
                self.nav.id = id.clone();
                if page == Page::Library {
                    self.nav.focus = id;
                    self.nav.tab = 1;
                    self.file = "SKILL.md".into();
                }
            }
            Some(Next::Retrieve) => {
                let (Ok(source), Some(plan)) = (state.source(), state.review.take()) else {
                    return;
                };
                let digest = text(&plan.details()["digest"]).to_owned();
                state.confirmed = false;
                state.last_saved = Arc::new(OnceLock::new());
                let last = state.last_saved.clone();
                self.task(tr("取回社区草稿"), move |db, progress| {
                    let id = plan.save(&db, &source, &digest, true, &progress.stop)?;
                    let _ = last.set(id.clone());
                    db.inventory()?;
                    Ok(format!("draft:{id}"))
                });
                if let Some(job) = &self.task {
                    self.advice.community.saving = Arc::downgrade(&job.progress);
                }
            }
            None => {}
        }
    }
}
