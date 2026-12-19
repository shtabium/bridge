//! Relaunch the manager using its own interactive user's ordinary shell token.
use crate::windows_listeners::{Handle, user_token};
use std::{
    mem::{size_of, size_of_val},
    os::windows::ffi::OsStrExt,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    Security::{
        EqualSid, GetTokenInformation, TOKEN_DUPLICATE, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER,
        TokenElevation,
    },
    System::{
        Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock, GetCommandLineW},
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{
            CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
            DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
            GetCurrentProcessId, InitializeProcThreadAttributeList, OpenProcess, OpenProcessToken,
            PROC_THREAD_ATTRIBUTE_PARENT_PROCESS, PROCESS_CREATE_PROCESS, PROCESS_INFORMATION,
            PROCESS_QUERY_LIMITED_INFORMATION, ResumeThread, STARTUPINFOEXW, TerminateProcess,
            UpdateProcThreadAttribute,
        },
    },
    UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId},
};

fn token(process: HANDLE, access: u32) -> Result<Handle, String> {
    let mut token = null_mut();
    if unsafe { OpenProcessToken(process, access, &mut token) } == 0 {
        return Err("Windows process token unavailable".into());
    }
    Ok(Handle(token))
}

fn elevated(process: HANDLE) -> Result<bool, String> {
    let token = token(process, TOKEN_QUERY)?;
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut size = size_of_val(&elevation) as u32;
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            size,
            &mut size,
        )
    } == 0
    {
        return Err("Windows token elevation unavailable".into());
    }
    Ok(elevation.TokenIsElevated != 0)
}

fn same_user(process: HANDLE, current_user: &[usize]) -> Result<bool, String> {
    let owner = user_token(process)?;
    Ok(unsafe {
        EqualSid(
            (*owner.as_ptr().cast::<TOKEN_USER>()).User.Sid,
            (*current_user.as_ptr().cast::<TOKEN_USER>()).User.Sid,
        ) != 0
    })
}

fn same_session(pid: u32) -> bool {
    let mut current = 0;
    let mut other = 0;
    unsafe {
        ProcessIdToSessionId(GetCurrentProcessId(), &mut current) != 0
            && ProcessIdToSessionId(pid, &mut other) != 0
            && current == other
    }
}

fn failure(label: &str) -> String {
    format!("{label}: {}", std::io::Error::last_os_error())
}

/// Returns true only after a verified ordinary child has been resumed. The
/// elevated parent must exit before it acquires a singleton or opens IPC.
pub fn relaunch_without_elevation() -> Result<bool, String> {
    let current = unsafe { GetCurrentProcess() };
    if !elevated(current)? {
        return Ok(false);
    }
    let user = user_token(current)?;
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(GetShellWindow(), &mut pid);
    }
    if pid == 0 || !same_session(pid) {
        return Err("Interactive Windows shell unavailable".into());
    }
    let shell = unsafe {
        OpenProcess(
            PROCESS_CREATE_PROCESS | PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            pid,
        )
    };
    if shell.is_null() {
        return Err(failure("Cannot access interactive Windows shell"));
    }
    let shell = Handle(shell);
    if elevated(shell.0)? || !same_user(shell.0, &user)? {
        return Err("Ordinary same-user Windows shell unavailable".into());
    }
    let shell_token = token(shell.0, TOKEN_QUERY | TOKEN_DUPLICATE)?;
    let exe = std::env::current_exe().map_err(|e| format!("Manager location unavailable: {e}"))?;
    let executable: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let directory: Vec<u16> = exe
        .parent()
        .ok_or("Manager directory unavailable")?
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    // Preserve the OS command line, including quoted paths and deep links.
    let mut command = unsafe {
        let original = GetCommandLineW();
        let mut length = 0;
        while *original.add(length) != 0 {
            length += 1;
        }
        std::slice::from_raw_parts(original, length + 1).to_vec()
    };
    let mut bytes = 0;
    unsafe {
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes);
    }
    if bytes == 0 {
        return Err(failure("Cannot allocate Windows startup attributes"));
    }
    let mut buffer = vec![0usize; bytes.div_ceil(size_of::<usize>())];
    let attributes = buffer.as_mut_ptr().cast();
    if unsafe { InitializeProcThreadAttributeList(attributes, 1, 0, &mut bytes) } == 0 {
        return Err(failure("Cannot initialize Windows startup attributes"));
    }
    let result = (|| {
        if unsafe {
            UpdateProcThreadAttribute(
                attributes,
                0,
                PROC_THREAD_ATTRIBUTE_PARENT_PROCESS as usize,
                (&shell.0 as *const HANDLE).cast(),
                size_of::<HANDLE>(),
                null_mut(),
                null(),
            )
        } == 0
        {
            return Err(failure("Cannot select interactive Windows shell"));
        }
        let mut environment = null_mut();
        if unsafe { CreateEnvironmentBlock(&mut environment, shell_token.0, 0) } == 0 {
            return Err(failure("Cannot create ordinary user environment"));
        }
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.lpAttributeList = attributes;
        let mut child = PROCESS_INFORMATION::default();
        let created = unsafe {
            CreateProcessW(
                executable.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
                environment,
                directory.as_ptr(),
                &startup.StartupInfo,
                &mut child,
            )
        };
        let error = if created == 0 {
            Some(failure("Cannot restart Bridge without elevation"))
        } else {
            None
        };
        unsafe {
            DestroyEnvironmentBlock(environment);
        }
        if let Some(error) = error {
            return Err(error);
        }
        let process = Handle(child.hProcess);
        let thread = Handle(child.hThread);
        let verified = same_session(child.dwProcessId)
            && matches!(same_user(process.0, &user), Ok(true))
            && matches!(elevated(process.0), Ok(false));
        if !verified || unsafe { ResumeThread(thread.0) } != 1 {
            unsafe {
                TerminateProcess(process.0, 1);
            }
            return Err("Ordinary Bridge child could not be verified and resumed".into());
        }
        Ok(true)
    })();
    unsafe {
        DeleteProcThreadAttributeList(attributes);
    }
    result
}
