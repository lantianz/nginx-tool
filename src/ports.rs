use crate::{nginx, platform};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::BTreeMap,
    io,
    net::{Ipv4Addr, Ipv6Addr},
    process::Command,
};
use windows_sys::Win32::{
    Foundation::*,
    NetworkManagement::IpHelper::*,
    Networking::WinSock::{AF_INET, AF_INET6},
    System::Threading::*,
};

#[derive(Debug, Clone)]
pub struct Owner {
    pub pid: u32,
    pub path: String,
    pub since: Option<u64>,
    pub addresses: Vec<String>,
}

impl Owner {
    pub fn description(&self) -> String {
        format!(
            "PID {}    {}\n{}\n启动时间    {}",
            self.pid,
            self.addresses.join("    "),
            self.path,
            self.since
                .map(platform::local_time)
                .unwrap_or_else(|| "无权读取".into())
        )
    }
}

// IP Helper returns a DWORD count followed by naturally aligned DWORD-based rows.
fn table(ip: u16, tcp: bool) -> Result<Vec<u32>> {
    let mut bytes = 4096;
    for _ in 0..5 {
        let mut buf = vec![0u32; (bytes as usize).div_ceil(4)];
        let ptr = buf.as_mut_ptr().cast();
        let rc = unsafe {
            if tcp {
                GetExtendedTcpTable(
                    ptr,
                    &mut bytes,
                    0,
                    ip.into(),
                    TCP_TABLE_OWNER_PID_LISTENER,
                    0,
                )
            } else {
                GetExtendedUdpTable(ptr, &mut bytes, 0, ip.into(), UDP_TABLE_OWNER_PID, 0)
            }
        };
        match rc {
            ERROR_SUCCESS => return Ok(buf),
            ERROR_INSUFFICIENT_BUFFER => continue,
            _ => return Err(io::Error::from_raw_os_error(rc as i32).into()),
        }
    }
    bail!("端点频繁变化，请重试")
}

fn endpoints(port: u16) -> Result<BTreeMap<u32, Vec<String>>> {
    let mut map = BTreeMap::<u32, Vec<String>>::new();
    macro_rules! read_table {
        ($ip:expr,$tcp:expr,$row:ty,$addr:expr) => {{
            let buf = table($ip, $tcp)?;
            let len = buf[0] as usize;
            ensure!(
                len <= ((buf.len() - 1) * 4) / size_of::<$row>(),
                "系统端点表长度异常"
            );
            // The four OWNER_PID structs have 4-byte alignment and only integer fields.
            let rows = unsafe { std::slice::from_raw_parts(buf[1..].as_ptr().cast::<$row>(), len) };
            for row in rows {
                if u16::from_be(row.dwLocalPort as u16) == port {
                    let protocol = if $tcp { "TCP LISTEN" } else { "UDP BOUND" };
                    map.entry(row.dwOwningPid)
                        .or_default()
                        .push(format!("{protocol}   {}:{port}", ($addr)(row)));
                }
            }
        }};
    }
    read_table!(
        AF_INET,
        true,
        MIB_TCPROW_OWNER_PID,
        |r: &MIB_TCPROW_OWNER_PID| Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes())
    );
    read_table!(
        AF_INET,
        false,
        MIB_UDPROW_OWNER_PID,
        |r: &MIB_UDPROW_OWNER_PID| Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes())
    );
    read_table!(
        AF_INET6,
        true,
        MIB_TCP6ROW_OWNER_PID,
        |r: &MIB_TCP6ROW_OWNER_PID| format!("[{}]", Ipv6Addr::from(r.ucLocalAddr))
    );
    read_table!(
        AF_INET6,
        false,
        MIB_UDP6ROW_OWNER_PID,
        |r: &MIB_UDP6ROW_OWNER_PID| format!("[{}]", Ipv6Addr::from(r.ucLocalAddr))
    );
    for values in map.values_mut() {
        values.sort();
    }
    Ok(map)
}

