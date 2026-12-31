//! Window and control lifetime is confined to the message thread.
use super::*;
use paint::Kind;
use windows_sys::Win32::{
    Graphics::Dwm::*, System::LibraryLoader::GetModuleHandleW, UI::Controls::Dialogs::*,
};

const CLASS: *const u16 = w!("Lantianz.NginxTool");
pub(super) const SHOW_APP: u32 = WM_APP + 3;
const EXIT_APP: u32 = WM_APP + 5;
const REFILTER: usize = 2;
const EXIT_TIMER: usize = 5;
thread_local! {
    static APP:RefCell<Option<App>>=const{RefCell::new(None)};
    static RESTART:u32=unsafe{RegisterWindowMessageW(w!("TaskbarCreated"))};
}

pub(super) fn choose(hwnd: HWND, exe: bool) -> Option<String> {
    let mut buf = vec![0; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFile: buf.as_mut_ptr(),
        nMaxFile: buf.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        lpstrFilter: if exe {
            w!("Nginx\0nginx.exe\0")
        } else {
            w!("Nginx 配置\0*.conf\0全部文件\0*.*\0")
        },
        ..Default::default()
    };
    let ok = unsafe { GetOpenFileNameW(&mut dialog) };
    unsafe {
        PostMessageW(hwnd, worker::READY, 0, 0);
    }
    (ok != 0).then(|| {
        String::from_utf16_lossy(&buf[..buf.iter().position(|v| *v == 0).unwrap_or(buf.len())])
    })
}

fn popup(hwnd: HWND, x: i32, y: i32, labels: &[&str]) -> Option<usize> {
    unsafe {
        let menu = CreatePopupMenu();
        for (i, t) in labels.iter().enumerate() {
            AppendMenuW(menu, MF_STRING, i + 1, wide(&t.replace('&', "&&")).as_ptr());
        }
        SetForegroundWindow(hwnd);
        let n = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, hwnd, null());
        DestroyMenu(menu);
        PostMessageW(hwnd, worker::READY, 0, 0);
        (n as usize).checked_sub(1)
    }
}

pub(super) fn show(hwnd: HWND) {
    unsafe {
        if cfg!(test) {
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            return;
        }
        ShowWindow(
            hwnd,
            if IsIconic(hwnd) != 0 {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        SetForegroundWindow(hwnd);
    }
}

fn show_tray_menu(hwnd: HWND) {
    unsafe { KillTimer(hwnd, tray::MENU_TIMER) };
    // TrackPopupMenu runs a nested message loop. Let worker results through.
    let Some((point, state)) = APP.with(|slot| {
        let mut guard = slot.try_borrow_mut().ok()?;
        let app = guard.as_mut()?;
        let state = tray::State::from_app(app);
        Some((app.tray_menu.take()?, state))
    }) else {
        return;
    };
    let id = tray::popup(hwnd, point, state);
    if id == 0 {
        return;
    }
    if id == tray::EXIT {
        unsafe { PostMessageW(hwnd, EXIT_APP, 0, 0) };
        return;
    }
    if matches!(id, tray::RESTORE | HOME | CONFIG | LOGS | PREFS) {
        show(hwnd);
    }
    APP.with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(app) = guard.as_mut()
        {
            app.tray_action(id);
        }
    });
}

