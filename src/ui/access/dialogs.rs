use super::panel::{action, action_width, badge, badge_width, hit, issue_button, row, toggle};
use super::*;
use myskills::i18n::{msg, tr};

fn source_block(
    ui: &mut Ui,
    db: &Store,
    title: &str,
    path: &Path,
    state: Option<State>,
    extra: &str,
) {
    Frame::new()
        .fill(pal().soft)
        .corner_radius(12)
        .inner_margin(14)
        .show(ui, |ui| {
            let r = row(ui, 42.);
            let p = ui.painter();
            let icon = r.left_center() + vec2(17.5, 0.);
            p.rect_filled(
                Rect::from_center_size(icon, Vec2::splat(35.)),
                9,
                pal().tint,
            );
            glyph(p, icon, Glyph::Folder, pal().accent);
            let at = r.left_center() + vec2(46., 0.);
            let state = state.unwrap_or(State::Missing);
            let caption = if extra.is_empty() {
                tr(state.label())
            } else {
                extra
            };
            let width = badge_width(p, caption).max(83.).min(r.width() * 0.5);
            let status = r.right_center() - vec2(width, 10.);
            let text = clipped(
                p,
                title,
                FontId::new(14., medium()),
                pal().text,
                (status.x - at.x - 18.).max(1.),
            );
            p.galley(at - vec2(0., 10. + text.size().y / 2.), text, pal().text);
            badge(ui, status, state, caption, r.right());
            let label = display_path(db, &path.to_string_lossy());
            let g = clipped(
                p,
                &label,
                FontId::proportional(13.),
                pal().muted,
                r.width() - 50.,
            );
            p.galley(at + vec2(0., 12. - g.size().y / 2.), g, pal().muted);
            let click = hit(ui, r, "copy-path", tr("复制目录路径"));
            if click
                .on_hover_text(format!(
                    "{title} · {caption}\n{}",
                    msg!("{label}\n点击复制完整路径", label)
                ))
                .clicked()
            {
                ui.ctx().copy_text(path.display().to_string());
            }
        });
    ui.add_space(6.);
}
fn permission_text(write: bool) -> (&'static str, &'static str) {
    if cfg!(target_os = "macos") {
        (
            if write {
                tr("在访达中选中目标，打开「显示简介 → 共享与权限」，确认当前账户可读写。")
            } else {
                tr("在访达中选中文件夹，打开「显示简介 → 共享与权限」，确认当前账户有读取权限。")
            },
            tr(
                "若「系统设置 → 隐私与安全性 → 文件与文件夹」中列有 MySkills，检查对应位置的开关。普通目录无需完全磁盘访问权限。",
            ),
        )
    } else if cfg!(windows) {
        (
            if write {
                tr(
                    "在文件资源管理器中打开目标文件和目录的「属性 → 安全」，确认当前账户的写入权限。",
                )
            } else {
                tr(
                    "在文件资源管理器中右键单击文件夹，打开「属性 → 安全」，确认当前用户可以列出文件夹内容并读取文件。",
                )
            },
            tr("桌面应用可能不会出现在「文件系统」隐私列表中。请先检查该文件夹的权限。"),
        )
    } else {
        (
            if write {
                tr("在文件管理器的「属性 → 权限」中确认当前用户可以写入目标文件和所在目录。")
            } else {
                tr(
                    "在文件管理器的「属性 → 权限」中确认当前用户可以进入上级目录、列出该目录并读取文件。",
                )
            },
            tr("只需检查指定目录和文件的访问权限，无需以管理员身份启动 MySkills。"),
        )
    }
}

