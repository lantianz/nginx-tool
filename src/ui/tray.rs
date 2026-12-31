//! Tray commands use the same worker and saved paths as the main window.
use super::*;
use windows_sys::Win32::UI::Shell::*;
use worker::Operation;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Indicator {
    Unconfigured,
    Unknown,
    Stopped,
    Running,
}

impl Indicator {
    fn from_app(app: &App) -> Self {
        match app.status {
            _ if app.settings.nginx_path.is_empty() => Self::Unconfigured,
            Err(_) => Self::Unknown,
            Ok(0) => Self::Stopped,
            Ok(_) => Self::Running,
        }
    }

    fn show(self, hwnd: HWND) -> bool {
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) };
        let Ok(icon) = native::Icon::load(self == Self::Running, size) else {
            return false;
        };
        let mut item = data(hwnd);
        item.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        item.uCallbackMessage = CALLBACK;
        item.hIcon = icon.0;
        let tip = wide(match self {
            Self::Unconfigured => "Nginx Tool · 未配置",
            Self::Unknown => "Nginx Tool · 状态未知",
            Self::Stopped => "Nginx Tool · 已停止",
            Self::Running => "Nginx Tool · 运行中",
        });
        item.szTip[..tip.len()].copy_from_slice(&tip);
        // Off-screen tests still load the real icons but never touch Explorer.
        if cfg!(test) {
            return true;
        }
        unsafe {
            if Shell_NotifyIconW(NIM_MODIFY, &item) != 0 {
                return true;
            }
            if Shell_NotifyIconW(NIM_ADD, &item) == 0 {
                return false;
            }
            item.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &item);
        }
        true
    }
}

pub(super) fn remove(hwnd: HWND) {
    if !cfg!(test) {
        unsafe { Shell_NotifyIconW(NIM_DELETE, &data(hwnd)) };
    }
}

pub(super) enum Notice {
    Opened,
    Hidden,
    Exiting,
    Login(bool),
    Process(Operation),
}

// Never put paths, command output or configuration details on the lock screen.
fn feedback(prefs: WindowPrefs, notice: Notice) -> Option<(&'static str, u32)> {
    if !prefs.notifications {
        return None;
    }
    use Notice::*;
    use Operation::*;
    let text = match notice {
        Opened => "管理工具已启动",
        Hidden => "已最小化到托盘",
        Exiting => "管理工具已退出",
        Login(true) if prefs.startup => "已开启开机自启",
        Login(true) => "已关闭开机自启",
        Login(false) => return Some(("开机自启设置失败", NIIF_ERROR)),
        Process(Completed(Action::Start)) => "Nginx 已启动",
        Process(Completed(Action::Stop)) => "Nginx 已停止",
        Process(Completed(Action::Restart)) => "Nginx 已重启",
        Process(Completed(Action::Reload)) => "配置重载成功",
        Process(Completed(Action::Test)) => "配置校验通过",
        Process(ReloadUnconfirmed) => {
            return Some(("未能确认重载结果，请检查 Nginx 错误日志", NIIF_WARNING));
        }
        Process(Failed(action)) => {
            return Some((
                match action {
                    Action::Start => "Nginx 启动失败",
                    Action::Stop => "Nginx 停止失败",
                    Action::Restart => "Nginx 重启失败",
                    Action::Reload => "配置重载失败，请查看操作日志",
                    Action::Test => "配置校验失败",
                },
                NIIF_ERROR,
            ));
        }
    };
    Some((text, NIIF_INFO))
}

pub(super) fn notify(app: &App, notice: Notice) -> bool {
    let Some((text, kind)) = feedback(app.settings.window, notice) else {
        return false;
    };
    if cfg!(test) {
        return false;
    }
    let mut item = data(app.hwnd);
    item.uFlags = NIF_INFO;
    item.dwInfoFlags = NIIF_RESPECT_QUIET_TIME | NIIF_NOSOUND | kind;
    let title = wide("Nginx Tool");
    let body = wide(text);
    item.szInfoTitle[..title.len()].copy_from_slice(&title);
    item.szInfo[..body.len()].copy_from_slice(&body);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &item) != 0 }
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
            startup: app.settings.window.startup,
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
                (START, "启动"),
                (RELOAD, "重载配置"),
                (TEST, "校验配置"),
                (RESTART, "重启"),
                (STOP, "停止"),
                (0, ""),
                (HOME, "端口查询"),
                (CONFIG, "配置管理"),
                (LOGS, "操作日志"),
                (PREFS, "应用设置"),
                (LOGIN, "开机自启"),
                (0, ""),
                (EXIT, "退出"),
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
        if selected == 0 && !cfg!(test) {
            Shell_NotifyIconW(NIM_SETFOCUS, &data(hwnd));
        }
        selected
    }
}

