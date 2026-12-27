//! Counts are in different units. Each opens the corresponding ordered list
//! from the same snapshot, without opening any transcript on the dashboard.
use super::*;
use myskills::{
    organize::workbench::{self, Item},
    recovery,
    replay_ui::SessionLabels,
};

const KINDS: [Kind; 4] = [
    Kind::Failure,
    Kind::Broken,
    Kind::Identical,
    Kind::Divergent,
];

fn title(kind: Kind) -> &'static str {
    match kind {
        Kind::Failure => tr("待核对失败"),
        Kind::Broken => tr("断链位置"),
        Kind::Identical => tr("相同副本组"),
        Kind::Divergent => tr("同名异版组"),
    }
}

#[derive(Default)]
pub(super) struct View {
    pub(super) active: Option<Kind>,
    kept: bool,
    query: String,
    page: usize,
}

#[derive(Default)]
pub(super) struct Health {
    pub(super) view: View,
    items: Vec<Item>,
    pub(super) retry: Option<EventRef>,
    rows: BTreeMap<(Kind, bool), Vec<usize>>,
    error: Option<String>,
    matches: Option<Vec<usize>>,
    projects: BTreeMap<usize, (usize, usize)>,
}

impl Health {
    pub(super) fn new(ds: &Dataset, db: &Store) -> Self {
        let (items, retry) = workbench::with_retry(ds);
        let mut health = Self {
            items,
            retry,
            ..Default::default()
        };
        if !health.items.is_empty() {
            match recovery::kept(db) {
                Ok(kept) => health.partition(&kept),
                Err(e) => health.error = Some(e.to_string()),
            }
        }
        health
    }

    fn partition(&mut self, kept: &HashSet<String>) {
        self.rows.clear();
        self.matches = None;
        self.projects.clear();
        self.error = None;
        for (i, row) in self.items.iter().enumerate() {
            self.rows
                .entry((row.kind, kept.contains(&row.id)))
                .or_default()
                .push(i);
        }
    }

    fn indices(&self, kind: Kind, kept: bool) -> &[usize] {
        self.rows.get(&(kind, kept)).map_or(&[], Vec::as_slice)
    }

    pub(super) fn count(&self, kind: Kind) -> usize {
        self.indices(kind, false).len()
    }

    pub(super) fn open_failures(&self) -> Vec<EventRef> {
        self.indices(Kind::Failure, false)
            .iter()
            .filter_map(|&i| self.items[i].event)
            .collect()
    }

    fn select(&mut self, kind: Kind) {
        self.matches = None;
        self.projects.clear();
        self.view = View {
            active: Some(kind),
            kept: self.count(kind) == 0 && !self.indices(kind, true).is_empty(),
            ..Default::default()
        };
    }

    fn filter(&mut self, ds: &Dataset, kind: Kind) {
        let query = self.view.query.trim();
        if query.is_empty() || self.matches.is_some() {
            return;
        }
        let needle = query.to_lowercase();
        let matches = |s: &str| s.to_lowercase().contains(&needle);
        let mut projects = BTreeMap::new();
        let mut found = vec![];
        for &i in self.indices(kind, self.view.kept) {
            let item = &self.items[i];
            if matches(&item.slug) || item.agents.iter().any(|s| matches(tr(s))) {
                found.push(i);
            } else if let Some(anchor) = item
                .event
                .into_iter()
                .chain(item.task_events.iter().copied())
                .find(|&(session, _)| {
                    matches(myskills::i18n::project(text(
                        &ds.sessions[session]["project"],
                    )))
                })
            {
                found.push(i);
                projects.insert(i, anchor);
            }
        }
        self.matches = Some(found);
        self.projects = projects;
    }
}

impl Home {
    pub(in crate::ui) fn sync_kept(&mut self, kept: &HashSet<String>) {
        self.health.partition(kept);
    }

    #[cfg(test)]
    pub(in crate::ui) fn health_counts(&self) -> [usize; 4] {
        KINDS.map(|kind| self.health.count(kind))
    }
}

enum Choice {
    Replay(usize, usize),
    Process(usize, String),
    Keep(String, bool),
}

struct Rows<'a> {
    ds: &'a Dataset,
    db: &'a Store,
    labels: SessionLabels<'a>,
    kept: bool,
    busy: bool,
}

