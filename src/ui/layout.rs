use super::*;
use cpui::IconName as Icon;
use paint::{Face::*, Kind, Tone::*, View};

pub(super) mod id {
    pub const HOME: u16 = 100;
    pub const CONFIG: u16 = 101;
    pub const LOGS: u16 = 102;
    pub const PREFS: u16 = 103;
    pub const COLLAPSE: u16 = 104;
    pub const ADMIN_START: u16 = 105;
    pub const HINT: u16 = 106;
    pub const REFRESH: u16 = 107;
    pub const START: u16 = 108;
    pub const STOP: u16 = 109;
    pub const RESTART: u16 = 110;
    pub const RELOAD: u16 = 111;
    pub const TEST: u16 = 112;
    pub const CONFIGURE: u16 = 113;
    pub const PORT: u16 = 114;
    pub const INSPECT: u16 = 115;
    pub const RELEASE: u16 = 116;
    pub const KILL: u16 = 117;
    pub const MORE: u16 = 118;
    pub const PORTS: u16 = 119;
    pub const PORT_DETAIL: u16 = 120;
    pub const LOAD: u16 = 121;
    pub const OPEN: u16 = 122;
    pub const ALL_FORMAT: u16 = 123;
    pub const NEW: u16 = 124;
    pub const MODE: u16 = 125;
    pub const QUERY: u16 = 126;
    pub const STATUS: u16 = 127;
    pub const CATEGORY: u16 = 128;
    pub const RESET: u16 = 129;
    pub const SERVERS: u16 = 130;
    pub const SHOW: u16 = 131;
    pub const EDIT: u16 = 132;
    pub const TOGGLE: u16 = 133;
    pub const DELETE: u16 = 134;
    pub const BACK: u16 = 135;
    pub const FORMAT: u16 = 136;
    pub const SAVE: u16 = 137;
    pub const FIND: u16 = 138;
    pub const LOCATE: u16 = 139;
    pub const GROUP: u16 = 140;
    pub const CODE: u16 = 141;
    pub const EXE: u16 = 142;
    pub const CHOOSE_EXE: u16 = 143;
    pub const CONF: u16 = 144;
    pub const CHOOSE_CONF: u16 = 145;
    pub const EXTERNAL: u16 = 146;
    pub const LIGHT: u16 = 147;
    pub const DARK: u16 = 148;
    pub const AUTO: u16 = 149;
    pub const DAYS: u16 = 150;
    pub const WEEK: u16 = 151;
    pub const MONTH: u16 = 152;
    pub const AUTOLOAD: u16 = 153;
    pub const LOGIN: u16 = 154;
    pub const APPLY: u16 = 155;
    pub const ABOUT: u16 = 156;
    pub const LOG_MODE: u16 = 157;
    pub const LEVEL: u16 = 158;
    pub const LOG_LIST: u16 = 159;
    pub const LOG_DETAIL: u16 = 160;
    pub const FILE_DIFF: u16 = 161;
    pub const SERVER_DIFF: u16 = 162;
    pub const LOCATION_DIFF: u16 = 163;
    pub const CLEAR: u16 = 164;
    pub const READ_LOGS: u16 = 165;
    pub const AUTO_SWITCH: u16 = 166;
    pub const LOG_ALL: u16 = 167;
    pub const CUSTOM_DAYS: u16 = 168;
    pub const CLOSE_TRAY: u16 = 169;
    pub const NOTIFICATIONS: u16 = 170;
    pub const CONFIRM_ACTIONS: u16 = 171;
}

use id::*;

pub(super) const MODES: [&str; 3] = ["全文", "端口", "Location"];
pub(super) const STATES: [&str; 3] = ["全部状态", "已启用", "已停用"];
pub(super) const LEVELS: [&str; 5] = ["全部等级", "信息", "成功", "警告", "错误"];

