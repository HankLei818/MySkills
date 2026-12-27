use super::*;
use myskills::i18n::{msg, tr};

pub(super) fn row(ui: &mut Ui, h: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover())
        .0
}
pub(super) fn hit(ui: &Ui, r: Rect, id: impl std::hash::Hash, label: &str) -> Response {
    let resp = ui.interact(r, ui.make_persistent_id(id), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    if resp.has_focus() {
        ui.painter()
            .rect_stroke(r, 8, Stroke::new(1.5_f32, pal().accent), StrokeKind::Inside);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
pub(super) fn toggle(ui: &Ui, at: Pos2, key: &str, label: &str, on: bool, enabled: bool) -> bool {
    let r = Rect::from_center_size(at, vec2(39., 23.));
    let res = ui.interact(
        r.expand2(vec2(3., 9.)),
        ui.make_persistent_id(("switch", key)),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    res.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, on, label));
    let amount = ui.ctx().animate_bool_responsive(res.id, on);
    let p = ui.painter();
    p.rect_filled(
        r,
        12,
        pal()
            .blend(pal().muted, if enabled { 0.46 } else { 0.20 })
            .lerp_to_gamma(pal().accent, amount),
    );
    let knob = at + vec2(-8. + 16. * amount, 0.);
    p.circle_filled(knob + vec2(0., 1.), 9.2, C::from_black_alpha(28));
    p.circle_filled(knob, 9., C::WHITE.lerp_to_gamma(pal().on, amount));
    if res.has_focus() || enabled && res.hovered() {
        p.rect_stroke(
            r.expand(2.),
            14,
            Stroke::new(1_f32, pal().accent),
            StrokeKind::Outside,
        );
    }
    enabled && res.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
pub(super) fn action_width(p: &Painter, label: &str, icon: bool) -> f32 {
    let text = p.layout_no_wrap(label.into(), FontId::new(14., medium()), pal().text);
    text.size().x + if icon { 40. } else { 16. }
}

pub(super) fn action(
    ui: &Ui,
    r: Rect,
    label: &str,
    id: impl std::hash::Hash,
    ic: Option<Glyph>,
    color: C,
) -> bool {
    let res = hit(ui, r, id, label);
    let p = ui.painter();
    if res.hovered() {
        p.rect_filled(r, 8, pal().hover);
    }
    let center = r.center() + vec2(if ic.is_some() { 10. } else { 0. }, 0.);
    let text = clipped(
        p,
        label,
        FontId::new(14., medium()),
        color,
        (r.width() - if ic.is_some() { 28. } else { 8. }).max(1.),
    );
    let res = if text.elided {
        res.on_hover_text(label)
    } else {
        res
    };
    if let Some(g) = ic {
        glyph(p, center - vec2(text.size().x * 0.5 + 15., 0.), g, color);
    }
    p.galley(center - text.size() * 0.5, text, color);
    res.clicked()
}
// Space from the centre of the status icon to the end of its caption.
pub(super) fn badge_width(p: &Painter, label: &str) -> f32 {
    12. + p
        .layout_no_wrap(label.into(), FontId::proportional(13.), pal().text)
        .size()
        .x
        .ceil()
}

pub(super) fn badge(ui: &Ui, at: Pos2, state: State, label: &str, right: f32) {
    let p = ui.painter();
    let c = match state {
        State::Ready => pal().accent,
        State::Off | State::Missing => pal().muted,
        State::Moved | State::Offline | State::Error => pal().bad,
        _ => pal().warn,
    };
    let stroke = Stroke::new(1.3_f32, c);
    let line = |a, b| {
        p.line_segment([at + a, at + b], stroke);
    };
    match state {
        State::Ready => {
            p.circle_stroke(at, 5.6, stroke);
            line(vec2(-2.7, 0.), vec2(-0.6, 2.1));
            line(vec2(-0.6, 2.1), vec2(3., -2.));
        }
        State::Off => {
            for x in [-2., 2.] {
                line(vec2(x, -3.5), vec2(x, 3.5));
            }
        }
        State::Missing => line(vec2(-4., 0.), vec2(4., 0.)),
        _ => {
            p.rect_stroke(
                Rect::from_center_size(at - vec2(0., 2.), vec2(6., 7.)),
                3,
                stroke,
                StrokeKind::Inside,
            );
            let rect = Rect::from_center_size(at + vec2(0., 2.), vec2(10.5, 7.5));
            p.rect_filled(rect, 1, pal().panel);
            p.rect_stroke(rect, 1, stroke, StrokeKind::Inside);
        }
    }
    if !label.is_empty() {
        let x = at.x + 12.;
        let text = clipped(p, label, FontId::proportional(13.), c, (right - x).max(1.));
        let origin = pos2(x, at.y - text.size().y / 2.);
        if text.elided {
            ui.interact(
                Rect::from_min_size(origin, text.size()),
                ui.id().with(("access-badge", label, at.y.to_bits())),
                Sense::hover(),
            )
            .on_hover_text(label);
        }
        p.galley(origin, text, c);
    }
}
fn thousands(n: usize) -> String {
    if n >= 1000 {
        format!("{},{:03}", thousands(n / 1000), n % 1000)
    } else {
        n.to_string()
    }
}
fn time_range(ui: &Ui, r: Rect, cfg: &mut V) {
    let days = [
        (7, tr("近 7 天")),
        (30, tr("近 30 天")),
        (90, tr("近 90 天")),
        (365, tr("近一年")),
        (-1, tr("全部历史")),
    ];
    let p = ui.painter();
    let title = p.text(
        r.left_center(),
        Align2::LEFT_CENTER,
        tr("读取范围"),
        FontId::proportional(13.),
        pal().muted,
    );
    let left = (title.width() + 12.).max(72.);
    let widths = days.map(|(_, label)| {
        let label = p.layout_no_wrap(label.into(), FontId::new(13., medium()), pal().text);
        (label.size().x + 14.).max(73.6)
    });
    let natural = widths.iter().sum::<f32>();
    let span = natural.min((r.width() - left - 6.).max(1.));
    let box_r = Rect::from_min_size(r.left_top() + vec2(left, 0.), vec2(span + 6., r.height()));
    p.rect_filled(box_r, 10, pal().soft);
    let mut x = box_r.left() + 3.;
    for (i, (n, label)) in days.into_iter().enumerate() {
        let width = widths[i] * span / natural;
        let rect = Rect::from_min_size(
            pos2(x, box_r.top() + 3.),
            vec2(width - 0.6, box_r.height() - 6.),
        );
        x += width;
        let active = cfg["days"] == n;
        let res = hit(ui, rect, ("period", n), label);
        if active {
            p.rect_filled(rect, 7, pal().panel);
            p.rect_stroke(rect, 7, Stroke::new(1_f32, pal().line), StrokeKind::Inside);
        } else if res.hovered() {
            p.rect_filled(rect, 7, pal().hover);
        }
        let color = if active { pal().text } else { pal().muted };
        let text = clipped(
            p,
            label,
            if active {
                FontId::new(13., medium())
            } else {
                FontId::proportional(13.)
            },
            color,
            (width - 6.).max(1.),
        );
        let res = if text.elided {
            res.on_hover_text(label)
        } else {
            res
        };
        p.galley(rect.center() - text.size() * 0.5, text, color);
        if res.clicked() {
            cfg["days"] = json!(n);
        }
    }
}
fn row_status(access: &AccessUi, g: Group, cfg: &V) -> (State, String) {
    if !g.active(cfg) {
        return (
            State::Off,
            if g == Group::Project {
                tr("可选")
            } else {
                tr("已停用")
            }
            .into(),
        );
    }
    if access.error {
        return (State::Error, tr("检查失败").into());
    }
    let Some(report) = &access.report else {
        return (State::Missing, tr("正在检查…").into());
    };
    let mut ready = 0;
    let mut active = 0;
    let mut first_error = None;
    for s in report.sources.iter().filter(|s| g.includes(s)) {
        if !myskills::access::enabled(cfg, &s.id) {
            continue;
        }
        active += 1;
        if s.state == State::Ready {
            ready += 1;
        }
        if s.state.issue() {
            first_error.get_or_insert(s.state);
        }
    }
    match first_error {
        Some(e) if ready == 0 => (e, tr(e.label()).into()),
        Some(_) => (State::Denied, tr("部分可读").into()),
        None if access.checking() => (State::Missing, tr("正在检查…").into()),
        None if active == 0 => (State::Missing, tr("未选择来源").into()),
        None if ready == 0 => (State::Missing, tr("未发现数据").into()),
        None if g == Group::Project => (State::Ready, tr("可读取").into()),
        None => (State::Ready, msg!("{ready} 个来源可读", ready)),
    }
}
fn section_row(ui: &Ui, rect: Rect, g: Group, cfg: &mut V, access: &mut AccessUi) {
    let (ic, c, desc) = match g {
        Group::Skills => (
            Glyph::Layers,
            pal().accent,
            tr("读取技能说明，合并各个 Agent 中的同名技能。"),
        ),
        Group::Logs => (
            Glyph::Rewind,
            pal().blue,
            tr("识别技能使用记录，用于评估表现。"),
        ),
        Group::Project => (
            Glyph::Folder,
            pal().muted,
            if Group::Skills.active(cfg) {
                tr("包括项目内的技能和本地源码库，不读取项目代码。")
            } else {
                tr("开启技能目录后，可在这里添加项目内的技能。")
            },
        ),
    };
    let p = ui.painter();
    let icon = rect.left_center() + vec2(20., 0.);
    p.rect_filled(
        Rect::from_center_size(icon, Vec2::splat(40.)),
        12,
        match g {
            Group::Skills => pal().tint,
            Group::Logs => pal().blend(c, 0.10),
            Group::Project => pal().soft,
        },
    );
    glyph(p, icon, ic, c);
    let caption = if g == Group::Project {
        tr("查看路径")
    } else {
        tr("选择来源")
    };
    let width = action_width(p, caption, false).max(80.);
    let choose = Rect::from_center_size(
        rect.right_center() - vec2(55. + width / 2., 0.),
        vec2(width, 36.),
    );
    let desc = p.layout(
        desc.to_owned(),
        FontId::proportional(14.),
        pal().muted,
        (choose.left() - rect.left() - 64.).max(1.),
    );
    let pos = rect.left_center() + vec2(56., -13. - (desc.size().y - 17.).max(0.) * 0.5);
    let label = p.text(
        pos,
        Align2::LEFT_CENTER,
        g.title(),
        FontId::new(17., medium()),
        pal().text,
    );
    let (state, cap) = row_status(access, g, cfg);
    badge(
        ui,
        label.right_center() + vec2(21., 0.),
        state,
        &cap,
        choose.left() - 8.,
    );
    p.galley(pos + vec2(0., 17.5), desc, pal().muted);
    if action(ui, choose, caption, ("open-sources", g), None, pal().muted) {
        access.popup = Some(Popup::Sources(g))
    }
    let enabled = g != Group::Project || Group::Skills.active(cfg);
    if toggle(
        ui,
        rect.right_center() - vec2(19.5, 0.),
        g.key(),
        &msg!("读取{}", g.title()),
        g.active(cfg),
        enabled,
    ) {
        g.toggle(cfg, &mut access.last_days);
    }
}
pub(super) fn issue_button(ui: &Ui, r: Rect, s: &Source) -> bool {
    let title = source_title(s);
    let status = tr(s.state.label());
    let label = format!("{title} · {status}");
    let res = hit(ui, r, ("fix", &s.id), &label);
    let p = ui.painter();
    if res.hovered() {
        p.rect_filled(r, 7, pal().blend(pal().warn, 0.08));
    }
    let right = r.right() - 22.;
    let at = pos2(
        right - badge_width(p, status).max(84.).min(r.width() * 0.52),
        r.center().y,
    );
    let t = clipped(
        p,
        &title,
        FontId::proportional(13.),
        pal().text,
        (at.x - r.left() - 18.).max(1.),
    );
    p.galley(r.left_center() - vec2(0., t.size().y / 2.), t, pal().text);
    badge(ui, at, s.state, status, right);
    glyph(p, r.right_center() - vec2(8., 0.), Glyph::Next, pal().muted);
    res.on_hover_text(format!("{label}\n{}", s.path.display()))
        .clicked()
}
fn attention(ui: &mut Ui, access: &mut AccessUi, cfg: &V, compact: bool) {
    let Some(report) = access.report.as_ref() else {
        return;
    };
    let issues = report
        .issues()
        .filter(|s| myskills::access::enabled(cfg, &s.id))
        .collect::<Vec<_>>();
    if issues.is_empty() {
        return;
    }
    let n = issues.len();
    let single = compact && n == 1;
    let height = if single {
        48.
    } else {
        51. + 36. * n.min(3) as f32 + if n > 3 { 32. } else { 0. }
    };
    let area = row(ui, height);
    let p = ui.painter();
    p.rect_filled(area, 13, pal().blend(pal().warn, 0.08));
    let r = area.shrink2(vec2(18., 8.));
    let head = Rect::from_min_size(r.min, vec2(r.width(), 32.));
    badge(
        ui,
        head.left_center() + vec2(7., 0.),
        State::Denied,
        "",
        head.right(),
    );
    let heading = p.text(
        head.left_center() + vec2(23., 0.),
        Align2::LEFT_CENTER,
        msg!("{n} 个来源需要处理", n),
        FontId::new(14., medium()),
        pal().warn,
    );
    let recheck = !single
        && action(
            ui,
            Rect::from_center_size(head.right_center() - vec2(45., 0.), vec2(90., 32.)),
            tr("重新检查"),
            "check-again",
            Some(Glyph::Rewind),
            pal().accent,
        );
    for (i, s) in issues.iter().take(3).enumerate() {
        let mut line =
            Rect::from_min_size(r.min + vec2(0., 32. + 36. * i as f32), vec2(r.width(), 36.));
        if single {
            line = head;
            line.min.x = heading.right() + 18.;
        }
        if issue_button(ui, line, s) {
            access.popup = Some(Popup::Repair((*s).clone()));
        }
    }
    if n > 3
        && action(
            ui,
            Rect::from_center_size(r.left_bottom() + vec2(64., -16.), vec2(128., 32.)),
            &msg!("查看全部 {n} 个来源", n),
            "issues",
            None,
            pal().accent,
        )
    {
        access.popup = Some(Popup::Issues);
    }
    ui.add_space(if compact { 10. } else { 17. });
    if recheck {
        access.recheck(cfg);
    }
}

fn summary(ui: &mut Ui, r: Rect, access: &mut AccessUi, cfg: &V) {
    let p = ui.painter();
    p.rect_filled(r, 11, pal().soft);
    let pt = r.left_center() + vec2(25., 0.);
    shield(p, pt, pal().accent);
    let mut x = r.left_center() + vec2(42., 0.);
    let mut part = |t: &str, num: bool| {
        x.x = p
            .text(
                x,
                Align2::LEFT_CENTER,
                t,
                if num {
                    FontId::new(15., medium())
                } else {
                    FontId::proportional(13.)
                },
                if num { pal().accent } else { pal().muted },
            )
            .right()
            + 4.;
    };
    if access.error {
        part(tr("未能完成检查，请重试。"), false);
    } else if let Some(rep) = &access.report
        && !access.checking()
    {
        if rep.skills > 0 || rep.sessions > 0 || rep.sources.iter().any(|s| s.state == State::Ready)
        {
            part(tr("预计索引"), false);
            part(&thousands(rep.skills), true);
            part(tr("个技能、"), false);
            if let Some(n) = rep.cached_sessions {
                part(&thousands(n), true);
                part(tr("条会话"), false);
            } else {
                part(&thousands(rep.sessions), true);
                part(tr("份会话日志"), false);
            }
        } else {
            part(tr("当前未选择可读来源，仍可进入工作台。"), false);
        }
    } else {
        part(tr("正在检查所选目录和会话文件…"), false);
    }
    let caption = if access.error {
        tr("重试")
    } else {
        tr("统计说明")
    };
    let width = action_width(p, caption, false).max(76.);
    if action(
        ui,
        Rect::from_center_size(
            r.right_center() - vec2(width / 2. + 6., 0.),
            vec2(width, 34.),
        ),
        caption,
        "estimate",
        None,
        pal().accent,
    ) {
        if access.error {
            access.recheck(cfg);
        } else {
            access.popup = Some(Popup::Estimate);
        }
    }
}
fn folder_row(ui: &Ui, r: Rect, db: &Store, cfg: &mut V, path: &str, access: &mut AccessUi) {
    let id = format!("folder|{path}");
    let enabled = myskills::access::enabled(cfg, &id);
    let p = ui.painter();
    glyph(
        p,
        r.left_center() + vec2(9., 0.),
        Glyph::Folder,
        pal().muted,
    );
    let t = clipped(
        p,
        &display_path(db, path),
        FontId::proportional(13.),
        pal().text,
        r.width() - 142.,
    );
    p.galley(
        r.left_center() + vec2(34., -11. - t.size().y / 2.),
        t,
        pal().text,
    );
    let s = access.report.as_ref().and_then(|rep| rep.find(&id));
    let pos = r.left_center() + vec2(41., 12.);
    let (status, label) = if !enabled {
        (State::Off, tr("已停用"))
    } else if let Some(s) = s {
        (s.state, tr(s.state.label()))
    } else {
        (State::Missing, tr("待检查"))
    };
    badge(ui, pos, status, label, r.right() - 108.);
    if toggle(
        ui,
        r.right_center() - vec2(70., 0.),
        &id,
        &msg!("读取 {path}", path),
        enabled,
        true,
    ) {
        set_source(cfg, &id, !enabled);
    }
    if action(
        ui,
        Rect::from_center_size(r.right_center() - vec2(17., 0.), Vec2::splat(34.)),
        "×",
        ("forget", path),
        None,
        pal().muted,
    ) {
        access.popup = Some(Popup::Remove(path.to_string()));
    }
}

impl App {
    pub(in crate::ui) fn access_panel(&mut self, ui: &mut Ui) {
        if self.access.scope.is_none() {
            self.request_check();
        }
        let height = ui.ctx().screen_rect().height();
        let compact = self.shell.compact || height <= 750.;
        let cfg = &mut self.settings;
        let state = &mut self.access;
        let short = height <= 710.
            && state
                .report
                .as_ref()
                .is_some_and(|rep| rep.issues().next().is_some());
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            attention(ui, state, cfg, short);
            let pad = if short {
                10.
            } else if compact {
                14.
            } else {
                21.
            };
            let h = if short { 47. } else { 49. };
            let logs = Group::Logs.active(cfg);
            let folders = list(&cfg["roots"]).to_vec();
            let extra = if logs {
                if compact { 48. } else { 54. }
            } else {
                0.
            };
            let total = 3. * (h + 2. * pad) + extra + folders.len() as f32 * 72.;
            let frame = row(ui, total);
            let p = ui.painter();
            p.rect_filled(frame, 15, pal().panel);
            p.rect_stroke(
                frame,
                15,
                Stroke::new(1_f32, pal().line),
                StrokeKind::Inside,
            );
            let outer = frame.shrink2(vec2(22., 0.));
            let mut y = outer.top();
            let separator = |y: f32| {
                p.line_segment(
                    [pos2(outer.left(), y), pos2(outer.right(), y)],
                    Stroke::new(1_f32, pal().line),
                );
            };
            for g in [Group::Skills, Group::Logs, Group::Project] {
                if g != Group::Skills {
                    separator(y);
                }
                let r = Rect::from_min_size(pos2(outer.left(), y + pad), vec2(outer.width(), h));
                section_row(ui, r, g, cfg, state);
                y += h + 2. * pad;
                if g == Group::Logs && logs {
                    y += extra;
                    time_range(
                        ui,
                        Rect::from_min_size(
                            pos2(outer.left() + 56., y - pad - 39.),
                            vec2(outer.width() - 56., 39.),
                        ),
                        cfg,
                    );
                }
            }
            for path in folders {
                separator(y);
                let r = Rect::from_min_size(pos2(outer.left(), y), vec2(outer.width(), 72.));
                folder_row(ui, r, &self.db, cfg, text(&path), state);
                y += 72.;
            }
            let actions = row(ui, if compact { 46. } else { 60. });
            let add = tr("添加目录");
            let help = tr("需要哪些权限？");
            let add_width = action_width(ui.painter(), add, true).min(actions.width() * 0.42);
            let help_width = action_width(ui.painter(), help, true).min(actions.width() * 0.56);
            if action(
                ui,
                Rect::from_center_size(
                    actions.left_center() + vec2(add_width / 2., 0.),
                    vec2(add_width, 36.),
                ),
                add,
                "add-root",
                Some(Glyph::Plus),
                pal().accent,
            ) && let Some(path) = rfd::FileDialog::new()
                .set_title(tr("选择技能目录"))
                .pick_folder()
            {
                state.popup = Some(Popup::Grant {
                    path,
                    previous: None,
                });
            }
            if action(
                ui,
                Rect::from_center_size(
                    actions.right_center() - vec2(help_width / 2., 0.),
                    vec2(help_width, 36.),
                ),
                help,
                "access-help",
                Some(Glyph::Help),
                pal().muted,
            ) {
                state.popup = Some(Popup::Help);
            }
            let r = row(ui, if compact { 47. } else { 59. });
            summary(ui, r, state, cfg);
        });
    }
}

impl App {
    pub(in crate::ui) fn source_health(&self, ui: &mut Ui) {
        let last = &self.data.status;
        if !last["finished"].is_number() {
            return;
        }
        ui.add_space(12.);
        let n = last["retained"].as_u64().unwrap_or_default();
        let faults = last["failures"].as_object().is_some_and(|m| !m.is_empty());
        egui::CollapsingHeader::new(em(
            msg!("来源状态   ·   {} 扫描", shown(&last["finished"])),
            15.,
        ))
        .default_open(n > 0 || faults)
        .show(ui, |ui| {
            muted(
                ui,
                tr("按日志文件统计。主动跳过和空文件单列，旧记录保留到修复或缩小范围。"),
            );
            let mut names = myskills::logreaders::READERS
                .iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>();
            names.extend(
                self.data
                    .skills
                    .iter()
                    .flat_map(|s| list(&s["locations"]))
                    .map(|l| text(&l["agent"]))
                    .filter(|s| !s.is_empty()),
            );
            Grid::new("log-health")
                .min_row_height(27.)
                .spacing(vec2(18., 4.))
                .striped(true)
                .show(ui, |ui| {
                    for title in [
                        tr("来源"),
                        tr("读取状态"),
                        tr("已解析"),
                        tr("跳过"),
                        tr("空"),
                        tr("未知"),
                        tr("损坏"),
                        tr("不可读"),
                        tr("沿用旧版"),
                    ] {
                        muted(ui, title);
                    }
                    ui.end_row();
                    for agent in names {
                        let id = format!("logs|{agent}");
                        let c = &last["coverage"][agent];
                        let label = if !myskills::logreaders::READERS.contains(&agent) {
                            tr("无适配器")
                        } else if !myskills::access::enabled(&self.data.config, &id) {
                            tr("已停用")
                        } else if list(&last["restricted"]).contains(&json!(id)) {
                            tr("受限")
                        } else if list(&last["readable"][&id]).is_empty() {
                            tr("未发现")
                        } else if last["failures"][agent].as_u64().unwrap_or_default() > 0 {
                            tr("需复查")
                        } else {
                            tr("可读取")
                        };
                        ui.label(agent);
                        ui.colored_label(
                            if label == tr("可读取") {
                                pal().accent
                            } else if label == tr("需复查") || label == tr("受限") {
                                pal().warn
                            } else {
                                pal().muted
                            },
                            label,
                        );
                        for key in [
                            "indexed",
                            "skipped",
                            "empty",
                            "unknown",
                            "damaged",
                            "unreadable",
                            "retained",
                        ] {
                            let val = c[key].as_u64().unwrap_or_default();
                            let warn = val > 0 && !matches!(key, "indexed" | "skipped" | "empty");
                            ui.colored_label(
                                if warn { pal().warn } else { pal().text },
                                if c.is_null() {
                                    "—".into()
                                } else {
                                    val.to_string()
                                },
                            );
                        }
                        ui.end_row();
                    }
                });
        });
    }
}
