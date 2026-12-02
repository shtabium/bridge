//! Native, content-free listener authority. No PowerShell or command-line reads.
use crate::{DesktopInstallation, EndpointAuthority};
use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr},
    path::Path,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, HANDLE},
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    },
    Security::{EqualSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser},
    System::{
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{
            GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
            PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        },
    },
};
struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
fn user_token(process: HANDLE) -> Result<Vec<usize>, String> {
    let mut token = std::ptr::null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err("Process owner unavailable".into());
    }
    let token = Handle(token);
    let mut size = 0;
    unsafe {
        GetTokenInformation(token.0, TokenUser, std::ptr::null_mut(), 0, &mut size);
    }
    if size == 0 || size > 65536 {
        return Err("Invalid process owner evidence".into());
    }
    let mut buffer = vec![0usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        )
    } == 0
    {
        return Err("Process owner unavailable".into());
    }
    Ok(buffer)
}
fn owned_process(pid: u32, expected: &Path, current_user: &[usize]) -> bool {
    let mut session = u32::MAX;
    let mut current_session = u32::MAX;
    if unsafe { ProcessIdToSessionId(pid, &mut session) } == 0
        || unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut current_session) } == 0
        || session != current_session
    {
        return false;
    }
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return false;
    }
    let process = Handle(process);
    let mut path = vec![0u16; 32768];
    let mut length = path.len() as u32;
    if unsafe { QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut length) } == 0
        || !crate::activation::same_executable(
            &String::from_utf16_lossy(&path[..length as usize]),
            expected,
        )
    {
        return false;
    }
    let Ok(owner) = user_token(process.0) else {
        return false;
    };
    unsafe {
        EqualSid(
            (*(owner.as_ptr().cast::<TOKEN_USER>())).User.Sid,
            (*(current_user.as_ptr().cast::<TOKEN_USER>())).User.Sid,
        ) != 0
    }
}
pub(super) fn listeners(
    installation: &DesktopInstallation,
) -> Result<Vec<EndpointAuthority>, String> {
    let expected = installation.executable()?;
    let mut token = std::ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err("Current process owner unavailable".into());
    }
    let token = Handle(token);
    let mut elevation: windows_sys::Win32::Security::TOKEN_ELEVATION =
        unsafe { std::mem::zeroed() };
    let mut elevation_size = std::mem::size_of_val(&elevation) as u32;
    if unsafe {
        GetTokenInformation(
            token.0,
            windows_sys::Win32::Security::TokenElevation,
            (&mut elevation as *mut windows_sys::Win32::Security::TOKEN_ELEVATION).cast(),
            elevation_size,
            &mut elevation_size,
        )
    } == 0
    {
        return Err("Current process elevation unavailable".into());
    }
    if elevation.TokenIsElevated != 0 {
        return Err("Run Bridge without elevation".into());
    }
    let current_user = user_token(unsafe { GetCurrentProcess() })?;
    let mut size = 0;
    let first = unsafe {
        GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut size,
            0,
            2,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if first != ERROR_INSUFFICIENT_BUFFER && first != 0 {
        return Err("TCP listener inventory unavailable".into());
    }
    // DWORD alignment for the native row table, bounded across concurrent socket churn.
    for _ in 0..3 {
        if !(4..=4 * 1024 * 1024).contains(&size) {
            return Err("TCP listener inventory exceeds bounds".into());
        }
        let mut data = vec![0u32; (size as usize).div_ceil(4)];
        let status = unsafe {
            GetExtendedTcpTable(
                data.as_mut_ptr().cast(),
                &mut size,
                0,
                2,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if status == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if status != 0 {
            return Err("TCP listener inventory unavailable".into());
        }
        if size < 4 {
            return Err("Invalid TCP listener inventory".into());
        }
        let count = data[0] as usize;
        if count > (size as usize - 4) / std::mem::size_of::<MIB_TCPROW_OWNER_PID>() {
            return Err("Invalid TCP listener inventory".into());
        }
        let rows = unsafe {
            std::slice::from_raw_parts(data.as_ptr().add(1).cast::<MIB_TCPROW_OWNER_PID>(), count)
        };
        let mut owners = HashMap::new();
        let mut result = Vec::new();
        for row in rows {
            if Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()) != Ipv4Addr::LOCALHOST {
                continue;
            }
            let port = u16::from_be(row.dwLocalPort as u16);
            if port == 0
                || !*owners
                    .entry(row.dwOwningPid)
                    .or_insert_with(|| owned_process(row.dwOwningPid, &expected, &current_user))
            {
                continue;
            }
            result.push(EndpointAuthority {
                address: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                owner_pid: row.dwOwningPid,
                executable: expected.clone(),
                package_version: installation.package_version.clone(),
            });
        }
        result.sort_by_key(|authority| (authority.owner_pid, authority.address.port()));
        result.dedup();
        return Ok(result);
    }
    Err("TCP listener inventory changed; retry discovery".into())
}