fn issue_text(s: State) -> (&'static str, &'static str) {
    match s {
        State::Lost => (
            tr("恢复文件夹访问"),
            tr("之前的访问权限已撤销。可重新选择此目录，或检查权限后再试。"),
        ),
        State::Denied => (tr("无法读取文件夹"), permission_text(false).0),
        State::Moved => (
            tr("找不到原来的文件夹"),
            tr("文件夹可能改名或移到了别处。请选择正确位置，或移回原处后再检查。"),
        ),
        State::Offline => (
            tr("等待设备重新连接"),
            tr("请连接外置硬盘或网络共享，在文件管理器里确认能打开该目录后再试。"),
        ),
        State::Policy => (
            tr("访问受组织策略限制"),
            tr("请联系设备管理员，申请读取这个目录。管理员允许后再检查，也可以先停用此来源。"),
        ),
        _ => (
            tr("暂时无法读取"),
            tr("请确认能正常打开该目录中的文件。如果文件正在同步，请等同步完成后再试。"),
        ),
    }
}
fn describe(ui: &mut Ui, t: &str) {
    ui.add(
        Label::new(
            RichText::new(t)
                .size(14.)
                .line_height(Some(23.))
                .color(pal().text),
        )
        .wrap(),
    );
}
fn footnote(ui: &mut Ui, t: &str) {
    ui.add_space(1.);
    ui.separator();
    paragraph(ui, t, 13., 21.);
}
fn popup_title(popup: &Popup) -> String {
    match popup {
        Popup::Help => tr("需要哪些权限？").into(),
        Popup::Estimate => tr("如何计算预计数量").into(),
        Popup::Sources(g) => msg!("{}范围", g.title()),
        Popup::Issues => tr("需要处理的来源").into(),
        Popup::Write(_) => tr("这项操作需要写入权限").into(),
        Popup::Repair(s) => issue_text(s.state).0.into(),
        Popup::Remove(_) => tr("移除目录？").into(),
        Popup::Grant { .. } => tr("允许读取这个文件夹？").into(),
    }
}
fn instructions(ui: &mut Ui) {
    for (title, desc) in [
        (
            tr("浏览与统计"),
            tr("只需读取选中的目录和文件。能正常读取时，无需额外授权。"),
        ),
        (
            tr("修改与清理"),
            tr("编辑、移动或清理时需要目标位置的写入权限。只有读取权限也能查看技能。"),
        ),
        (
            tr("分析与同步"),
            tr(
                "本机 Agent 可能连接云端模型，仓库同步需要独立授权。扫描不会调用模型，也不会上传会话。",
            ),
        ),
    ] {
        heading(ui, title, 16.);
        paragraph(ui, desc, 14., 22.);
        ui.add_space(4.);
    }
    if cfg!(target_os = "macos") {
        footnote(ui, tr("首次启动不会要求完全磁盘访问权限。"));
    }
}

