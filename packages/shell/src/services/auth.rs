//! Checking the user's password for the lock screen, through PAM (the `shell-lock` service,
//! `security.pam.services.shell-lock` in the NixOS config; `hyprlock`'s until that exists). It
//! blocks (PAM waits out a delay after a wrong password), so it runs off the UI thread.
//!
//! The conversation answers every prompt that hides its input with the password, and nothing
//! else; the password's copies are wiped when PAM is done with them.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr;

use nix::libc;
use zeroize::Zeroizing;

const PAM_SUCCESS: c_int = 0;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_CONV_ERR: c_int = 19;
const PAM_BUF_ERR: c_int = 5;
const PAM_REFRESH_CRED: c_int = 0x0010;

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

#[repr(C)]
struct PamConv {
    conv: extern "C" fn(c_int, *mut *const PamMessage, *mut *mut PamResponse, *mut c_void) -> c_int,
    appdata_ptr: *mut c_void,
}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(service: *const c_char, user: *const c_char, conv: *const PamConv, pamh: *mut *mut c_void) -> c_int;
    fn pam_authenticate(pamh: *mut c_void, flags: c_int) -> c_int;
    fn pam_setcred(pamh: *mut c_void, flags: c_int) -> c_int;
    fn pam_end(pamh: *mut c_void, status: c_int) -> c_int;
    fn pam_strerror(pamh: *mut c_void, errnum: c_int) -> *const c_char;
}

/// Answers PAM's prompts: the password for hidden ones (and visible ones, which some modules
/// use for it), nothing for messages.
extern "C" fn converse(count: c_int, messages: *mut *const PamMessage, responses: *mut *mut PamResponse, data: *mut c_void) -> c_int {
    if count <= 0 || messages.is_null() || responses.is_null() || data.is_null() {
        return PAM_CONV_ERR;
    }
    // The password, NUL-terminated.
    let password = data as *const c_char;
    let count = count as usize;
    // PAM frees the array and each answer with free(): they must come from malloc.
    let answers = unsafe { libc::calloc(count, std::mem::size_of::<PamResponse>()) as *mut PamResponse };
    if answers.is_null() {
        return PAM_BUF_ERR;
    }
    for i in 0..count {
        // Linux-PAM passes an array of pointers.
        let message = unsafe { &**messages.add(i) };
        if matches!(message.msg_style, PAM_PROMPT_ECHO_OFF | PAM_PROMPT_ECHO_ON) {
            let copy = unsafe { libc::strdup(password) };
            if copy.is_null() {
                for j in 0..i {
                    let answer = unsafe { &mut *answers.add(j) };
                    wipe_and_free(answer.resp);
                }
                unsafe { libc::free(answers as *mut c_void) };
                return PAM_BUF_ERR;
            }
            unsafe { (*answers.add(i)).resp = copy };
        }
    }
    unsafe { *responses = answers };
    PAM_SUCCESS
}

fn wipe_and_free(s: *mut c_char) {
    if s.is_null() {
        return;
    }
    unsafe {
        let len = libc::strlen(s);
        ptr::write_bytes(s, 0, len);
        libc::free(s as *mut c_void);
    }
}

/// The PAM service: the shell's own, else hyprlock's (the same kind of stack).
fn service() -> &'static str {
    if std::path::Path::new("/etc/pam.d/shell-lock").exists() { "shell-lock" } else { "hyprlock" }
}

/// The user this shell runs as.
pub fn user() -> String {
    std::env::var("USER").ok().filter(|u| !u.is_empty()).unwrap_or_else(|| {
        let entry = unsafe { libc::getpwuid(libc::getuid()) };
        if entry.is_null() || unsafe { (*entry).pw_name }.is_null() {
            return String::new();
        }
        unsafe { CStr::from_ptr((*entry).pw_name) }.to_string_lossy().into_owned()
    })
}

/// Checks `password` for the current user. Blocking.
pub fn check(password: Zeroizing<String>) -> Result<(), String> {
    let service = CString::new(service()).expect("no NUL");
    let user = CString::new(user()).map_err(|_| "Bad user name".to_string())?;
    if password.as_bytes().contains(&0) {
        return Err("The password can't hold a NUL".into());
    }
    // NUL-terminated for PAM, and wiped when this returns.
    let mut bytes = Zeroizing::new(Vec::with_capacity(password.len() + 1));
    bytes.extend_from_slice(password.as_bytes());
    bytes.push(0);
    let conv = PamConv { conv: converse, appdata_ptr: bytes.as_ptr() as *mut c_void };
    let mut handle: *mut c_void = ptr::null_mut();
    let started = unsafe { pam_start(service.as_ptr(), user.as_ptr(), &conv, &mut handle) };
    if started != PAM_SUCCESS || handle.is_null() {
        return Err(format!("PAM didn't start ({started})"));
    }
    let result = unsafe { pam_authenticate(handle, 0) };
    if result == PAM_SUCCESS {
        // Renews Kerberos tickets and the like; failing it doesn't keep you out.
        unsafe { pam_setcred(handle, PAM_REFRESH_CRED) };
    }
    let message = if result == PAM_SUCCESS {
        None
    } else {
        let text = unsafe { pam_strerror(handle, result) };
        Some(if text.is_null() { format!("Not accepted ({result})") } else { unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned() })
    };
    unsafe { pam_end(handle, result) };
    match message {
        None => Ok(()),
        Some(m) => Err(m),
    }
}

#[cfg(test)]
mod tests {
    /// Asks PAM about a password that's surely wrong; run by hand (`cargo test -- --ignored`),
    /// since it counts as a failed login.
    #[test]
    #[ignore]
    fn refuses_a_wrong_password() {
        let result = super::check(zeroize::Zeroizing::new("definitely not the password 7f3a".to_string()));
        assert!(result.is_err(), "{result:?}");
        eprintln!("PAM said: {}", result.unwrap_err());
    }
}
