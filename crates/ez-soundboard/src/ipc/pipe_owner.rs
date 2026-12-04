//! Windows: the command pipe is this user's alone. Pipe names are the whole machine's, so
//! the instance makes its pipe owned by this user and open only to them, and a client talks
//! only to a pipe this user owns (another user may have made one of the same name first).

use std::io;
use std::os::windows::io::{AsHandle, AsRawHandle};

use interprocess::local_socket::Stream;
use interprocess::os::windows::security_descriptor::SecurityDescriptor;
use widestring::U16CString;
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
use windows_sys::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    EqualSid, GetSecurityDescriptorOwner, GetTokenInformation, TokenUser,
    DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, TOKEN_QUERY,
    TOKEN_USER,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// This process's user, as a SID string (`S-1-5-21-…`).
pub fn current_user_sid() -> io::Result<String> {
    with_current_user(sid_string)
}

/// Runs `f` with this process's user SID (valid only during the call).
fn with_current_user<T>(f: impl FnOnce(PSID) -> io::Result<T>) -> io::Result<T> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo handle of this process needs no closing; `token` is closed below.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let result = with_token_user(token, f);
    // SAFETY: `token` was opened above and is closed once.
    unsafe { CloseHandle(token) };
    result
}

fn with_token_user<T>(token: HANDLE, f: impl FnOnce(PSID) -> io::Result<T>) -> io::Result<T> {
    let mut len = 0u32;
    // SAFETY: a size query: no buffer is written.
    unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut len) };
    // u64s keep the TOKEN_USER at the start aligned.
    let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
    // SAFETY: `buf` holds `len` bytes.
    let ok =
        unsafe { GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), len, &mut len) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: filled with a TOKEN_USER above; its SID points into `buf`, alive here.
    let sid = unsafe { (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    f(sid)
}

fn sid_string(sid: PSID) -> io::Result<String> {
    let mut text = std::ptr::null_mut();
    // SAFETY: `sid` is a valid SID; the string is freed with LocalFree below.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(take_local_string(text))
}

/// Copies a string the system allocated and frees it.
fn take_local_string(text: *mut u16) -> String {
    // SAFETY: a NUL-terminated string from the system, freed once after the copy.
    let copy = unsafe { widestring::U16CStr::from_ptr_str(text) }.to_string_lossy();
    unsafe { LocalFree(text.cast()) };
    copy
}

/// The security descriptor of the command pipe: owned by this user, open to them alone
/// (the access list is protected: nothing is inherited).
pub fn pipe_descriptor() -> io::Result<SecurityDescriptor> {
    let sid = current_user_sid()?;
    let sddl =
        U16CString::from_str(format!("O:{sid}D:P(A;;GA;;;{sid})")).map_err(io::Error::other)?;
    SecurityDescriptor::deserialize(&sddl)
}

/// The owner and access list of the pipe at the other end of `stream`, in the security
/// descriptor string format (`O:<sid>D:…`).
pub fn pipe_security(stream: &Stream) -> io::Result<String> {
    security(
        stream,
        OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
    )
}

/// Refuses `stream` unless this user owns its pipe.
/// Owners are compared as binary SIDs: the descriptor's text form writes well-known
/// accounts in short form (`O:LA`, `O:SY`), which never equals `O:S-1-5-…`.
pub fn ensure_ours(stream: &Stream) -> io::Result<()> {
    let ours = with_current_user(|user| {
        let descriptor = descriptor_of(stream, OWNER_SECURITY_INFORMATION)?;
        let ours = owner_is(descriptor, user);
        // SAFETY: allocated by GetSecurityInfo, freed once.
        unsafe { LocalFree(descriptor) };
        ours
    })?;
    if ours {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the command pipe belongs to another user",
        ))
    }
}

/// Whether `descriptor`'s owner is the SID `user`.
fn owner_is(descriptor: PSECURITY_DESCRIPTOR, user: PSID) -> io::Result<bool> {
    let mut owner: PSID = std::ptr::null_mut();
    let mut defaulted = 0;
    // SAFETY: `descriptor` is valid; `owner` points into it.
    if unsafe { GetSecurityDescriptorOwner(descriptor, &mut owner, &mut defaulted) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: both are valid SIDs (a missing owner is null and matches nobody).
    Ok(!owner.is_null() && unsafe { EqualSid(owner, user) } != 0)
}

/// The pipe's security descriptor (the parts in `what`); the caller frees it with LocalFree.
fn descriptor_of(stream: &Stream, what: u32) -> io::Result<PSECURITY_DESCRIPTOR> {
    let handle = match stream {
        Stream::NamedPipe(pipe) => pipe.as_handle().as_raw_handle(),
    };
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `handle` is the open pipe; the caller frees the descriptor.
    let err = unsafe {
        GetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            what,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    if err != 0 {
        return Err(io::Error::from_raw_os_error(err as i32));
    }
    Ok(descriptor)
}

fn security(stream: &Stream, what: u32) -> io::Result<String> {
    let descriptor = descriptor_of(stream, what)?;
    let mut text = std::ptr::null_mut();
    // SAFETY: `descriptor` came from GetSecurityInfo above.
    let ok = unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            SDDL_REVISION_1,
            what,
            &mut text,
            std::ptr::null_mut(),
        )
    };
    let result = if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(take_local_string(text))
    };
    // SAFETY: allocated by GetSecurityInfo, freed once.
    unsafe { LocalFree(descriptor) };
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW,
    };

    fn descriptor(sddl: &str) -> PSECURITY_DESCRIPTOR {
        let text = U16CString::from_str(sddl).unwrap();
        let mut descriptor = std::ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        };
        assert_ne!(ok, 0, "{sddl}: {}", io::Error::last_os_error());
        descriptor
    }

    fn sid(text: &str) -> PSID {
        let text = U16CString::from_str(text).unwrap();
        let mut sid = std::ptr::null_mut();
        assert_ne!(
            unsafe { ConvertStringSidToSidW(text.as_ptr(), &mut sid) },
            0
        );
        sid
    }

    /// Windows writes well-known owners in short form (`O:SY`, `O:LA`); the owner still
    /// matches the same account's full SID.
    #[test]
    fn owner_in_short_form_matches_its_full_sid() {
        let system_owned = descriptor("O:SYD:P(A;;GA;;;SY)");
        assert!(owner_is(system_owned, sid("S-1-5-18")).unwrap());
        assert!(!owner_is(system_owned, sid("S-1-1-0")).unwrap());
    }
}
