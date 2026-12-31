use crate::{
    config::{self, Document, Edit},
    history::{self, Change, Entry},
    nginx::{self, Action},
    ports::{self, Owner},
    storage::{self, Settings, WindowPrefs},
};
use anyhow::{Context, Result, ensure};
use std::{
    sync::{
        Arc,
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const READY: u32 = WM_APP + 1;
pub enum Job {
    Init(Result<Settings>),
    Settings(Settings),
    Window(WindowPrefs),
    Status,
    TrayStatus,
    Process(Action),
    Inspect(u16),
    Release(u16, Vec<Owner>, bool),
    Detail(Owner),
    Load,
    Change(Arc<Document>, Edit),
    Format(String, bool),
    Locate(String, String, usize),
    Logs,
    Clear,
    OpenConfig(String),
    About,
}

pub enum Event {
    Settings(Settings),
    Window(WindowPrefs),
    Status(Result<usize, String>, Option<usize>),
    TrayStatus(Result<usize, String>),
    Ports(u16, Vec<Owner>),
    Detail(String),
    Document(Arc<Document>, bool),
    Formatted(String),
    Located(usize, usize),
    Logs(Vec<Arc<Entry>>),
    Operation(Operation),
    Done(Result<String, String>),
}

#[derive(Clone, Copy)]
pub enum Operation {
    Completed(Action),
    Failed(Action),
    ReloadUnconfirmed,
}

fn process(
    settings: &Settings,
    action: Action,
    saved: bool,
    send: &impl Fn(Event),
    log: &mut impl FnMut(&str, &str, Option<Change>, u32),
) -> Result<String> {
    let prefix = if saved { "配置已保存 · " } else { "" };
    let (operation, level, result) = match nginx::run(settings, action) {
        Ok(nginx::Report::Complete(msg)) => (
            Operation::Completed(action),
            "成功",
            Ok(format!("{prefix}{msg}")),
        ),
        Ok(nginx::Report::Unconfirmed) => (
            Operation::ReloadUnconfirmed,
            "警告",
            Ok(format!(
                "{prefix}未能确认重载结果，请检查 Nginx 错误日志\n配置校验通过，但未能确认新工作进程持续运行。"
            )),
        ),
        Err(e) => (
            Operation::Failed(action),
            if saved { "警告" } else { "错误" },
            Err(format!("{prefix}{e:#}")),
        ),
    };
    send(Event::Operation(operation));
    let msg = match &result {
        Ok(s) | Err(s) => s,
    };
    log(level, msg, None, settings.log_retention_days);
    result.map_err(anyhow::Error::msg)
}

pub struct Worker {
    pub tx: SyncSender<Job>,
    pub rx: Receiver<Event>,
}

pub fn start(window: isize) -> Result<Worker> {
    // One optional status probe and one user command may coexist.
    let (tx, jobs) = mpsc::sync_channel(2);
    let (events, rx) = mpsc::channel();
    thread::Builder::new()
        .name("nginx-worker".into())
        .spawn(move || {
            let send = |event| {
                if events.send(event).is_ok() {
                    unsafe {
                        PostMessageW(window as _, READY, 0, 0);
                    }
                }
            };
            let mut settings = Settings::default();
            while let Ok(job) = jobs.recv() {
                let poll = matches!(job, Job::Status | Job::TrayStatus);
                let silent = matches!(
                    job,
                    Job::Logs
                        | Job::Format(..)
                        | Job::Locate(..)
                        | Job::Detail(_)
                        | Job::Clear
                        | Job::About
                );
                let refresh = matches!(
                    job,
                    Job::Init(_) | Job::Settings(_) | Job::Process(_) | Job::Release(..)
                );
                let mut logs_ok = true;
                let added = std::cell::Cell::new(false);
                let mut log = |level: &str, message: &str, change: Option<Change>, days: u32| {
                    added.set(true);
                    let save = || -> Result<()> {
                        let mut entries: Vec<Entry> =
                            storage::read_json(&storage::data("logs.json")?)?;
                        entries.insert(0, Entry::new(level, message, change));
                        history::store(&mut entries, days)
                    };
                    logs_ok &= save().is_ok();
                };
                let result = (|| -> Result<String> {
                    match job {
                        Job::Init(initial) => {
                            settings = initial?;
                            let mut entries: Vec<Entry> =
                                storage::read_json(&storage::data("logs.json")?)?;
                            if !entries.is_empty() {
                                history::store(&mut entries, settings.log_retention_days)?;
                            }
                            Ok(String::new())
                        }
                        Job::Settings(next) => {
                            next.save()?;
                            settings = next;
                            send(Event::Settings(settings.clone()));
                            Ok("设置已保存".into())
                        }
                        Job::Window(window) => {
                            let change_admin = settings.window.run_as_admin != window.run_as_admin;
                            let mut next = settings.clone();
                            next.window = window;
                            next.save()?;
                            settings = next;
                            send(Event::Window(window));
                            Ok(if change_admin {
                                "管理员启动设置将在下次启动时生效".into()
                            } else {
                                "偏好已保存".into()
                            })
                        }
                        Job::Status => {
                            send(status(&settings));
                            Ok(String::new())
                        }
                        Job::TrayStatus => {
                            send(Event::TrayStatus(
                                nginx::count(&settings).map_err(|e| e.to_string()),
                            ));
                            Ok(String::new())
                        }
                        Job::Process(action) => process(&settings, action, false, &send, &mut log),
                        Job::Inspect(port) => {
                            let rows = ports::inspect(port)?;
                            let msg = format!("端口 {port} · {} 个占用进程", rows.len());
                            send(Event::Ports(port, rows));
                            Ok(msg)
                        }
                        Job::Detail(owner) => {
                            send(Event::Detail(ports::detail(&owner)?));
                            Ok(String::new())
                        }
                        Job::Release(port, owners, all) => {
                            let result = ports::release(port, &owners, all);
                            send(Event::Ports(port, ports::inspect(port)?));
                            result
                        }
                        Job::Load => {
                            let doc = storage::load_config(&settings.config()?)?;
                            send(Event::Document(Arc::new(doc), false));
                            Ok("已读取配置".into())
                        }
                        Job::Change(doc, edit) => {
                            let file = settings.config()?;
                            let action = match edit {
                                Edit::Toggle(i)
                                    if doc.servers.get(i).is_some_and(|s| s.enabled) =>
                                {
                                    "停用 Server"
                                }
                                Edit::Toggle(_) => "恢复 Server",
                                Edit::Delete(_) => "删除 Server",
                                Edit::Save { index: None, .. } => "新增 Server",
                                Edit::Save { .. } => "更新 Server",
                                Edit::Format => "格式化全文",
                            };
                            let (next, index) = doc.change(edit)?;
                            storage::replace(&file, &doc.source, &next.source, |path| {
                                nginx::test(&settings, path).map(|_| ())
                            })?;
                            let next = Arc::new(next);
                            send(Event::Document(next.clone(), true));
                            let change = Change::between(&settings.config_path, &doc, &next, index);
                            log("成功", action, Some(change), settings.log_retention_days);
                            if settings.auto_reload_after_save {
                                if nginx::count(&settings).is_ok_and(|n| n == 0) {
                                    return Ok("配置已保存 · Nginx 未运行，已跳过重载".into());
                                }
                                process(&settings, Action::Reload, true, &send, &mut log)
                            } else {
                                Ok("配置已保存 · 自动重载已关闭".into())
                            }
                        }
                        Job::Format(text, nested) => {
                            send(Event::Formatted(config::indent(
                                &text,
                                usize::from(nested),
                            )?));
                            Ok("已格式化草稿，尚未保存".into())
                        }
                        Job::Locate(text, q, from) => {
                            let query = q.trim().to_lowercase();
                            let matches: Vec<_> = config::locations(&text)?
                                .into_iter()
                                .filter(|(k, _)| k.to_lowercase().contains(&query))
                                .collect();
                            ensure!(!matches.is_empty(), "没有匹配的 Location");
                            let (name, span) = &matches[from % matches.len()];
                            let start = text[..span.start].encode_utf16().count();
                            let end = start + text[span.clone()].encode_utf16().count();
                            send(Event::Located(start, end));
                            Ok(format!(
                                "location {name} · {}/{}",
                                from % matches.len() + 1,
                                matches.len()
                            ))
                        }
                        Job::Logs => {
                            let mut entries: Vec<Entry> =
                                storage::read_json(&storage::data("logs.json")?)?;
                            history::retain(
                                &mut entries,
                                settings.log_retention_days,
                                history::now(),
                            );
                            send(Event::Logs(entries.into_iter().map(Arc::new).collect()));
                            Ok(String::new())
                        }
                        Job::Clear => {
                            history::store(&mut vec![], settings.log_retention_days)?;
                            send(Event::Logs(vec![]));
                            Ok("日志已清空".into())
                        }
                        Job::OpenConfig(path) => {
                            let file = std::path::Path::new(&path);
                            ensure!(file.is_absolute() && file.is_file(), "请选择有效的配置文件");
                            let dir = std::env::var_os("SystemRoot").context("找不到系统目录")?;
                            std::process::Command::new(
                                std::path::PathBuf::from(dir).join("System32/notepad.exe"),
                            )
                            .arg(file)
                            .spawn()?;
                            Ok("已在记事本打开配置".into())
                        }
                        Job::About => {
                            use std::ptr::null;
                            use windows_sys::{
                                Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOW},
                                core::w,
                            };
                            let result = unsafe {
                                ShellExecuteW(
                                    std::ptr::null_mut(),
                                    w!("open"),
                                    w!("https://github.com/lantianz/nginx-tool"),
                                    null(),
                                    null(),
                                    SW_SHOW,
                                )
                            };
                            ensure!(result as isize > 32, "无法打开项目主页");
                            Ok(String::new())
                        }
                    }
                })();
                if poll {
                    continue;
                }
                if refresh {
                    send(status(&settings));
                }
                if !silent && !added.get() {
                    let (level, msg) = match &result {
                        Ok(msg) => ("成功", msg.clone()),
                        Err(e) => ("错误", format!("{e:#}")),
                    };
                    if !msg.is_empty() {
                        log(level, &msg, None, settings.log_retention_days);
                    }
                }
                send(Event::Done(if !logs_ok {
                    Err(format!(
                        "{} · 操作日志写入失败",
                        result.unwrap_or_else(|e| format!("{e:#}"))
                    ))
                } else {
                    result.map_err(|e| format!("{e:#}"))
                }));
            }
        })?;
    Ok(Worker { tx, rx })
}

fn status(settings: &Settings) -> Event {
    match nginx::inspect(settings, true) {
        Ok((count, memory)) => Event::Status(Ok(count), memory),
        Err(e) => Event::Status(Err(e.to_string()), None),
    }
}
