//! Tray commands use the same worker and saved paths as the main window.
use super::*;
use windows_sys::Win32::UI::Shell::*;

pub(super) const CALLBACK: u32 = WM_APP + 2;
pub(super) const MENU_READY: u32 = WM_APP + 4;
pub(super) const MENU_TIMER: usize = 3;
pub(super) const RESTORE: u16 = 1;
pub(super) const EXIT: u16 = 2;
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

pub(super) fn icon(hwnd: HWND, operation: u32) -> bool {
    let mut item = data(hwnd);
    unsafe {
        if matches!(operation, NIM_ADD | NIM_MODIFY) {
            item.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
            item.uCallbackMessage = CALLBACK;
            item.hIcon = SendMessageW(hwnd, WM_GETICON, ICON_SMALL as usize, 0) as HICON;
            let tip = wide("Nginx Tool");
            item.szTip[..tip.len()].copy_from_slice(&tip);
        }
        if Shell_NotifyIconW(operation, &item) == 0 {
            return false;
        }
        if operation == NIM_ADD {
            item.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &item);
        }
    }
    true
}

// Never put paths, command output or configuration details on the lock screen.
fn feedback(id: u16, success: bool, startup: bool) -> &'static str {
    if !success {
        return "操作未正常完成，打开主窗口查看详情";
    }
    match id {
        START => "Nginx 已启动",
        STOP => "Nginx 已停止",
        RESTART => "Nginx 已重启",
        RELOAD => "已发送重载信号",
        TEST => "配置校验通过",
        LOGIN if startup => "已开启登录时启动",
        LOGIN => "已关闭登录时启动",
        _ => "操作完成",
    }
}

pub(super) fn notify(app: &App, id: u16, success: bool) {
    let mut item = data(app.hwnd);
    item.uFlags = NIF_INFO;
    item.dwInfoFlags =
        NIIF_RESPECT_QUIET_TIME | NIIF_NOSOUND | if success { NIIF_INFO } else { NIIF_ERROR };
    let title = wide("Nginx Tool");
    let body = wide(feedback(id, success, app.settings.startup));
    item.szInfoTitle[..title.len()].copy_from_slice(&title);
    item.szInfo[..body.len()].copy_from_slice(&body);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &item) };
}

pub(super) struct State {
    configured: bool,
    busy: bool,
    startup: bool,
    count: Option<usize>,
}

impl State {
    pub(super) fn from_app(app: &App) -> Self {
        Self {
            configured: !app.settings.nginx_path.is_empty() && !app.settings.config_path.is_empty(),
            busy: app.busy || app.finishing_save,
            startup: app.settings.startup,
            count: if app.polling && app.tray_menu.is_some() {
                None
            } else {
                app.status.as_ref().ok().copied()
            },
        }
    }

    fn enabled(&self, id: u16) -> bool {
        match id {
            RESTORE => true,
            _ if self.busy => false,
            LOGIN | HOME | CONFIG | LOGS | PREFS | EXIT => true,
            _ if !self.configured => false,
            START => self.count == Some(0),
            STOP | RESTART | RELOAD => self.count.is_some_and(|n| n > 0),
            TEST => true,
            _ => false,
        }
    }

    fn label(&self) -> String {
        match self.count {
            _ if self.busy => "正在处理…".into(),
            _ if !self.configured => "Nginx 未配置".into(),
            Some(0) => "Nginx 已停止".into(),
            Some(n) => format!("Nginx 运行中  ·  {n} 个进程"),
            None => "Nginx 状态未知".into(),
        }
    }