impl App {
    pub(super) fn control(&self, id: u16) -> HWND {
        unsafe { GetDlgItem(self.hwnd, id.into()) }
    }
    pub(super) fn send(&self, id: u16, message: u32, w: usize, l: isize) -> isize {
        unsafe { SendMessageW(self.control(id), message, w, l) }
    }
    pub(super) fn set(&self, id: u16, text: &str) {
        let value = if matches!(id, CODE | PORT_DETAIL | LOG_DETAIL) {
            config::normalize(text, "\r\n")
        } else {
            text.to_owned()
        };
        unsafe {
            SetWindowTextW(self.control(id), wide(&value).as_ptr());
        }
    }
    pub(super) fn get(&self, id: u16) -> String {
        unsafe {
            let hwnd = self.control(id);
            let mut buf = vec![0; GetWindowTextLengthW(hwnd) as usize + 1];
            let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            String::from_utf16_lossy(&buf[..len as usize])
        }
    }
    pub(super) fn selected(&self, id: u16) -> Option<usize> {
        self.send(id, LB_GETCURSEL, 0, 0).try_into().ok()
    }
    pub(super) fn rows(
        &self,
        id: u16,
        count: usize,
        empty: &'static str,
        row: impl Fn(usize) -> Option<String> + 'static,
    ) {
        if self.control(id).is_null() {
            return;
        }
        // LBS_NODATA asks for text only for visible rows, including during scrolling.
        paint::set_rows(
            id,
            Box::new(move |i| {
                if count == 0 {
                    Some(empty.into())
                } else {
                    row(i)
                }
            }),
        );
        self.send(id, LB_SETCOUNT, count.max(1), 0);
        self.send(id, LB_SETCURSEL, if count == 0 { usize::MAX } else { 0 }, 0);
        self.send(id, LB_SETTOPINDEX, 0, 0);
        unsafe {
            InvalidateRect(self.control(id), null(), 1);
        }
    }
    pub(super) fn menu(&self, id: u16, labels: &[&str]) -> Option<usize> {
        let mut r = RECT::default();
        unsafe {
            GetWindowRect(self.control(id), &mut r);
        }
        popup(self.hwnd, r.left, r.bottom, labels)
    }