fn source_row(ui: &mut Ui, src: &Source, group: Group, db: &Store, cfg: &mut V) -> Option<Popup> {
    let r = row(ui, 71.);
    let p = ui.painter();
    let key = &src.id;
    let project = group == Group::Project;
    let enabled = if project {
        Group::Skills.active(cfg)
    } else {
        group.active(cfg) && (key != "skills|源码库" || Group::Project.active(cfg))
    };
    let selected = if project {
        group.active(cfg)
    } else {
        exclusion(key).is_some_and(|(k, n)| !list(&cfg[k]).iter().any(|x| x == n))
    };
    let on = myskills::access::enabled(cfg, key);
    let at = r.left_center() + vec2(14., 0.);
    if project {
        glyph(p, at, Glyph::Folder, pal().muted);
    } else {
        agent_badge(p, at, &src.name);
    }
    let label = if project {
        tr("本机项目库")
    } else {
        &src.name
    };
    let title = at + vec2(24., -11.);
    let state = if on { src.state } else { State::Off };
    let caption = if key == "skills|源码库" && !enabled {
        tr("项目未开启")
    } else if on && state == State::Off {
        tr("待检查")
    } else {
        tr(state.label())
    };
    let width = if state.issue() {
        action_width(p, caption, false)
    } else {
        badge_width(p, caption)
    }
    .max(82.)
    .min(r.width() * 0.46);
    let right = r.right() - 56.;
    let action_at = pos2(right - width, r.center().y);
    let click = Rect::from_min_max(
        pos2(title.x, r.top() + 9.),
        pos2(action_at.x - 18., r.bottom() - 9.),
    );
    let text = clipped(
        p,
        label,
        FontId::new(14., medium()),
        pal().text,
        click.width(),
    );
    let short_title = text.elided;
    p.galley(title - vec2(0., text.size().y / 2.), text, pal().text);
    let mut hint = display_path(db, &src.path.to_string_lossy());
    if src.paths.len() > 1 {
        hint = msg!("{} 处 · {hint}", src.paths.len(), hint);
    }
    let g = clipped(
        p,
        &hint,
        FontId::proportional(12.5),
        pal().muted,
        click.width(),
    );
    p.galley(title + vec2(0., 24. - g.size().y / 2.), g, pal().muted);
    let select = hit(ui, click, ("paths", key), tr("复制目录路径"));
    let paths = || {
        src.paths
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    };
    if select
        .on_hover_ui(|ui| {
            ui.set_max_width(470.);
            if short_title {
                ui.label(label);
            }
            ui.label(tr("点击复制完整路径"));
            for path in src.paths.iter().take(6) {
                muted(ui, display_path(db, &path.to_string_lossy()));
            }
            if src.paths.len() > 6 {
                muted(ui, msg!("另有 {} 处", src.paths.len() - 6));
            }
        })
        .clicked()
    {
        ui.ctx().copy_text(paths());
    }
    if state.issue() {
        if action(
            ui,
            Rect::from_center_size(action_at + vec2(width / 2., 0.), vec2(width, 36.)),
            caption,
            ("repair", key),
            None,
            pal().warn,
        ) {
            return Some(Popup::Repair(src.clone()));
        }
    } else {
        badge(ui, action_at, state, caption, right);
    }
    if toggle(
        ui,
        r.right_center() - vec2(20., 0.),
        key,
        &msg!("读取 {}", source_title(src)),
        selected,
        enabled,
    ) {
        set_source(cfg, key, !selected);
    }
    p.line_segment(
        [r.left_bottom(), r.right_bottom()],
        Stroke::new(1_f32, pal().line),
    );
    None
}
fn source_list(
    ui: &mut Ui,
    db: &Store,
    cfg: &mut V,
    state: &mut AccessUi,
    g: Group,
) -> Option<Popup> {
    let project = g == Group::Project;
    paragraph(
        ui,
        if project {
            tr("只识别项目中的技能目录。可通过「添加目录」选择其他位置。")
        } else {
            tr("按来源控制本次读取，已停用的目录将跳过。")
        },
        14.,
        23.,
    );
    if !project {
        let r = row(ui, 50.);
        ui.painter().rect_filled(r, 11, pal().soft);
        let title = msg!("读取{}", g.title());
        ui.painter().text(
            r.left_center() + vec2(14., 0.),
            Align2::LEFT_CENTER,
            &title,
            FontId::new(14., medium()),
            pal().text,
        );
        if toggle(
            ui,
            r.right_center() - vec2(34., 0.),
            g.key(),
            &title,
            g.active(cfg),
            true,
        ) {
            g.toggle(cfg, &mut state.last_days);
        }
    }
    let Some(report) = &state.report else {
        ui.spinner();
        return None;
    };
    let mut next = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        for src in report.sources.iter().filter(|s| g.includes(s)) {
            if let Some(popup) = source_row(ui, src, g, db, cfg) {
                next = Some(popup);
            }
        }
    });
    let hint = if project && !Group::Skills.active(cfg) {
        tr("请先在读取范围中开启技能目录。")
    } else {
        tr("未发现表示没有找到相应目录，无需额外授权。点击路径可复制全部位置。")
    };
    paragraph(ui, hint, 13., 21.);
    next
}