    fn menu(&self) -> HMENU {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return menu;
            }
            let title = wide(&self.label());
            AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, title.as_ptr());
            for (id, text) in [
                (RESTORE, "显示主窗口"),
                (0, ""),
                (START, "启动 Nginx"),
                (RELOAD, "重载配置"),
                (TEST, "校验配置"),
                (RESTART, "重启 Nginx…"),
                (STOP, "停止 Nginx…"),
                (0, ""),
                (HOME, "端口查询"),
                (CONFIG, "配置管理"),
                (LOGS, "操作日志"),
                (PREFS, "应用设置"),
                (LOGIN, "登录时启动"),
                (0, ""),
                (EXIT, "退出 Nginx Tool"),
            ] {
                if id == 0 {
                    AppendMenuW(menu, MF_SEPARATOR, 0, null());
                    continue;
                }
                let mut flags = MF_STRING;
                if !self.enabled(id) {
                    flags |= MF_GRAYED;
                }
                if id == LOGIN && self.startup {
                    flags |= MF_CHECKED;
                }
                AppendMenuW(menu, flags, id.into(), wide(text).as_ptr());
            }
            SetMenuDefaultItem(menu, RESTORE.into(), 0);
            menu
        }
    }
}

pub(super) fn popup(hwnd: HWND, point: POINT, state: State) -> u16 {
    unsafe {
        let menu = state.menu();
        if menu.is_null() {
            return RESTORE;
        }
        SetForegroundWindow(hwnd);
        let selected = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        ) as u16;
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        if selected == 0 {
            icon(hwnd, NIM_SETFOCUS);
        }
        selected
    }
}

impl App {
    pub(super) fn tray_event(&mut self, wp: WPARAM, lp: LPARAM) {
        let event = lp as u16 as u32;
        let legacy = lp >> 16 == 0;
        if (legacy && wp != 1) || (!legacy && lp >> 16 != 1) {
            return;
        }
        if matches!(event, NIN_SELECT | NIN_KEYSELECT | NIN_BALLOONUSERCLICK)
            || (legacy && event == WM_LBUTTONUP)
        {
            self.tray_menu = None;
            unsafe { PostMessageW(self.hwnd, native::SHOW_APP, 0, 0) };
            return;
        }
        if event != WM_CONTEXTMENU && !(legacy && event == WM_RBUTTONUP) {
            return;
        }
        // v4 supplies the icon anchor for keyboard access and the cursor for a click.
        let mut point = POINT {
            x: wp as i16 as i32,
            y: (wp >> 16) as i16 as i32,
        };
        if legacy || (point.x == -1 && point.y == -1) {
            unsafe { GetCursorPos(&mut point) };
        }
        self.tray_menu = Some(point);
        let state = State::from_app(self);
        if state.configured && !state.busy {
            self.submit(Job::Status);
        }
        // Bound the wait even when the executable is on a slow network drive.
        if !self.polling || unsafe { SetTimer(self.hwnd, MENU_TIMER, 150, None) } == 0 {
            unsafe { PostMessageW(self.hwnd, MENU_READY, 0, 0) };
        }
    }

    pub(super) fn tray_action(&mut self, id: u16) {
        if !State::from_app(self).enabled(id) {
            return;
        }
        match id {
            RESTORE | EXIT => return,
            HOME => {
                self.command(HOME, BN_CLICKED);
                if self.page == Page::Home {
                    unsafe { SetFocus(self.control(PORT)) };
                    self.send(PORT, EM_SETSEL, 0, -1);
                }
                return;
            }
            LOGS if self.page == Page::Logs => return self.read_page(),
            CONFIG | LOGS | PREFS => return self.command(id, BN_CLICKED),
            STOP | RESTART => {
                let verb = if id == STOP { "停止" } else { "重启" };
                if !self.confirm(&format!(
                    "确认{verb} Nginx？服务可能暂时不可用。\n{}\n{}",
                    self.settings.nginx_path, self.settings.config_path
                )) {
                    return;
                }
            }
            _ => {}
        }
        if id == LOGIN {
            self.submit(Job::Startup(!self.settings.startup));
        } else {
            self.command(id, BN_CLICKED);
        }
        if self.busy {
            self.tray_job = Some(id);
        } else if self.error {
            notify(self, id, false);
        }
    }
}

