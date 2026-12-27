use super::*;
use chrono::{Datelike, NaiveDate};
use myskills::i18n::{msg, tr};
mod activity;
mod details;
mod health;
mod priorities;
#[cfg(test)]
mod tests;
use activity::{Day, EventRef, Metric, PERIODS, UNKNOWN, WindowData};
use myskills::lab::database;
use myskills::organize::workbench::Kind;
#[derive(Default)]
pub(super) struct Home {
    pub visible: usize,
    pub archived: usize,
    pub starred: usize,
    pub drafts: usize,
    pub groups: BTreeMap<String, usize>,
    pub failed: Vec<(usize, usize)>,
    pub active: Vec<usize>,
    priorities: priorities::Priorities,
    health: health::Health,
    show_support: bool,
    event_count: usize,
    pub sources: usize,
    windows: Vec<WindowData>,
    days: Vec<Day>,
    period: Option<usize>,
    metric: Metric,
    detail: Option<Detail>,
    pub latest: Option<Experiment>,
}
enum Detail {
    Day(usize),
    Ranks,
    Skill(String, Vec<EventRef>),
    Failures,
}
pub(super) struct Experiment {
    pub id: String,
    pub uid: String,
    pub plan: V,
    pub pairs: V,
}
impl Experiment {
    pub fn name(&self) -> &str {
        match myskills::lab::comparison(&self.plan) {
            "prompt" => tr("Prompt 改写对照"),
            "version" => tr("技能版本对照"),
            _ => tr("技能开关对照"),
        }
    }
    pub fn single_pair(&self) -> Option<&V> {
        let [pair] = list(&self.pairs) else {
            return None;
        };
        (pair["issue"] == "").then_some(pair)
    }
    pub fn result(&self) -> String {
        let pairs = list(&self.pairs);
        if self.plan["workflow"] == true {
            return msg!("普通工作流 · {} 组记录，单独核对", pairs.len());
        }
        let Some(pair) = self.single_pair() else {
            let count = pairs.iter().filter(|p| p["issue"] == "").count();
            return msg!(
                "{} 个 Agent · {} / {} 组对照有效",
                list(&self.plan["agents"]).len(),
                count,
                pairs.len()
            );
        };
        let outcome = |side: &str| match text(&pair[side]["outcome"]) {
            "pass" => tr("通过"),
            "fail" => tr("未通过"),
            "timeout" => tr("超时"),
            _ => tr("待复核"),
        };
        let [a, b] = if self.plan["comparison"] == "prompt" {
            [tr("原稿"), tr("改写")]
        } else {
            myskills::lab::arms(&self.plan)
        };
        msg!(
            "{} · {}{}，{}{} · 1 个用例",
            text(&pair["agent"]),
            a,
            outcome("off"),
            b,
            outcome("on")
        )
    }
}
fn group_count(n: usize) -> String {
    if n >= 1000 {
        format!("{},{:03}", group_count(n / 1000), n % 1000)
    } else {
        n.to_string()
    }
}
impl Home {
    pub fn in_dialog(&self) -> bool {
        self.detail.is_some() || self.health.view.active.is_some()
    }
    pub fn read_lab(&mut self, db: &Store, ds: &Dataset) {
        self.latest = (|| -> Option<Experiment> {
            let sql = database::read(&db.data, Duration::from_millis(30)).ok()??;
            let mut q=sql.prepare("SELECT skill,uid,value,trials FROM lab WHERE kind='plan' AND trials IS NOT NULL ORDER BY rowid DESC LIMIT 50").ok()?;
            let mut rows = q.query([]).ok()?;
            while let Some(row) = rows.next().ok()? {
                let id: String = row.get(0).ok()?;
                if ds.skills.iter().any(|s| s["id"] == id) {
                    let uid: String = row.get(1).ok()?;
                    let Ok(plan) = database::record(&row.get::<_, String>(2).ok()?, &uid, "plan")
                    else {
                        continue;
                    };
                    let Ok(runs) = database::trials(&row.get::<_, String>(3).ok()?, &plan) else {
                        continue;
                    };
                    let mut report = myskills::lab::report(&plan, &runs);
                    return Some(Experiment {
                        id,
                        uid,
                        plan,
                        pairs: report["pairs"].take(),
                    });
                }
            }
            None
        })()
    }
    pub fn refresh(&mut self, ds: &Dataset, db: &Store) {
        self.read_lab(db, ds);
        self.refresh_labels(ds);
        self.activity(ds);
        self.health = health::Health::new(ds, db);
        self.failed = self.health.open_failures();
        self.priorities = priorities::Priorities::new(ds, &self.failed);
    }
    pub(super) fn replace(&mut self, mut ready: Self) {
        ready.metric = self.metric;
        ready.period = self.period;
        ready.health.view = std::mem::take(&mut self.health.view);
        *self = ready;
    }
    pub(super) fn refresh_labels(&mut self, ds: &Dataset) {
        let count = |key: &str| {
            ds.skills
                .iter()
                .filter(|s| match key {
                    "archived" => s["archived"] == true,
                    "starred" => s["archived"] != true && s["starred"] == true,
                    "draft" => {
                        s["archived"] != true
                            && list(&s["locations"]).iter().any(|l| l["scope"] == "草稿")
                    }
                    _ => s["archived"] != true,
                })
                .map(|s| text(&s["slug"]))
                .collect::<HashSet<_>>()
                .len()
        };
        self.visible = count("");
        self.archived = count("archived");
        self.starred = count("starred");
        self.drafts = count("draft");
        self.groups = ds
            .categories
            .keys()
            .map(|id| {
                (
                    id.clone(),
                    ds.skills
                        .iter()
                        .filter(|s| s["category"] == *id && s["archived"] != true)
                        .map(|s| text(&s["slug"]))
                        .collect::<HashSet<_>>()
                        .len(),
                )
            })
            .collect();
    }
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
fn label(p: &Painter, x: f32, y: f32, s: impl AsRef<str>, size: f32, c: C) {
    p.text(
        pos2(x, y),
        Align2::LEFT_CENTER,
        s.as_ref(),
        if size > 13. {
            FontId::new(size, medium())
        } else {
            FontId::proportional(size)
        },
        c,
    );
}
fn hit(ui: &mut Ui, r: Rect, id: impl std::hash::Hash) -> Response {
    let response = ui
        .interact(r, ui.id().with(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if response.has_focus() && !response.hovered() {
        ui.painter().rect_stroke(
            r.expand(2.),
            7,
            Stroke::new(1_f32, pal().accent),
            StrokeKind::Outside,
        );
    }
    response
}

fn caption(ui: &mut Ui, r: Rect, w: &WindowData, metric: Metric, unknown: usize) -> bool {
    let p = ui.painter().clone();
    let basis = if metric == Metric::Active {
        tr("会话最近活动日")
    } else {
        tr("事件发生日")
    };
    let basis = p.text(
        r.left_center(),
        Align2::LEFT_CENTER,
        basis,
        FontId::proportional(12.),
        pal().muted,
    );
    let range = format!(
        "{} – {}",
        w.dates[0].format("%m/%d"),
        w.dates.last().unwrap().format("%m/%d")
    );
    label(
        &p,
        basis.right() + 12.,
        r.center().y,
        range,
        12.,
        pal().muted,
    );
    if unknown == 0 {
        return false;
    }
    let label = msg!("时间未知 {unknown} {}  →", unknown, metric.unit());
    let part = Rect::from_min_max(pos2(r.right() - 132., r.top()), r.max);
    let res = hit(ui, part, "unknown-time");
    res.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
    p.text(
        part.right_center(),
        Align2::RIGHT_CENTER,
        label,
        FontId::proportional(12.),
        pal().accent,
    );
    res.on_hover_text(tr("全部索引中的未知日期记录，未计入所选时段。"))
        .clicked()
}
fn chart(ui: &mut Ui, r: Rect, w: &WindowData, metric: Metric) -> Option<usize> {
    let m = metric as usize;
    let t = pal();
    let p = ui.painter().clone();
    let max = w.series.iter().map(|x| x[m]).max().unwrap_or(0);
    if max == 0 {
        let message = if metric == Metric::Active {
            tr("期间没有带日期的活跃会话")
        } else {
            tr("期间没有带日期的技能事件")
        };
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            message,
            FontId::proportional(14.),
            t.muted,
        );
        return None;
    }
    let unit = ([1, 2, 5, 10, 20, 25, 50, 100, 200, 500, 1000]
        .into_iter()
        .find(|x| x * 4 >= max)
        .unwrap_or(max.div_ceil(4))) as f32;
    for i in 0..5 {
        let y = r.bottom() - r.height() * i as f32 / 4.;
        p.text(
            pos2(r.left() - 13., y),
            Align2::RIGHT_CENTER,
            format!("{}", unit * i as f32),
            FontId::proportional(12.),
            t.muted,
        );
        p.extend(Shape::dashed_line(
            &[pos2(r.left(), y), pos2(r.right(), y)],
            Stroke::new(1_f32, t.line),
            3.,
            2.,
        ));
    }
    let n = w.series.len();
    let dx = r.width() / (n - 1) as f32;
    let xy = |i: usize| {
        pos2(
            r.left() + i as f32 * dx,
            r.bottom() - r.height() * w.series[i][m] as f32 / (unit * 4.),
        )
    };
    let mut curve = vec![xy(0)];
    for i in 1..n {
        let a = xy(i - 1);
        let b = xy(i);
        for k in 1..=20 {
            let f = k as f32 / 20.;
            curve.push(pos2(
                a.x + dx * f,
                a.y + (b.y - a.y) * f * f * (3. - 2. * f),
            ));
        }
    }
    let mut mesh = Mesh::default();
    for (q, &pt) in curve.iter().enumerate() {
        mesh.colored_vertex(
            pt,
            t.sea
                .gamma_multiply(0.03 + 0.24 * (r.bottom() - pt.y) / r.height()),
        );
        mesh.colored_vertex(pos2(pt.x, r.bottom()), t.sea.gamma_multiply(0.02));
        let j = 2 * q as u32;
        if j > 0 {
            mesh.add_triangle(j - 2, j - 1, j);
            mesh.add_triangle(j - 1, j, j + 1);
        }
    }
    p.add(mesh);
    p.add(Shape::line(curve, Stroke::new(2.4_f32, t.sea)));
    for j in 0..6 {
        let k = ((n - 1) * j + 2) / 5;
        let day = w.dates[k];
        p.text(
            pos2(xy(k).x, r.bottom() + 19.),
            Align2::CENTER_CENTER,
            format!("{}/{}", day.month(), day.day()),
            FontId::proportional(12.),
            t.muted,
        );
    }
    let resp = hit(ui, r.expand(6.), "trend");
    let focus = resp
        .hover_pos()
        .map(|v| (((v.x - r.left()) / dx).round() as usize).min(n - 1))
        .or_else(|| {
            if !resp.has_focus() {
                return None;
            }
            let key = resp.id.with((n, m));
            let mut i = ui.data(|d| d.get_temp::<usize>(key)).unwrap_or(n - 1);
            if ui.input_mut(|s| s.consume_key(Modifiers::NONE, Key::ArrowLeft)) {
                i = i.saturating_sub(1);
            }
            if ui.input_mut(|s| s.consume_key(Modifiers::NONE, Key::ArrowRight)) {
                i = (i + 1).min(n - 1);
            }
            ui.data_mut(|d| d.insert_temp(key, i));
            let info = format!("{}  ·  {} {}  ↵", w.dates[i], w.series[i][m], metric.unit());
            p.text(
                r.center_top() + vec2(0., -9.),
                Align2::CENTER_CENTER,
                info,
                FontId::proportional(12.),
                t.accent,
            );
            Some(i)
        });
    let peak = w.series.iter().position(|j| j[m] == max).unwrap_or(0);
    for k in [focus.unwrap_or(peak), n - 1] {
        let pt = xy(k);
        if k != n - 1 || focus == Some(k) {
            p.circle_filled(pt, 9., t.blend(t.sea, 0.13));
        }
        p.circle(pt, 3.6, t.panel, Stroke::new(2_f32, t.sea));
    }
    if let Some(i) = focus {
        let [events, skills, active] = w.series[i];
        if resp
            .on_hover_text(msg!(
                "{}   ·   {events} 条事件   {skills} 个技能   {active} 场活跃会话\n点击查看当天{}",
                w.dates[i],
                events,
                skills,
                active,
                metric.name()
            ))
            .clicked()
        {
            return Some(i);
        }
    }
    None
}
fn entry(ui: &mut Ui, r: Rect, g: Glyph, color: C, name: &str, desc: &str, trailing: &str) -> bool {
    let mut resp = hit(ui, r, ("entry", r.min.x.to_bits(), r.min.y.to_bits()));
    let p = ui.painter();
    let t = pal();
    if resp.hovered() {
        p.rect_filled(r.expand2(vec2(6., 0.)), 9, t.soft);
    }
    let y = r.center().y;
    let x = r.left();
    p.rect_filled(rect(x, y - 17.5, 35., 35.), 9, t.blend(color, 0.11));
    glyph(p, pos2(x + 17.5, y), g, color);
    let tail = p.text(
        pos2(r.right() - 29., y),
        Align2::RIGHT_CENTER,
        trailing,
        FontId::proportional(12.),
        t.muted,
    );
    let available = tail.left() - x - 51.;
    for (s, dy, f, c) in [
        (name, -11., FontId::new(14., medium()), t.text),
        (desc, 12., FontId::proportional(12.), t.muted),
    ] {
        let gal = clipped(p, s, f, c, available.max(1.));
        if gal.elided {
            resp = resp.on_hover_text(s);
        }
        p.galley(pos2(x + 47., y + dy - gal.size().y / 2.), gal, c);
    }
    glyph(p, pos2(r.right() - 9., y), Glyph::Next, t.muted);
    resp.clicked()
}
impl App {
    pub(super) fn open_latest(&mut self) {
        if let Some(e) = &self.home.latest {
            let (id, uid) = (e.id.clone(), e.uid.clone());
            self.go(Page::Labs);
            self.nav.id = id.clone();
            self.lab.open_report(&id, &uid);
        }
    }
    pub(super) fn dashboard(&mut self, ui: &mut Ui) {
        let t = pal();
        let ds = self.data.clone();
        let compact =
            self.shell.compact || ui.available_width() < 960. || ui.available_height() < 720.;
        let pad = if compact { 24. } else { 44. };
        ScrollArea::vertical()
            .id_salt("dashboard")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.workspace_notice(ui, pad);
                let width = (ui.available_width() - 2. * pad).max(580.);
                if ds.sessions.is_empty() && ds.skills.is_empty() {
                    ui.add_space(pad);
                    self.replay_priorities(ui, pad);
                    return;
                }
                let height = if compact { 327. } else { 378. };
                let lead = if compact { 96. } else { 122. };
                let row_h = if compact { 61. } else { 71. };
                let (r, _) = ui.allocate_exact_size(vec2(width + 2. * pad, lead - 12.), Sense::hover());
                let p = ui.painter().clone();
                let x = r.left() + pad;
                let y = r.top() + lead;
                let right = x + width;
                let ranking = p.layout_no_wrap(tr("常用技能").into(), FontId::new(17., medium()), t.text);
                let sessions = p.layout_no_wrap(tr("会话数").into(), FontId::proportional(12.), t.muted);
                // Keep the column heading clear of the count in wider system fonts.
                let rank_width = (width * 0.35).max(25. + ranking.size().x + 12. + sessions.size().x + 26.);
                let split = right - rank_width;
                label(&p, x, y - 76., tr("工作台"), 26., t.text);
                glyph(&p, pos2(x + 7., y - 40.), Glyph::Clock, t.muted);
                let meta = msg!("{} 更新   ·   {} 个技能   ·   {} 场会话   ·   {} 个会话来源", shown(&ds.status["finished"]), self.home.visible, group_count(ds.sessions.len()), self.home.sources);
                label(
                    &p,
                    x + 22.,
                    y - 40.,
                    meta,
                    if width < 760. { 12. } else { 13. },
                    t.muted,
                );
                // This toolbar overlays the heading. A scope here would move the
                // parent cursor back above the scan summary and cover its text.
                let mut actions=ui.new_child(
                    UiBuilder::new()
                        .max_rect(rect(x, y - 95., width, 38.))
                        .layout(Layout::right_to_left(Align::Center)),
                );
                if primary(&mut actions, tr("用 AI 分析")) {
                    self.run_advisor()
                }
                if outline(&mut actions, tr("重新扫描")) {
                    self.scan()
                }
                self.replay_priorities(ui, pad);
                self.health_strip(ui, pad);
                let (r, _) = ui.allocate_exact_size(
                    vec2(width + 2. * pad, height + row_h * 3. + 98.),
                    Sense::hover(),
                );
                let y = r.top();
                let card = rect(x, y, width, height);
                p.rect(
                    card,
                    15,
                    t.panel,
                    Stroke::new(1_f32, t.stroke),
                    StrokeKind::Inside,
                );
                p.vline(split, y..=y + height, Stroke::new(1_f32, t.line));
                let a = x + 26.;
                let b = split + 25.;
                let activity = p.text(
                    pos2(a, y + 39.),
                    Align2::LEFT_CENTER,
                    tr("技能活动"),
                    FontId::new(17., medium()),
                    t.text,
                );
                let help = activity.right_center() + vec2(16., 0.);
                glyph(&p, help, Glyph::Help, t.muted);
                let scope = match ds.config["days"].as_i64() {
                    Some(-1) => tr("全部历史").to_owned(),
                    Some(0) => tr("只读取目录").to_owned(),
                    Some(days) => msg!("近 {days} 天修改的日志", days),
                    None => tr("未知").to_owned(),
                };
                ui.interact(
                    Rect::from_center_size(help, vec2(24., 26.)),
                    ui.id().with("counts"),
                    Sense::hover(),
                )
                .on_hover_text(msg!("扫描范围 · {scope}\n按本地自然日统计，截至上次扫描当天。技能事件包含加载、读取、推断与请求，不代表成功。涉及技能按名称去重，活跃会话统计含技能事件的线程。缺少事件日期的记录单列。", scope));
                let periods = PERIODS.map(|d| msg!("{d} 天", d));
                let period_font = FontId::proportional(12.);
                let button_width = periods.iter().map(|label| {
                    p.layout_no_wrap(label.clone(), period_font.clone(), t.text).size().x + 12.
                }).fold(50., f32::max);
                let bar_width = PERIODS.len() as f32 * button_width + 4.;
                let start = split - 26. - bar_width;
                p.rect_filled(rect(start, y + 24., bar_width, 31.), 9, t.soft);
                let mut period = self.home.period.unwrap_or(1);
                for (i, caption) in periods.into_iter().enumerate() {
                    let part = rect(start + 2. + button_width * i as f32, y + 26., button_width, 27.);
                    let res = hit(ui, part, ("period", PERIODS[i]));
                    if res.clicked() {
                        period = i;
                        self.home.period = Some(i)
                    }
                    if period == i {
                        p.rect(
                            part,
                            7,
                            t.panel,
                            Stroke::new(1_f32, t.line),
                            StrokeKind::Inside,
                        );
                    } else if res.hovered() {
                        p.rect_filled(part, 7, t.hover);
                    }
                    p.text(
                        part.center(),
                        Align2::CENTER_CENTER,
                        caption,
                        period_font.clone(),
                        if period == i { t.text } else { t.muted },
                    );
                }
                let Some(w) = self.home.windows.get(period) else {
                    return;
                };
                for (i, metric) in Metric::ALL.into_iter().enumerate() {
                    let name = metric.name();
                    let step = ((split - a - 16.) / 3.).min(155.);
                    let xx = a + i as f32 * step;
                    let response = hit(ui, rect(xx - 12., y + 63., step, 65.), ("metric", i));
                    if response.clicked() {
                        self.home.metric = metric;
                    }
                    let on = self.home.metric == metric;
                    if on {
                        p.circle_filled(pos2(xx - 9., y + 85.), 3.5, t.sea);
                    }
                    label(
                        &p,
                        xx,
                        y + 84.,
                        name,
                        13.,
                        if on { t.accent } else { t.muted },
                    );
                    label(
                        &p,
                        xx,
                        y + 114.,
                        w.totals[i].to_string(),
                        29.,
                        if on { t.accent } else { t.text },
                    );
                }
                let unknown = self.home.days[UNKNOWN].counts()[self.home.metric as usize];
                if caption(ui,rect(a,y+131.,split-a-24.,24.),w,self.home.metric,unknown) {
                    self.home.detail = Some(Detail::Day(UNKNOWN));
                }
                if let Some(i) = chart(
                    ui,
                    rect(x + 59., y + 175., split - x - 102., height - 229.),
                    w,
                    self.home.metric,
                ) {
                    self.home.detail = Some(Detail::Day(w.start()+i))
                }
                p.galley(pos2(b, y + 39. - ranking.size().y / 2.), ranking, t.text);
                p.galley(pos2(right - 26. - sessions.size().x, y + 39. - sessions.size().y / 2.), sessions, t.muted);
                let scope = tr("按事件发生日 · 会话去重");
                let scope_size = if p.layout_no_wrap(scope.into(), FontId::proportional(12.), t.muted).size().x > right - b - 12. {
                    11.
                } else {
                    12.
                };
                label(&p, b, y + 61., scope, scope_size, t.muted);
                let mut chosen = None;
                for (i, (slug, n)) in w.rank.iter().take(5).enumerate() {
                    let cy = y + 90. + i as f32 * ((height - 124.) / 5.);
                    let area = rect(b - 6., cy - 20., right - b - 12., 40.);
                    let res = hit(ui, area, ("rank", i));
                    if res.hovered() {
                        p.rect_filled(area, 7, t.soft);
                    }
                    tile(&p, rect(b, cy - 16., 32., 32.), slug);
                    let len = right - b - 105.;
                    p.galley(
                        pos2(b + 43., cy - 16.),
                        clipped(&p, slug, FontId::new(13., medium()), t.text, len),
                        t.text,
                    );
                    p.text(
                        pos2(right - 26., cy),
                        Align2::RIGHT_CENTER,
                        n.to_string(),
                        FontId::new(14., medium()),
                        t.text,
                    );
                    for (f, col) in [(1., t.soft), (*n as f32 / w.rank[0].1 as f32, t.sea)] {
                        p.rect_filled(rect(b + 43., cy + 10., len * f, 4.), 2, col);
                    }
                    if res.on_hover_text(msg!("{slug} · 查看这 {n} 场会话中的事件", slug, n)).clicked() {
                        chosen = Some(slug.clone())
                    }
                }
                if w.rank.is_empty() {
                    label(&p, b, y + 93., tr("这段时间没有技能事件"), 13., t.muted);
                } else {
                    label(
                        &p,
                        b,
                        y + height - 35.,
                        msg!("查看全部 {} 个技能  →", w.rank.len()),
                        13.,
                        t.accent,
                    );
                    if hit(ui, rect(b, y + height - 52., 161., 34.), "ranks").clicked() {
                        self.home.detail = Some(Detail::Ranks);
                    }
                }
                if let Some(slug) = chosen {
                    let events = self.home.skill_events(&ds,&slug);
                    self.home.detail = Some(Detail::Skill(slug, events))
                }
                let gap = if compact { 34. } else { 60. };
                let col = (width - gap) / 2.;
                let h = y + height + 43.;
                let section = |ui: &mut Ui, i: usize, name: &str, action: &str, color: C| {
                    let xx = x + (col + gap) * i as f32;
                    let text = p.text(
                        pos2(xx + col - 23., h),
                        Align2::RIGHT_CENTER,
                        action,
                        FontId::proportional(12.),
                        color,
                    );
                    glyph(&p, pos2(xx + col - 8., h), Glyph::Next, color);
                    let title = p.layout(name.into(), FontId::new(17., medium()), t.text, (text.left() - xx - 14.).max(1.));
                    p.galley(pos2(xx, h - title.size().y / 2.), title, t.text);
                    let button = rect(xx, h - 16., col, 32.).with_min_x(text.left() - 8.);
                    hit(ui, button, ("more", i)).clicked()
                };
                if self.setup.after_scan {
                    let info = self.assistant_summary(ui.ctx());
                    let events = self.home.event_count;
                    let default = text(&ds.config["assistant"]);
                    for (i, (name, action)) in [(tr("索引范围"), tr("权限设置")), (tr("分析助手"), tr("助手设置"))]
                        .into_iter()
                        .enumerate()
                    {
                        if section(ui, i, name, action, t.accent) {
                            self.go(Page::Settings);
                            self.nav.tab = if i == 0 { 0 } else { 4 };
                        }
                    }
                    for (j, (g, title, hint, page)) in [
                        (
                            Glyph::Layers,
                            tr("技能目录"),
                            msg!("{} 个技能 · {} 份来源", self.home.visible, ds.skills.len()),
                            Page::Library,
                        ),
                        (
                            Glyph::Rewind,
                            tr("会话记录"),
                            msg!("{} 个来源 · {} 场会话", self.home.sources, group_count(ds.sessions.len())),
                            Page::Replay,
                        ),
                        (
                            Glyph::Chart,
                            tr("技能事件"),
                            msg!("{} 个事件 · {} 场活跃会话", group_count(events), self.home.active.len()),
                            Page::Replay,
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let yy = h + 21. + row_h * j as f32;
                        if j > 0 {
                            p.hline(x..=x + col, yy, Stroke::new(1_f32, t.line));
                            p.hline(x + col + gap..=right, yy, Stroke::new(1_f32, t.line));
                        }
                        if entry(
                            ui,
                            rect(x, yy, col, row_h),
                            g,
                            [t.sea, t.blue, t.violet][j],
                            title,
                            &hint,
                            "",
                        ) {
                            self.go(page);
                            if j == 1 {
                                self.nav.filter.clear()
                            }
                        }
                        let (name, status, color) = info[j];
                        let detail = if default == name {
                            tr("默认助手")
                        } else if name == "FreeHand" {
                            tr("保留本机工具和全局指令")
                        } else {
                            tr("临时会话 · 关闭工具调用")
                        };
                        if entry(
                            ui,
                            rect(x + col + gap, yy, col, row_h),
                            Glyph::Spark,
                            color,
                            name,
                            detail,
                            status,
                        ) {
                            self.go(Page::Settings);
                            self.nav.tab = 4;
                        }
                    }
                    return;
                }
                for (i, (name, action)) in [(tr("待处理"), tr("全部建议")), (tr("继续上次工作"), tr("会话复盘"))]
                    .iter()
                    .enumerate()
                {
                    if section(ui, i, name, action, t.muted) {
                        self.go(if i == 0 { Page::Organize } else { Page::Replay });
                    }
                }
                let item = |i: usize, j: usize| {
                    let xx = x + (col + gap) * i as f32;
                    let yy = h + 21. + row_h * j as f32;
                    if j > 0 {
                        p.hline(xx..=xx + col, yy, Stroke::new(1_f32, t.line));
                    }
                    rect(xx, yy, col, row_h)
                };
                let mut k = 0;
                if let Some(i)=self.next_review {
                    let task=&ds.tasks.items[i];
                    let r=&ds.sessions[task.parts[0].session];
                    let title=msg!("复核任务 · {}", truncate(myskills::i18n::project(text(&r["project"])),18));
                    let desc=msg!("{} 个线程 · {}", task.parts.len(), if task.uncertain{tr("先确认任务归属")}else{tr("核对交付结果和技能职责")});
                    if entry(ui,item(0,k),Glyph::Rewind,t.sea,&title,&desc,""){
                        self.open_task_queue();
                    }
                    k+=1;
                }
                if let Some((title,desc))=self.tracking.next() {
                    if entry(ui,item(0,k),Glyph::Flask,t.accent,&title,&desc,""){
                        self.resume_change();
                    }
                    k+=1;
                }
                for (n, title, desc, ic, c, mode) in [
                    (
                        self.home.failed.len(),
                        "{n} 条失败信号待复核",
                        tr("核对后续读取和加载，再判断交付结果"),
                        Glyph::Wave,
                        t.coral,
                        None,
                    ),
                    (
                        self.home.health.count(Kind::Broken),
                        "{n} 个失效链接",
                        tr("原目录已找不到，逐项查看影响范围"),
                        Glyph::Link,
                        t.warn,
                        Some(0),
                    ),
                    (
                        self.home.health.count(Kind::Identical),
                        "{n} 组内容相同的副本",
                        tr("对照安装位置，选择需要保留的版本"),
                        Glyph::Copy,
                        t.blue,
                        Some(1),
                    ),
                    (
                        self.home.health.count(Kind::Divergent),
                        "{n} 组同名不同版本",
                        tr("先对比内容差异，再选择保留版本"),
                        Glyph::Layers,
                        t.violet,
                        Some(2),
                    ),
                ] {
                    if n == 0 || k == 3 {
                        continue;
                    }
                    let title = myskills::i18n::render(title, &[format_args!("{n}")]);
                    if entry(ui, item(0, k), ic, c, &title, desc, "") {
                        if let Some(index) = mode {
                            self.show_cleanup(index)
                        } else {
                            self.home.detail = Some(Detail::Failures)
                        }
                    }
                    k += 1;
                }
                if k == 0 {
                    label(&p, x, h + 50., tr("当前没有待复核项"), 14., t.muted);
                }
                let mut j = 0;
                if let Some(e) = &self.home.latest {
                    if entry(
                        ui,
                        item(1, j),
                        Glyph::Flask,
                        t.sea,
                        e.name(),
                        &e.result(),
                        "",
                    ) {
                        self.open_latest()
                    }
                    j += 1;
                }
                for i in 0..(3 - j) {
                    let Some(&idx) = self.home.active.get(i) else {
                        break;
                    };
                    let row = &ds.sessions[idx];
                    let desc = msg!("{} · {} 个技能 · {} 轮", text(&row["agent"]), row["stats"].as_object().map_or(0, |v| v.values().filter(|s| myskills::evidence::observed(s)).count()), row["turns"]);
                    let date = details::date(&row["time"]);
                    if entry(
                        ui,
                        item(1, i + j),
                        Glyph::Chat,
                        t.sky,
                        myskills::i18n::project(text(&row["project"])),
                        &desc,
                        date.split_whitespace().last().unwrap_or(""),
                    ) {
                        self.session(text(&row["id"]), "")
                    }
                }
                if j == 0
                    && self.home.active.is_empty()
                    && entry(
                        ui,
                        item(1, 0),
                        Glyph::Settings,
                        t.sky,
                        tr("接入本机会话"),
                        tr("查看数据源或重新扫描"),
                        "",
                    )
                {
                    self.go(Page::Settings);
                    self.nav.tab = 0
                }
            });
        if self.home.health.view.active.is_some() {
            self.health_dialog(ui.ctx())
        } else {
            self.home_dialog(ui.ctx())
        }
    }
}
