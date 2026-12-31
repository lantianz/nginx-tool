mod dialog;
mod layout;
mod native;
mod paint;
mod scroll;
mod surface;
mod tray;

use crate::{
    config::{self, Document, Edit, Server},
    history::Entry,
    nginx::Action,
    platform::{self, wide},
    ports::Owner,
    storage::{Settings, WindowPrefs},
    worker::{self, Event, Job, Worker},
};
use anyhow::{Context, Result, ensure};
use layout::id::*;
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
    sync::Arc,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};

pub fn run() -> Result<()> {
    native::run()
}
pub fn startup_error(text: &str) {
    let _graphics = surface::Session::start().ok();
    dialog::show(
        null_mut(),
        platform::dark_mode(),
        "无法启动 Nginx Tool",
        "",
        text,
        None,
    );
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Page {
    Home,
    Config,
    Logs,
    Settings,
    Editor,
}

const HISTORY_LEN: usize = 30;

struct App {
    hwnd: HWND,
    visible: Vec<u16>,
    worker: Worker,
    page: Page,
    collapsed: bool,
    busy: bool,
    finishing_save: bool,
    polling: bool,
    pending: bool,
    indicator: Option<tray::Indicator>,
    tray_menu: Option<POINT>,
    tray_job: Option<u16>,
    window_pending: Option<WindowPrefs>,
    admin: bool,
    system_dark: bool,
    dark: Option<bool>,
    notice: String,
    progress: String,
    error: bool,
    status: Result<usize, String>,
    memory: Vec<usize>,
    sampled_at: Option<std::time::Instant>,
    settings: Settings,
    draft: Settings,
    port: u16,
    owners: Vec<Owner>,
    doc: Option<Arc<Document>>,
    mode: usize,
    state: usize,
    category: Option<String>,
    matches: Vec<usize>,
    edit_index: Option<usize>,
    readonly: bool,
    location: usize,
    logs: Vec<Arc<Entry>>,
    filtered: Vec<usize>,
    only_changes: bool,
    level: usize,
    scope: usize,
}

impl App {
    fn new(hwnd: HWND) -> Result<Self> {
        Ok(Self {
            hwnd,
            visible: vec![],
            worker: worker::start(hwnd as isize)?,
            page: Page::Home,
            collapsed: false,
            busy: false,
            finishing_save: false,
            polling: false,
            pending: false,
            indicator: None,
            tray_menu: None,
            tray_job: None,
            window_pending: None,
            admin: platform::is_admin(),
            system_dark: platform::dark_mode(),
            dark: None,
            notice: "就绪".into(),
            progress: String::new(),
            error: false,
            status: Err("等待读取".into()),
            memory: Vec::new(),
            sampled_at: None,
            settings: Settings::default(),
            draft: Settings::default(),
            port: 0,
            owners: vec![],
            doc: None,
            mode: 0,
            state: 0,
            category: None,
            matches: vec![],
            edit_index: None,
            readonly: false,
            location: 0,
            logs: vec![],
            filtered: vec![],
            only_changes: false,
            level: 0,
            scope: 0,
        })
    }
    fn note(&mut self, text: impl Into<String>, error: bool) {
        self.notice = text.into();
        self.error = error;
        self.render();
    }
    fn confirm(&self, title: &str, summary: &str, details: &str, action: &str) -> bool {
        dialog::show(
            self.hwnd,
            self.dark.unwrap_or_default(),
            title,
            summary,
            details,
            Some(action),
        )
    }
    fn confirm_process(&self, action: Action) -> bool {
        if !self.settings.window.confirm_actions {
            return true;
        }
        let (title, summary, label) = match action {
            Action::Start => ("启动 Nginx？", "将使用以下程序和配置启动服务。", "启动"),
            Action::Stop => ("停止 Nginx？", "服务将停止接收新连接。", "停止"),
            Action::Restart => ("重启 Nginx？", "重启期间服务可能短暂中断。", "重启"),
            Action::Reload => (
                "重载配置？",
                "将应用磁盘上的配置，未保存的编辑不会生效。",
                "重载",
            ),
            Action::Test => return true,
        };
        self.confirm(
            title,
            summary,
            &format!(
                "{}\n{}",
                self.settings.nginx_path, self.settings.config_path
            ),
            label,
        )
    }
    fn window_prefs(&self) -> WindowPrefs {
        self.window_pending.unwrap_or(self.settings.window)
    }
    fn unsaved_settings(&self) -> bool {
        if self.page != Page::Settings
            || (self.busy && self.tray_job.is_none() && self.window_pending.is_none())
        {
            return false;
        }
        let days = if self.visible.contains(&DAYS) {
            self.get(DAYS).parse::<u32>().ok()
        } else {
            Some(self.draft.log_retention_days)
        };
        self.get(EXE) != self.settings.nginx_path
            || self.get(CONF) != self.settings.config_path
            || self.draft.theme != self.settings.theme
            || self.draft.auto_reload_after_save != self.settings.auto_reload_after_save
            || days != Some(self.settings.log_retention_days)
    }
    fn can_leave(&self) -> bool {
        if self.unsaved_settings() {
            return self.confirm("放弃未保存的设置？", "离开后将丢失本次修改。", "", "放弃");
        }
        if self.page == Page::Editor && !self.readonly {
            if self.busy {
                return false;
            }
            if self.send(CODE, EM_GETMODIFY, 0, 0) != 0 || self.send(GROUP, EM_GETMODIFY, 0, 0) != 0
            {
                return self.confirm(
                    "放弃未保存的修改？",
                    "离开后将丢失当前 Server 草稿。",
                    "",
                    "放弃",
                );
            }
        }
        true
    }
    fn window_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) != 0 && IsIconic(self.hwnd) == 0 }
    }
    fn poll_status(&mut self, visible: bool) {
        if !self.busy && !self.settings.nginx_path.is_empty() {
            self.submit(if visible {
                Job::Status
            } else {
                Job::TrayStatus
            });
        }
    }
    fn submit(&mut self, job: Job) {
        if self.busy {
            self.note("任务正在进行，请稍后再试", true);
            return;
        }
        if matches!(job, Job::Status | Job::TrayStatus) {
            if !self.polling {
                self.polling = self.worker.tx.try_send(job).is_ok();
            }
            return;
        }
        let text = match &job {
            Job::Change(..) => "正在校验并保存配置…",
            Job::Load => "正在读取配置…",
            Job::Logs => "正在读取日志…",
            Job::Inspect(_) | Job::Detail(_) => "正在查询进程信息…",
            Job::Init(_) => "正在加载偏好设置…",
            Job::Settings(_) => "正在保存设置…",
            Job::Window(_) => "",
            Job::Process(Action::Reload) => "正在校验配置并核实重载结果…",
            _ => "正在处理…",
        };
        if self.worker.tx.try_send(job).is_err() {
            self.note("后台任务不可用", true);
            return;
        }
        self.busy = true;
        self.progress = text.into();
        self.error = false;
        if self.page == Page::Editor {
            self.lock_editor(true);
        }
        self.render();
    }
    fn lock_editor(&self, lock: bool) {
        for id in [CODE, GROUP] {
            self.send(id, EM_SETREADONLY, (self.readonly || lock) as usize, 0);
        }
    }

    fn update_status(&mut self, status: Result<usize, String>, memory_changed: bool) {
        self.polling = false;
        let changed = self.status != status;
        self.status = status;
        self.sync_tray(false);
        if !self.window_visible() {
            return;
        }
        if changed {
            self.render();
        } else if self.page == Page::Home && memory_changed {
            // Sampling must not resize or repaint the port list and editor.
            paint::refresh_memory(self);
        }
    }

    fn receive(&mut self) {
        while let Ok(event) = self.worker.rx.try_recv() {
            match event {
                Event::Settings(next) => {
                    if next.nginx_path != self.settings.nginx_path {
                        self.memory.clear();
                        self.status = Err("等待读取".into());
                    }
                    if next.config_path != self.settings.config_path {
                        self.doc = None;
                        self.matches.clear();
                        self.category = None;
                    }
                    self.settings = next;
                    self.sync_tray(false);
                    self.draft = self.settings.clone();
                    if self.page == Page::Settings {
                        self.fill_settings();
                    }
                    if self.settings.nginx_path.is_empty() && self.page == Page::Home {
                        self.notice.clear();
                    }
                }
                Event::Window(window) => {
                    // Updating these switches must leave unrelated settings drafts intact.
                    self.settings.window = window;
                    self.draft.window = window;
                }
                Event::TrayStatus(status) => {
                    // A count-only probe must not discard valid memory samples.
                    if !matches!(status, Ok(1..)) {
                        self.memory.clear();
                    }
                    self.update_status(status, false);
                }
                Event::Status(status, memory) => {
                    let stale = self.sampled_at.is_some_and(|t| t.elapsed().as_secs() > 12);
                    let changed = match memory {
                        None => !self.memory.is_empty(),
                        Some(bytes) => {
                            stale
                                || self.memory.len() < HISTORY_LEN
                                || self.memory.iter().any(|&m| m != bytes)
                        }
                    };
                    if memory.is_none() || stale {
                        self.memory.clear();
                    }
                    if let Some(bytes) = memory {
                        self.sampled_at = Some(std::time::Instant::now());
                        if self.memory.len() == HISTORY_LEN {
                            self.memory.remove(0);
                        }
                        self.memory.push(bytes);
                    }
                    self.update_status(status, changed);
                }
                Event::Ports(port, owners) => {
                    self.port = port;
                    self.owners = owners;
                    if self.page == Page::Home {
                        self.render();
                        self.port_rows();
                    }
                }
                Event::Detail(text) => self.set(PORT_DETAIL, &text),
                Event::Document(doc, saved) => {
                    // This worker is serial. Its next Done belongs to the post-save work,
                    // even when another user command has already been queued.
                    if saved {
                        self.busy = false;
                        self.finishing_save = true;
                        self.notice = "配置已保存".into();
                        if self.pending {
                            self.pending = false;
                            self.read_page();
                        }
                    }
                    if !matches!(self.page, Page::Config | Page::Editor) {
                        self.render();
                        continue;
                    }
                    self.doc = Some(doc);
                    if saved && self.page == Page::Editor {
                        self.page = Page::Config;
                        self.set(CODE, "");
                    }
                    if self.page == Page::Config {
                        self.filter();
                        self.render();
                    }
                }
                Event::Formatted(value) => {
                    self.set(CODE, &value);
                    self.send(CODE, EM_SETMODIFY, 1, 0);
                }
                Event::Located(start, end) => {
                    unsafe {
                        SetFocus(self.control(CODE));
                    }
                    self.send(CODE, EM_SETSEL, start, end as isize);
                    self.send(CODE, EM_SCROLLCARET, 0, 0);
                    self.location += 1;
                }
                Event::Logs(logs) => {
                    if self.page == Page::Logs {
                        self.logs = logs;
                        self.log_rows();
                    }
                }
                Event::Operation(operation) => {
                    tray::notify(self, tray::Notice::Process(operation));
                }
                Event::Done(result) => {
                    let post_save = std::mem::take(&mut self.finishing_save);
                    if !post_save {
                        self.window_pending = None;
                        if self.tray_job.take() == Some(LOGIN) {
                            tray::notify(self, tray::Notice::Login(result.is_ok()));
                        }
                        self.busy = false;
                        if self.page == Page::Editor {
                            self.lock_editor(false);
                        }
                    }
                    match result {
                        Ok(s) if !s.is_empty() => {
                            self.error = false;
                            self.notice = s;
                        }
                        Err(e) => {
                            self.error = true;
                            self.notice = e;
                        }
                        _ => {}
                    }
                    if !post_save && self.pending {
                        self.pending = false;
                        self.read_page();
                    } else {
                        self.render();
                    }
                }
            }
        }
    }

    fn navigate(&mut self, page: Page) {
        if !self.can_leave() {
            return;
        }
        if self.page == Page::Editor {
            self.set(CODE, "");
        }
        if self.page == Page::Logs && page != Page::Logs {
            self.logs.clear();
            self.filtered.clear();
            paint::clear_rows(LOG_LIST);
            self.set(LOG_DETAIL, "");
        }
        if page != Page::Config && page != Page::Editor {
            self.doc = None;
            self.matches.clear();
            paint::clear_rows(SERVERS);
        }
        self.page = page;
        self.pending = false;
        self.render();
        match page {
            Page::Home => self.port_rows(),
            Page::Settings => {
                self.draft = self.settings.clone();
                self.fill_settings();
                self.render();
            }
            Page::Config | Page::Logs => self.read_page(),
            _ => {}
        }
    }
    fn read_page(&mut self) {
        if self.busy {
            self.pending = true;
            return;
        }
        match self.page {
            Page::Config => {
                self.doc = None;
                self.filter();
                self.submit(Job::Load);
            }
            Page::Logs => self.submit(Job::Logs),
            _ => {}
        }
    }
    fn fill_settings(&self) {
        self.set(EXE, &self.settings.nginx_path);
        self.set(CONF, &self.settings.config_path);
        self.set(DAYS, &self.settings.log_retention_days.to_string());
    }
    fn port_rows(&self) {
        let owners = self.owners.clone();
        self.rows(
            PORTS,
            owners.len(),
            if self.port == 0 {
                "等待查询\n输入端口号后按 Enter"
            } else {
                "端口空闲\n未发现监听进程"
            },
            move |index| {
                let o = owners.get(index)?;
                let file = o.path.rsplit('\\').next().unwrap_or("");
                Some(format!(
                    "{file}    ·    PID {}\n{}",
                    o.pid,
                    o.addresses.join("  ")
                ))
            },
        );
        self.port_detail();
    }
    fn port_detail(&self) {
        if let Some(o) = self.selected(PORTS).and_then(|i| self.owners.get(i)) {
            self.set(PORT_DETAIL, &o.description());
        } else if self.port != 0 {
            self.set(PORT_DETAIL, &format!("端口 {} 当前空闲", self.port));
        }
    }
    fn port_action(&mut self, id: u16) -> Result<()> {
        let port = self
            .get(PORT)
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .context("请输入 1 至 65535 之间的端口号")?;
        if id == INSPECT {
            self.submit(Job::Inspect(port));
            return Ok(());
        }
        ensure!(port == self.port, "端口已改变，请先重新查询");
        let all = id == RELEASE;
        let owners = if all {
            self.owners.clone()
        } else {
            let o = self
                .selected(PORTS)
                .and_then(|i| self.owners.get(i))
                .context("请先选择进程")?
                .clone();
            if id == MORE {
                self.submit(Job::Detail(o));
                return Ok(());
            }
            vec![o]
        };
        ensure!(!owners.is_empty(), "端口没有占用进程");
        let list = owners
            .iter()
            .map(Owner::description)
            .collect::<Vec<_>>()
            .join("\n\n");
        if self.confirm(
            &format!(
                "{}端口 {port} 的进程？",
                if all {
                    "结束全部占用"
                } else {
                    "结束占用"
                }
            ),
            "强制结束进程可能丢失未保存的数据。",
            &list,
            if all { "释放端口" } else { "结束进程" },
        ) {
            self.submit(Job::Release(port, owners, all));
        }
        Ok(())
    }
    fn filter(&mut self) {
        let query = self.get(QUERY);
        self.matches.clear();
        let Some(doc) = &self.doc else {
            self.rows(SERVERS, 0, "未加载配置", |_| None);
            return;
        };
        for (index, s) in doc.servers.iter().enumerate() {
            if (self.state == 0 || s.enabled == (self.state == 1))
                && self
                    .category
                    .as_ref()
                    .is_none_or(|cat| cat.to_lowercase() == s.category.to_lowercase())
                && s.matches(self.mode, &query)
            {
                self.matches.push(index);
            }
        }
        let doc = doc.clone();
        let matches = self.matches.clone();
        self.rows(SERVERS, matches.len(), "无匹配结果", move |index| {
            let s = doc.servers.get(*matches.get(index)?)?;
            let domain = if s.category.is_empty() {
                String::new()
            } else {
                s.names.join(", ").replace('\t', " ")
            };
            let lines = if s.lines.0 == s.lines.1 {
                s.lines.0.to_string()
            } else {
                format!("{} – {}", s.lines.0, s.lines.1)
            };
            Some(format!(
                "{}\t{domain}\t{}\t{}\t{lines}\t{}",
                s.label().replace('\t', " "),
                s.listen.join(", ").replace('\t', " "),
                s.locations.len(),
                if s.enabled { "启用" } else { "停用" }
            ))
        });
    }
    fn selected_index(&self) -> Option<usize> {
        self.selected(SERVERS)
            .and_then(|row| self.matches.get(row).copied())
    }
    fn selected_server(&self) -> Option<&Server> {
        self.doc.as_ref()?.servers.get(self.selected_index()?)
    }

    fn editor(&mut self, id: u16) -> Result<()> {
        ensure!(self.doc.is_some(), "请先加载配置文件");
        let (index, text, category) = if id == NEW {
            (None,"server {\n    listen 8080;\n    server_name localhost;\n\n    location / {\n        root html;\n        index index.html;\n    }\n}".to_owned(),String::new())
        } else {
            let server = self.selected_server().context("请先选择 Server")?;
            (
                self.selected_index(),
                self.doc.as_ref().unwrap().editor_text(server),
                server.category.clone(),
            )
        };
        self.edit_index = index;
        self.readonly = id == SHOW;
        self.page = Page::Editor;
        self.location = 0;
        self.render();
        self.set(CODE, &text);
        self.set(GROUP, &category);
        self.set(FIND, "");
        self.lock_editor(false);
        self.send(CODE, EM_SETMODIFY, 0, 0);
        self.send(GROUP, EM_SETMODIFY, 0, 0);
        unsafe {
            SetFocus(self.control(if self.readonly { FIND } else { CODE }));
        }
        Ok(())
    }
    fn change(&mut self, id: u16) -> Result<()> {
        let doc = self.doc.clone().context("请先加载配置文件")?;
        let edit = match id {
            SAVE => Edit::Save {
                index: self.edit_index,
                text: self.get(CODE),
                category: self.get(GROUP),
            },
            ALL_FORMAT => {
                if !self.confirm(
                    "格式化整份配置？",
                    "校验通过后将保存到以下文件。",
                    &self.settings.config_path,
                    "格式化",
                ) {
                    return Ok(());
                }
                Edit::Format
            }
            _ => {
                let i = self.selected_index().context("请先选择 Server")?;
                let server = &doc.servers[i];
                let action = if id == DELETE {
                    "删除"
                } else if server.enabled {
                    "停用"
                } else {
                    "恢复"
                };
                if !self.confirm(
                    &format!("{action} Server？"),
                    &format!(
                        "将修改配置文件的第 {} 至 {} 行。",
                        server.lines.0, server.lines.1
                    ),
                    &format!("{}\n{}", server.label(), self.settings.config_path),
                    action,
                ) {
                    return Ok(());
                }
                if id == DELETE {
                    Edit::Delete(i)
                } else {
                    Edit::Toggle(i)
                }
            }
        };
        self.submit(Job::Change(doc, edit));
        Ok(())
    }
    fn log_rows(&mut self) {
        self.filtered = self
            .logs
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                (!self.only_changes || e.change.is_some())
                    && (self.level == 0 || e.level == layout::LEVELS[self.level])
            })
            .map(|(i, _)| i)
            .collect();
        let rows: Vec<_> = self
            .filtered
            .iter()
            .map(|i| self.logs[*i].clone())
            .collect();
        self.rows(LOG_LIST, rows.len(), "暂无记录", move |index| {
            let e = rows.get(index)?;
            Some(format!(
                "{}    ·    {}\n{}   {}",
                e.level,
                e.summary.lines().next().unwrap_or(""),
                e.stamp(),
                if e.change.is_some() {
                    "文件变更"
                } else {
                    ""
                }
            ))
        });
        self.render();
        self.log_detail();
    }
    fn log_detail(&self) {
        let text = self
            .selected(LOG_LIST)
            .and_then(|i| self.filtered.get(i))
            .and_then(|i| self.logs.get(*i))
            .map(|e| e.detail(self.scope))
            .unwrap_or_default();
        self.set(LOG_DETAIL, &text);
    }
    fn command(&mut self, id: u16, code: u32) {
        if let Err(err) = self.action(id, code) {
            self.note(format!("{err:#}"), true);
        }
    }
    fn action(&mut self, id: u16, code: u32) -> Result<()> {
        match id {
            HOME | CONFIG | LOGS | PREFS | CONFIGURE => {
                let page = match id {
                    HOME => Page::Home,
                    CONFIG => Page::Config,
                    LOGS => Page::Logs,
                    _ => Page::Settings,
                };
                if self.page != page {
                    self.navigate(page);
                }
            }
            COLLAPSE => {
                self.collapsed = !self.collapsed;
                self.render();
            }
            HINT => {
                let status = self.status.as_ref().err().map(String::as_str).unwrap_or("");
                let notice = if self.busy {
                    &self.progress
                } else {
                    &self.notice
                };
                let details = [notice.as_str(), status, &self.settings.config_path]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n\n");
                dialog::show(
                    self.hwnd,
                    self.dark.unwrap_or_default(),
                    "操作详情",
                    "",
                    &details,
                    None,
                );
            }
            BACK if self.page == Page::Editor => self.navigate(Page::Config),
            BACK => {}
            SAVE if self.page != Page::Editor || self.readonly => {}
            PORTS if code == LBN_SELCHANGE => self.port_detail(),
            LOG_LIST => {
                self.render();
                self.log_detail();
            }
            SERVERS if code == LBN_SELCHANGE => self.render(),
            MODE | STATUS | CATEGORY | RESET => {
                match id {
                    MODE => {
                        if let Some(i) = self.menu(id, &layout::MODES) {
                            self.mode = i;
                        }
                    }
                    STATUS => {
                        if let Some(i) = self.menu(id, &layout::STATES) {
                            self.state = i;
                        }
                    }
                    CATEGORY => {
                        let mut cats = std::collections::BTreeMap::new();
                        if let Some(doc) = &self.doc {
                            for s in &doc.servers {
                                if !s.category.is_empty() {
                                    cats.entry(s.category.to_lowercase())
                                        .or_insert(s.category.as_str());
                                }
                            }
                        }
                        let labels: Vec<_> = std::iter::once("全部分类")
                            .chain(cats.into_values())
                            .collect();
                        if let Some(i) = self.menu(id, &labels) {
                            self.category = (i != 0).then(|| labels[i].to_string());
                        }
                    }
                    _ => {
                        self.mode = 0;
                        self.state = 0;
                        self.category = None;
                        self.set(QUERY, "");
                    }
                }
                self.filter();
                self.render();
            }
            LOG_ALL | LOG_MODE | LEVEL => {
                if id == LOG_MODE || id == LOG_ALL {
                    self.only_changes = id == LOG_MODE;
                } else if let Some(i) = self.menu(id, &layout::LEVELS) {
                    self.level = i;
                }
                self.log_rows();
            }
            FILE_DIFF | SERVER_DIFF | LOCATION_DIFF => {
                self.scope = (id - FILE_DIFF) as usize;
                self.log_detail();
                self.render();
            }
            _ if self.busy => return Ok(()),
            START | STOP | RESTART | RELOAD | TEST
                if self.settings.nginx_path.is_empty() || self.settings.config_path.is_empty() =>
            {
                self.navigate(Page::Settings)
            }
            REFRESH => self.submit(Job::Status),
            START | STOP | RESTART | RELOAD | TEST => {
                let a = match id {
                    START => Action::Start,
                    STOP => Action::Stop,
                    RESTART => Action::Restart,
                    RELOAD => Action::Reload,
                    _ => Action::Test,
                };
                if self.confirm_process(a) {
                    self.submit(Job::Process(a));
                }
            }
            INSPECT | MORE | KILL | RELEASE => self.port_action(id)?,
            PORTS if code == LBN_DBLCLK => self.port_action(MORE)?,
            LOAD | READ_LOGS => self.read_page(),
            OPEN => self.submit(Job::OpenConfig(self.settings.config_path.clone())),
            NEW | SHOW | EDIT => self.editor(id)?,
            SERVERS if code == LBN_DBLCLK => self.editor(SHOW)?,
            SAVE | DELETE | TOGGLE | ALL_FORMAT => self.change(id)?,
            LOCATE => self.submit(Job::Locate(self.get(CODE), self.get(FIND), self.location)),
            FORMAT => self.submit(Job::Format(self.get(CODE), self.edit_index.is_some())),
            CLEAR => {
                if self.confirm(
                    "清空操作日志？",
                    "全部日志和最近三次配置差异将被永久删除。",
                    "",
                    "清空",
                ) {
                    self.submit(Job::Clear);
                }
            }
            CHOOSE_EXE | CHOOSE_CONF => {
                if let Some(path) = native::choose(self.hwnd, id == CHOOSE_EXE) {
                    self.set(if id == CHOOSE_EXE { EXE } else { CONF }, &path);
                    if id == CHOOSE_EXE
                        && self.get(CONF).trim().is_empty()
                        && let Some(dir) = std::path::Path::new(&path).parent()
                    {
                        self.set(CONF, &dir.join("conf/nginx.conf").to_string_lossy());
                    }
                }
            }
            EXTERNAL => self.submit(Job::OpenConfig(self.get(CONF))),
            ABOUT => self.submit(Job::About),
            LOGIN | ADMIN_START | CLOSE_TRAY | NOTIFICATIONS | CONFIRM_ACTIONS => {
                let mut prefs = self.settings.window;
                match id {
                    LOGIN => prefs.startup = !prefs.startup,
                    ADMIN_START => prefs.run_as_admin = !prefs.run_as_admin,
                    NOTIFICATIONS => prefs.notifications = !prefs.notifications,
                    CONFIRM_ACTIONS => prefs.confirm_actions = !prefs.confirm_actions,
                    _ => prefs.close_to_tray = !prefs.close_to_tray,
                }
                self.window_pending = Some(prefs);
                self.submit(Job::Window(prefs));
                if !self.busy {
                    self.window_pending = None;
                    self.render();
                }
            }
            LIGHT | DARK | AUTO | AUTOLOAD => {
                match id {
                    AUTOLOAD => {
                        self.draft.auto_reload_after_save = !self.draft.auto_reload_after_save
                    }
                    _ => {
                        self.draft.theme = match id {
                            LIGHT => "light",
                            DARK => "dark",
                            _ => "auto",
                        }
                        .into()
                    }
                }
                self.render();
            }
            AUTO_SWITCH => {
                let mut next = self.settings.clone();
                next.auto_reload_after_save = !next.auto_reload_after_save;
                self.submit(Job::Settings(next));
            }
            WEEK | MONTH | CUSTOM_DAYS => {
                let previous = self.draft.log_retention_days;
                self.draft.log_retention_days = match id {
                    WEEK => 7,
                    MONTH => 30,
                    _ => 0,
                };
                self.render();
                if id == CUSTOM_DAYS {
                    if previous != 0 {
                        self.set(DAYS, &previous.to_string());
                    }
                    unsafe {
                        SetFocus(self.control(DAYS));
                    }
                    self.send(DAYS, EM_SETSEL, 0, -1);
                }
            }
            APPLY => {
                self.draft.nginx_path = self.get(EXE).trim().trim_matches('"').into();
                self.draft.config_path = self.get(CONF).trim().trim_matches('"').into();
                let mut next = self.draft.clone();
                if self.visible.contains(&DAYS) {
                    next.log_retention_days = self.get(DAYS).parse().context("请输入保留天数")?;
                }
                self.submit(Job::Settings(next));
            }
            _ => {}
        }
        Ok(())
    }
}
