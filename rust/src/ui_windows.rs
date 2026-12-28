//! Windows user interface made of system parts: a tray icon with a popup menu, and a panel of
//! standard controls. The panel's window also gets the tray and timer messages.
//!
//! Many calls send messages back to `wndproc` before they return, so `core` is never borrowed across them.

use std::cell::{Cell, RefCell};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{SS_ENDELLIPSIS, SS_ICON, SS_LEFT, SS_NOPREFIX};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::Controls::{ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::Plaque;
use crate::core::{Action, Core, Entry, RELEASES, TrayIcon};
use crate::icon::Pixels;
use crate::system::dll;
use crate::system::registry::{read_user, wide, windows_build};
use crate::{now, until_next_second};

const TRAY_MESSAGE: u32 = WM_APP + 1;
const TICK: usize = 1;
const FADE: usize = 2;
const ID_CLOSE: usize = 101;
const ID_SNOOZE: usize = 102;

// panel size and margin at 100%
const WIDTH: i32 = 340;
const HEIGHT: i32 = 152;
const MARGIN: i32 = 16;

/// How long the panel stays over a full-screen app.
const OVERLAY_TIME: Duration = Duration::from_secs(15);

#[derive(Clone, Copy)]
struct Theme {
    dark: bool,
    back: COLORREF,
    text: COLORREF,
    dim: COLORREF,
    brush: HBRUSH,
}

struct Ui {
    core: RefCell<Core>,
    hwnd: HWND,
    picture: HWND,
    heading: HWND,
    subtitle: HWND,
    countdown: HWND,
    close: HWND,
    snooze: HWND,
    theme: Cell<Theme>,
    /// Heading, normal and countdown fonts.
    fonts: Cell<[HFONT; 3]>,
    picture_icon: Cell<HICON>,
    tray_icon: Cell<Option<TrayIcon>>,
    tray_hicon: Cell<HICON>,
    tip: RefCell<String>,
    shown: Cell<Plaque>,
    /// When `shown` last changed.
    shown_at: Cell<Instant>,
    /// False also when the panel has left a full-screen app alone.
    visible: Cell<bool>,
    /// Over a full-screen app the panel only shows: no buttons, and the mouse goes through it.
    overlay: Cell<bool>,
    alpha: Cell<u8>,
    /// Explorer sends it when it has restarted and lost the tray icons.
    taskbar_created: u32,
}

fn set_text(hwnd: HWND, text: &str) {
    // SAFETY: the text ends with a zero.
    unsafe { SetWindowTextW(hwnd, wide(text).as_ptr()) };
}

fn make_icon(image: &Pixels) -> HICON {
    let size = image.size as usize;
    // the format of icon resources: a bitmap header, rows from the bottom up, then an unused 1-bit mask
    let mask = size.div_ceil(32) * 4 * size;
    let mut data = Vec::with_capacity(40 + size * size * 4 + mask);
    for v in [40, image.size, image.size * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        data.extend(v.to_le_bytes());
    }
    for row in image.rgba.chunks(size).rev() {
        data.extend(row.iter().flat_map(|&[r, g, b, a]| [b, g, r, a]));
    }
    data.resize(data.len() + mask, 0);
    let s = image.size as i32;
    // SAFETY: `data` is a complete icon image.
    unsafe { CreateIconFromResourceEx(data.as_ptr(), data.len() as u32, 1, 0x0003_0000, s, s, LR_DEFAULTCOLOR) }
}

fn load_theme() -> Theme {
    // SAFETY: the structure says its size.
    let high_contrast = unsafe {
        let mut hc: HIGHCONTRASTW = zeroed();
        hc.cbSize = size_of::<HIGHCONTRASTW>() as u32;
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, (&raw mut hc).cast(), 0) != 0
            && hc.dwFlags & HCF_HIGHCONTRASTON != 0
    };
    let light = read_user(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme");
    let dark = !high_contrast && light.is_some_and(|v| v.first() == Some(&0));
    // SAFETY: no pointers here.
    unsafe {
        let (back, text) =
            if dark { (0x20_20_20, 0xFF_FF_FF) } else { (GetSysColor(COLOR_WINDOW), GetSysColor(COLOR_WINDOWTEXT)) };
        let dim = if high_contrast { text } else if dark { 0xB0_B0_B0 } else { 0x60_60_60 };
        Theme { dark, back, text, dim, brush: CreateSolidBrush(back) }
    }
}

/// Lets the popup menu follow the dark theme. There is no documented way; many programs use this one.
fn allow_dark_menus() {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const ALLOW_DARK: i32 = 1;
    if windows_build() < 18362 {
        return; // this number means another function there
    }
    if let Some(f) = dll::function("uxtheme.dll", SET_PREFERRED_APP_MODE as *const u8) {
        // SAFETY: since build 18362 the function with this number takes and returns an int.
        unsafe {
            let f: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            f(ALLOW_DARK);
        }
    }
}

fn set_window_theme(hwnd: HWND, name: &str) {
    if let Some(f) = dll::function("uxtheme.dll", c"SetWindowTheme".as_ptr().cast()) {
        // SAFETY: this is the documented type of SetWindowTheme, and the name ends with a zero.
        unsafe {
            let f: unsafe extern "system" fn(HWND, *const u16, *const u16) -> i32 = std::mem::transmute(f);
            f(hwnd, wide(name).as_ptr(), null());
        }
    }
}

/// Older systems only return an error for attributes that they do not know.
fn set_dwm_attribute(hwnd: HWND, attribute: i32, value: i32) {
    if let Some(f) = dll::function("dwmapi.dll", c"DwmSetWindowAttribute".as_ptr().cast()) {
        // SAFETY: this is the documented type of DwmSetWindowAttribute; our attributes are 4 bytes each.
        unsafe {
            let f: unsafe extern "system" fn(HWND, u32, *const i32, u32) -> i32 = std::mem::transmute(f);
            f(hwnd, attribute as u32, &value, 4);
        }
    }
}

impl Ui {
    fn px(&self, v: i32) -> i32 {
        // SAFETY: `hwnd` is alive as long as `self` is in use.
        v * unsafe { GetDpiForWindow(self.hwnd) }.max(96) as i32 / 96
    }

    fn tick(&self) {
        let now = now();
        self.core.borrow_mut().tick(now);
        self.update_panel();
        self.update_tray(false);
        // SAFETY: replaces the timer with the same number.
        unsafe { SetTimer(self.hwnd, TICK, until_next_second(now).as_millis() as u32, None) };
    }

    fn act(&self, action: Action) {
        if action == Action::Quit {
            // SAFETY: the window belongs to this thread.
            unsafe { DestroyWindow(self.hwnd) };
            return;
        }
        if action == Action::Releases {
            // SAFETY: the strings end with a zero.
            unsafe {
                let (open, page) = (wide("open"), wide(RELEASES));
                ShellExecuteW(self.hwnd, open.as_ptr(), page.as_ptr(), null(), null(), SW_SHOWNORMAL);
            }
            return;
        }
        self.core.borrow_mut().act(action, now());
        if matches!(action, Action::Language(_)) {
            self.set_panel_texts();
        }
        self.tick();
    }

    fn update_panel(&self) {
        let (plaque, countdown) = {
            let core = self.core.borrow();
            (core.app.plaque, core.app.countdown(now()))
        };
        let changed = self.shown.replace(plaque) != plaque;
        if changed {
            self.shown_at.set(Instant::now());
        }
        let overlay = plaque != Plaque::Hidden && self.full_screen_in_front();
        let overlay_changed = self.overlay.replace(overlay) != overlay;
        if overlay_changed {
            self.set_click_through(overlay);
        }
        // it comes back when the full-screen app is left, or for the next event
        let visible = plaque != Plaque::Hidden && !(overlay && self.shown_at.get().elapsed() >= OVERLAY_TIME);
        let was_visible = self.visible.replace(visible);
        if !visible {
            if was_visible {
                // SAFETY: plain calls on our own window.
                unsafe {
                    KillTimer(self.hwnd, FADE);
                    ShowWindow(self.hwnd, SW_HIDE);
                }
            }
            return;
        }
        set_text(self.countdown, &countdown);
        if changed || overlay_changed || !was_visible {
            self.set_panel_texts();
        }
        if !was_visible {
            self.alpha.set(0);
            // SAFETY: plain calls on our own window.
            unsafe {
                SetLayeredWindowAttributes(self.hwnd, 0, 0, LWA_ALPHA);
                self.place();
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                SetTimer(self.hwnd, FADE, 15, None);
            }
        }
    }

    /// Whether the active window, such as a game or a video, covers the whole screen with the panel.
    fn full_screen_in_front(&self) -> bool {
        // SAFETY: the structures say their size; a window that has just closed only makes the calls fail.
        unsafe {
            let front = GetForegroundWindow();
            // a maximized window also covers the screen when the taskbar hides itself, but it has a caption
            if front.is_null() || GetWindowLongPtrW(front, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION {
                return false;
            }
            // the desktop covers the screen too
            let (mut process, mut shell) = (0, 0);
            GetWindowThreadProcessId(front, &mut process);
            GetWindowThreadProcessId(GetShellWindow(), &mut shell);
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTOPRIMARY);
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            let mut area: RECT = zeroed();
            if process == shell || GetWindowRect(front, &mut area) == 0 || GetMonitorInfoW(monitor, &mut info) == 0 {
                return false;
            }
            let screen = info.rcMonitor;
            area.left <= screen.left
                && area.top <= screen.top
                && area.right >= screen.right
                && area.bottom >= screen.bottom
        }
    }

    /// Games hide the cursor but it still moves: over the panel it would appear and take their clicks.
    fn set_click_through(&self, on: bool) {
        // SAFETY: plain calls on our own window.
        unsafe {
            let style = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let flag = WS_EX_TRANSPARENT as isize;
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, if on { style | flag } else { style & !flag });
        }
    }

    fn set_panel_texts(&self) {
        let text = self.core.borrow().panel_text();
        let Some(text) = text else { return };
        set_text(self.hwnd, &text.heading);
        set_text(self.heading, &text.heading);
        set_text(self.subtitle, &text.subtitle);
        set_text(self.close, &text.close);
        set_text(self.snooze, text.snooze.as_deref().unwrap_or_default());
        let buttons = !self.overlay.get();
        for (button, visible) in [(self.close, buttons), (self.snooze, buttons && text.snooze.is_some())] {
            // SAFETY: plain call on our own control.
            unsafe { ShowWindow(button, if visible { SW_SHOWNA } else { SW_HIDE }) };
        }
        self.layout();
    }

    /// Fonts, picture and places of the controls for the current scale and texts.
    fn layout(&self) {
        let px = |v| self.px(v);
        // SAFETY: the structures say their size; old objects are deleted after they are replaced.
        unsafe {
            let mut m: NONCLIENTMETRICSW = zeroed();
            m.cbSize = size_of::<NONCLIENTMETRICSW>() as u32;
            let dpi = GetDpiForWindow(self.hwnd).max(96);
            SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS, m.cbSize, (&raw mut m).cast(), 0, dpi);
            let normal = m.lfMessageFont;
            let heading = LOGFONTW { lfHeight: -px(19), lfWeight: FW_SEMIBOLD as i32, ..normal };
            let countdown = LOGFONTW { lfHeight: -px(30), ..normal };
            let fonts = [CreateFontIndirectW(&heading), CreateFontIndirectW(&normal), CreateFontIndirectW(&countdown)];
            for (control, font) in [
                (self.heading, fonts[0]),
                (self.subtitle, fonts[1]),
                (self.close, fonts[1]),
                (self.snooze, fonts[1]),
                (self.countdown, fonts[2]),
            ] {
                SendMessageW(control, WM_SETFONT, font as WPARAM, 1);
            }
            for old in self.fonts.replace(fonts) {
                DeleteObject(old);
            }

            let image = self.core.borrow().picture(px(26) as u32);
            let icon = make_icon(&image);
            SendMessageW(self.picture, STM_SETICON, icon as WPARAM, 0);
            DestroyIcon(self.picture_icon.replace(icon));

            let place = |control, x, y, w, h| MoveWindow(control, x, y, w, h, 1);
            place(self.picture, px(18), px(16), px(26), px(26));
            place(self.heading, px(52), px(14), px(WIDTH - 52 - 14), px(30));
            place(self.subtitle, px(18), px(48), px(WIDTH - 32), px(20));
            place(self.countdown, px(18), px(68), px(140), px(40));
            let (height, mut right) = (px(30), px(WIDTH - 14));
            for button in [self.close, self.snooze] {
                let width = (self.text_width(button, fonts[1]) + px(28)).max(px(80));
                place(button, right - width, px(HEIGHT - 14) - height, width, height);
                right -= width + px(8);
            }
        }
        self.place();
    }

    fn text_width(&self, control: HWND, font: HFONT) -> i32 {
        let mut text = [0u16; 128];
        // SAFETY: the buffer's size is passed along, and the device context gets its old font back.
        unsafe {
            let len = GetWindowTextW(control, text.as_mut_ptr(), text.len() as i32);
            let dc = GetDC(control);
            let old = SelectObject(dc, font);
            let mut size: SIZE = zeroed();
            GetTextExtentPoint32W(dc, text.as_ptr(), len, &mut size);
            SelectObject(dc, old);
            ReleaseDC(control, dc);
            size.cx
        }
    }

    /// Bottom right corner of the main screen, above the taskbar.
    fn place(&self) {
        let px = |v| self.px(v);
        // SAFETY: `area` is a RECT, as this parameter requires.
        unsafe {
            let mut area: RECT = zeroed();
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0);
            let (w, h) = (px(WIDTH), px(HEIGHT));
            let (x, y) = (area.right - w - px(MARGIN), area.bottom - h - px(MARGIN));
            SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
        }
    }

    fn fade(&self) {
        let alpha = self.alpha.get().saturating_add(18);
        self.alpha.set(alpha);
        // SAFETY: plain calls on our own window.
        unsafe {
            SetLayeredWindowAttributes(self.hwnd, 0, alpha, LWA_ALPHA);
            if alpha == u8::MAX {
                KillTimer(self.hwnd, FADE);
            }
        }
    }

    fn apply_theme(&self) {
        let theme = load_theme();
        let old = self.theme.replace(theme);
        for button in [self.close, self.snooze] {
            set_window_theme(button, if theme.dark { "DarkMode_Explorer" } else { "Explorer" });
        }
        set_dwm_attribute(self.hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, theme.dark.into());
        set_dwm_attribute(self.hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
        // SAFETY: plain calls on our own window; the old brush is no longer in use.
        unsafe {
            RedrawWindow(self.hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
            DeleteObject(old.brush);
        }
    }

    /// Adds the icon if it is not there: Explorer may start later than the app, or restart.
    fn update_tray(&self, force: bool) {
        let (icon, tip) = {
            let core = self.core.borrow();
            let now = now();
            (core.tray_icon(now), format!("It's Cup Time\n{}", core.headline(now, true)))
        };
        let new_icon = self.tray_icon.replace(Some(icon)) != Some(icon);
        if !new_icon && !force && *self.tip.borrow() == tip {
            return;
        }
        let old = new_icon.then(|| self.tray_hicon.replace(make_icon(&icon.draw())));
        let mut data = self.tray_data();
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = TRAY_MESSAGE;
        data.hIcon = self.tray_hicon.get();
        // the last element stays zero
        let room = data.szTip.len() - 1;
        for (to, from) in data.szTip[..room].iter_mut().zip(tip.encode_utf16()) {
            *to = from;
        }
        self.tip.replace(tip);
        // SAFETY: `data` is complete; the shell keeps its own copy of the icon.
        unsafe {
            if Shell_NotifyIconW(NIM_MODIFY, &data) == 0 && Shell_NotifyIconW(NIM_ADD, &data) == 0 {
                self.tip.borrow_mut().clear(); // try again at the next tick
            }
            if let Some(old) = old {
                DestroyIcon(old);
            }
        }
    }

    fn tray_data(&self) -> NOTIFYICONDATAW {
        // SAFETY: all fields may be zero.
        let mut data: NOTIFYICONDATAW = unsafe { zeroed() };
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = 1;
        data
    }

    fn open_menu(&self) {
        let entries = self.core.borrow().menu(now(), true);
        let mut actions = vec![];
        // SAFETY: the menu is destroyed, together with its submenus, after it has closed.
        let chosen = unsafe {
            let menu = build_menu(&entries, &mut actions);
            let mut at: POINT = zeroed();
            GetCursorPos(&mut at);
            // without this and the message after it, a click elsewhere does not close the menu
            SetForegroundWindow(self.hwnd);
            let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN;
            let chosen = TrackPopupMenuEx(menu, flags, at.x, at.y, self.hwnd, null());
            PostMessageW(self.hwnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
            chosen
        };
        if let Some(&action) = usize::try_from(chosen - 1).ok().and_then(|i| actions.get(i)) {
            self.act(action);
        }
    }
}

/// The number of an item is its place in `actions` plus one: zero means that nothing was chosen.
unsafe fn build_menu(entries: &[Entry], actions: &mut Vec<Action>) -> HMENU {
    unsafe {
        let menu = CreatePopupMenu();
        for entry in entries {
            let (title, action, enabled, checked) = match entry {
                Entry::Separator => {
                    AppendMenuW(menu, MF_SEPARATOR, 0, null());
                    continue;
                }
                Entry::Note(title) => {
                    AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, wide(title).as_ptr());
                    continue;
                }
                Entry::Sub { title, entries } => {
                    let sub = build_menu(entries, actions);
                    AppendMenuW(menu, MF_STRING | MF_POPUP, sub as usize, wide(title).as_ptr());
                    continue;
                }
                Entry::Item { title, action, enabled } => (title, action, enabled, &false),
                Entry::Check { title, action, enabled, checked } => (title, action, enabled, checked),
            };
            actions.push(*action);
            let mut flags = MF_STRING;
            if !enabled {
                flags |= MF_GRAYED;
            }
            if *checked {
                flags |= MF_CHECKED;
            }
            AppendMenuW(menu, flags, actions.len(), wide(title).as_ptr());
        }
        menu
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let default = || unsafe { DefWindowProcW(hwnd, msg, w, l) };
    // SAFETY: zero until `run` stores a pointer to a `Ui` that is never freed.
    let Some(ui) = (unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Ui).as_ref() }) else {
        return default();
    };
    match msg {
        WM_TIMER if w == TICK => ui.tick(),
        WM_TIMER if w == FADE => ui.fade(),
        WM_COMMAND if w >> 16 == BN_CLICKED as usize => match w & 0xFFFF {
            ID_CLOSE => ui.act(Action::Close),
            ID_SNOOZE => ui.act(Action::Snooze),
            _ => return default(),
        },
        TRAY_MESSAGE => {
            if matches!(l as u32, WM_LBUTTONUP | WM_RBUTTONUP) {
                ui.open_menu();
            }
        }
        // clicks on the panel leave the focus where it is
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_CLOSE => ui.act(Action::Close),
        WM_ERASEBKGND => unsafe {
            let mut area: RECT = zeroed();
            GetClientRect(hwnd, &mut area);
            FillRect(w as HDC, &area, ui.theme.get().brush);
            return 1;
        },
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => unsafe {
            let (theme, control) = (ui.theme.get(), l as HWND);
            let dim = control == ui.subtitle || control == ui.countdown && ui.shown.get() == Plaque::Work;
            SetTextColor(w as HDC, if dim { theme.dim } else { theme.text });
            SetBkColor(w as HDC, theme.back);
            return theme.brush as LRESULT;
        },
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
            ui.apply_theme();
            ui.layout();
            return default();
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => ui.layout(),
        WM_TIMECHANGE | WM_POWERBROADCAST => {
            ui.tick();
            return default();
        }
        WM_DESTROY => unsafe {
            Shell_NotifyIconW(NIM_DELETE, &ui.tray_data());
            PostQuitMessage(0);
        },
        _ if msg == ui.taskbar_created => ui.update_tray(true),
        _ => return default(),
    }
    0
}