impl View {
    fn divider(&mut self, x: i32, y: i32, w: i32) {
        self.panel([x, y, w, 1], self.colors.edge, self.colors.edge, 0);
    }
    fn segments(&mut self, x: i32, y: i32, bw: i32, choices: &[(u16, &str)], current: usize) {
        self.panel(
            [x, y, bw * choices.len() as i32 + 6, 36],
            self.colors.tint,
            self.colors.tint,
            16,
        );
        for (i, (id, label)) in choices.iter().enumerate() {
            self.button(
                *id,
                [x + 3 + i as i32 * bw, y + 3, bw, 30],
                *label,
                Segment(i == current),
            );
        }
    }
    fn dot(&mut self, x: i32, y: i32, live: bool) {
        let color = if live {
            self.colors.green
        } else {
            self.colors.muted
        };
        self.panel([x, y, 7, 7], color, color, 7);
    }
}

impl App {
    pub(super) fn view(&self, width: i32, h: i32, dpi: i32) -> View {
        let theme = if self.page == Page::Settings {
            &self.draft.theme
        } else {
            &self.settings.theme
        };
        let mut v = View::new(
            dpi,
            theme == "dark" || (theme == "auto" && self.system_dark),
        );
        v.page = self.page;
        let c = v.colors;
        let slim = self.collapsed || width < 990;
        let side = if slim { 68 } else { 196 };
        let gap = if width < 1030 { 26 } else { 36 };
        let x = side + gap;
        let w = width - x - gap;
        let y = h - 56;
        v.panel([0, 0, side, h], c.sidebar, c.sidebar, 0);
        v.panel([side - 1, 0, 1, h], c.edge, c.edge, 0);
        v.panel([19, 25, 30, 30], c.ink, c.ink, 16);
        v.center([19, 24, 30, 30], "N", Brand, c.card);
        if !slim {
            v.label([58, 20, 113, 40], "Nginx Tool", Brand, c.ink);
        }
        if width >= 990 {
            v.icon_button(
                COLLAPSE,
                if slim {
                    [12, 66, 44, 32]
                } else {
                    [152, 24, 32, 32]
                },
                if slim {
                    Icon::SidebarCollapsed
                } else {
                    Icon::Sidebar
                },
                "",
                Nav,
            );
        }
        let active = if self.page == Page::Editor {
            Page::Config
        } else {
            self.page
        };
        let top = if slim { 114 } else { 92 };
        for (id, page, icon, label, yy) in [
            (HOME, Page::Home, Icon::Server, "运行与端口", top),
            (CONFIG, Page::Config, Icon::FileCode, "配置管理", top + 48),
            (LOGS, Page::Logs, Icon::History, "操作日志", top + 96),
            (PREFS, Page::Settings, Icon::Settings, "应用设置", h - 68),
        ] {
            v.icon_button(
                id,
                [12, yy, side - 24, 40],
                icon,
                if slim { "" } else { label },
                if active == page { NavOn } else { Nav },
            );
        }
        let title = match self.page {
            Page::Home => "运行与端口",
            Page::Logs => "操作日志",
            Page::Config => "配置管理",
            Page::Settings => "应用设置",
            Page::Editor => {
                if self.readonly {
                    "Server 详情"
                } else if self.edit_index.is_some() {
                    "编辑 Server"
                } else {
                    "新增 Server"
                }
            }
        };
        v.label([x, 23, w - 260, 40], title, Title, c.ink);
        let live = self.status.as_ref().is_ok_and(|n| *n > 0);
        let state = match &self.status {
            Ok(0) => "已停止",
            Ok(_) => "运行中",
            Err(_) if self.settings.nginx_path.is_empty() => "未配置",
            Err(_) => "状态未知",
        };
        v.divider(side, h - 40, width - side);
        let mut left = x;
        if self.page != Page::Home {
            v.dot(x, h - 23, live);
            v.label(
                [x + 15, h - 40, 115, 40],
                format!("Nginx  {state}"),
                Small,
                c.soft,
            );
            left += 135;
        }
        if self.page == Page::Home {
            v.label(
                [side + 18, h - 40, 90, 40],
                if self.admin {
                    "管理员"
                } else {
                    "普通用户"
                },
                Small,
                c.soft,
            );
            left += 92;
        }
        let notice = if self.busy {
            &self.progress
        } else {
            &self.notice
        };
        if !notice.is_empty() && notice != "就绪" && notice != "已读取配置" {
            v.label(
                [left, h - 40, x + w - left - 78, 40],
                notice.lines().next().unwrap_or(""),
                Small,
                if self.error { c.red } else { c.soft },
            );
            v.button(HINT, [x + w - 64, h - 34, 64, 28], "详情", Flat);
        } else {
            v.label(
                [left, h - 40, x + w - left, 40],
                if matches!(self.page, Page::Home | Page::Config) {
                    self.settings.config_path.as_str()
                } else {
                    ""
                },
                Small,
                c.soft,
            );
        }
        match self.page {
            Page::Home => self.home(&mut v, x, w, y, state, live),
            Page::Config => self.config_page(&mut v, x, w, y),
            Page::Logs => self.history_page(&mut v, x, w, y),
            Page::Settings => self.preferences(&mut v, x, w, y),
            Page::Editor => {
                v.icon_button(
                    BACK,
                    [x + w - 94, 24, 94, 36],
                    Icon::ArrowLeft,
                    "返回",
                    Flat,
                );
                v.label([x, 87, 54, 36], "分类", Body, c.soft);
                v.input(GROUP, [x + 47, 87, 180, 36], Kind::Field);
                v.label([x + 252, 87, 78, 36], "Location", Body, c.soft);
                v.input(FIND, [x + 327, 87, w - 432, 36], Kind::Field);
                v.button(LOCATE, [x + w - 96, 87, 96, 36], "下一个", Normal);
                v.input(
                    CODE,
                    [x, 143, w, y - if self.readonly { 147 } else { 201 }],
                    Kind::Code,
                );
                v.line_numbers(self.hwnd);
                if !self.readonly {
                    v.icon_button(FORMAT, [x, y - 40, 108, 36], Icon::Format, "格式化", Normal);
                    v.icon_button(
                        SAVE,
                        [x + w - 145, y - 40, 145, 36],
                        Icon::Save,
                        "校验并保存",
                        Primary,
                    );
                }
            }
        }
        v
    }

