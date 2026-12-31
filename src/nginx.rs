use crate::{
    platform::{self, Handle},
    storage::Settings,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    io::{self, Read},
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::INVALID_HANDLE_VALUE,
    System::{Diagnostics::ToolHelp::*, ProcessStatus::*, Threading::CREATE_NO_WINDOW},
};

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Start,
    Stop,
    Restart,
    Reload,
    Test,
}

pub fn count(settings: &Settings) -> Result<usize> {
    Ok(inspect(settings, false)?.0)
}

fn working_set(handle: &Handle) -> Option<usize> {
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let mut stats = PROCESS_MEMORY_COUNTERS {
        cb: size,
        ..Default::default()
    };
    (unsafe { K32GetProcessMemoryInfo(handle.0, &mut stats, size) } != 0)
        .then_some(stats.WorkingSetSize)
}

#[cfg(test)]
#[test]
fn chart_can_sample_the_test_process_with_query_access() -> Result<()> {
    let handle = platform::process(std::process::id(), 0)?;
    assert!(working_set(&handle).is_some_and(|bytes| bytes > 0));
    Ok(())
}

// Reuse the handle opened for path matching. A partial sample would understate memory.
pub fn inspect(settings: &Settings, sample: bool) -> Result<(usize, Option<usize>)> {
    scan(settings, sample, |_, _| {})
}

fn scan(
    settings: &Settings,
    sample: bool,
    mut visit: impl FnMut(&PROCESSENTRY32W, &Handle),
) -> Result<(usize, Option<usize>)> {
    let target = settings.exe()?.to_string_lossy().to_lowercase();
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error().into());
    }
    let snapshot = Handle(snapshot);
    let mut item = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut live = unsafe { Process32FirstW(snapshot.0, &mut item) };
    let mut found = 0;
    let mut memory = sample.then_some(0usize);
    let mut denied = false;
    while live != 0 {
        let n = item
            .szExeFile
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(item.szExeFile.len());
        if String::from_utf16_lossy(&item.szExeFile[..n]).eq_ignore_ascii_case("nginx.exe") {
            match platform::process(item.th32ProcessID, 0)
                .and_then(|p| Ok((platform::image(&p)?, p)))
            {
                Ok((path, handle)) if path.to_string_lossy().to_lowercase() == target => {
                    visit(&item, &handle);
                    found += 1;
                    memory = memory.and_then(|total| total.checked_add(working_set(&handle)?));
                }
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => denied = true,
                _ => {}
            }
        }
        live = unsafe { Process32NextW(snapshot.0, &mut item) };
    }
    ensure!(found != 0 || !denied, "无法核实 Nginx 路径，请检查进程权限");
    Ok((found, memory.filter(|_| found > 0 && !denied)))
}

// Drain both pipes while the command runs, bound captured output and the wait.
pub fn output(command: &mut Command) -> Result<String> {
    fn drain(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<io::Result<Vec<u8>>> {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            pipe.by_ref().take(256 * 1024).read_to_end(&mut bytes)?;
            io::copy(&mut pipe, &mut io::sink())?;
            Ok(bytes)
        })
    }
    let mut child = command
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("命令启动失败")?;
    let out = drain(child.stdout.take().unwrap());
    let err = drain(child.stderr.take().unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("命令超时，请检查配置、权限或网络路径");
        }
        thread::sleep(Duration::from_millis(25));
    };
    let read = |task: thread::JoinHandle<io::Result<Vec<u8>>>| -> Result<String> {
        while !task.is_finished() {
            ensure!(Instant::now() < deadline, "读取命令输出超时");
            thread::sleep(Duration::from_millis(5));
        }
        Ok(platform::decode(
            &task.join().map_err(|_| anyhow::anyhow!("读取输出失败"))??,
        ))
    };
    let stdout = read(out)?;
    let stderr = read(err)?;
    ensure!(status.success(), "命令失败 ({status})\n{stderr}\n{stdout}");
    Ok(if stdout.is_empty() { stderr } else { stdout })
}

