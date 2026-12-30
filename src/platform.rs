use anyhow::{Result, ensure};
use std::{
    io,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Globalization::MultiByteToWideChar,
        Storage::FileSystem::FileTimeToLocalFileTime,
        System::{Com::*, Registry::*, Threading::*, Time::FileTimeToSystemTime},
        UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::w,
};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

pub struct Handle(pub HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

pub fn process(pid: u32, access: u32) -> io::Result<Handle> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | access, 0, pid) };
    if handle.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(Handle(handle))
    }
}

pub fn image(handle: &Handle) -> io::Result<PathBuf> {
    let mut buf = vec![0; 32768];
    let mut len = buf.len() as u32;
    if unsafe { QueryFullProcessImageNameW(handle.0, 0, buf.as_mut_ptr(), &mut len) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(PathBuf::from(String::from_utf16_lossy(
        &buf[..len as usize],
    )))
}

pub fn created(handle: &Handle) -> io::Result<u64> {
    let mut time = FILETIME::default();
    let mut other = [FILETIME::default(); 3];
    if unsafe {
        GetProcessTimes(
            handle.0,
            &mut time,
            &mut other[0],
            &mut other[1],
            &mut other[2],
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64)
}

pub fn local_time(ticks: u64) -> String {
    let t = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut local = FILETIME::default();
    let mut tm = SYSTEMTIME::default();
    unsafe {
        if FileTimeToLocalFileTime(&t, &mut local) == 0
            || FileTimeToSystemTime(&local, &mut tm) == 0
        {
            return "未知".into();
        }
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        tm.wYear, tm.wMonth, tm.wDay, tm.wHour, tm.wMinute, tm.wSecond
    )
}

pub fn decode(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.trim().to_owned();
    }
    let mut buf = vec![0; bytes.len()];
    let len = unsafe {
        MultiByteToWideChar(
            936,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            buf.as_mut_ptr(),
            buf.len() as i32,
        )
    };
    String::from_utf16_lossy(&buf[..len as usize])
        .trim()
        .to_owned()
}

const RUN: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const ITEM: *const u16 = w!("NginxTool");
pub const HANDOFF: &str = "--elevated";

pub fn startup_value() -> io::Result<Option<String>> {
    let mut buf = [0u16; 1024];
    let mut size = size_of_val(&buf) as u32;
    match unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            ITEM,
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    } {
        ERROR_SUCCESS => Ok(Some(String::from_utf16_lossy(
            &buf[..(size as usize / 2).saturating_sub(1)],
        ))),
        ERROR_FILE_NOT_FOUND => Ok(None),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

pub fn startup_command() -> Result<String> {
    startup_command_for(&std::env::current_exe()?)
}

fn startup_command_for(exe: &std::path::Path) -> Result<String> {
    let cmd = format!("\"{}\"", exe.display());
    ensure!(
        cmd.encode_utf16().count() < 260,
        "启动路径过长，请缩短程序路径"
    );
    Ok(cmd)
}

#[cfg(test)]
#[test]
fn startup_quotes_only_the_tool_path() {
    use std::path::Path;
    let exe = Path::new(r"C:\工具 目录\nginx-tool.exe");
    assert_eq!(
        startup_command_for(exe).unwrap(),
        r#""C:\工具 目录\nginx-tool.exe""#
    );
    assert!(startup_command_for(Path::new(&"界".repeat(260))).is_err());
}

pub fn set_startup(value: Option<&str>) -> io::Result<()> {
    let code = if let Some(value) = value {
        let buf = wide(value);
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                ITEM,
                REG_SZ,
                buf.as_ptr().cast(),
                (buf.len() * 2) as u32,
            )
        }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, ITEM) }
    };
    if code == ERROR_SUCCESS || (value.is_none() && code == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

pub fn dark_mode() -> bool {
    let mut light = 1u32;
    let mut size = 4;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut light as *mut u32).cast(),
            &mut size,
        );
    }
    light == 0
}

// Invoke only the current executable. The marker prevents a second prompt, it
// never grants permissions or substitutes for checking the actual token.
pub fn request_admin() -> io::Result<()> {
    let path: Vec<u16> = std::env::current_exe()?
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    let args = wide(HANDOFF);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: path.as_ptr(),
        lpParameters: args.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    unsafe {
        let hr = CoInitializeEx(
            null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        );
        if hr < 0 {
            return Err(io::Error::other(format!("COM 初始化失败 ({hr:#x})")));
        }
        let result = if ShellExecuteExW(&mut info) == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        };
        CoUninitialize();
        result
    }
}

pub struct Instance {
    mutex: Handle,
}
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe { ReleaseMutex(self.mutex.0) };
    }
}

pub fn single_instance(handoff: bool) -> Result<Option<Instance>> {
    acquire("Local\\lantianz.nginx-tool.main", handoff)
}

fn acquire(name: &str, handoff: bool) -> Result<Option<Instance>> {
    let handle = unsafe { CreateMutexW(null(), 1, wide(name).as_ptr()) };
    let err = unsafe { GetLastError() };
    // A normal second launch may not have MUTEX_ALL_ACCESS to the administrator's lock.
    if handle.is_null() && err == ERROR_ACCESS_DENIED && !handoff {
        return Ok(None);
    }
    ensure!(!handle.is_null(), "无法建立单实例锁 ({err})");
    let handle = Handle(handle);
    if err == ERROR_ALREADY_EXISTS {
        if !handoff {
            return Ok(None);
        }
        // Only the UAC child may wait for the launcher to drop its lock.
        match unsafe { WaitForSingleObject(handle.0, 5000) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => {}
            WAIT_TIMEOUT => return Ok(None),
            _ => return Err(io::Error::last_os_error().into()),
        }
    }
    Ok(Some(Instance { mutex: handle }))
}

#[cfg(test)]
#[test]
fn startup_lock_rejects_duplicates_and_allows_handoff() -> Result<()> {
    let name = format!("Local\\nginx-tool-test-{}", std::process::id());
    let launcher = acquire(&name, false)?.unwrap();
    assert!(acquire(&name, false)?.is_none());
    // Keep the object alive so the child must acquire the original mutex even
    // if the launcher exits before the scheduler runs the second thread.
    let keep_alive = Handle(unsafe { CreateMutexW(null(), 0, wide(&name).as_ptr()) });
    assert!(!keep_alive.0.is_null());
    std::thread::scope(|scope| {
        let child = scope.spawn(|| {
            let _instance = acquire(&name, true).unwrap().unwrap();
            assert!(acquire(&name, false).unwrap().is_none());
        });
        drop(launcher);
        child.join().unwrap();
    });
    drop(keep_alive);
    assert!(acquire(&name, false)?.is_some());
    Ok(())
}
