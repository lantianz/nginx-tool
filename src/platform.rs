use anyhow::{Result, ensure};
use std::{
    io,
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Globalization::MultiByteToWideChar,
        Storage::FileSystem::FileTimeToLocalFileTime,
        System::{Registry::*, Threading::*, Time::FileTimeToSystemTime},
    },
    core::w,
};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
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
pub const TRAY_ARG: &str = "--tray";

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

pub fn startup_command(silent: bool) -> Result<String> {
    startup_command_for(&std::env::current_exe()?, silent)
}

fn startup_command_for(exe: &std::path::Path, silent: bool) -> Result<String> {
    let mut cmd = format!("\"{}\"", exe.display());
    if silent {
        cmd.push(' ');
        cmd.push_str(TRAY_ARG);
    }
    ensure!(
        cmd.encode_utf16().count() < 260,
        "启动路径过长，请缩短程序路径"
    );
    Ok(cmd)
}

#[cfg(test)]
#[test]
fn startup_quotes_the_tool_and_respects_silent_mode() {
    use std::path::Path;
    let exe = Path::new(r"C:\工具 目录\nginx-tool.exe");
    assert_eq!(
        startup_command_for(exe, true).unwrap(),
        r#""C:\工具 目录\nginx-tool.exe" --tray"#
    );
    assert_eq!(
        startup_command_for(exe, false).unwrap(),
        r#""C:\工具 目录\nginx-tool.exe""#
    );
    assert!(startup_command_for(Path::new(&"界".repeat(260)), true).is_err());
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

pub fn single_instance() -> Result<Option<Handle>> {
    let handle = unsafe { CreateMutexW(null(), 0, w!("Local\\lantianz.nginx-tool.main")) };
    let err = unsafe { GetLastError() };
    ensure!(!handle.is_null(), "无法建立单实例锁 ({err})");
    let handle = Handle(handle);
    Ok((err != ERROR_ALREADY_EXISTS).then_some(handle))
}
