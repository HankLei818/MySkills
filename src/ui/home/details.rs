use super::*;
use myskills::evidence;
use myskills::i18n::{msg, tr};

enum Action {
    Session(usize, Option<usize>),
    Open(String),
    Evidence(String),
    Ranks,
}

pub(super) fn date(time: &V) -> String {
    if evidence::day(time).is_some() {
        shown(time)
    } else {
        tr("时间未知").into()
    }
}

fn evidence_kind(event: &V) -> &'static str {
    match text(&event["kind"]) {
        _ if event["failed"] == true => tr("请求失败"),
        "loaded" => tr("明确加载"),
        "read" => tr("读取入口"),
        "inferred" => tr("推断读取"),
        "requested" => tr("仅有请求"),
        _ => tr("未知证据"),
    }
}

// Render visible rows only. The coordinate, not the skill and turn alone,
// identifies a specific repeated read when opening replay.
fn events(ui: &mut Ui, ds: &Dataset, items: &[EventRef], action: &mut Option<Action>) {
    if items.is_empty() {
        muted(ui, tr("当天没有技能事件。"));
        return;
    }
    ScrollArea::vertical()
        .id_salt("home-events")
        .max_height(ui.available_height())
        .show_rows(ui, 52., items.len(), |ui, range| {
            for &(i, j) in &items[range] {
                let row = &ds.sessions[i];
                let event = &row["events"][j];
                let (r, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 52.), Sense::click());
                let slug = text(&event["skill"]);
                if response.hovered() || response.has_focus() {
                    ui.painter().rect_filled(r, 7, pal().soft);
                }
                let title = clipped(
                    ui.painter(),
                    slug,
                    FontId::new(14., medium()),
                    pal().accent,
                    r.width() - 135.,
                );
                ui.painter()
                    .galley(r.min + vec2(6., 4.), title, pal().accent);
                let mut info = format!("{} · {}", text(&row["agent"]), evidence_kind(event));
                if let Some(turn) = event["turn"].as_u64() {
                    info.push_str(&msg!(" · 第 {turn} 轮", turn));
                }
                if let Some(line) = event["line"].as_u64() {
                    info.push_str(&msg!(" · 第 {line} 行", line));
                }
                if let Some(project) = row["project"].as_str() {
                    info.push_str(&format!(" · {project}"));
                }
                let sub = clipped(
                    ui.painter(),
                    &info,
                    FontId::proportional(13.),
                    pal().muted,
                    r.width() - 12.,
                );
                ui.painter().galley(r.min + vec2(6., 28.), sub, pal().muted);
                ui.painter().text(
                    r.right_top() + vec2(-6., 14.),
                    Align2::RIGHT_CENTER,
                    date(&event["time"]),
                    FontId::proportional(13.),
                    pal().muted,
                );
                response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, slug));
                if response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(format!("{slug}\n{info} · {}", evidence::model(row, event)))
                    .clicked()
                {
                    *action = Some(Action::Session(i, Some(j)));
                }
            }
        });
}

