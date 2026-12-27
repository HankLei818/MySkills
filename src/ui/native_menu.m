#import <AppKit/AppKit.h>

// All entry points run on the AppKit thread. Menu items hold their
// target weakly, so keep one target alive across language and layout changes.
@interface MSMenuTarget : NSObject <NSMenuItemValidation>
@property(nonatomic, weak) NSWindow *window;
@property(nonatomic, strong) NSMutableArray<NSMenuItem *> *commands;
@property(nonatomic) void (*invoke)(size_t, const char *);
@property(nonatomic) uint64_t enabled;
@property(nonatomic) BOOL doubleClick;
- (void)routeEditing:(NSNotification *)notification;
- (void)invokeItem:(NSMenuItem *)item;
@end

static MSMenuTarget *target;
static NSMenu *bar, *group, *windows, *help, *services;
static uint64_t checked;

static uint64_t commandBit(NSMenuItem *item) {
    return (NSUInteger)item.tag < 64 ? UINT64_C(1) << item.tag : 0;
}

@implementation MSMenuTarget

- (BOOL)ownsKeyboard {
    NSWindow *window = self.window;
    return window && NSApp.isActive && NSApp.keyWindow == window &&
           !NSApp.modalWindow && !window.attachedSheet;
}

// Native panels must validate their own editing actions, including while
// an open/save dialog is running a nested modal event loop.
- (void)routeEditing:(NSNotification *)notification {
    NSWindow *key = notification ? notification.object : NSApp.keyWindow;
    // eframe can install the menu before its first window is shown.
    if (!self.window && [key isKindOfClass:NSClassFromString(@"WinitWindow")]) {
        self.window = key;
    }
    // AppKit positions the traffic lights and handles dragging and full screen.
    // The content view draws the navigation in the same row.
    if (self.window && !self.window.toolbar) {
        NSWindow *window = self.window;
        if (@available(macOS 11.0, *)) {
            window.toolbarStyle = NSWindowToolbarStyleUnified;
            window.titlebarSeparatorStyle = NSTitlebarSeparatorStyleNone;
        }
        window.toolbar = [[NSToolbar alloc] initWithIdentifier:@"MySkills.Navigation"];
    }
    BOOL local = key && key == self.window;
    for (NSMenuItem *item in self.commands) {
        NSString *selector = item.representedObject;
        if (selector.length) {
            item.target = local ? self : nil;
            item.action = local ? @selector(invokeItem:) : NSSelectorFromString(selector);
        }
        if (item.target == self) item.enabled = local && (self.enabled & commandBit(item));
    }
}

- (BOOL)validateMenuItem:(NSMenuItem *)item {
    return self.ownsKeyboard && (self.enabled & commandBit(item)) != 0;
}

- (void)invokeItem:(NSMenuItem *)item {
    NSString *selector = item.representedObject;
    // A sheet can take focus between validation and the action.
    if (!self.ownsKeyboard) {
        if (selector.length) {
            [NSApp sendAction:NSSelectorFromString(selector) to:nil from:item];
        }
        return;
    }
    if (!self.invoke || !(self.enabled & commandBit(item))) return;
    NSString *paste = nil;
    if ([selector isEqualToString:@"paste:"]) {
        paste = [NSPasteboard.generalPasteboard stringForType:NSPasteboardTypeString];
        if (!paste.length) return;
    }
    self.invoke((size_t)item.tag, paste.UTF8String);
}
@end

// Window coordinates are in AppKit points, independent of the user's UI zoom.
// Full-screen controls can temporarily move to a separate system window.
void ms_window_controls(float *width, float *height) {
    NSWindow *window = target.window;
    if (!window || (window.styleMask & NSWindowStyleMaskFullScreen)) return;
    NSButton *button = [window standardWindowButton:NSWindowZoomButton];
    if (button.window != window || button.hidden) return;
    NSRect bounds = [button convertRect:button.bounds toView:nil];
    CGFloat middle = NSHeight(window.frame) - NSMidY(bounds);
    if (middle > 0 && middle < 40) {
        *width = MAX(*width, NSMaxX(bounds) + 8);
        *height = 2 * middle;
    }
}

