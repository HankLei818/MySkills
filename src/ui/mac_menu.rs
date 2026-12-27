//! AppKit owns the menu. Keep window state and all workspace changes in the
//! same egui event loop as toolbar clicks, including during sheet dismissal.
use super::*;
use myskills::i18n::{self, Locale};
use std::{
    cell::RefCell,
    ffi::{CStr, CString, c_char, c_int},
};

unsafe extern "C" {
    fn ms_menu_begin(invoke: extern "C" fn(usize, *const c_char));
    fn ms_menu_group(title: *const c_char, role: c_int);
    fn ms_menu_item(
        title: *const c_char,
        shortcut: *const c_char,
        selector: *const c_char,
        index: c_int,
    );
    fn ms_menu_commit();
    fn ms_menu_state(enabled: u64, checked: u64);
    fn ms_window_controls(width: *mut f32, height: *mut f32);
    fn ms_titlebar_click();
}

/// Reserve space for the native buttons before the first key-window event too.
pub(super) fn titlebar(ctx: &Context) -> Vec2 {
    let mut size = vec2(88., 52.);
    if MENU.with_borrow(Option::is_some) {
        // SAFETY: the menu is installed only on the AppKit thread. Both
        // output pointers are valid for this synchronous call.
        unsafe { ms_window_controls(&mut size.x, &mut size.y) };
    }
    (size / ctx.zoom_factor()).max(vec2(64., 36.))
}