#[cfg(test)]
pub(super) fn exercise(app: &mut App) -> Result<()> {
    use std::sync::mpsc;
    // Only inspect requests. Never launch nginx or write a real Run key here.
    let (tx, jobs) = mpsc::sync_channel(2);
    let (events, rx) = mpsc::channel();
    app.worker = Worker { tx, rx };
    app.page = Page::Home;
    app.render();
    app.tray_action(PREFS);
    assert!(app.page == Page::Settings);
    app.set(CONF, "unsaved.conf");
    app.tray_action(LOGIN);
    assert!(matches!(jobs.try_recv(), Ok(Job::Startup(true))));
    assert!(!app.settings.startup);
    app.tray_action(RELOAD);
    assert!(jobs.try_recv().is_err());
    events.send(Event::Startup(true))?;
    events.send(Event::Done(Ok("已开启登录时启动".into())))?;
    app.receive();
    assert!(app.settings.startup && app.draft.startup);
    assert_eq!(app.get(CONF), "unsaved.conf");
    assert_ne!(app.settings.config_path, "unsaved.conf");
    assert!(!app.busy && app.tray_job.is_none());
    app.tray_action(LOGIN);
    assert!(matches!(jobs.try_recv(), Ok(Job::Startup(false))));
    events.send(Event::Done(Err("模拟写入失败".into())))?;
    app.receive();
    assert!(app.error && app.settings.startup && app.draft.startup);
    app.set(CONF, &app.settings.config_path);
    app.tray_action(HOME);
    assert!(app.page == Page::Home);
    app.tray_event(0, (1 << 16) | WM_CONTEXTMENU as isize);
    assert!(matches!(jobs.try_recv(), Ok(Job::Status)));
    assert!(app.polling && app.tray_menu.take().is_some());
    unsafe { KillTimer(app.hwnd, MENU_TIMER) };
    events.send(Event::Status(Ok(0)))?;
    app.receive();
    app.tray_action(RELOAD);
    assert!(jobs.try_recv().is_err());
    app.tray_action(START);
    assert!(matches!(jobs.try_recv(), Ok(Job::Process(Action::Start))));
    events.send(Event::Status(Ok(2)))?;
    events.send(Event::Done(Ok("Nginx 已启动".into())))?;
    app.receive();
    app.tray_action(RELOAD);
    assert!(matches!(jobs.try_recv(), Ok(Job::Process(Action::Reload))));
    events.send(Event::Done(Ok("已发送重载信号".into())))?;
    app.receive();
    app.tray_action(TEST);
    assert!(matches!(jobs.try_recv(), Ok(Job::Process(Action::Test))));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_menu_tracks_process_state_and_login_preference() {
        for (configured, busy, startup, count) in [
            (false, false, false, None),
            (true, false, false, Some(0)),
            (true, false, true, Some(2)),
            (true, true, true, Some(2)),
            (true, false, true, None),
        ] {
            let state = State {
                configured,
                busy,
                startup,
                count,
            };
            let menu = state.menu();
            assert!(!menu.is_null());
            let flags = |id: u16| unsafe { GetMenuState(menu, id.into(), MF_BYCOMMAND) };
            let enabled = |id| flags(id) & MF_GRAYED == 0;
            assert_eq!(
                unsafe { GetMenuDefaultItem(menu, 0, 0) },
                u32::from(RESTORE)
            );
            assert_eq!(flags(LOGIN) & MF_CHECKED != 0, startup);
            assert!(enabled(RESTORE));
            for id in [HOME, CONFIG, LOGS, PREFS, LOGIN, EXIT] {
                assert_eq!(enabled(id), !busy);
            }
            assert_eq!(enabled(START), !busy && count == Some(0));
            assert_eq!(enabled(TEST), !busy && configured);
            for id in [STOP, RESTART, RELOAD] {
                assert_eq!(enabled(id), !busy && count == Some(2));
            }
            assert_ne!(unsafe { DestroyMenu(menu) }, 0);
        }
    }

    #[test]
    fn notifications_use_safe_summaries() {
        assert_eq!(feedback(RELOAD, true, false), "已发送重载信号");
        assert_eq!(feedback(LOGIN, true, true), "已开启登录时启动");
        assert_eq!(feedback(LOGIN, true, false), "已关闭登录时启动");
        assert!(feedback(STOP, false, false).contains("查看详情"));
    }
}
