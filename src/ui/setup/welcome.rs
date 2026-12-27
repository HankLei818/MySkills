use super::*;
use myskills::i18n::{msg, tr};

fn words(p: &Painter, at: Pos2, label: impl ToString, size: f32, color: C, bold: bool) {
    p.text(
        at,
        Align2::CENTER_CENTER,
        label,
        if bold {
            FontId::new(size, medium())
        } else {
            FontId::proportional(size)
        },
        color,
    );
}

fn hit(ui: &Ui, rect: Rect, label: &str) -> Response {
    let res = ui.interact(rect, ui.make_persistent_id(label), Sense::click());
    res.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    if res.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(3.),
            11,
            Stroke::new(1.6_f32, pal().accent),
            StrokeKind::Outside,
        );
    }
    res.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn button(ui: &Ui, r: Rect, name: &str, main: bool, arrow: bool) -> bool {
    let res = hit(ui, r, name);
    let t = pal();
    let p = ui.painter();
    let color = if main {
        t.on
    } else if res.hovered() {
        t.text
    } else {
        t.muted
    };
    if main || res.hovered() {
        p.rect_filled(
            r,
            if r.height() > 45. { 12 } else { 9 },
            if !main {
                t.hover
            } else if res.hovered() {
                t.accent.lerp_to_gamma(t.text, 0.13)
            } else {
                t.accent
            },
        );
    }
    let shift = if arrow { -12. } else { 0. };
    let font = if r.height() > 45. { 16. } else { 14. };
    words(p, r.center() + vec2(shift, 0.), name, font, color, main);
    if arrow {
        glyph(
            p,
            r.center()
                + vec2(
                    p.layout_no_wrap(name.into(), FontId::new(font, medium()), color)
                        .size()
                        .x
                        * 0.5
                        + 6.,
                    0.,
                ),
            Glyph::Arrow,
            color,
        )
    }
    res.clicked()
}

fn logo(p: &Painter, id: TextureId, center: Pos2, side: f32) {
    p.image(
        id,
        Rect::from_center_size(center, Vec2::splat(side)),
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        C::WHITE,
    );
}

fn shield(p: &Painter, center: Pos2) {
    let at = |x, y| center + vec2(x, y);
    let stroke = Stroke::new(1.4_f32, pal().muted);
    p.add(Shape::closed_line(
        vec![
            at(0., -7.),
            at(6., -4.5),
            at(5.5, 2.),
            at(3., 5.),
            at(0., 7.),
            at(-3., 5.),
            at(-5.5, 2.),
            at(-6., -4.5),
        ],
        stroke,
    ));
    p.add(Shape::line(
        vec![at(-2.7, 0.), at(-0.5, 2.), at(2.8, -2.)],
        stroke,
    ));
}

fn halo(p: &Painter, center: Pos2, r: Vec2) {
    let t = pal();
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, t.bg.lerp_to_gamma(t.tint, 0.62));
    for i in 0..=72 {
        let a = i as f32 * std::f32::consts::TAU / 72.;
        mesh.colored_vertex(center + vec2(a.cos() * r.x, a.sin() * r.y), t.bg);
        if i > 0 {
            mesh.add_triangle(0, i, i + 1)
        }
    }
    p.add(mesh);
    for i in -26..=26 {
        for j in -12..=12 {
            let d = vec2(i as f32 * 17., j as f32 * 17.);
            let alpha = 1. - (d / vec2(450., 215.)).length_sq();
            if alpha > 0. {
                p.circle_filled(center + d, 0.82, t.accent.gamma_multiply(alpha * 0.20));
            }
        }
    }
}