impl Rows<'_> {
    fn event_label(&self, (i, j): (usize, usize)) -> String {
        let session = &self.ds.sessions[i];
        let event = &session["events"][j];
        let mut detail = format!(
            "{}  ·  {}  ·  {}",
            myskills::i18n::project(text(&session["project"])),
            self.labels.reference(session),
            details::date(&event["time"])
        );
        if let Some(turn) = event["turn"].as_u64() {
            detail.push_str(&msg!(" · 第 {turn} 轮", turn));
        }
        detail
    }

    fn row(
        &self,
        ui: &mut Ui,
        item: &Item,
        event: Option<(usize, usize)>,
        action: &mut Option<Choice>,
    ) {
        ui.add(Label::new(em(&item.slug, 15.)).truncate())
            .on_hover_text(&item.slug);
        let mut info = item
            .agents
            .iter()
            .map(|s| tr(s).to_owned())
            .collect::<Vec<_>>();
        if item.tasks.len() <= 1 {
            info.push(if item.tasks.is_empty() {
                tr("未关联任务").into()
            } else {
                msg!("关联任务 {}", item.tasks.len())
            });
        }
        if let Some(anchor) = event {
            info.push(self.event_label(anchor));
        }
        muted(ui, info.join("  ·  "));
        if item.task_events.len() > 1 {
            CollapsingHeader::new(msg!("关联任务 {}", item.tasks.len()))
                .id_salt("related")
                .show(ui, |ui| {
                    let id = ui.id().with("page");
                    let mut page = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or_default();
                    let n = item.task_events.len();
                    page = page.min((n - 1) / 12);
                    for &(i, j) in item.task_events.iter().skip(page * 12).take(12) {
                        let name = format!(
                            "{}  ·  {}",
                            text(&self.ds.sessions[i]["agent"]),
                            self.event_label((i, j))
                        );
                        if ui
                            .add(
                                Button::new(RichText::new(&name).color(pal().accent))
                                    .truncate()
                                    .frame(false),
                            )
                            .on_hover_text(&name)
                            .clicked()
                        {
                            *action = Some(Choice::Replay(i, j));
                        }
                    }
                    if n > 12 {
                        cleanup::manage_pages(ui, &mut page, n);
                        ui.data_mut(|d| d.insert_temp(id, page));
                    }
                });
        }
        if let Some((i, j)) = item.location {
            let path = display_path(self.db, text(&self.ds.skills[i]["locations"][j]["path"]));
            ui.add(Label::new(RichText::new(&path).color(pal().muted).size(13.)).truncate())
                .on_hover_text(path);
        }
        ui.horizontal_wrapped(|ui| {
            if let Some((i, j)) = event
                && link(ui, tr("查看原轮次"))
            {
                *action = Some(Choice::Replay(i, j));
            }
            let tab = match item.kind {
                Kind::Failure => None,
                Kind::Broken => Some(0),
                Kind::Identical => Some(1),
                Kind::Divergent => Some(2),
            };
            if !self.kept
                && let Some(tab) = tab
                && link(ui, tr("处理此项"))
            {
                *action = Some(Choice::Process(tab, item.id.clone()));
            }
            let label = if self.kept {
                tr("取消保留")
            } else {
                tr("保留")
            };
            if ui.add_enabled_ui(!self.busy, |ui| link(ui, label)).inner {
                *action = Some(Choice::Keep(item.id.clone(), !self.kept));
            }
        });
    }
}

impl App {
    pub(super) fn health_strip(&mut self, ui: &mut Ui, pad: f32) {
        let health = &mut self.home.health;
        if let Some(error) = &health.error {
            ui.colored_label(pal().warn, format!("{} · {error}", tr("技能健康")));
            return;
        }
        let t = pal();
        let width = ui.available_width();
        let slot = (width - 2. * pad - 24.) / 4.;
        let entries = KINDS.map(|kind| {
            let count = health.count(kind);
            let color = if count == 0 {
                t.muted
            } else {
                match kind {
                    Kind::Failure => t.coral,
                    Kind::Broken => t.warn,
                    Kind::Identical => t.blue,
                    Kind::Divergent => t.violet,
                }
            };
            let number =
                ui.painter()
                    .layout_no_wrap(group_count(count), FontId::new(18., medium()), color);
            let name = ui.painter().layout(
                title(kind).into(),
                FontId::proportional(13.),
                t.text,
                (slot - number.size().x - 33.).max(40.),
            );
            (kind, number, name, color)
        });
        let height = entries
            .iter()
            .map(|(_, _, name, _)| name.size().y + 16.)
            .fold(44., f32::max);
        let (r, _) = ui.allocate_exact_size(vec2(width, height + 10.), Sense::hover());
        for (i, (kind, number, name, color)) in entries.into_iter().enumerate() {
            let bounds = rect(
                r.left() + pad + i as f32 * (slot + 8.),
                r.top(),
                slot,
                height,
            );
            let response = hit(ui, bounds, ("health", kind));
            response.widget_info(|| {
                WidgetInfo::labeled(
                    WidgetType::Button,
                    true,
                    format!("{} {}", title(kind), health.count(kind)),
                )
            });
            let focus = response.hovered() || response.has_focus();
            let p = ui.painter();
            p.rect(
                bounds,
                9,
                if focus { t.blend(color, 0.09) } else { t.panel },
                Stroke::new(1., if focus { color } else { t.stroke }),
                StrokeKind::Inside,
            );
            let x = bounds.left() + 12.;
            let y = bounds.center().y;
            p.galley(
                pos2(x + number.size().x + 9., y - name.size().y / 2.),
                name,
                t.text,
            );
            p.galley(pos2(x, y - number.size().y / 2.), number, color);
            if response.clicked() {
                health.select(kind);
            }
        }
    }