fn command(settings: &Settings, config: &Path) -> Result<Command> {
    let exe = settings.exe()?;
    let dir = exe.parent().context("程序目录无效")?;
    let mut cmd = Command::new(&exe);
    cmd.current_dir(dir)
        .arg("-p")
        .arg(format!("{}/", dir.to_string_lossy().replace('\\', "/")))
        .arg("-c")
        .arg(config.to_string_lossy().replace('\\', "/"))
        .creation_flags(CREATE_NO_WINDOW);
    Ok(cmd)
}
pub fn test(settings: &Settings, file: &Path) -> Result<String> {
    output(command(settings, file)?.arg("-t")).context("配置校验失败")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Process {
    pid: u32,
    parent: u32,
    created: u64,
}

fn processes(settings: &Settings) -> Result<Vec<Process>> {
    let mut list = Vec::new();
    let (count, _) = scan(settings, false, |entry, handle| {
        if let Ok(created) = platform::created(handle) {
            list.push(Process {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                created,
            });
        }
    })?;
    ensure!(count == list.len(), "无法核实 Nginx 进程创建时间");
    Ok(list)
}

// A successful signal alone says nothing about whether the master accepted
// the config. Track children of one unambiguous master across snapshots.
fn master(before: &[Process]) -> Option<Process> {
    let mut roots = before
        .iter()
        .filter(|p| !before.iter().any(|q| q.pid == p.parent));
    let root = *roots.next()?;
    (roots.next().is_none() && before.iter().any(|p| p.parent == root.pid)).then_some(root)
}

fn new_worker(before: &[Process], after: &[Process], parent: Process) -> Option<Process> {
    if !after.contains(&parent) {
        return None;
    }
    after
        .iter()
        .find(|p| p.parent == parent.pid && !before.contains(p))
        .copied()
}

pub enum Report {
    Complete(String),
    Unconfirmed,
}

fn reload(settings: &Settings, file: &Path) -> Result<Report> {
    let before = processes(settings)?;
    ensure!(!before.is_empty(), "Nginx 未运行，无法重载配置");
    output(command(settings, file)?.args(["-s", "reload"]))
        .context("重载失败，请核对权限及 PID 文件")?;
    let Some(parent) = master(&before) else {
        return Ok(Report::Unconfirmed);
    };
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        thread::sleep(Duration::from_millis(120));
        let Ok(after) = processes(settings) else {
            continue;
        };
        ensure!(!after.is_empty(), "重载失败，Nginx 已退出");
        if let Some(worker) = new_worker(&before, &after, parent) {
            // Ignore short-lived children. Old workers can legitimately drain
            // existing connections well beyond the verification deadline.
            thread::sleep(Duration::from_millis(300));
            if let Ok(stable) = processes(settings)
                && stable.contains(&parent)
                && stable.contains(&worker)
            {
                return Ok(Report::Complete(format!(
                    "配置重载成功\n主进程 PID {} · 新工作进程 PID {}",
                    parent.pid, worker.pid
                )));
            }
        }
    }
    Ok(Report::Unconfirmed)
}

pub fn run(settings: &Settings, action: Action) -> Result<Report> {
    let file = settings.config()?;
    if matches!(action, Action::Test) {
        return Ok(Report::Complete(format!(
            "配置校验通过\n{}",
            test(settings, &file)?
        )));
    }
    if matches!(action, Action::Reload) {
        test(settings, &file).context("未执行重载")?;
        return reload(settings, &file);
    }
    let running = count(settings)? > 0;
    if matches!(action, Action::Start) {
        ensure!(!running, "该目录的 Nginx 已在运行");
    }
    if !matches!(action, Action::Stop) {
        test(settings, &file)?;
    }
    if matches!(action, Action::Stop | Action::Restart) && running {
        output(command(settings, &file)?.args(["-s", "quit"]))
            .context("停止失败，请检查实例权限和 PID 文件")?;
        let deadline = Instant::now() + Duration::from_secs(6);
        while count(settings)? > 0 {
            ensure!(
                Instant::now() < deadline,
                "仍有进程在退出，未重复启动，请稍后刷新"
            );
            thread::sleep(Duration::from_millis(150));
        }
    }
    if matches!(action, Action::Stop) {
        return Ok(Report::Complete("Nginx 已停止".into()));
    }
    let mut child = command(settings, &file)?
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    thread::sleep(Duration::from_millis(350));
    if let Some(status) = child.try_wait()? {
        bail!("Nginx 启动后退出 ({status})，请检查 logs/error.log 和端口");
    }
    Ok(Report::Complete(
        if matches!(action, Action::Restart) {
            "Nginx 已重启"
        } else {
            "Nginx 已启动"
        }
        .into(),
    ))
}

#[test]
fn reload_tracks_the_same_master_and_a_new_child() {
    let root = Process {
        pid: 5,
        parent: 2,
        created: 10,
    };
    let old = Process {
        pid: 6,
        parent: 5,
        created: 11,
    };
    let new = Process {
        pid: 7,
        parent: 5,
        created: 12,
    };
    let before = [root, old];
    assert_eq!(master(&before), Some(root));
    assert_eq!(master(&[root]), None);
    assert_eq!(master(&[root, old, Process { pid: 8, ..root }]), None);
    assert_eq!(new_worker(&before, &before, root), None);
    assert_eq!(new_worker(&before, &[root, old, new], root), Some(new));
    assert_eq!(
        new_worker(&before, &[root, Process { parent: 1, ..new }], root),
        None
    );
    assert_eq!(
        new_worker(
            &before,
            &[
                Process {
                    created: 99,
                    ..root
                },
                new
            ],
            root
        ),
        None
    );
}