// AppKit counts clicks using the user's timing and pointer tolerance.
// Defer resizing until egui has finished drawing the current frame.
void ms_titlebar_click(void) {
    if (!target.doubleClick) return;
    target.doubleClick = NO;
    NSWindow *window = target.window;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (window != target.window || !target.ownsKeyboard ||
            (window.styleMask & NSWindowStyleMaskFullScreen)) return;
        NSString *action = [NSUserDefaults.standardUserDefaults stringForKey:@"AppleActionOnDoubleClick"];
        if ([action isEqualToString:@"Minimize"]) {
            [window performMiniaturize:nil];
        } else if (!action || [action isEqualToString:@"Maximize"] || [action isEqualToString:@"Fill"]) {
            [window performZoom:nil];
        }
    });
}

static NSString *menuText(const char *value) {
    return value ? [NSString stringWithUTF8String:value] : @"";
}

void ms_menu_begin(void (*invoke)(size_t index, const char *paste_utf8)) {
    if (!target) {
        target = [MSMenuTarget new];
        target.window = NSApp.mainWindow;
        // A pointer move can replace NSApp.currentEvent before egui reports
        // the click. Keep only AppKit's double-click flag for our own window.
        [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseUp
                                              handler:^NSEvent *(NSEvent *event) {
            target.doubleClick = event.window == target.window && event.clickCount == 2;
            return event;
        }];
        [NSNotificationCenter.defaultCenter addObserver:target
                                              selector:@selector(routeEditing:)
                                                  name:NSWindowDidBecomeKeyNotification
                                                object:nil];
    }
    target.invoke = invoke;
    target.commands = [NSMutableArray array];
    bar = [[NSMenu alloc] initWithTitle:@""];
    group = windows = help = services = nil;
}

void ms_menu_group(const char *title, int role) {
    NSString *label = menuText(title);
    group = [[NSMenu alloc] initWithTitle:label];
    NSMenuItem *item = [bar addItemWithTitle:label action:NULL keyEquivalent:@""];
    item.submenu = group;
    if (role == 1) windows = group;
    if (role == 2) help = group;
}

void ms_menu_item(const char *title, const char *shortcut, const char *selector, int index) {
    NSString *action = menuText(selector);
    if ([action isEqualToString:@"separator"]) {
        [group addItem:NSMenuItem.separatorItem];
        return;
    }
    NSString *label = menuText(title);
    if ([action isEqualToString:@"services"]) {
        // AppKit keeps the Services menu first registered by the window
        // framework. Move that instance when rebuilding the localized bar.
        services = NSApp.servicesMenu ?: [[NSMenu alloc] initWithTitle:label];
        NSMenu *parent = services.supermenu;
        NSInteger index = [parent indexOfItemWithSubmenu:services];
        if (parent && index >= 0) [parent itemAtIndex:index].submenu = nil;
        services.title = label;
        [group addItemWithTitle:label action:NULL keyEquivalent:@""].submenu = services;
        return;
    }

    NSEventModifierFlags modifiers = NSEventModifierFlagCommand;
    while (shortcut && *shortcut) {
        if (*shortcut == '$') modifiers |= NSEventModifierFlagShift;
        else if (*shortcut == '~') modifiers |= NSEventModifierFlagOption;
        else if (*shortcut == '^') modifiers |= NSEventModifierFlagControl;
        else break;
        ++shortcut;
    }
    SEL sel = index < 0 ? NSSelectorFromString(action) : @selector(invokeItem:);
    NSMenuItem *item = [group addItemWithTitle:label action:sel keyEquivalent:menuText(shortcut)];
    item.keyEquivalentModifierMask = modifiers;
    if (index >= 0) {
        item.target = target;
        item.tag = index;
        item.representedObject = action;
        [target.commands addObject:item];
    }
}

void ms_menu_state(uint64_t enabled, uint64_t selected) {
    target.enabled = enabled;
    checked = selected;
    for (NSMenuItem *item in target.commands) {
        // Accessibility clients can query a closed menu before AppKit next
        // calls validateMenuItem:. Keep those flags in sync with the window.
        if (item.target == target) item.enabled = (enabled & commandBit(item)) != 0;
        item.state = (checked & commandBit(item)) ? NSControlStateValueOn : NSControlStateValueOff;
    }
}

void ms_menu_commit(void) {
    [target routeEditing:nil];
    ms_menu_state(target.enabled, checked);
    NSApp.mainMenu = bar;
    NSApp.servicesMenu = services;
    NSApp.windowsMenu = windows;
    NSApp.helpMenu = help;
}