    fn home(&self, v: &mut View, x: i32, w: i32, y: i32, state: &str, live: bool) {
        let c = v.colors;
        let end = x + w;
        v.icon_button(
            CONFIGURE,
            [end - 168, 25, 112, 36],
            Icon::Settings,
            "路径设置",
            Normal,
        );
        v.icon_button(REFRESH, [end - 44, 25, 44, 36], Icon::Refresh, "", Normal);
        v.card([x, 88, w, 157]);
        let sx = x + 24;
        v.panel([sx, 113, 44, 44], c.tint, c.tint, 22);
        v.icon([sx, 113, 44, 44], Icon::Server, c.ink);
        let row = if self.settings.nginx_path.is_empty() {
            120
        } else {
            108
        };
        v.label([sx + 58, row, 70, 28], "Nginx", Brand, c.ink);
        v.dot(sx + 122, row + 11, live);
        v.label([sx + 136, row, 90, 28], state, Body, c.soft);
        v.label(
            [sx + 58, 137, w - 432, 24],
            &self.settings.nginx_path,
            Body,
            c.soft,
        );

        v.label([end - 325, 106, 64, 24], "进程数", Small, c.soft);
        v.label(
            [end - 325, 130, 66, 32],
            self.status
                .as_ref()
                .map_or_else(|_| "—".into(), |n| n.to_string()),
            Number,
            c.ink,
        );
        v.panel([end - 262, 115, 1, 40], c.edge, c.edge, 0);
        v.chart([end - 237, 106, 213, 56], &self.memory);
        let actions = [
            (START, Icon::Play, "启动"),
            (STOP, Icon::Stop, "停止"),
            (RESTART, Icon::RotateCcw, "重启"),
            (RELOAD, Icon::Refresh, "重载配置"),
            (TEST, Icon::ShieldCheck, "校验配置"),
        ];
        for (i, (id, icon, text)) in actions.into_iter().enumerate() {
            let a = (w - 38) * i as i32 / 5;
            let b = (w - 38) * (i as i32 + 1) / 5;
            v.icon_button(
                id,
                [sx + a, 182, b - a - 10, 39],
                icon,
                text,
                if (id == START && !live) || (id == RELOAD && live) {
                    Primary
                } else {
                    Normal
                },
            );
        }
        let results = !self.owners.is_empty();
        v.label([x, 275, 172, 36], "端口查询", Heading, c.ink);
        if results {
            v.button(MORE, [end - 307, 275, 101, 34], "进程详情", Normal);
            v.button(KILL, [end - 196, 275, 94, 34], "结束进程", Normal);
            v.button(RELEASE, [end - 96, 275, 96, 34], "释放端口", Danger);
        }
        let field_w = (w * 42 / 100).max(285);
        v.input(PORT, [x, 326, field_w - 119, 40], Kind::Field);
        v.icon_button(
            INSPECT,
            [x + field_w - 109, 326, 109, 40],
            Icon::Search,
            "查询",
            Primary,
        );
        if results {
            v.input(PORTS, [x, 383, field_w, y - 385], Kind::List);
            v.input(
                PORT_DETAIL,
                [x + field_w + 18, 326, w - field_w - 18, y - 328],
                Kind::Read,
            );
        } else if self.port != 0 {
            v.dot(x + 2, 401, true);
            v.label(
                [x + 18, 386, w - 18, 36],
                format!("端口 {} 未被占用", self.port),
                Body,
                c.ink,
            );
        }
    }