fn choose_again(s: &Source) -> Option<PathBuf> {
    let mut pick = rfd::FileDialog::new().set_title(tr("重新选择来源目录"));
    if let Some(dir) = s.path.parent() {
        pick = pick.set_directory(dir);
    }
    pick.pick_folder()
}
fn write_status(path: &Path) -> &'static str {
    let Ok(meta) = path.symlink_metadata() else {
        return tr("未找到目标，请检查文件位置");
    };
    if meta.is_symlink() {
        return tr("该位置为链接，请先核对原始目录");
    }
    if meta.is_file() {
        return if std::fs::OpenOptions::new().write(true).open(path).is_ok() {
            tr("当前可写，请重新确认原操作")
        } else {
            tr("仍无法写入，请检查共享与访问权限")
        };
    }
    #[cfg(unix)]
    if meta.is_dir() {
        return if std::process::Command::new("/bin/test")
            .arg("-w")
            .arg(path)
            .status()
            .is_ok_and(|s| s.success())
        {
            tr("目录写入检查通过，请重新确认原操作")
        } else {
            tr("目录仍无法写入，请检查访问权限")
        };
    }
    if meta.permissions().readonly() {
        tr("目标目前为只读")
    } else {
        tr("已检查目标属性，请在原操作中确认写入权限")
    }
}