fn motif(ui: &Ui, brand: TextureId, center: Pos2, s: f32) {
    let p = ui.painter();
    let t = pal();
    halo(p, center, vec2(625., 400.) * s);
    let a = |x, y| center + vec2(x, y) * s;
    let time = ui.input(|i| i.time) as f32;
    for (i, (x, y, g, c)) in [
        (-210., -81., Glyph::Folder, t.blue),
        (-289., 0., Glyph::Grid, t.text),
        (-210., 81., Glyph::Layers, t.violet),
        (210., -81., Glyph::Wave, t.sea),
        (289., 0., Glyph::Chart, t.blue),
        (210., 81., Glyph::Spark, t.violet),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = if i < 3 { -1. } else { 1. };
        let end = a(x, y);
        let curve = egui::epaint::CubicBezierShape::from_points_stroke(
            [
                a(50. * dir, y * 0.23),
                a(155. * dir, y * 0.23),
                a(x - 105. * dir, y),
                end,
            ],
            false,
            C::TRANSPARENT,
            Stroke::new(1.5_f32, t.bg.lerp_to_gamma(t.sea, 0.39)),
        );
        let phase = (time / 4.6 + i as f32 * 0.178).fract();
        let pt = curve.sample(if i < 3 { 1. - phase } else { phase });
        p.add(curve);
        p.circle_filled(pt, 3. * s, t.sea);
        let rect = Rect::from_center_size(end, Vec2::splat(52. * s));
        for j in 1..=5 {
            p.rect_filled(
                rect.translate(vec2(0., j as f32)).expand(j as f32 * 1.1),
                15,
                C::from_black_alpha(2),
            );
        }
        p.rect(
            rect,
            14,
            t.panel,
            Stroke::new(1_f32, t.line),
            StrokeKind::Inside,
        );
        if i == 1 {
            let stroke = Stroke::new(1.7_f32, c);
            p.rect_stroke(
                Rect::from_center_size(end, vec2(21., 17.)),
                3,
                stroke,
                StrokeKind::Inside,
            );
            p.add(Shape::line(
                vec![
                    end + vec2(-6., -3.),
                    end + vec2(-3., 0.),
                    end + vec2(-6., 3.),
                ],
                stroke,
            ));
            p.line_segment([end + vec2(0., 3.), end + vec2(5., 3.)], stroke);
        } else {
            glyph(p, end, g, c)
        }
    }
    for (n, strength) in [(174., 0.12), (148., 0.22)] {
        p.rect_stroke(
            Rect::from_center_size(center, Vec2::splat(n * s)),
            (n * s * 0.32) as u8,
            Stroke::new(1_f32, t.sea.gamma_multiply(strength)),
            StrokeKind::Inside,
        );
    }
    let side = s * 121.;
    for i in 1..=10 {
        p.rect_filled(
            Rect::from_center_size(
                center + vec2(0., s * i as f32 * 0.95),
                Vec2::splat(side + i as f32 * 1.8),
            ),
            (side * 0.3) as u8,
            C::from_rgba_unmultiplied(5, 43, 30, 3),
        );
    }
    logo(p, brand, center, side);
    if ui.input(|i| i.focused) {
        ui.ctx().request_repaint_after(Duration::from_millis(33))
    }
}