    fn config_page(&self, v: &mut View, x: i32, w: i32, y: i32) {
        let c = v.colors;
        let end = x + w;
        v.icon_button(
            NEW,
            [end - 142, 24, 142, 38],
            Icon::Plus,
            "新增 Server",
            Primary,
        );
        v.label([end - 333, 24, 100, 38], "保存后重载", Body, c.soft);
        v.button(
            AUTO_SWITCH,
            [end - 237, 24, 52, 38],
            "保存后重载",
            Switch(self.settings.auto_reload_after_save),
        );
        v.button(
            MODE,
            [x, 89, 108, 36],
            format!("{}  ▾", MODES[self.mode]),
            Normal,
        );
        v.input(QUERY, [x + 117, 89, w - 462, 36], Kind::Field);
        v.button(
            STATUS,
            [end - 335, 89, 108, 36],
            format!("{}  ▾", STATES[self.state]),
            Normal,
        );
        v.button(
            CATEGORY,
            [end - 218, 89, 146, 36],
            format!("{}  ▾", self.category.as_deref().unwrap_or("全部分类")),
            Normal,
        );
        v.button(RESET, [end - 64, 89, 64, 36], "重置", Flat);
        let total = self.doc.as_ref().map_or(0, |d| d.servers.len());
        let enabled = self
            .doc
            .as_ref()
            .map_or(0, |d| d.servers.iter().filter(|s| s.enabled).count());
        let summary = if total == self.matches.len() {
            format!(
                "{} 个 Server    ·    {} 启用    {} 停用",
                total,
                enabled,
                total - enabled
            )
        } else {
            format!("匹配 {} / {}", self.matches.len(), total)
        };
        v.label([x, 144, w - 452, 34], summary, Small, c.soft);
        for (id, dx, bw, icon, text) in [
            (LOAD, 452, 102, Icon::Refresh, "重新读取"),
            (OPEN, 346, 102, Icon::FolderOpen, "打开文件"),
            (ALL_FORMAT, 240, 126, Icon::Format, "格式化全文"),
            (RELOAD, 110, 110, Icon::Sync, "重载配置"),
        ] {
            v.icon_button(id, [end - dx, 144, bw, 34], icon, text, Flat);
        }
        v.panel([x, 192, w, 37], c.faint, c.faint, 12);
        for (pct, label) in [
            (0, "项目 / 域名"),
            (37, "监听"),
            (59, "Location"),
            (72, "配置行"),
            (86, "状态"),
        ] {
            let left = x + (w - scroll::LANE) * pct / 100 + 13;
            v.label([left, 192, 100, 37], label, Small, c.soft);
        }
        v.input(SERVERS, [x, 234, w, y - 300], Kind::List);
        if !self.matches.is_empty() {
            v.divider(x, y - 57, w);
            v.icon_button(EDIT, [x, y - 39, 96, 36], Icon::Edit, "编辑", Primary);
            v.button(SHOW, [x + 106, y - 39, 98, 36], "查看详情", Normal);
            v.button(
                TOGGLE,
                [x + 214, y - 39, 98, 36],
                if self.selected_server().is_some_and(|s| !s.enabled) {
                    "恢复启用"
                } else {
                    "临时停用"
                },
                Normal,
            );
            v.icon_button(
                DELETE,
                [end - 88, y - 39, 88, 36],
                Icon::Trash,
                "删除",
                Danger,
            );
        }
    }