impl App {
    pub(in crate::ui) fn access_modal(&mut self, ctx: &Context) -> bool {
        let Some(which) = self.access.popup.take() else {
            return false;
        };
        let mut next = None;
        let mut close = false;
        let drawer = matches!(which, Popup::Sources(_));
        let title = popup_title(&which);
        let id = Id::new(("access-modal", &title));
        let dialog = if drawer {
            Modal::new(id).area(Modal::default_area(id).anchor(Align2::RIGHT_CENTER, Vec2::ZERO))
        } else {
            Modal::new(id)
        };
        let result = dialog
            .backdrop_color(if pal().bg == myskills::palette::DARK.bg {
                C::from_black_alpha(130)
            } else {
                C::from_rgba_unmultiplied(8, 29, 22, 68)
            })
            .frame(
                Frame::window(&ctx.style())
                    .inner_margin(Margin::symmetric(24, 18))
                    .corner_radius(if drawer { 0 } else { 18 }),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 10.;
                ui.set_width((ctx.screen_rect().width() - 78.).min(if drawer {
                    515.
                } else {
                    486.
                }));
                let h = ctx.screen_rect().height() - if drawer { 38. } else { 84. };
                if drawer {
                    ui.set_height(h);
                } else {
                    ui.set_max_height(h);
                }
                ui.horizontal(|ui| {
                    ui.set_height(38.);
                    heading(ui, &title, 20.);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let res = ui.add(
                            Button::new(RichText::new("×").size(21.).color(pal().muted))
                                .min_size(Vec2::splat(36.))
                                .frame(false),
                        );
                        close |= res.on_hover_text(tr("关闭（Esc）")).clicked();
                    });
                });
                ScrollArea::vertical()
                    .id_salt(id)
                    .max_height((h - 122.).max(80.))
                    .auto_shrink([false, !drawer])
                    .show(ui, |ui| {
                        next = self.access_body(ui, &which);
                    });
                ui.separator();
                let (done, target) = self.access_footer(ui, &which);
                close |= done;
                next = target.or(next.take());
            });
        if !close && !result.should_close() {
            self.access.popup = next.or(Some(which));
        }
        true
    }
    fn access_body(&mut self, ui: &mut Ui, which: &Popup) -> Option<Popup> {
        let mut next = None;
        match which {
            Popup::Help => instructions(ui),
            Popup::Estimate => {
                describe(
                    ui,
                    tr(
                        "技能按已索引的名称合并，新发现的技能按目录名预估。会话按日志文件的最后修改时间筛选。",
                    ),
                );
                paragraph(
                    ui,
                    tr(
                        "检查阶段不解析会话内容。已有匹配的索引时，显示去重会话数。否则显示待扫描的日志文件数。实际数量以扫描后的去重结果为准。",
                    ),
                    14.,
                    23.,
                );
            }
            Popup::Sources(g) => {
                next = source_list(ui, &self.db, &mut self.settings, &mut self.access, *g)
            }
            Popup::Issues => {
                if let Some(report) = &self.access.report {
                    for src in report.issues() {
                        let r = row(ui, 39.);
                        if issue_button(ui, r, src) {
                            next = Some(Popup::Repair(src.clone()));
                        }
                    }
                }
            }
            Popup::Grant { path, .. } => {
                source_block(
                    ui,
                    &self.db,
                    &path.file_name().unwrap_or_default().to_string_lossy(),
                    path,
                    None,
                    tr("仅读取"),
                );
                describe(
                    ui,
                    tr(
                        "MySkills 将在此目录中查找技能定义和来源。本次只读取文件，不会改动原始内容。",
                    ),
                );
                footnote(ui, tr("可在「权限与数据源」中随时停止读取。"));
            }
            Popup::Remove(path) => {
                describe(
                    ui,
                    &msg!(
                        "下次扫描将跳过 {}，保留磁盘中的所有文件。",
                        display_path(&self.db, path)
                    ),
                );
            }
            Popup::Repair(src) => {
                source_block(
                    ui,
                    &self.db,
                    &source_title(src),
                    &src.path,
                    Some(src.state),
                    "",
                );
                describe(ui, issue_text(src.state).1);
                if src.state == State::Lost {
                    paragraph(ui, permission_text(false).0, 13., 21.);
                }
                if matches!(src.state, State::Denied | State::Lost) {
                    paragraph(ui, permission_text(false).1, 13., 21.);
                }
                footnote(ui, tr("也可以停用这个来源，继续读取其他已授权目录。"));
            }
            Popup::Write(path) => {
                source_block(
                    ui,
                    &self.db,
                    tr("目标位置"),
                    path,
                    Some(State::Denied),
                    tr("写入受限"),
                );
                describe(
                    ui,
                    tr("浏览和统计仍可使用。恢复写入权限后，保存、移动或卸载仍需再次确认。"),
                );
                paragraph(ui, permission_text(true).0, 13., 21.);
                footnote(ui, tr("重新检查仅核对访问权限，不会重试上次操作。"));
            }
        }
        next
    }
    fn access_footer(&mut self, ui: &mut Ui, which: &Popup) -> (bool, Option<Popup>) {
        let mut next = None;
        let mut close = false;
        ui.horizontal(|ui| {
            match which {
                Popup::Repair(s) if link(ui, tr("停用此来源")) => {
                    set_source(&mut self.settings, &s.id, false);
                    self.note(tr("已从本次读取范围中排除，可随时重新开启"));
                    close = true;
                }
                Popup::Grant { .. } => close |= link(ui, tr("取消")),
                _ => {}
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| match which {
                Popup::Sources(_) => close |= primary(ui, tr("完成")),
                Popup::Remove(path) => {
                    if primary(ui, tr("移除来源")) {
                        forget_folder(&mut self.settings, path);
                        close = true;
                    }
                    close |= outline(ui, tr("取消"));
                }
                Popup::Grant { path, previous } => {
                    if primary(ui, tr("允许读取")) {
                        match register_folder(
                            &self.db,
                            &mut self.settings,
                            path,
                            previous.as_deref(),
                        ) {
                            Ok(()) => self.request_check(),
                            Err(e) => self.note(e.to_string()),
                        }
                        close = true;
                    }
                    close |= outline(ui, tr("不允许"));
                }
                Popup::Repair(src) => {
                    if primary(ui, tr("重新检查")) {
                        self.access.recheck(&self.settings);
                        close = true;
                    }
                    if !matches!(src.state, State::Policy | State::Offline)
                        && outline(ui, tr("重新选择"))
                        && let Some(path) = choose_again(src)
                    {
                        if let Some(p) = src.id.strip_prefix("folder|") {
                            next = Some(Popup::Grant {
                                path,
                                previous: Some(p.to_owned()),
                            });
                        } else {
                            if src.path == path
                                || src.path.canonicalize().is_ok_and(|cur| cur == path)
                            {
                                self.access.recheck(&self.settings);
                            } else {
                                self.note(tr(
                                    "请选择原来源目录。其他技能位置可通过「添加目录」登记。",
                                ));
                            }
                            close = true;
                        }
                    }
                }
                Popup::Write(path) => {
                    if primary(ui, tr("重新检查")) {
                        self.note(write_status(path));
                        close = true;
                    }
                    close |= outline(ui, tr("保持只读"));
                }
                _ => close |= primary(ui, tr("知道了")),
            });
        });
        (close, next)
    }
}
