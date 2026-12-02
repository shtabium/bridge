//! Apply the private DACL in-process: spawning whoami/icacls for each journal
//! artifact made focused-chat selection wait on many Windows process launches.
use std::{ffi::c_void, io, os::windows::ffi::OsStrExt, path::Path};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, LocalFree},
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1,
        },
        DACL_SECURITY_INFORMATION, GetTokenInformation, PROTECTED_DACL_SECURITY_INFORMATION,
        SetFileSecurityW, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}
struct Local(*mut c_void);
impl Drop for Local {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}
fn wide(value: &std::ffi::OsStr) -> Vec<u16> {
    value.encode_wide().chain(Some(0)).collect()
}
fn current_user_sid() -> io::Result<String> {
    let mut token = std::ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = Handle(token);
    let mut size = 0;
    unsafe { GetTokenInformation(token.0, TokenUser, std::ptr::null_mut(), 0, &mut size) };
    if size == 0 || size > 65536 {
        return Err(io::Error::other("Invalid current-user token size"));
    }
    // TOKEN_USER contains pointers; give the Windows output its native alignment.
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
        return Err(io::Error::last_os_error());
    }
    let mut text = std::ptr::null_mut();
    if unsafe {
        ConvertSidToStringSidW(
            (*(buffer.as_ptr().cast::<TOKEN_USER>())).User.Sid,
            &mut text,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let _text = Local(text.cast());
    let mut length = 0;
    // ConvertSidToStringSidW returns a NUL-terminated SID owned by LocalFree.
    unsafe {
        while *text.add(length) != 0 {
            length += 1;
        }
    }
    Ok(String::from_utf16_lossy(unsafe {
        std::slice::from_raw_parts(text, length)
    }))
}
pub(super) fn protect(path: &Path) -> io::Result<()> {
    // Protected (non-inherited) DACL, full control for current user and SYSTEM.
    // Replace the whole DACL so pre-existing explicit foreign grants cannot leak.
    let sddl = format!("D:P(A;;FA;;;SY)(A;;FA;;;{})", current_user_sid()?);
    let mut descriptor = std::ptr::null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide(sddl.as_ref()).as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let descriptor = Local(descriptor);
    if unsafe {
        SetFileSecurityW(
            wide(path.as_os_str()).as_ptr(),
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            descriptor.0,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Security::{
        Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW, GetFileSecurityW,
    };
    #[test]
    fn private_acl_survives_create_and_replace() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("private");
        crate::securefs::protected_dir(&directory).unwrap();
        let file = directory.join("artifact");
        crate::securefs::create_protected(&file, b"private").unwrap();
        let replacement = directory.join("replacement");
        crate::securefs::create_protected(&replacement, b"updated").unwrap();
        crate::securefs::replace(&replacement, &file).unwrap();
        let sid = current_user_sid().unwrap();
        for path in [&directory, &file] {
            let path = wide(path.as_os_str());
            let mut size = 0;
            unsafe {
                GetFileSecurityW(
                    path.as_ptr(),
                    DACL_SECURITY_INFORMATION,
                    std::ptr::null_mut(),
                    0,
                    &mut size,
                )
            };
            assert!(size > 0);
            let mut buffer = vec![0usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
            assert_ne!(
                unsafe {
                    GetFileSecurityW(
                        path.as_ptr(),
                        DACL_SECURITY_INFORMATION,
                        buffer.as_mut_ptr().cast(),
                        size,
                        &mut size,
                    )
                },
                0
            );
            let mut text = std::ptr::null_mut();
            assert_ne!(
                unsafe {
                    ConvertSecurityDescriptorToStringSecurityDescriptorW(
                        buffer.as_mut_ptr().cast(),
                        SDDL_REVISION_1,
                        DACL_SECURITY_INFORMATION,
                        &mut text,
                        std::ptr::null_mut(),
                    )
                },
                0
            );
            let _text = Local(text.cast());
            let mut length = 0;
            unsafe {
                while *text.add(length) != 0 {
                    length += 1;
                }
            }
            let actual =
                String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) });
            assert_eq!(actual, format!("D:P(A;;FA;;;SY)(A;;FA;;;{sid})"));
        }
        assert!(protect(&directory.join("absent")).is_err());
    }
}