/// Only the space left between the controls belongs to the window.
pub(super) fn titlebar_space(ui: &Ui, height: f32) {
    let rect = Rect::from_x_y_ranges(ui.available_rect_before_wrap().x_range(), 0.0..=height);
    if rect.is_positive()
        && ui
            .interact(rect, ui.id().with("titlebar"), Sense::CLICK)
            .clicked()
        && MENU.with_borrow(Option::is_some)
    {
        // SAFETY: the menu is installed only on the AppKit thread.
        unsafe { ms_titlebar_click() };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    System(&'static str),
    Quit,
    Page(Page),
    NewDraft,
    Scan,
    Index,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Find,
    Search,
    Back,
    Forward,
    Sidebar,
    Dark,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    Shortcuts,
    Guide,
    Report,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Presentation {
    language: Locale,
    mini: bool,
    fullscreen: bool,
}

type Item = (&'static str, &'static str, Command);
type Group = (&'static str, c_int, Vec<Item>);

fn groups(view: Presentation) -> [Group; 6] {
    use super::Page as Screen;
    use Command::*;
    let sep = ("", "", System("separator"));
    let file = if view.language == Locale::Zh {
        "文件"
    } else {
        tr("文件菜单")
    };
    [
        (
            "MySkills",
            0,
            vec![
                (
                    tr("关于 MySkills"),
                    "",
                    System("orderFrontStandardAboutPanel:"),
                ),
                sep,
                (tr("设置…"), ",", Page(Screen::Settings)),
                sep,
                (tr("服务"), "", System("services")),
                sep,
                (tr("隐藏 MySkills"), "h", System("hide:")),
                (tr("隐藏其他"), "~h", System("hideOtherApplications:")),
                (tr("全部显示"), "", System("unhideAllApplications:")),
                sep,
                (tr("退出 MySkills"), "q", Quit),
            ],
        ),
        (
            file,
            0,
            vec![
                (tr("新建技能草稿…"), "n", NewDraft),
                (tr("重新扫描"), "r", Scan),
                (tr("索引详情…"), "", Index),
                sep,
                (tr("关闭窗口"), "w", System("performClose:")),
            ],
        ),
        (
            tr("编辑"),
            0,
            vec![
                (tr("撤销"), "z", Undo),
                (tr("重做"), "$z", Redo),
                sep,
                (tr("剪切"), "x", Cut),
                (tr("复制"), "c", Copy),
                (tr("粘贴"), "v", Paste),
                (tr("全选"), "a", SelectAll),
                sep,
                (tr("查找…"), "f", Find),
                (tr("全局搜索…"), "k", Search),
            ],
        ),
        (
            tr("视图"),
            0,
            vec![
                (tr("工作台"), "$h", Page(Screen::Home)),
                (tr("技能库"), "1", Page(Screen::Library)),
                (tr("会话复盘"), "2", Page(Screen::Replay)),
                (tr("跨端对比"), "3", Page(Screen::Compare)),
                sep,
                (tr("后退"), "[", Back),
                (tr("前进"), "]", Forward),
                sep,
                (
                    tr(if view.mini {
                        "显示侧栏"
                    } else {
                        "隐藏侧栏"
                    }),
                    "~s",
                    Sidebar,
                ),
                (tr("深色模式"), "", Dark),
                sep,
                (tr("放大"), "=", ZoomIn),
                (tr("缩小"), "-", ZoomOut),
                (tr("实际大小"), "0", ResetZoom),
                sep,
                (
                    tr(if view.fullscreen {
                        "退出全屏幕"
                    } else {
                        "进入全屏幕"
                    }),
                    "^f",
                    System("toggleFullScreen:"),
                ),
            ],
        ),
        (
            tr("窗口"),
            1,
            vec![
                (tr("最小化"), "m", System("performMiniaturize:")),
                (tr("缩放"), "", System("performZoom:")),
                sep,
                (tr("前置全部窗口"), "", System("arrangeInFront:")),
            ],
        ),
        (
            tr("帮助"),
            2,
            vec![
                (tr("MySkills 使用手册"), "", Guide),
                (tr("键盘快捷键"), "/", Shortcuts),
                sep,
                (tr("反馈问题…"), "", Report),
            ],
        ),
    ]
}

struct Menu {
    presentation: Presentation,
    commands: Vec<Command>,
    pending: Vec<(Command, String)>,
    enabled: u64,
    checked: u64,
    ctx: Context,
}

thread_local! {
    static MENU: RefCell<Option<Menu>> = const { RefCell::new(None) };
}

// AppKit can deliver this while tracking a menu. Never reenter a widget,
// hold a borrow of App, or keep the pasteboard's temporary pointer.
extern "C" fn enqueue(index: usize, paste: *const c_char) {
    let _ = MENU.try_with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return;
        };
        let Some(menu) = slot.as_mut() else { return };
        let Some(&command) = menu.commands.get(index) else {
            return;
        };
        if index >= 64 || menu.enabled & (1 << index) == 0 {
            return;
        }
        let value = if command == Command::Paste && !paste.is_null() {
            // SAFETY: the bridge retains the UTF-8 string for the entire callback.
            unsafe { CStr::from_ptr(paste) }
                .to_string_lossy()
                .replace("\r\n", "\n")
        } else {
            String::new()
        };
        menu.pending.push((command, value));
        let ctx = menu.ctx.clone();
        drop(slot);
        ctx.request_repaint();
    });
}

impl Menu {
    fn install(ctx: &Context, presentation: Presentation) -> Self {
        let mut commands = Vec::new();
        // AppKit handles the shortcuts. A disabled item must not fall
        // through to egui's global 5x zoom shortcut.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        // SAFETY: only called from the root eframe update on the AppKit main
        // thread. The bridge copies these strings before the calls return.
        unsafe {
            ms_menu_begin(enqueue);
            for (name, role, items) in groups(presentation) {
                ms_menu_group(CString::new(name).unwrap().as_ptr(), role);
                for (title, shortcut, command) in items {
                    let selector = match command {
                        Command::System(selector) => selector,
                        Command::Quit => "terminate:",
                        Command::Undo => "undo:",
                        Command::Redo => "redo:",
                        Command::Cut => "cut:",
                        Command::Copy => "copy:",
                        Command::Paste => "paste:",
                        Command::SelectAll => "selectAll:",
                        _ => "",
                    };
                    let index = if matches!(command, Command::System(_)) {
                        -1
                    } else {
                        assert!(commands.len() < 64, "menu command mask exhausted");
                        commands.push(command);
                        commands.len() as c_int - 1
                    };
                    ms_menu_item(
                        CString::new(title).unwrap().as_ptr(),
                        CString::new(shortcut).unwrap().as_ptr(),
                        CString::new(selector).unwrap().as_ptr(),
                        index,
                    );
                }
            }
            ms_menu_commit();
        }
        Self {
            presentation,
            commands,
            pending: Vec::new(),
            enabled: 0,
            checked: 0,
            ctx: ctx.clone(),
        }
    }
}

// Resizing a zoomed window must not push controls outside its minimum layout.
fn zoom_limit(points: Vec2, current: f32) -> f32 {
    let size = points * current;
    let scale = (size.x / 960.).min(size.y / 660.);
    ((scale * 10. + 0.01).floor() / 10.).clamp(1., 5.)
}

// Update flags after widgets have reported text focus and modal state.
// Rebuild titles only when the language or a dynamic menu label changes.
pub(super) fn sync(app: Option<&App>, ctx: &Context) {
    let presentation = Presentation {
        language: i18n::current(),
        mini: app.is_some_and(|a| a.shell.mini),
        fullscreen: ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)),
    };
    let editing = ctx.output(|o| o.ime.is_some());
    let ready = app.filter(|a| a.navigation_available(ctx));
    let dark = app.is_some_and(|a| a.shell.dark(ctx));
    let zoom = ctx.zoom_factor();
    let limit = zoom_limit(ctx.screen_rect().size(), zoom);
    if zoom > limit {
        ctx.set_zoom_factor(limit);
    } else if zoom < limit
        && ctx.input_mut(|i| i.consume_shortcut(&egui::gui_zoom::kb_shortcuts::ZOOM_IN))
    {
        egui::gui_zoom::zoom_in(ctx);
    }
    if MENU.with_borrow(|slot| slot.as_ref().is_none_or(|m| m.presentation != presentation)) {
        let menu = Menu::install(ctx, presentation);
        MENU.set(Some(menu));
    }
    let changed = MENU.with_borrow_mut(|slot| {
        let menu = slot.as_mut().unwrap();
        let mut enabled = 0;
        let mut checked = 0;
        for (i, &cmd) in menu.commands.iter().enumerate() {
            let available = match cmd {
                Command::ZoomIn => zoom < limit,
                Command::ZoomOut => zoom > 0.7,
                _ => cmd.enabled(ready, editing),
            };
            if available {
                enabled |= 1 << i;
            }
            if match cmd {
                Command::Page(page) => app.is_some_and(|a| a.nav.page == page) && ready.is_some(),
                Command::Dark => dark,
                _ => false,
            } {
                checked |= 1 << i;
            }
        }
        if (enabled, checked) != (menu.enabled, menu.checked) {
            menu.enabled = enabled;
            menu.checked = checked;
            Some((enabled, checked))
        } else {
            None
        }
    });
    if let Some((enabled, checked)) = changed {
        // SAFETY: only the main thread calls sync, after installing the menu.
        unsafe { ms_menu_state(enabled, checked) };
    }
}

