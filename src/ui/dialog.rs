//! CPUI content and buttons, with Windows handling modality, focus and Tab.
use super::*;
use cpui::IconName;
use paint::{Face, Kind, Tone, View};
use windows_sys::Win32::{
    System::{LibraryLoader::GetModuleHandleW, SystemServices::SS_BLACKRECT},
    UI::Shell::{DefSubclassProc, SetWindowSubclass},
};

const BODY: u16 = 201;
const CLOSE: u16 = 202;
const COPY: u16 = 203;
const ACCEPT: u16 = 204;
const CANCEL: u16 = IDCANCEL as u16;
const ENTER: u16 = IDOK as u16;

#[cfg(test)]
thread_local! {
    pub(super) static ACCEPT_NEXT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// Standard dialog template, followed by empty menu, class and title fields.
#[repr(C, align(4))]
struct Template {
    header: DLGTEMPLATE,
    strings: [u16; 3],
}

struct Dialog<'a> {
    dark: bool,
    title: &'a str,
    summary: &'a str,
    details: &'a str,
    action: Option<&'a str>,
}

fn dim_owner(owner: HWND) -> HWND {
    unsafe {
        let mut r = RECT::default();
        let mut origin = POINT::default();
        if IsWindowVisible(owner) == 0
            || IsIconic(owner) != 0
            || GetClientRect(owner, &mut r) == 0
            || ClientToScreen(owner, &mut origin) == 0
        {
            return null_mut();
        }
        let shade = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            w!("STATIC"),
            null(),
            WS_POPUP | SS_BLACKRECT,
            origin.x,
            origin.y,
            r.right,
            r.bottom,
            owner,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if !shade.is_null() && SetLayeredWindowAttributes(shade, 0, 54, LWA_ALPHA) != 0 {
            ShowWindow(shade, SW_SHOWNOACTIVATE);
        }
        shade
    }
}

pub(super) fn show(
    owner: HWND,
    dark: bool,
    title: &str,
    summary: &str,
    details: &str,
    action: Option<&str>,
) -> bool {
    let dialog = Dialog {
        dark,
        title,
        summary,
        details,
        action,
    };
    let shade = dim_owner(owner);
    let template = Template {
        header: DLGTEMPLATE {
            style: WS_POPUP | WS_CLIPCHILDREN | DS_NOIDLEMSG as u32,
            dwExtendedStyle: if shade.is_null() {
                WS_EX_APPWINDOW
            } else {
                WS_EX_TOOLWINDOW
            },
            ..Default::default()
        },
        strings: [0; 3],
    };
    // The template and the borrowed text outlive this modal message loop.
    let result = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null()),
            &template.header,
            owner,
            Some(procedure),
            (&dialog as *const Dialog) as isize,
        )
    };
    paint::set_dialog(null_mut(), None);
    if !shade.is_null() {
        unsafe { DestroyWindow(shade) };
    }
    if !owner.is_null() {
        // Drain worker messages that arrived while App was borrowed.
        unsafe { PostMessageW(owner, worker::READY, 0, 0) };
    }
    result == IDOK as isize
}