impl App {
    pub(super) fn guide_top(&mut self, ui: &Ui) {
        let r = ui.max_rect();
        let y = r.top() + if r.height() <= 800. { 28. } else { 35. };
        #[cfg(target_os = "macos")]
        let inset = {
            let bar = mac_menu::titlebar(ui.ctx());
            mac_menu::titlebar_space(ui, bar.y);
            bar.x + 40.
        };
        #[cfg(not(target_os = "macos"))]
        let inset = 42.;
        let left = pos2(r.left() + inset, y);
        let p = ui.painter();
        logo(p, self.brand.id(), left, 31.);
        let label = p.text(
            left + vec2(24., 0.),
            Align2::LEFT_CENTER,
            "MySkills",
            FontId::new(18., medium()),
            pal().text,
        );
        p.text(
            label.right_center() + vec2(8., 1.),
            Align2::LEFT_CENTER,
            env!("CARGO_PKG_VERSION"),
            FontId::proportional(12.),
            pal().muted,
        );
        let center = pos2(r.right() - 44., y);
        let toggle = hit(
            ui,
            Rect::from_center_size(center, Vec2::splat(38.)),
            tr("切换深浅主题"),
        );
        if toggle.hovered() {
            p.rect_filled(toggle.rect, 9, pal().hover);
        }
        glyph(
            p,
            center,
            if self.shell.dark(ui.ctx()) {
                Glyph::Sun
            } else {
                Glyph::Moon
            },
            pal().muted,
        );
        if toggle.on_hover_text(tr("切换深浅主题")).clicked() {
            self.switch_theme(ui.ctx())
        }
    }
    pub(super) fn welcome(&mut self, ui: &mut Ui) {
        let r = ui.max_rect();
        let center = r.center();
        let h = r.height();
        let s = (h * 0.88 / 700.).min(1.04);
        let logo_at = center - vec2(0., (h * 0.175).min(166.));
        let restoring = self.setup.first() && self.snapshots.open;
        // Paint the opaque halo before all header actions, including recovery.
        if !restoring {
            motif(ui, self.brand.id(), logo_at, s);
        }
        self.guide_top(ui);
        let top = r.top() + if r.height() <= 800. { 28. } else { 35. };
        let inset = if self.setup.first() { 400. } else { 166. };
        let picker = Rect::from_center_size(pos2(r.right() - inset, top), vec2(188., 38.));
        let mut language = ui.new_child(
            UiBuilder::new()
                .max_rect(picker)
                .layout(Layout::left_to_right(Align::Center)),
        );
        self.language_picker(&mut language);
        if self.setup.first() {
            let area = Rect::from_center_size(pos2(r.right() - 183., top), vec2(216., 36.));
            let label = if restoring {
                tr("返回引导")
            } else {
                tr("从快照恢复")
            };
            if button(ui, area, label, false, false) && !self.snapshots.busy() {
                self.snapshots.open = !restoring;
                ui.ctx().request_repaint();
            }
            if restoring {
                let mut content = r.shrink2(vec2(40., 80.));
                content = Rect::from_center_size(
                    content.center(),
                    vec2(content.width().min(690.), content.height()),
                );
                ui.scope_builder(UiBuilder::new().max_rect(content), |ui| {
                    ui.spacing_mut().item_spacing = vec2(10., 9.);
                    ScrollArea::vertical().show(ui, |ui| {
                        heading(ui, tr("从快照恢复"), 26.);
                        muted(ui, tr("恢复之前无需授权任何新来源，完成后可在新窗口核对。"));
                        ui.add_space(14.);
                        self.snapshots.recovery_panel(ui, &self.db.home);
                    });
                });
                return;
            }
        }
        let y = logo_at.y + 122. * s + (h * 0.04).clamp(22., 44.) + 27.;
        let at = |dy| pos2(center.x, y + dy);
        words(
            ui.painter(),
            at(0.),
            tr("欢迎使用 MySkills"),
            (r.width() * 0.035).clamp(34., 41.),
            pal().text,
            true,
        );
        words(
            ui.painter(),
            at(51.),
            tr("查看每轮提问、技能调用和回答，找到需要重试的地方。"),
            16.,
            pal().muted,
            false,
        );
        let dy = if h < 760. { 109. } else { 131. };
        if self.setup.first() {
            let width = ((r.width() - 84.) / 2.).clamp(160., 270.);
            let x = (width + 16.) / 2.;
            let area = |dx, dy, h| Rect::from_center_size(at(dy) + vec2(dx, 0.), vec2(width, h));
            let sample = area(-x, dy, 49.);
            ui.painter().rect(
                sample,
                12.,
                pal().panel,
                Stroke::new(1., pal().line),
                StrokeKind::Inside,
            );
            if button(ui, sample, tr("先体验示例"), false, false) {
                self.open_sample();
            }
            if button(ui, area(x, dy, 49.), tr("复盘我的会话"), true, true) {
                self.connect_session_source();
            }
            if button(
                ui,
                area(-x, dy + 53., 38.),
                tr("先看看工作台"),
                false,
                false,
            ) {
                self.skip_guide();
            }
            if button(ui, area(x, dy + 53., 38.), tr("自定义设置"), false, false) {
                self.prepare_edit(true);
                self.setup.stage = Some(Stage::Read);
            }
        } else {
            if button(
                ui,
                Rect::from_center_size(at(dy), vec2(258., 49.)),
                tr("检查当前设置"),
                true,
                true,
            ) {
                self.prepare_edit(true);
                self.setup.stage = Some(Stage::Read);
            }
            if button(
                ui,
                Rect::from_center_size(at(dy + 54.), vec2(258., 43.)),
                tr("返回设置"),
                false,
                false,
            ) {
                self.skip_guide();
            }
        }
        let foot = pos2(center.x, r.bottom() - 38.);
        let label = tr("仅在本机建立索引，随时可调整读取范围");
        let width = ui
            .painter()
            .layout_no_wrap(label.into(), FontId::proportional(13.), pal().muted)
            .size()
            .x;
        let resp = hit(
            ui,
            Rect::from_center_size(foot, vec2(width + 48., 40.)),
            label,
        );
        shield(ui.painter(), foot - vec2(width / 2. + 6., 0.));
        words(
            ui.painter(),
            foot + vec2(12., 0.),
            label,
            13.,
            if resp.hovered() {
                pal().accent
            } else {
                pal().muted
            },
            false,
        );
        if resp.clicked() {
            self.setup.prompt = Some(Prompt::Privacy)
        }
    }
    fn steps(&mut self, ui: &Ui, at: Pos2, stage: Stage) {
        let active = if stage == Stage::Read { 1 } else { 2 };
        let t = pal();
        let titles = [tr("欢迎"), tr("读取范围"), tr("分析助手")];
        let widths = titles.map(|title| {
            31. + ui
                .painter()
                .layout_no_wrap(title.into(), FontId::new(13., medium()), t.text)
                .size()
                .x
        });
        let gap = 78.;
        let mut x = -(widths.iter().sum::<f32>() + gap * 2.) / 2.;
        for (i, (title, w)) in titles.into_iter().zip(widths).enumerate() {
            let pt = at + vec2(x + 12., 0.);
            let p = ui.painter();
            if i < active {
                p.circle_filled(pt, 11.5, t.tint);
                p.add(Shape::line(
                    vec![pt + vec2(-4., 0.), pt + vec2(-1., 3.), pt + vec2(4., -3.)],
                    Stroke::new(1.6_f32, t.accent),
                ));
                if hit(
                    ui,
                    Rect::from_center_size(at + vec2(x + w / 2., 0.), vec2(w, 36.)),
                    title,
                )
                .clicked()
                {
                    self.setup.stage = Some(if i == 0 { Stage::Welcome } else { Stage::Read });
                }
            } else {
                if i == active {
                    p.circle_filled(pt, 11.5, t.accent);
                } else {
                    p.circle_stroke(pt, 11., Stroke::new(1_f32, t.stroke));
                }
                words(
                    p,
                    pt,
                    i + 1,
                    12.,
                    if i == active { t.on } else { t.muted },
                    true,
                );
            }
            p.text(
                pt + vec2(19., 0.),
                Align2::LEFT_CENTER,
                title,
                FontId::new(
                    13.,
                    if i == active {
                        medium()
                    } else {
                        FontFamily::Proportional
                    },
                ),
                if i == active { t.accent } else { t.muted },
            );
            if i < 2 {
                p.hline(
                    (at.x + x + w + 15.)..=(at.x + x + w + gap - 15.),
                    at.y,
                    Stroke::new(1_f32, t.line),
                );
            }
            x += w + gap;
        }
    }
    pub(super) fn guide_page(&mut self, ui: &mut Ui, stage: Stage) {
        self.guide_top(ui);
        let r = ui.max_rect();
        let read = stage == Stage::Read;
        let compact = r.height() <= 800.;
        let h = if compact { 56. } else { 70. };
        let x = r.center().x;
        let content = Rect::from_min_max(
            pos2(x - 395., r.top() + h),
            pos2(x + 395., r.bottom() - h - 8.),
        );
        let issues = self
            .access
            .report
            .as_ref()
            .map_or(0, |r| r.issues().count());
        let short = r.height() <= 710. && issues > 0 && read;
        ui.scope_builder(UiBuilder::new().max_rect(content),|ui|{
            ScrollArea::vertical().id_salt(("setup",read)).auto_shrink([false,false]).show(ui,|ui|{
                let top=if compact{0.}else if r.height()<=870.||issues>0{12.}else{26.};
                ui.add_space(top);
                let rect=ui.allocate_exact_size(vec2(ui.available_width(),32.),Sense::hover()).0;
                self.steps(ui,rect.center(),stage);
                ui.add_space(if compact{16.}else{30.});
                heading(ui,if read{tr("选择允许读取的数据")}else{tr("连接你的 Agent")},27.);
                if !short{
                    ui.add_space(8.);
                    paragraph(ui,if read{tr("只检查你选择的目录。即使部分目录无法访问，也能继续使用。")}else{tr("沿用本机登录，无需填写 API 密钥。选择助手不会自动发起分析。")},14.,23.);
                }
                ui.add_space(if compact{16.}else{24.});
                if read{self.access_panel(ui)}else{
                    self.guide_agents(ui,false);
                    ui.add_space(14.);
                    ui.horizontal(|ui|{
                        let r=ui.allocate_exact_size(vec2(26.,22.),Sense::hover()).0;
                        shield(ui.painter(),r.center()-vec2(4.,0.));
                        muted(ui,tr("只有你确认发起分析后，才会将所选内容交给助手。模型服务可能在云端运行。"));
                    });
                }
                ui.add_space(10.);
            });
        });
        let y = content.bottom();
        let bar = |dx, w| Rect::from_center_size(pos2(x + dx, (y + r.bottom()) / 2.), vec2(w, 42.));
        ui.painter()
            .hline(r.x_range(), y, Stroke::new(1_f32, pal().line));
        if button(ui, bar(-321., 148.), tr("上一步"), false, false) {
            self.setup.stage = Some(if read { Stage::Welcome } else { Stage::Read });
        }
        glyph(
            ui.painter(),
            bar(-321., 148.).left_center() + vec2(4., 0.),
            Glyph::Back,
            pal().muted,
        );
        if (!self.setup.first() || read)
            && button(
                ui,
                bar(90., 165.),
                if self.setup.first() {
                    tr("稍后设置")
                } else {
                    tr("取消设置")
                },
                false,
                false,
            )
        {
            self.skip_guide()
        }
        let label = if read {
            tr("下一步")
        } else if self.no_input() {
            tr("暂不扫描")
        } else if issues > 0 {
            tr("扫描可用来源")
        } else if self.setup.first() {
            tr("开始扫描")
        } else {
            tr("保存并扫描")
        };
        if button(ui, bar(292., 206.), label, true, read) {
            if read {
                self.setup.stage = Some(Stage::Agents)
            } else {
                self.save_scope()
            }
        }
    }