    fn history_page(&self, v: &mut View, x: i32, w: i32, y: i32) {
        let c = v.colors;
        let end = x + w;
        v.icon_button(
            READ_LOGS,
            [end - 145, 24, 44, 36],
            Icon::Refresh,
            "",
            Normal,
        );
        v.button(CLEAR, [end - 96, 24, 96, 36], "清空日志", Danger);
        v.segments(
            x,
            88,
            92,
            &[(LOG_ALL, "全部日志"), (LOG_MODE, "文件变更")],
            usize::from(self.only_changes),
        );
        v.button(
            LEVEL,
            [x + 205, 88, 119, 36],
            format!("{}  ▾", LEVELS[self.level]),
            Normal,
        );
        let count = |level: &str| self.logs.iter().filter(|e| e.level == level).count();
        v.label(
            [end - 343, 88, 343, 36],
            format!(
                "共 {} 条     ·     变更 {}     ·     成功 {}     ·     错误 {}",
                self.logs.len(),
                self.logs.iter().filter(|e| e.change.is_some()).count(),
                count("成功"),
                count("错误")
            ),
            Body,
            c.soft,
        );
        v.divider(x, 146, w);
        let current = self
            .selected(LOG_LIST)
            .and_then(|i| self.filtered.get(i))
            .and_then(|i| self.logs.get(*i));
        let details = current.is_some_and(|entry| {
            entry.change.is_some()
                || entry.summary.contains('\n')
                || entry.summary.chars().count() > 45
        });
        let split = w * 40 / 100;
        v.input(
            LOG_LIST,
            [x, 166, if details { split - 16 } else { w }, y - 170],
            Kind::List,
        );
        if !details {
            return;
        }
        v.panel([x + split, 166, 1, y - 170], c.edge, c.edge, 0);
        let has_change = current.is_some_and(|entry| entry.change.is_some());
        let mut top = 166;
        if has_change {
            v.segments(
                x + split + 20,
                top,
                94,
                &[
                    (FILE_DIFF, "文件"),
                    (SERVER_DIFF, "Server"),
                    (LOCATION_DIFF, "Location"),
                ],
                self.scope,
            );
            top += 50;
        }
        v.input(
            LOG_DETAIL,
            [x + split + 20, top, w - split - 20, y - top - 4],
            Kind::Read,
        );
    }

