//! Checking a password with PAM, for the lock screen. The PAM service is
//! `brasa-lock` (NixOS: `security.pam.services.brasa-lock`), so it follows
//! the system's rules (delays after a wrong password, fingerprint later).

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};

const PAM_SUCCESS: c_int = 0;
const PAM_BUF_ERR: c_int = 5;
const PAM_CONV_ERR: c_int = 19;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
/// Re-read credentials (Kerberos tickets and the like) after unlocking.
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
extern "C" {
    fn pam_start(service: *const c_char, user: *const c_char, conv: *const PamConv, pamh: *mut *mut c_void) -> c_int;
    fn pam_authenticate(pamh: *mut c_void, flags: c_int) -> c_int;
    fn pam_acct_mgmt(pamh: *mut c_void, flags: c_int) -> c_int;
    fn pam_setcred(pamh: *mut c_void, flags: c_int) -> c_int;
    fn pam_end(pamh: *mut c_void, status: c_int) -> c_int;
    fn pam_strerror(pamh: *mut c_void, errnum: c_int) -> *const c_char;
}

/// PAM asks; the answer to every hidden or visible prompt is the password.
extern "C" fn converse(n: c_int, msgs: *mut *const PamMessage, out: *mut *mut PamResponse, data: *mut c_void) -> c_int {
    if n <= 0 || msgs.is_null() || out.is_null() || data.is_null() {
        return PAM_CONV_ERR;
    }
    // SAFETY: PAM passes `n` messages and wants `n` responses it will free.
    unsafe {
        let password = &*(data as *const CString);
        let responses = libc::calloc(n as usize, std::mem::size_of::<PamResponse>()) as *mut PamResponse;
        if responses.is_null() {
            return PAM_BUF_ERR;
        }
        for i in 0..n as usize {
            let msg = &**msgs.add(i);
            if msg.msg_style == PAM_PROMPT_ECHO_OFF || msg.msg_style == PAM_PROMPT_ECHO_ON {
                (*responses.add(i)).resp = libc::strdup(password.as_ptr());
            }
        }
        *out = responses;
    }
    PAM_SUCCESS
}

/// Check `password` for `user`. Blocks (PAM may wait a few seconds after a
/// wrong password), so call it off the UI thread.
pub fn authenticate(service: &str, user: &str, password: &str) -> Result<(), String> {
    let service = CString::new(service).map_err(|_| "bad service name")?;
    let user = CString::new(user).map_err(|_| "bad user name")?;
    let password = CString::new(password).map_err(|_| "the password can't contain a NUL")?;
    let conv = PamConv { conv: converse, appdata_ptr: &password as *const CString as *mut c_void };
    let mut handle: *mut c_void = std::ptr::null_mut();
    // SAFETY: plain libpam calls; `password` and `conv` outlive the handle.
    unsafe {
        let started = pam_start(service.as_ptr(), user.as_ptr(), &conv, &mut handle);
        if started != PAM_SUCCESS || handle.is_null() {
            return Err("PAM could not start".into());
        }
        let mut status = pam_authenticate(handle, 0);
        if status == PAM_SUCCESS {
            status = pam_acct_mgmt(handle, 0);
        }
        if status == PAM_SUCCESS {
            pam_setcred(handle, PAM_REFRESH_CRED);
        }
        let error = (status != PAM_SUCCESS).then(|| CStr::from_ptr(pam_strerror(handle, status)).to_string_lossy().into_owned());
        pam_end(handle, status);
        match error {
            None => Ok(()),
            Some(e) => Err(e),
        }
    }
}