pub fn run(core: Core) -> Result<(), Box<dyn std::error::Error>> {
    allow_dark_menus();
    let class = wide("itscuptime");
    // SAFETY: strings end with a zero, structures say their size, handles are used on this thread only.
    unsafe {
        // also makes sure that the themed controls from the manifest are loaded
        let init = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES,
        };
        InitCommonControlsEx(&init);
        let instance = GetModuleHandleW(null());
        let mut wc: WNDCLASSW = zeroed();
        wc.style = CS_DROPSHADOW;
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = instance;
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let ex_style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
        let style = WS_POPUP | WS_CLIPCHILDREN;
        let hwnd = CreateWindowExW(
            ex_style, class.as_ptr(), wide("It's Cup Time").as_ptr(), style, 0, 0, WIDTH, HEIGHT,
            null_mut(), null_mut(), instance, null(),
        );
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let child = |class: &str, style: u32, id: usize| {
            let style = WS_CHILD | WS_VISIBLE | style;
            let (class, menu) = (wide(class), id as HMENU);
            CreateWindowExW(0, class.as_ptr(), null(), style, 0, 0, 0, 0, hwnd, menu, instance, null())
        };
        let label = SS_LEFT | SS_NOPREFIX | SS_ENDELLIPSIS;
        let ui: &'static Ui = Box::leak(Box::new(Ui {
            core: RefCell::new(core),
            hwnd,
            picture: child("STATIC", SS_ICON, 0),
            heading: child("STATIC", label, 0),
            subtitle: child("STATIC", label, 0),
            countdown: child("STATIC", label, 0),
            snooze: child("BUTTON", WS_TABSTOP | BS_PUSHBUTTON as u32, ID_SNOOZE),
            close: child("BUTTON", WS_TABSTOP | BS_PUSHBUTTON as u32, ID_CLOSE),
            theme: Cell::new(load_theme()),
            fonts: Cell::new([null_mut(); 3]),
            picture_icon: Cell::new(null_mut()),
            tray_icon: Cell::new(None),
            tray_hicon: Cell::new(null_mut()),
            tip: RefCell::new(String::new()),
            shown: Cell::new(Plaque::Hidden),
            shown_at: Cell::new(Instant::now()),
            visible: Cell::new(false),
            overlay: Cell::new(false),
            alpha: Cell::new(0),
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
        }));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ui as *const Ui as isize);
        ui.apply_theme();
        ui.tick();

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