    pub(super) fn health_dialog(&mut self, ctx: &Context) {
        let health = &mut self.home.health;
        let Some(mut active) = health.view.active else {
            return;
        };
        let mut action = None;
        let mut close = false;
        let modal = Modal::new(Id::new("skill-health")).frame(
            Frame::window(&ctx.style())
                .inner_margin(18)
                .corner_radius(14),
        );
        let response = modal.show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 96.).min(800.));
            // egui reuses the previous dialog height. A short empty list must
            // not constrain a later category with an explanation and actions.
            ui.set_max_height((ctx.screen_rect().height() - 96.).max(240.));
            ui.horizontal(|ui| {
                heading(ui, tr("技能健康"), 20.);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = outline(ui, tr("关闭"));
                });
            });
            if let Some(error) = &health.error {
                ui.colored_label(pal().warn, error);
                return;
            }
            ui.horizontal_wrapped(|ui| {
                for kind in KINDS {
                    if tab(
                        ui,
                        &format!("{}  {}", title(kind), health.count(kind)),
                        active == kind,
                    ) {
                        active = kind;
                        health.select(kind);
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                let old = health.view.kept;
                ui.selectable_value(&mut health.view.kept, false, tr("待处理"));
                let retained = health.indices(active, true).len();
                ui.selectable_value(
                    &mut health.view.kept,
                    true,
                    msg!("已保留  {retained}", retained),
                );
                let changed = ui
                    .add(
                        TextEdit::singleline(&mut health.view.query)
                            .desired_width(304.)
                            .hint_text(tr("搜索技能、客户端或项目")),
                    )
                    .changed();
                if old != health.view.kept || changed {
                    health.matches = None;
                    health.projects.clear();
                    health.view.page = 0;
                }
            });
            health.filter(&self.data, active);
            let rows = health.matches.as_deref().unwrap_or_else(|| {
                health
                    .rows
                    .get(&(active, health.view.kept))
                    .map_or(&[], Vec::as_slice)
            });
            if rows.is_empty() {
                muted(
                    ui,
                    if health.matches.is_some() {
                        tr("没有匹配的建议")
                    } else if health.view.kept {
                        tr("还没有保留的建议")
                    } else {
                        tr("该类没有待处理项")
                    },
                );
                return;
            }
            health.view.page = health.view.page.min((rows.len() - 1) / 12);
            let start = health.view.page * 12;
            let page = &rows[start..rows.len().min(start + 12)];
            if active != Kind::Failure && page.iter().any(|&i| health.items[i].event.is_some()) {
                muted(ui, tr("同名记录不能确定实际使用了哪一份。"));
            }
            let footer = if rows.len() > 12 { 44. } else { 0. };
            let room = (ui.available_height() - footer).max(150.);
            ScrollArea::vertical()
                .min_scrolled_height(150.)
                .max_height(room.min(ctx.screen_rect().height() * 0.52))
                .auto_shrink([false, true])
                .id_salt((
                    "health",
                    active,
                    health.view.kept,
                    &health.view.query,
                    start,
                ))
                .show(ui, |ui| {
                    let detail = Rows {
                        ds: &self.data,
                        db: &self.db,
                        labels: SessionLabels {
                            titles: &self.names.titles,
                            widths: &self.threads.widths,
                            skill: None,
                        },
                        kept: health.view.kept,
                        busy: self.task.is_some(),
                    };
                    for &i in page {
                        let item = &health.items[i];
                        ui.separator();
                        let event = health.projects.get(&i).copied().or(item.event);
                        ui.push_id(&item.id, |ui| detail.row(ui, item, event, &mut action));
                    }
                });
            if rows.len() > 12 {
                cleanup::manage_pages(ui, &mut health.view.page, rows.len());
            }
        });
        if close
            || response.should_close()
            || matches!(action, Some(Choice::Process(..) | Choice::Replay(..)))
        {
            health.view.active = None;
        }
        match action {
            Some(Choice::Replay(i, j)) => {
                let ds = self.data.clone();
                let session = &ds.sessions[i];
                self.open_replay_event(
                    text(&session["id"]),
                    text(&session["events"][j]["skill"]),
                    Some(j),
                );
            }
            Some(Choice::Process(tab, id)) => {
                self.show_cleanup(tab);
                self.nav.focus = id;
            }
            Some(Choice::Keep(id, keep)) => {
                let ds = self.data.clone();
                let label = if keep {
                    tr("保留")
                } else {
                    tr("取消保留")
                };
                self.task(label, move |db, _| {
                    db.check_sources(&ds)?;
                    if keep {
                        recovery::keep(&db, &[id])?;
                    } else {
                        recovery::unkeep(&db, &id)?;
                    }
                    Ok(label.into())
                });
            }
            None => (),
        }
    }
}