impl App {
    pub(super) fn home_dialog(&mut self, ctx: &Context) {
        let Some(detail) = &self.home.detail else {
            return;
        };
        let ds = self.data.clone();
        let home = &self.home;
        let w = &home.windows[home.period.unwrap_or(1)];
        let basis = |d: usize| {
            if d == UNKNOWN {
                tr("时间未知").to_owned()
            } else {
                w.dates[d - w.start()].to_string()
            }
        };
        let mut action = None;
        let mut close = false;
        let res = Modal::new(Id::new("activity-detail")).show(ctx, |ui| {
            ui.set_width(540.);
            ui.set_max_height(ctx.screen_rect().height() - 56.);
            let title = match detail {
                Detail::Day(d) => msg!("{}的{}", basis(*d), home.metric.name()),
                Detail::Ranks => msg!("近 {} 天常用技能", w.dates.len()),
                Detail::Skill(_, _) => tr("技能事件明细").into(),
                Detail::Failures => tr("待复核的失败信号").into(),
            };
            ui.horizontal(|ui| {
                heading(ui, &title, 20.);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = outline(ui, tr("关闭"));
                    if matches!(detail, Detail::Skill(..)) && link(ui, tr("全部排行")) {
                        action = Some(Action::Ranks);
                    }
                });
            });
            ui.add_space(6.);
            let height = ctx.screen_rect().height() * 0.56;
            ui.set_max_height(height + 52.);
            match detail {
                Detail::Ranks => {
                    muted(
                        ui,
                        tr("按事件发生日筛选。重复读取按会话去重，点击名称查看技能。"),
                    );
                    ScrollArea::vertical()
                        .id_salt("home-rank")
                        .max_height(height)
                        .show_rows(ui, 33., w.rank.len(), |ui, range| {
                            for (slug, n) in &w.rank[range] {
                                ui.allocate_ui_with_layout(
                                    vec2(ui.available_width(), 33.),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        let name = msg!("{slug}    ·    {n} 场会话", slug, n);
                                        let button = Button::new(
                                            RichText::new(&name).color(pal().accent).size(14.),
                                        )
                                        .frame(false)
                                        .truncate();
                                        if ui
                                            .add_sized(
                                                vec2(ui.available_width() - 115., 30.),
                                                button,
                                            )
                                            .on_hover_text(&name)
                                            .clicked()
                                        {
                                            action = Some(Action::Open(slug.clone()));
                                        }
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if link(ui, tr("查看事件")) {
                                                    action = Some(Action::Evidence(slug.clone()));
                                                }
                                            },
                                        );
                                    },
                                );
                            }
                        });
                }
                Detail::Day(d) if home.metric == Metric::Active => {
                    let rows = &home.days[*d].active;
                    muted(
                        ui,
                        msg!(
                            "{} 场有技能记录的会话。活动日期仅用于定位线程。",
                            rows.len()
                        ),
                    );
                    ScrollArea::vertical()
                        .id_salt(("home-activity", d))
                        .max_height(height)
                        .show_rows(ui, 32., rows.len(), |ui, range| {
                            for &i in &rows[range] {
                                let r = &ds.sessions[i];
                                let source = match text(&r["activitySource"]) {
                                    "mtime" => tr("文件修改时间"),
                                    "created" => tr("创建时间"),
                                    "event" => tr("末次活动"),
                                    _ => tr("时间来源未知"),
                                };
                                let name = format!(
                                    "{}    {} · {} · {source}",
                                    date(&r["time"]),
                                    text(&r["agent"]),
                                    myskills::i18n::project(text(&r["project"]))
                                );
                                let button =
                                    Button::new(RichText::new(&name).color(pal().accent).size(14.))
                                        .frame(false)
                                        .truncate();
                                if ui
                                    .add_sized(vec2(ui.available_width(), 32.), button)
                                    .on_hover_text(name)
                                    .clicked()
                                {
                                    action = Some(Action::Session(i, None));
                                }
                            }
                        });
                }
                Detail::Day(d) => {
                    let day = &home.days[*d];
                    let scope = if *d == UNKNOWN {
                        tr("全部索引，未计入趋势")
                    } else {
                        tr("按本地发生日")
                    };
                    muted(
                        ui,
                        msg!(
                            "{} 条事件 · {} 个技能 · {scope}",
                            day.events.len(),
                            day.counts()[1],
                            scope
                        ),
                    );
                    events(ui, &ds, &day.events, &mut action);
                }
                Detail::Skill(slug, rows) => {
                    let n = w
                        .rank
                        .iter()
                        .find(|(s, _)| s == slug)
                        .map_or(0, |(_, n)| *n);
                    ui.horizontal(|ui| {
                        if link(ui, &truncate(slug, 22)) {
                            action = Some(Action::Open(slug.clone()));
                        }
                        muted(
                            ui,
                            msg!(
                                "近 {} 天 · {n} 场会话 · {} 条事件",
                                w.dates.len(),
                                n,
                                rows.len()
                            ),
                        );
                    });
                    events(ui, &ds, rows, &mut action);
                }
                Detail::Failures => {
                    muted(
                        ui,
                        msg!(
                            "全部索引 · {} 条请求失败信号。交付结果另行复核。",
                            home.failed.len()
                        ),
                    );
                    events(ui, &ds, &home.failed, &mut action);
                }
            }
        });
        if close || res.should_close() || action.is_some() {
            self.home.detail = None;
        }
        match action {
            Some(Action::Ranks) => self.home.detail = Some(Detail::Ranks),
            Some(Action::Open(slug)) => self.open_skill(&slug, Page::Library),
            Some(Action::Evidence(slug)) => {
                let events = self.home.skill_events(&ds, &slug);
                self.home.detail = Some(Detail::Skill(slug, events));
            }
            Some(Action::Session(i, event)) => {
                let row = &ds.sessions[i];
                let sid = text(&row["id"]);
                let slug = event.map_or("", |j| text(&row["events"][j]["skill"]));
                self.session(sid, slug);
                if let Some(j) = event {
                    self.replay.focus_index(sid, j);
                }
            }
            None => (),
        }
    }
}