    pub(super) fn scan_page(&mut self, ui: &Ui) {
        self.guide_top(ui);
        let Some(task) = self.task.as_ref() else {
            return;
        };
        let p = &task.progress;
        let total = p.total.load(Ordering::Acquire);
        let done = p.done.load(Ordering::Acquire);
        let paused = p.paused.load(Ordering::Acquire);
        let commit = p.committing.load(Ordering::Acquire);
        let stopping = p.stop.load(Ordering::Acquire);
        let percent = 100 * done / total.max(1);
        let t = pal();
        let paint = ui.painter();
        let at = |dy| ui.max_rect().center() + vec2(0., dy);
        let center = at(-120.);
        logo(paint, self.brand.id(), center, 68.);
        paint.circle_stroke(center, 49., Stroke::new(3_f32, t.tint));
        let start = if paused {
            0.
        } else {
            ui.input(|i| i.time) as f32 * 4.
        };
        paint.add(Shape::line(
            (0..28)
                .map(|i| center + Vec2::angled(start + i as f32 * 0.06) * 49.)
                .collect(),
            Stroke::new(3_f32, t.accent),
        ));
        let title = if stopping {
            tr("正在取消扫描")
        } else if commit {
            tr("正在更新索引")
        } else if paused {
            tr("扫描已暂停")
        } else if total == 0 {
            tr("正在检查读取范围")
        } else {
            tr("正在统计会话")
        };
        words(paint, at(-25.), title, 27., t.text, true);
        let line = if total == 0 {
            tr("正在整理技能目录").to_string()
        } else {
            msg!("已处理 {done} / {total} 份会话文件", done, total)
        };
        words(paint, at(17.), line, 14., t.muted, false);
        let meter = Rect::from_center_size(at(65.) - vec2(26., 0.), vec2(374., 7.));
        paint.rect_filled(meter, 4, t.line);
        if percent > 0 {
            paint.rect_filled(
                Rect::from_min_size(meter.min, vec2(meter.width() * percent as f32 / 100., 7.)),
                4,
                t.accent,
            );
        }
        words(
            paint,
            at(65.) + vec2(196., 0.),
            format!("{percent}%"),
            13.,
            t.text,
            true,
        );
        if !commit && !stopping {
            if button(
                ui,
                Rect::from_center_size(at(129.) - vec2(96., 0.), vec2(174., 42.)),
                tr("取消扫描"),
                false,
                false,
            ) {
                self.setup.clicked_pause = paused;
                p.paused.store(true, Ordering::Release);
                self.setup.prompt = Some(Prompt::CancelScan);
            }
            if button(
                ui,
                Rect::from_center_size(at(129.) + vec2(96., 0.), vec2(174., 42.)),
                if paused {
                    tr("继续扫描")
                } else {
                    tr("暂停")
                },
                true,
                false,
            ) {
                p.paused.store(!paused, Ordering::Release);
            }
        }
        words(
            paint,
            at(191.),
            tr("仅在本机建立索引，不调用分析助手"),
            13.,
            t.muted,
            false,
        );
        if !paused {
            ui.ctx().request_repaint_after(Duration::from_millis(32));
        }
    }
}