    pub(super) fn render(&mut self) {
        unsafe {
            let mut r = RECT::default();
            GetClientRect(self.hwnd, &mut r);
            if r.right == 0 || r.bottom == 0 {
                return;
            }
            let dpi = (GetDpiForWindow(self.hwnd) as i32).max(96);
            let view = self.view(r.right * 96 / dpi, r.bottom * 96 / dpi, dpi);
            let controls = view.controls.clone();
            let dark = i32::from(view.dark);
            if self.dark != Some(view.dark) {
                DwmSetWindowAttribute(
                    self.hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                    (&dark as *const i32).cast(),
                    4,
                );
                self.dark = Some(view.dark);
            }
            paint::install(view);
            for id in self.visible.drain(..) {
                if !controls.iter().any(|ctrl| ctrl.id == id) {
                    ShowWindow(GetDlgItem(self.hwnd, id.into()), SW_HIDE);
                }
            }
            for ctrl in controls {
                self.visible.push(ctrl.id);
                let id = ctrl.id;
                let mut hwnd = self.control(id);
                let b = ctrl.area;
                if hwnd.is_null() {
                    let (class, style) = match ctrl.kind {
                        Kind::Button(..) => (w!("BUTTON"), BS_OWNERDRAW as u32),
                        Kind::List => (
                            w!("LISTBOX"),
                            (LBS_NOTIFY
                                | LBS_OWNERDRAWFIXED
                                | LBS_NODATA
                                | LBS_NOINTEGRALHEIGHT
                                | LBS_DISABLENOSCROLL) as u32
                                | WS_VSCROLL,
                        ),
                        Kind::Field => (
                            w!("EDIT"),
                            (ES_AUTOHSCROLL
                                | if matches!(id, PORT | DAYS) {
                                    ES_NUMBER
                                } else {
                                    0
                                }) as u32,
                        ),
                        Kind::Read => (
                            w!("EDIT"),
                            (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32 | WS_VSCROLL,
                        ),
                        Kind::Code => (
                            w!("EDIT"),
                            (ES_MULTILINE
                                | ES_AUTOVSCROLL
                                | ES_AUTOHSCROLL
                                | ES_WANTRETURN
                                | ES_NOHIDESEL) as u32
                                | WS_VSCROLL
                                | WS_HSCROLL,
                        ),
                    };
                    hwnd = CreateWindowExW(
                        0,
                        class,
                        null(),
                        WS_CHILD | WS_TABSTOP | style,
                        b.left,
                        b.top,
                        b.right - b.left,
                        b.bottom - b.top,
                        self.hwnd,
                        id as usize as HMENU,
                        GetModuleHandleW(null()),
                        null(),
                    );
                    if hwnd.is_null() {
                        continue;
                    }
                    if matches!(ctrl.kind, Kind::List | Kind::Code | Kind::Read) {
                        scroll::attach(hwnd, id);
                    }
                    if matches!(ctrl.kind, Kind::Code | Kind::Read | Kind::Field) {
                        let limit = match id {
                            PORT => 5,
                            DAYS => 3,
                            CODE | PORT_DETAIL | LOG_DETAIL => 32 * 1024 * 1024,
                            _ => 32767,
                        };
                        self.send(id, EM_LIMITTEXT, limit, 0);
                        self.send(
                            id,
                            EM_SETMARGINS,
                            (EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize,
                            0,
                        );
                    }
                    if id == PORT {
                        self.set(PORT, "80");
                    }
                }
                if let Kind::Button(tone, _) = ctrl.kind {
                    let accessible = if let paint::Tone::Switch(on) = tone {
                        format!("{}，{}", ctrl.text, if on { "已开启" } else { "已关闭" })
                    } else if !ctrl.text.is_empty() {
                        ctrl.text.clone()
                    } else {
                        match id {
                            HOME => "运行与端口",
                            CONFIG => "配置管理",
                            LOGS => "操作日志",
                            PREFS => "设置",
                            READ_LOGS | REFRESH => "刷新",
                            EXTERNAL => "打开配置文件",
                            COLLAPSE if !self.collapsed => "收起导航",
                            _ => "展开导航",
                        }
                        .into()
                    };
                    if self.get(id) != accessible {
                        SetWindowTextW(hwnd, wide(&accessible).as_ptr());
                    }
                }
                let font = paint::font(
                    self.hwnd,
                    matches!(ctrl.kind, Kind::Code) || id == LOG_DETAIL,
                );
                if self.send(id, WM_GETFONT, 0, 0) != font as isize {
                    self.send(id, WM_SETFONT, font as usize, 0);
                }
                if matches!(ctrl.kind, Kind::List) {
                    self.send(id, LB_SETITEMHEIGHT, 0, (62 * dpi / 96) as isize);
                }
                let (width, height) = scroll::window_size(hwnd, &ctrl, dpi);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    b.left,
                    b.top,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                InvalidateRect(hwnd, null(), 0);
            }
            InvalidateRect(self.hwnd, null(), 0);
        }
    }
}

// Owner drawing reads a separate immutable view, including during synchronous child notifications.
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                paint::paint(hwnd);
                return 0;
            }
            WM_ERASEBKGND => return 1,
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_CANCELMODE | WM_CAPTURECHANGED
            | WM_MOUSELEAVE | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                if scroll::input(hwnd, msg, wp, lp) {
                    return 0;
                }
            }
            WM_DRAWITEM if lp != 0 => {
                paint::draw(&*(lp as *const DRAWITEMSTRUCT));
                return 1;
            }
            WM_MEASUREITEM if lp != 0 => {
                (*(lp as *mut MEASUREITEMSTRUCT)).itemHeight = 62;
                return 1;
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORSTATIC => {
                return paint::color(hwnd, wp as HDC);
            }
            WM_GETMINMAXINFO if lp != 0 => {
                let dpi = GetDpiForWindow(hwnd).max(96) as i32;
                (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT {
                    x: 900 * dpi / 96,
                    y: 620 * dpi / 96,
                };
                // The off-screen test window must fit both test sizes even on a small CI desktop.
                #[cfg(test)]
                {
                    (*(lp as *mut MINMAXINFO)).ptMaxTrackSize = POINT { x: 1380, y: 840 };
                }
                return 0;
            }
            WM_DPICHANGED => {
                let r = *(lp as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                return 0;
            }
            WM_DESTROY => {
                paint::suspend(hwnd);
                tray::remove(hwnd);
                PostQuitMessage(0);
                return 0;
            }
            SHOW_APP => {
                if IsWindowEnabled(hwnd) != 0 {
                    show(hwnd);
                }
                return 0;
            }
            tray::MENU_READY => {
                show_tray_menu(hwnd);
                return 0;
            }
            WM_TIMER if wp == tray::MENU_TIMER => {
                show_tray_menu(hwnd);
                return 0;
            }
            WM_TIMER if wp == paint::FRAME_TIMER => {
                paint::animate(hwnd);
                return 0;
            }
            WM_SHOWWINDOW if wp == 0 => paint::suspend(hwnd),
            WM_SIZE if wp == SIZE_MINIMIZED as usize => paint::suspend(hwnd),
            WM_SETTINGCHANGE => paint::suspend(hwnd),
            _ => {}
        }
        let handled = APP.with(|slot| {
            let Ok(mut guard) = slot.try_borrow_mut() else {
                return false;
            };
            let Some(app) = guard.as_mut() else {
                if msg == WM_TIMER && wp == EXIT_TIMER {
                    DestroyWindow(hwnd);
                    return true;
                }
                return false;
            };
            match msg {
                _ if msg != 0 && RESTART.with(|id| *id == msg) => {
                    if !app.sync_tray(true) {
                        PostMessageW(hwnd, SHOW_APP, 0, 0);
                    }
                }
                tray::CALLBACK => app.tray_event(wp, lp),
                WM_SHOWWINDOW if wp != 0 => {
                    app.render();
                    app.poll_status(true);
                }
                WM_SIZE if wp != SIZE_MINIMIZED as usize => app.render(),
                WM_SETTINGCHANGE => {
                    app.system_dark = platform::dark_mode();
                    app.render();
                }
                WM_COMMAND => {
                    let id = wp as u16;
                    let code = (wp >> 16) as u32;
                    if code == EN_CHANGE && id == QUERY {
                        SetTimer(hwnd, REFILTER, 130, None);
                    } else if code == EN_CHANGE && id == FIND {
                        app.location = 0;
                    } else if code == BN_CLICKED || code == LBN_SELCHANGE || code == LBN_DBLCLK {
                        app.command(id, code);
                    }
                }
                WM_TIMER if wp == REFILTER => {
                    KillTimer(hwnd, REFILTER);
                    if app.page == Page::Config {
                        app.filter();
                        app.render();
                    }
                }
                WM_TIMER if wp == 1 => app.poll_status(app.window_visible()),
                worker::READY => {
                    app.receive();
                    if app.tray_menu.is_some() && !app.polling {
                        PostMessageW(hwnd, tray::MENU_READY, 0, 0);
                    }
                }
                WM_CLOSE if app.window_prefs().close_to_tray => {
                    if app.sync_tray(true) {
                        ShowWindow(hwnd, SW_HIDE);
                        tray::notify(app, tray::Notice::Hidden);
                    } else {
                        app.note("系统托盘不可用，请关闭托盘设置后退出", true);
                    }
                }
                WM_CLOSE | EXIT_APP => {
                    if app.busy || app.finishing_save {
                        app.note("正在处理任务，请完成后退出", true);
                    } else if app.can_leave() {
                        // Removing the icon immediately can cancel a queued notification.
                        // Drop the worker and stop accepting commands while Explorer displays it.
                        if tray::notify(app, tray::Notice::Exiting)
                            && SetTimer(hwnd, EXIT_TIMER, 800, None) != 0
                        {
                            ShowWindow(hwnd, SW_HIDE);
                            EnableWindow(hwnd, 0);
                            guard.take();
                        } else {
                            DestroyWindow(hwnd);
                        }
                    }
                }
                _ => return false,
            }
            true
        });
        // Nested message loops must not let DefWindowProc bypass the close policy.
        if handled || msg == WM_CLOSE {
            0
        } else {
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}

pub(super) struct Icon(pub(super) HICON);

impl Icon {
    pub(super) fn load(running: bool, size: i32) -> std::io::Result<Self> {
        // Numeric icon group IDs in build.rs. Own each size independently.
        let id = if running { 102 } else { 101 };
        let icon = unsafe {
            LoadImageW(
                GetModuleHandleW(null()),
                id as *const u16,
                IMAGE_ICON,
                size,
                size,
                LR_DEFAULTCOLOR,
            )
        };
        if icon.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self(icon))
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe { DestroyIcon(self.0) };
    }
}

fn key(hwnd: HWND, msg: &MSG) -> bool {
    unsafe {
        let id = GetDlgCtrlID(msg.hwnd) as u16;
        let ctrl = GetKeyState(VK_CONTROL.into()) < 0;
        let key = msg.wParam as u16;
        let command = match key {
            VK_TAB => {
                let next =
                    GetNextDlgTabItem(hwnd, msg.hwnd, (GetKeyState(VK_SHIFT.into()) < 0) as i32);
                SetFocus(next);
                return true;
            }
            65 if ctrl
                && matches!(
                    id,
                    QUERY
                        | EXE
                        | CONF
                        | GROUP
                        | CODE
                        | FIND
                        | PORT_DETAIL
                        | LOG_DETAIL
                        | PORT
                        | DAYS
                ) =>
            {
                SendMessageW(msg.hwnd, EM_SETSEL, 0, -1);
                return true;
            }
            83 if ctrl => SAVE,
            VK_ESCAPE => BACK,
            VK_RETURN if id == PORT => INSPECT,
            VK_RETURN if id == FIND => LOCATE,
            VK_RETURN if id == SERVERS => SHOW,
            VK_RETURN if id == CODE => return false,
            VK_RETURN => {
                SendMessageW(msg.hwnd, BM_CLICK, 0, 0);
                return true;
            }
            _ => return false,
        };
        PostMessageW(hwnd, WM_COMMAND, command as usize, 0);
    }
    true
}

fn relaunch(
    enabled: bool,
    admin: bool,
    handoff: bool,
    request: impl FnOnce() -> std::io::Result<()>,
) -> std::io::Result<bool> {
    if !enabled || admin || handoff {
        return Ok(false);
    }
    match request() {
        Ok(()) => Ok(true),
        Err(e) if e.raw_os_error() == Some(ERROR_CANCELLED as i32) => Ok(false),
        Err(e) => Err(e),
    }
}

pub(super) fn run() -> Result<()> {
    let handoff = std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == platform::HANDOFF);
    let Some(_mutex) = platform::single_instance(handoff)? else {
        unsafe {
            let other = FindWindowW(CLASS, null());
            if !other.is_null() {
                PostMessageW(other, SHOW_APP, 0, 0);
            }
        }
        return Ok(());
    };
    // Resolve UAC before creating the window, tray icon, renderer or worker.
    let initial = Settings::load();
    let enabled = initial.as_ref().is_ok_and(|s| s.window.run_as_admin);
    let warning = match relaunch(
        enabled,
        platform::is_admin(),
        handoff,
        platform::request_admin,
    ) {
        Ok(true) => return Ok(()),
        Ok(false) => None,
        Err(e) => Some(format!("无法申请管理员权限，已按普通权限启动\n{e}")),
    };
    let _graphics = surface::Session::start()?;
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(null());
        let logo = Icon::load(false, GetSystemMetrics(SM_CXICON))?;
        let small = Icon::load(false, GetSystemMetrics(SM_CXSMICON))?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hIcon: logo.0,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let dpi = GetDpiForSystem() as i32;
        let width = (1100 * dpi / 96).min(GetSystemMetrics(SM_CXSCREEN));
        let height = (692 * dpi / 96).min(GetSystemMetrics(SM_CYSCREEN) - 48 * dpi / 96);
        let hwnd = CreateWindowExW(
            0,
            CLASS,
            w!("Nginx Tool"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - height) / 2,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, logo.0 as isize);
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small.0 as isize);
        let mut app = App::new(hwnd)?;
        if app.admin {
            // Explorer and a second launch can run at medium integrity. These
            // messages only restore the window/icon or open the native menu.
            for message in [SHOW_APP, tray::CALLBACK, RESTART.with(|id| *id)] {
                if message != 0 {
                    ChangeWindowMessageFilterEx(hwnd, message, MSGFLT_ALLOW, null_mut());
                }
            }
        }
        if let Ok(settings) = &initial {
            app.settings = settings.clone();
        }
        if let Some(warning) = warning {
            app.notice = warning;
        }
        app.sync_tray(true);
        if initial.is_ok() {
            tray::notify(&app, tray::Notice::Opened);
        }
        app.submit(Job::Init(initial));
        APP.with_borrow_mut(|slot| *slot = Some(app));
        SetTimer(hwnd, 1, 4000, None);
        show(hwnd);
        let mut msg = MSG::default();
        loop {
            let rc = GetMessageW(&mut msg, null_mut(), 0, 0);
            if rc < 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            if rc == 0 {
                break;
            }
            if msg.message == WM_KEYDOWN && key(hwnd, &msg) {
                continue;
            }
            if msg.message == WM_MOUSEMOVE {
                let id = GetDlgCtrlID(msg.hwnd) as u16;
                let button = msg.hwnd != hwnd
                    && paint::with_view(|v| {
                        v.controls
                            .iter()
                            .any(|c| c.id == id && matches!(c.kind, Kind::Button(..)))
                    });
                paint::hover(hwnd, if button { msg.hwnd } else { null_mut() });
            } else if msg.message == WM_MOUSELEAVE {
                paint::leave(hwnd, msg.hwnd);
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        APP.with_borrow_mut(|slot| *slot = None);
        UnregisterClassW(CLASS, instance);
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn embedded_icons_have_distinct_colors() -> Result<()> {
    for size in [16, 20, 24, 32, 48, 256] {
        for running in [false, true] {
            let icon = Icon::load(running, size)?;
            unsafe {
                let mut info = ICONINFO::default();
                assert_ne!(GetIconInfo(icon.0, &mut info), 0);
                let dc = CreateCompatibleDC(null_mut());
                let old = SelectObject(dc, info.hbmColor);
                let background = GetPixel(dc, size / 2, size / 8);
                let letter = GetPixel(dc, size / 2, size / 2);
                SelectObject(dc, old);
                DeleteDC(dc);
                DeleteObject(info.hbmColor);
                DeleteObject(info.hbmMask);
                assert_eq!(letter, 0xffffff);
                let green = (background >> 8) & 255;
                assert_eq!(green > 128 && green > (background & 255), running);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn elevation_prompts_once_and_falls_back_on_cancel() -> Result<()> {
    for (enabled, admin, handoff) in [
        (false, false, false),
        (true, true, false),
        (true, false, true),
        (true, true, true),
    ] {
        assert!(!relaunch(enabled, admin, handoff, || panic!(
            "unexpected UAC"
        ))?);
    }
    assert!(relaunch(true, false, false, || Ok(()))?);
    let cancel = || Err(std::io::Error::from_raw_os_error(ERROR_CANCELLED as i32));
    assert!(!relaunch(true, false, false, cancel)?);
    assert!(relaunch(true, false, false, || Err(std::io::Error::other("denied"))).is_err());
    Ok(())
}

#[cfg(test)]
#[test]
fn hidden_window_navigation() -> Result<()> {
    let _graphics = surface::Session::start()?;
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: w!("NginxTool.NativeTest"),
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&class), 0);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.lpszClassName,
            w!("Nginx Tool test"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            -32000,
            -32000,
            1100,
            692,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        assert!(!hwnd.is_null());
        let mut app = App::new(hwnd)?;
        app.system_dark = false;
        app.admin = false;
        app.settings.nginx_path = r"C:\nginx\nginx.exe".into();
        app.settings.config_path = r"C:\nginx\conf\nginx.conf".into();
        app.status = Ok(2);
        app.memory = [
            16, 16, 19, 17, 18, 20, 20, 24, 19, 18, 18, 19, 18, 17, 21, 20, 19, 25, 24, 26, 25, 21,
            19, 17, 18, 21, 21, 19, 22, 23,
        ]
        .into_iter()
        .map(|m| m * 1024 * 1024)
        .collect();
        app.render();
        app.port_rows();
        assert_eq!(app.get(PORT), "80");
        paint::snapshot(&app, "home");
        app.notice = "配置重载成功\n主进程 PID 2048 · 新工作进程 PID 4096".into();
        app.action(HINT, BN_CLICKED)?;
        assert!(!app.confirm_process(Action::Restart));
        dialog::ACCEPT_NEXT.set(true);
        assert!(app.confirm_process(Action::Restart));
        assert!(app.confirm_process(Action::Test));
        assert_ne!(IsWindowEnabled(hwnd), 0);
        app.port = 80;
        app.owners.push(Owner {
            pid: 1028,
            path: r"C:\nginx\nginx.exe".into(),
            since: None,
            addresses: vec!["TCP LISTEN   0.0.0.0:80".into()],
        });
        app.render();
        app.port_rows();
        assert!(app.get(PORT_DETAIL).contains("1028"));
        paint::snapshot(&app, "ports");
        app.navigate(Page::Settings);
        assert_eq!(app.get(EXE), app.settings.nginx_path);
        paint::snapshot(&app, "settings-light");
        let resize = |app: &mut App, width, height| {
            assert_ne!(
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    0,
                    0,
                    width,
                    height,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE
                ),
                0
            );
            app.render();
        };
        resize(&mut app, 900, 620);
        paint::snapshot(&app, "settings-compact");
        resize(&mut app, 1100, 692);
        app.action(DARK, 0)?;
        paint::snapshot(&app, "settings");
        app.notice = "配置校验失败，未执行重载\n".to_owned()
            + &"nginx: invalid directive in nginx.conf\n".repeat(30);
        app.action(HINT, BN_CLICKED)?;
        assert!(!app.confirm_process(Action::Restart));
        app.action(CUSTOM_DAYS, 0)?;
        assert_eq!(app.get(DAYS), "30");
        app.action(WEEK, 0)?;
        assert_eq!(app.draft.log_retention_days, 7);
        assert!(!app.visible.contains(&DAYS));
        app.page = Page::Config;
        app.doc=Some(Arc::new(config::Document::parse("events {}\nhttp {\n    server {\n        # 本地开发\n        listen 8080;\n        server_name dev.local;\n\n        location /api {\n            proxy_pass http://127.0.0.1:3000;\n        }\n    }\n    server { listen 80; server_name localhost; }\n}".into())?));
        app.render();
        app.filter();
        app.render();
        assert_eq!(app.send(SERVERS, LB_GETCOUNT, 0, 0), 2);
        paint::snapshot(&app, "config");
        app.mode = 1;
        app.set(QUERY, "80");
        app.filter();
        assert_eq!(app.selected_index(), Some(1));
        app.action(RESET, 0)?;
        app.editor(EDIT)?;
        assert_eq!(app.get(GROUP), "本地开发");
        assert!(app.get(CODE).contains("proxy_pass"));
        paint::snapshot(&app, "editor");
        app.page = Page::Logs;
        app.logs
            .push(Arc::new(Entry::new("成功", "校验通过", None)));
        app.render();
        app.log_rows();
        assert!(!app.visible.contains(&LOG_DETAIL));
        let original = app.doc.as_ref().unwrap();
        let updated = Document::parse(original.source.replace("127.0.0.1:3000", "127.0.0.1:3001"))?;
        let change =
            crate::history::Change::between(&app.settings.config_path, original, &updated, Some(0));
        app.logs
            .insert(0, Arc::new(Entry::new("成功", "更新 Server", Some(change))));
        app.log_rows();
        app.action(LOCATION_DIFF, 0)?;
        assert!(app.get(LOG_DETAIL).contains("127.0.0.1:3001"));
        paint::snapshot(&app, "logs");
        scroll::tests::exercise(&mut app)?;
        for page in [
            Page::Home,
            Page::Config,
            Page::Settings,
            Page::Logs,
            Page::Editor,
        ] {
            app.page = page;
            for (width, height, dpi) in [(884, 581, 96), (995, 620, 144), (1200, 720, 192)] {
                let view = app.view(width, height, dpi);
                for (i, ctrl) in view.controls.iter().enumerate() {
                    let b = ctrl.area;
                    assert!(
                        b.left >= 0
                            && b.top >= 0
                            && b.right <= width * dpi / 96 + 1
                            && b.bottom <= height * dpi / 96 + 1
                    );
                    for other in &view.controls[..i] {
                        let a = other.area;
                        assert!(
                            a.right <= b.left
                                || a.left >= b.right
                                || a.bottom <= b.top
                                || a.top >= b.bottom,
                            "overlap {} {}",
                            ctrl.id,
                            other.id
                        );
                    }
                }
            }
        }
        tray::exercise(&mut app)?;
        app.settings.window = WindowPrefs::default();

        // Drive the real window procedure, with only shell registration stubbed out.
        app.navigate(Page::Settings);
        app.set(CONF, "unsaved.conf");
        let (tx, jobs) = std::sync::mpsc::sync_channel(2);
        let (events, rx) = std::sync::mpsc::channel();
        app.worker = Worker { tx, rx };
        APP.with_borrow_mut(|slot| *slot = Some(app));
        SendMessageW(hwnd, WM_CLOSE, 0, 0);
        assert_ne!(IsWindow(hwnd), 0);
        assert_eq!(IsWindowVisible(hwnd), 0);
        APP.with_borrow_mut(|slot| {
            let app = slot.as_mut().unwrap();
            app.status = Ok(2);
            app.tray_action(STOP);
            assert!(!app.busy && jobs.try_recv().is_err());
            assert_eq!(IsWindowVisible(hwnd), 0);
            assert_ne!(IsWindowEnabled(hwnd), 0);
        });
        for (count, expected, samples) in [
            (Ok(2), tray::Indicator::Running, 1),
            (Ok(0), tray::Indicator::Stopped, 0),
            (Ok(1), tray::Indicator::Running, 0),
            (Err("权限不足".into()), tray::Indicator::Unknown, 0),
        ] {
            SendMessageW(hwnd, WM_TIMER, 1, 0);
            SendMessageW(hwnd, WM_TIMER, 1, 0);
            assert!(matches!(jobs.try_recv(), Ok(Job::TrayStatus)));
            assert!(jobs.try_recv().is_err());
            events.send(Event::TrayStatus(count))?;
            SendMessageW(hwnd, worker::READY, 0, 0);
            APP.with_borrow(|slot| {
                let app = slot.as_ref().unwrap();
                assert_eq!(app.indicator, Some(expected));
                assert_eq!(app.memory.len(), samples);
            });
            assert_eq!(IsWindowVisible(hwnd), 0);
        }
        SendMessageW(hwnd, SHOW_APP, 0, 0);
        assert_ne!(IsWindowVisible(hwnd), 0);
        assert!(matches!(jobs.try_recv(), Ok(Job::Status)));
        events.send(Event::Status(Ok(1), Some(12 << 20)))?;
        SendMessageW(hwnd, worker::READY, 0, 0);
        APP.with_borrow_mut(|slot| slot.as_mut().unwrap().indicator = None);
        SendMessageW(hwnd, RESTART.with(|id| *id), 0, 0);
        APP.with_borrow_mut(|slot| {
            let app = slot.as_mut().unwrap();
            assert_eq!(app.indicator, Some(tray::Indicator::Running));
            assert_eq!(app.get(CONF), "unsaved.conf");
            app.set(CONF, &app.settings.config_path);
            app.settings.window.close_to_tray = false;
            app.busy = true;
        });
        SendMessageW(hwnd, WM_CLOSE, 0, 0);
        assert_ne!(IsWindowVisible(hwnd), 0);
        APP.with_borrow_mut(|slot| {
            let app = slot.as_mut().unwrap();
            app.settings.window.close_to_tray = true;
            app.busy = false;
        });
        SendMessageW(hwnd, WM_CLOSE, 0, 0);
        assert_eq!(IsWindowVisible(hwnd), 0);
        events.send(Event::Settings(Settings::default()))?;
        SendMessageW(hwnd, worker::READY, 0, 0);
        SendMessageW(hwnd, WM_TIMER, 1, 0);
        assert!(jobs.try_recv().is_err());
        APP.with_borrow(|slot| {
            let app = slot.as_ref().unwrap();
            assert_eq!(app.indicator, Some(tray::Indicator::Unconfigured));
            assert!(app.memory.is_empty());
        });
        SendMessageW(hwnd, EXIT_APP, 0, 0);
        assert_eq!(IsWindow(hwnd), 0);
        APP.with_borrow_mut(|slot| *slot = None);
        UnregisterClassW(class.lpszClassName, instance);
    }
    Ok(())
}