impl Dialog<'_> {
    fn layout(&self, dpi: i32, width: i32, max_height: i32) -> (View, i32) {
        let mut v = View::new(dpi, self.dark);
        let c = v.colors;
        let lines: i32 = self
            .details
            .lines()
            .map(|line| {
                let units: i32 = line
                    .chars()
                    .map(|ch| if ch.is_ascii() { 8 } else { 15 })
                    .sum();
                1 + units / (width - 90)
            })
            .sum();
        let body_top = if self.summary.is_empty() { 76 } else { 88 };
        let body_height = if self.details.is_empty() {
            0
        } else {
            (lines * 23 + 24).clamp(68, (max_height - body_top - 96).clamp(68, 310))
        };
        let bottom = body_top + body_height + if body_height > 0 { 22 } else { 4 };
        let height = bottom + 60;
        v.panel([0, 0, width, height], c.card, c.edge, 26);
        let icon = match self.action {
            Some("启动") => IconName::Play,
            Some("重启") => IconName::RotateCcw,
            Some("重载") => IconName::Refresh,
            Some("停止") => IconName::Stop,
            Some(_) => IconName::Alert,
            None => IconName::Info,
        };
        let icon_y = if self.summary.is_empty() { 18 } else { 23 };
        v.panel([24, icon_y, 40, 40], c.tint, c.tint, 22);
        v.icon([24, icon_y, 40, 40], icon, c.ink);
        let top = if self.summary.is_empty() { 23 } else { 16 };
        v.label([78, top, width - 143, 30], self.title, Face::Heading, c.ink);
        v.label([78, 46, width - 102, 24], self.summary, Face::Body, c.soft);
        v.icon_button(
            CLOSE,
            [width - 48, 14, 32, 32],
            IconName::Close,
            "",
            Tone::Flat,
        );
        if body_height > 0 {
            v.input(BODY, [24, body_top, width - 48, body_height], Kind::Read);
        }
        if let Some(label) = self.action {
            v.button(CANCEL, [width - 214, bottom, 88, 36], "取消", Tone::Normal);
            v.button(ACCEPT, [width - 116, bottom, 92, 36], label, Tone::Primary);
        } else {
            if body_height > 0 {
                v.icon_button(
                    COPY,
                    [24, bottom, 82, 36],
                    IconName::Copy,
                    "复制",
                    Tone::Flat,
                );
            }
            v.button(CANCEL, [width - 116, bottom, 92, 36], "关闭", Tone::Primary);
        }
        (v, height)
    }

    fn init(&self, hwnd: HWND) -> bool {
        unsafe {
            let owner = GetWindow(hwnd, GW_OWNER);
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(
                MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            ) == 0
            {
                return false;
            }
            let work = monitor.rcWork;
            let mut anchor = work;
            if IsWindowVisible(owner) != 0 && IsIconic(owner) == 0 {
                GetWindowRect(owner, &mut anchor);
            }
            let dpi = GetDpiForWindow(if owner.is_null() { hwnd } else { owner }).max(96) as i32;
            let scale = |n: i32| (n * dpi + 48) / 96;
            let max_w = (work.right - work.left) * 96 / dpi;
            let max_h = (work.bottom - work.top) * 96 / dpi;
            let width = (if self.action.is_some() { 472 } else { 552 }).min((max_w - 24).max(320));
            let (view, height) = self.layout(dpi, width, max_h);
            let (w, h) = (scale(width), scale(height));
            let x = ((anchor.left + anchor.right - w) / 2)
                .max(work.left)
                .min(work.right - w);
            let y = ((anchor.top + anchor.bottom - h) / 2)
                .max(work.top)
                .min(work.bottom - h);
            let (x, y) = if cfg!(test) { (-32000, -32000) } else { (x, y) };
            SetWindowTextW(hwnd, wide(self.title).as_ptr());
            SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, scale(26), scale(26));
            if !rgn.is_null() && SetWindowRgn(hwnd, rgn, 0) == 0 {
                DeleteObject(rgn);
            }
            let controls = view.controls.clone();
            paint::set_dialog(hwnd, Some(view));
            for ctrl in controls {
                let id = ctrl.id;
                let (class, style, caption) = if id == BODY {
                    (
                        w!("EDIT"),
                        (ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY) as u32 | WS_VSCROLL,
                        config::normalize(self.details, "\r\n"),
                    )
                } else {
                    (
                        w!("BUTTON"),
                        BS_OWNERDRAW as u32,
                        if id == CLOSE {
                            "关闭".into()
                        } else {
                            ctrl.text.clone()
                        },
                    )
                };
                let child = CreateWindowExW(
                    0,
                    class,
                    wide(&caption).as_ptr(),
                    WS_CHILD | WS_TABSTOP | style,
                    0,
                    0,
                    0,
                    0,
                    hwnd,
                    id as usize as HMENU,
                    GetModuleHandleW(null()),
                    null(),
                );
                if child.is_null() {
                    return false;
                }
                SendMessageW(child, WM_SETFONT, paint::font(hwnd, false) as usize, 0);
                if id == BODY {
                    scroll::attach(child, id);
                    SendMessageW(
                        child,
                        EM_SETMARGINS,
                        (EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize,
                        0,
                    );
                } else {
                    SetWindowSubclass(child, Some(button), id.into(), 0);
                }
                let (cw, ch) = scroll::window_size(child, &ctrl, dpi);
                SetWindowPos(
                    child,
                    null_mut(),
                    ctrl.area.left,
                    ctrl.area.top,
                    cw,
                    ch,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            SetFocus(GetDlgItem(hwnd, IDCANCEL));
            true
        }
    }
}

unsafe extern "system" fn button(
    child: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEMOVE => paint::hover(GetParent(child), child),
            WM_MOUSELEAVE => paint::leave(GetParent(child), child),
            _ => {}
        }
        DefSubclassProc(child, msg, wp, lp)
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                let dialog = &*(lp as *const Dialog);
                if !dialog.init(hwnd) {
                    EndDialog(hwnd, IDCANCEL as isize);
                }
                #[cfg(test)]
                PostMessageW(hwnd, WM_APP + 20, 0, 0);
                return 0;
            }
            #[cfg(test)]
            m if m == WM_APP + 20 => {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                let name = if GetDlgItem(hwnd, ACCEPT.into()).is_null() {
                    "details"
                } else {
                    "confirm"
                };
                let theme = paint::view_for(hwnd, |v| if v.dark { "dark" } else { "light" });
                paint::snapshot_window(hwnd, &format!("{name}-{theme}"));
                if ACCEPT_NEXT.replace(false) {
                    SetFocus(GetDlgItem(hwnd, ACCEPT.into()));
                    SendMessageW(hwnd, WM_COMMAND, IDOK as usize, 0);
                } else {
                    SendMessageW(GetDlgItem(hwnd, IDCANCEL), BM_CLICK, 0, 0);
                }
                // Fail closed even if a control cannot be activated on a CI desktop.
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            WM_DESTROY => paint::suspend(hwnd),
            WM_CLOSE => {
                EndDialog(hwnd, IDCANCEL as isize);
            }
            WM_COMMAND if (wp >> 16) as u32 == BN_CLICKED => {
                let id = if wp as u16 == ENTER {
                    // Owner-drawn buttons can report IDOK on Enter. Only the
                    // explicitly focused action can authorize a change.
                    match GetDlgCtrlID(GetFocus()) as u16 {
                        ACCEPT => ACCEPT,
                        COPY => COPY,
                        _ => CANCEL,
                    }
                } else {
                    wp as u16
                };
                match id {
                    COPY => {
                        let body = GetDlgItem(hwnd, BODY.into());
                        SendMessageW(body, EM_SETSEL, 0, -1);
                        SendMessageW(body, WM_COPY, 0, 0);
                        SendMessageW(body, EM_SETSEL, 0, 0);
                    }
                    ACCEPT => {
                        EndDialog(hwnd, IDOK as isize);
                    }
                    CLOSE | CANCEL => {
                        EndDialog(hwnd, IDCANCEL as isize);
                    }
                    _ => return 0,
                }
            }
            WM_PAINT => paint::paint(hwnd),
            WM_ERASEBKGND => return 1,
            WM_DRAWITEM if lp != 0 => paint::draw(&*(lp as *const DRAWITEMSTRUCT)),
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => return paint::color(hwnd, wp as HDC),
            WM_TIMER if wp == paint::FRAME_TIMER => paint::animate(hwnd),
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_CANCELMODE | WM_CAPTURECHANGED
            | WM_MOUSELEAVE | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                return scroll::input(hwnd, msg, wp, lp) as isize;
            }
            _ => return 0,
        }
        1
    }
}