impl Command {
    fn enabled(self, ready: Option<&App>, editing: bool) -> bool {
        match self {
            Self::System(_) => false,
            Self::Undo | Self::Redo | Self::Cut | Self::Paste => editing,
            Self::SelectAll => editing || ready.is_some(),
            Self::Quit
            | Self::Copy
            | Self::Guide
            | Self::Report
            | Self::ZoomIn
            | Self::ZoomOut
            | Self::ResetZoom => true,
            Self::Back => ready.is_some_and(|a| !a.back.is_empty()),
            Self::Forward => ready.is_some_and(|a| !a.forward.is_empty()),
            Self::Scan => {
                ready.is_some_and(|a| a.task.is_none() && !a.access.checking() && !a.dirty())
            }
            Self::NewDraft => ready.is_some_and(|a| a.task.is_none() && !a.dirty()),
            Self::Sidebar => ready.is_some_and(|a| a.nav.page != Page::Settings),
            _ => ready.is_some(),
        }
    }

    fn apply(self, app: Option<&mut App>, ctx: &Context, input: &mut RawInput, value: String) {
        match self {
            Self::Quit => {
                // Like the red window button, allow the app to protect edits.
                ctx.send_viewport_cmd(ViewportCommand::Close);
                ctx.request_repaint();
            }
            Self::Cut => input.events.push(Event::Cut),
            Self::Copy => input.events.push(Event::Copy),
            Self::Paste if !value.is_empty() => input.events.push(Event::Paste(value)),
            Self::Paste | Self::System(_) => (),
            Self::Undo | Self::Redo | Self::SelectAll => {
                let modifiers = Modifiers {
                    command: true,
                    mac_cmd: true,
                    shift: self == Self::Redo,
                    ..Default::default()
                };
                for pressed in [true, false] {
                    input.events.push(Event::Key {
                        key: if self == Self::SelectAll {
                            Key::A
                        } else {
                            Key::Z
                        },
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    });
                }
            }
            Self::ZoomIn => egui::gui_zoom::zoom_in(ctx),
            Self::ZoomOut => egui::gui_zoom::zoom_out(ctx),
            Self::ResetZoom => ctx.set_zoom_factor(1.),
            Self::Guide | Self::Report => {
                let url = if self == Self::Report {
                    "https://github.com/HankLei818/MySkills/issues/new/choose".to_owned()
                } else {
                    let path = match i18n::current() {
                        Locale::En => "guide.md".to_owned(),
                        Locale::Zh => "guide.zh-CN.md".to_owned(),
                        other => format!("i18n/{}.md", other.code()),
                    };
                    format!("https://github.com/HankLei818/MySkills/blob/main/docs/{path}")
                };
                ctx.open_url(OpenUrl::new_tab(url));
            }
            _ => {
                let Some(app) = app.filter(|a| a.navigation_available(ctx)) else {
                    return;
                };
                if !self.enabled(Some(app), false) {
                    return;
                }
                match self {
                    Self::Page(page) if app.nav.page != page => app.go(page),
                    Self::NewDraft => app.new_skill_draft(),
                    Self::Scan => app.scan(),
                    Self::Index => app.open(Dialog::Index),
                    Self::Search => app.open(Dialog::Search),
                    Self::Find => app.find(),
                    Self::Back => app.prev(),
                    Self::Forward => app.next(),
                    Self::Sidebar => app.toggle_sidebar(ctx),
                    Self::Dark => app.switch_theme(ctx),
                    Self::Shortcuts => app.shell.help = true,
                    _ => (),
                }
            }
        }
    }
}

pub(super) fn dispatch(mut app: Option<&mut App>, ctx: &Context, input: &mut RawInput) {
    let pending =
        MENU.with_borrow_mut(|slot| slot.as_mut().map(|m| std::mem::take(&mut m.pending)));
    if input.focused
        && input.viewport_id == ViewportId::ROOT
        && let Some(commands) = pending
    {
        for (command, value) in commands {
            command.apply(app.as_deref_mut(), ctx, input, value);
        }
    }
}

#[cfg(test)]
mod tests;