    fn preferences(&self, v: &mut View, x: i32, w: i32, y: i32) {
        let c = v.colors;
        let end = x + w;
        v.button(APPLY, [end - 116, 24, 116, 38], "保存设置", Primary);
        let step = ((y - 141) / 7).clamp(51, 72);
        let rows = |index: i32| 78 + step * index + if index > 3 { 18 } else { 0 };
        let left = x + 166;
        for (i, label, icon) in [
            (0, "Nginx 程序", Icon::Server),
            (1, "配置文件", Icon::FileConfig),
            (2, "界面主题", Icon::Palette),
            (3, "日志保留", Icon::History),
        ] {
            let top = rows(i);
            v.icon([x, top, 22, 36], icon, c.soft);
            v.label([x + 34, top, 145, 36], label, Body, c.ink);
            if i != 3 {
                v.divider(x, top + (step + 36) / 2, w);
            }
        }
        for (i, id, browse) in [(0, EXE, CHOOSE_EXE), (1, CONF, CHOOSE_CONF)] {
            let top = rows(i);
            let extra = if i == 1 { 53 } else { 0 };
            v.input(id, [left, top, w - 262 - extra, 36], Kind::Field);
            v.button(browse, [end - 86 - extra, top, 86, 36], "浏览", Normal);
            if i == 1 {
                v.icon_button(
                    EXTERNAL,
                    [end - 44, top, 44, 36],
                    Icon::ExternalLink,
                    "",
                    Normal,
                );
            }
        }
        let theme = match self.draft.theme.as_str() {
            "light" => 0,
            "dark" => 1,
            _ => 2,
        };
        v.segments(
            end - 300,
            rows(2),
            98,
            &[(LIGHT, "浅色"), (DARK, "深色"), (AUTO, "跟随系统")],
            theme,
        );
        let preset = match self.draft.log_retention_days {
            7 => 0,
            30 => 1,
            _ => 2,
        };
        v.segments(
            end - 300,
            rows(3),
            98,
            &[(WEEK, "7 天"), (MONTH, "30 天"), (CUSTOM_DAYS, "自定义")],
            preset,
        );
        if preset == 2 {
            v.input(DAYS, [end - 420, rows(3), 74, 36], Kind::Field);
            v.label([end - 335, rows(3), 22, 36], "天", Body, c.soft);
        }
        let prefs = self.window_prefs();
        let col = (w - 24) / 2;
        for (index, (id, label, icon, on)) in [
            (LOGIN, "开机自启", Icon::Power, prefs.startup),
            (
                ADMIN_START,
                "以管理员身份启动",
                Icon::ShieldCheck,
                prefs.run_as_admin,
            ),
            (
                CLOSE_TRAY,
                "关闭时最小化到托盘",
                Icon::PanelBottomCollapsed,
                prefs.close_to_tray,
            ),
            (NOTIFICATIONS, "系统通知", Icon::Bell, prefs.notifications),
            (
                AUTOLOAD,
                "保存后重载",
                Icon::Refresh,
                self.draft.auto_reload_after_save,
            ),
            (
                CONFIRM_ACTIONS,
                "危险操作确认",
                Icon::Shield,
                prefs.confirm_actions,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let row = index as i32 / 2;
            let left = x + (col + 24) * (index as i32 % 2);
            let top = rows(row + 4);
            if row == 0 {
                v.card([left, top - (step - 36) / 2, col, step * 3]);
            } else {
                v.divider(left + 16, top - (step - 36) / 2, col - 32);
            }
            v.icon([left + 15, top, 22, 36], icon, c.soft);
            v.label([left + 48, top, col - 120, 36], label, Body, c.ink);
            v.button(id, [left + col - 64, top, 52, 36], label, Switch(on));
        }
        v.label(
            [x, y - 28, 250, 30],
            concat!("Nginx Tool    v", env!("CARGO_PKG_VERSION")),
            Small,
            c.soft,
        );
        v.icon_button(
            ABOUT,
            [end - 95, y - 32, 95, 36],
            Icon::ExternalLink,
            "GitHub",
            Flat,
        );
    }
}