impl App {
    pub(super) fn sync_tray(&mut self, force: bool) -> bool {
        let next = Indicator::from_app(self);
        if force || self.indicator != Some(next) {
            self.indicator = next.show(self.hwnd).then_some(next);
        }
        self.indicator.is_some()
    }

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
            self.submit(Job::TrayStatus);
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
            _ => {}
        }
        self.command(id, BN_CLICKED);
        if self.busy {
            self.tray_job = Some(id);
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
    assert!(matches!(
        jobs.try_recv(),
        Ok(Job::Window(WindowPrefs { startup: true, .. }))
    ));
    assert!(!app.settings.window.startup);
    app.tray_action(RELOAD);
    assert!(jobs.try_recv().is_err());
    events.send(Event::Window(WindowPrefs {
        startup: true,
        ..Default::default()
    }))?;
    events.send(Event::Done(Ok("已开启开机自启".into())))?;
    app.receive();
    assert!(app.settings.window.startup && app.draft.window.startup);
    assert_eq!(app.get(CONF), "unsaved.conf");
    assert_ne!(app.settings.config_path, "unsaved.conf");
    assert!(!app.busy && app.tray_job.is_none());
    app.tray_action(LOGIN);
    assert!(matches!(
        jobs.try_recv(),
        Ok(Job::Window(WindowPrefs { startup: false, .. }))
    ));
    events.send(Event::Done(Err("模拟写入失败".into())))?;
    app.receive();
    assert!(app.error && app.settings.window.startup && app.draft.window.startup);
    for (id, success) in [
        (ADMIN_START, false),
        (ADMIN_START, true),
        (CLOSE_TRAY, false),
        (CLOSE_TRAY, true),
        (NOTIFICATIONS, false),
        (NOTIFICATIONS, true),
        (CONFIRM_ACTIONS, false),
        (CONFIRM_ACTIONS, true),
    ] {
        let saved = app.settings.window;
        let mut requested = saved;
        match id {
            ADMIN_START => requested.run_as_admin = !saved.run_as_admin,
            NOTIFICATIONS => requested.notifications = !saved.notifications,
            CONFIRM_ACTIONS => requested.confirm_actions = !saved.confirm_actions,
            _ => requested.close_to_tray = !saved.close_to_tray,
        }
        app.action(id, BN_CLICKED)?;
        assert!(matches!(jobs.try_recv(), Ok(Job::Window(w)) if w == requested));
        assert_eq!(app.window_prefs(), requested);
        assert_eq!(app.settings.window, saved);
        assert!(app.unsaved_settings());
        if success {
            events.send(Event::Window(requested))?;
            events.send(Event::Done(Ok(String::new())))?;
        } else {
            events.send(Event::Done(Err("模拟写入失败".into())))?;
        }
        app.receive();
        assert_eq!(app.error, !success);
        assert_eq!(app.window_prefs(), if success { requested } else { saved });
        assert_eq!(app.draft.window, app.settings.window);
        assert!(app.window_pending.is_none() && !app.busy);
        assert_eq!(app.get(CONF), "unsaved.conf");
    }
    app.set(CONF, &app.settings.config_path);
    assert!(!app.unsaved_settings());
    app.tray_action(HOME);
    assert!(app.page == Page::Home);
    app.tray_event(0, (1 << 16) | WM_CONTEXTMENU as isize);
    assert!(matches!(jobs.try_recv(), Ok(Job::TrayStatus)));
    assert!(app.polling && app.tray_menu.take().is_some());
    unsafe { KillTimer(app.hwnd, MENU_TIMER) };
    events.send(Event::TrayStatus(Ok(0)))?;
    app.receive();
    assert_eq!(app.indicator, Some(Indicator::Stopped));
    assert!(app.memory.is_empty());
    app.tray_action(RELOAD);
    assert!(jobs.try_recv().is_err());
    app.settings.window.confirm_actions = true;
    app.tray_action(START);
    assert!(!app.busy && jobs.try_recv().is_err());
    app.settings.window.confirm_actions = false;
    for action in [Action::Start, Action::Stop, Action::Restart, Action::Reload] {
        assert!(app.confirm_process(action));
    }
    app.tray_action(START);
    assert!(matches!(jobs.try_recv(), Ok(Job::Process(Action::Start))));
    events.send(Event::Status(Ok(2), Some(16 << 20)))?;
    events.send(Event::Done(Ok("Nginx 已启动".into())))?;
    app.receive();
    assert_eq!(app.indicator, Some(Indicator::Running));
    assert_eq!(app.memory, [16 << 20]);
    app.settings.window.confirm_actions = true;
    for id in [STOP, RELOAD, RESTART] {
        app.tray_action(id);
        app.action(id, BN_CLICKED)?;
        assert!(!app.busy && jobs.try_recv().is_err());
    }
    app.settings.window.confirm_actions = false;
    unsafe { ValidateRect(app.hwnd, null()) };
    for sample in 1..=HISTORY_LEN {
        events.send(Event::Status(Ok(2), Some(sample << 20)))?;
    }
    app.receive();
    assert_eq!(app.memory.len(), HISTORY_LEN);
    assert_eq!(app.memory[0], 1 << 20);
    let mut area = RECT::default();
    assert_ne!(unsafe { GetUpdateRect(app.hwnd, &mut area, 0) }, 0);
    assert!(area.left > 0 && area.bottom - area.top < 120);
    app.sampled_at = Some(std::time::Instant::now() - std::time::Duration::from_secs(15));
    events.send(Event::Status(Ok(2), Some(18 << 20)))?;
    app.receive();
    assert_eq!(app.memory, [18 << 20]);
    app.tray_action(RELOAD);
    assert!(matches!(jobs.try_recv(), Ok(Job::Process(Action::Reload))));
    events.send(Event::Done(Ok("配置重载成功".into())))?;
    app.receive();
    app.tray_action(TEST);
    assert!(matches!(jobs.try_recv(), Ok(Job::Process(Action::Test))));
    events.send(Event::Done(Ok(String::new())))?;
    app.receive();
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
            for (id, title) in [
                (START, "启动"),
                (RESTART, "重启"),
                (STOP, "停止"),
                (EXIT, "退出"),
            ] {
                let mut text = [0; 32];
                let len = unsafe {
                    GetMenuStringW(
                        menu,
                        id.into(),
                        text.as_mut_ptr(),
                        text.len() as i32,
                        MF_BYCOMMAND,
                    )
                };
                assert_eq!(String::from_utf16_lossy(&text[..len as usize]), title);
            }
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
        use Notice::*;
        use Operation::*;
        let mut prefs = WindowPrefs::default();
        for notice in [Opened, Hidden, Exiting] {
            assert!(feedback(prefs, notice).is_some());
        }
        assert_eq!(
            feedback(prefs, Process(Completed(Action::Reload))),
            Some(("配置重载成功", NIIF_INFO))
        );
        assert_eq!(
            feedback(prefs, Process(ReloadUnconfirmed)).unwrap().1,
            NIIF_WARNING
        );
        assert_eq!(
            feedback(prefs, Process(Failed(Action::Reload))).unwrap().1,
            NIIF_ERROR
        );
        assert_eq!(feedback(prefs, Login(true)).unwrap().0, "已关闭开机自启");
        prefs.startup = true;
        assert_eq!(feedback(prefs, Login(true)).unwrap().0, "已开启开机自启");
        prefs.notifications = false;
        for notice in [
            Opened,
            Hidden,
            Exiting,
            Login(true),
            Process(Completed(Action::Start)),
            Process(Failed(Action::Stop)),
            Process(ReloadUnconfirmed),
        ] {
            assert!(feedback(prefs, notice).is_none());
        }
    }
}