pub fn inspect(port: u16) -> Result<Vec<Owner>> {
    ensure!(port > 0, "端口应为 1 至 65535");
    Ok(endpoints(port)?
        .into_iter()
        .map(|(pid, addresses)| {
            let handle = platform::process(pid, 0).ok();
            let path = handle
                .as_ref()
                .and_then(|h| platform::image(h).ok())
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "无权读取程序路径".into());
            let since = handle.as_ref().and_then(|h| platform::created(h).ok());
            Owner {
                pid,
                path,
                since,
                addresses,
            }
        })
        .collect())
}

fn verify(owner: &Owner, access: u32) -> Result<platform::Handle> {
    let handle = platform::process(owner.pid, access).context("无法访问该进程，请检查权限")?;
    ensure!(
        Some(platform::created(&handle)?) == owner.since,
        "该 PID 已被复用或无法核实，请重新查询"
    );
    Ok(handle)
}

pub fn detail(owner: &Owner) -> Result<String> {
    let _handle = verify(owner, 0)?;
    // CIM is invoked only on explicit request. The sole formatted value is a u32 PID.
    let script = format!(
        r#"[Console]::OutputEncoding=[Text.Encoding]::UTF8
$p=Get-CimInstance Win32_Process -Filter 'ProcessId={}' -ErrorAction Stop
$o=Invoke-CimMethod -InputObject $p -MethodName GetOwner -ErrorAction SilentlyContinue
Write-Output "$($o.Domain)\$($o.User)"
Write-Output $p.CommandLine"#,
        owner.pid
    );
    let shell = std::path::PathBuf::from(std::env::var_os("SystemRoot").context("找不到系统目录")?)
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let response = nginx::output(Command::new(shell).args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &script,
    ]))?;
    let (user, cmd) = response.split_once('\n').unwrap_or((&response, ""));
    Ok(format!(
        "{}\n启动用户    {}\n命令行    {}",
        owner.description(),
        user.trim(),
        if cmd.is_empty() { "不可用" } else { cmd }
    ))
}

pub fn release(port: u16, owners: &[Owner], all: bool) -> Result<String> {
    let mut handles = vec![];
    for owner in owners {
        ensure!(
            owner.pid > 4 && owner.pid != std::process::id(),
            "禁止结束系统或自身进程"
        );
        let handle = verify(owner, PROCESS_TERMINATE | PROCESS_SYNCHRONIZE)?;
        let mut critical = 0;
        ensure!(
            unsafe { IsProcessCritical(handle.0, &mut critical) } != 0 && critical == 0,
            "不允许结束关键进程或无法核实的进程"
        );
        handles.push(handle);
    }
    let live = endpoints(port)?;
    ensure!(
        !owners.is_empty()
            && (!all || owners.len() == live.len())
            && owners
                .iter()
                .all(|o| live.get(&o.pid) == Some(&o.addresses)),
        "端口占用已变化，请重新查询"
    );
    for handle in handles {
        if unsafe { TerminateProcess(handle.0, 1) } == 0 {
            return Err(io::Error::last_os_error()).context("结束失败，请刷新端口信息");
        }
        unsafe {
            WaitForSingleObject(handle.0, 1000);
        }
    }
    if endpoints(port)?.is_empty() {
        Ok(format!("端口 {port} 已释放"))
    } else {
        Ok(format!("已结束所选进程，端口 {port} 仍有占用"))
    }
}

#[cfg(test)]
#[test]
fn inspect_loopback_without_terminating_processes() -> Result<()> {
    let tcp = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let udp = std::net::UdpSocket::bind(("127.0.0.1", 0))?;
    for (addr, protocol) in [(tcp.local_addr()?, "TCP"), (udp.local_addr()?, "UDP")] {
        let rows = inspect(addr.port())?;
        let me = rows
            .iter()
            .find(|owner| owner.pid == std::process::id())
            .context("未找到测试端口")?;
        assert!(
            me.addresses
                .iter()
                .any(|a| a.starts_with(protocol) && a.ends_with(&addr.to_string()))
        );
        let mut stale = me.clone();
        stale.since = Some(1);
        assert!(verify(&stale, 0).is_err());
    }
    Ok(())
}
