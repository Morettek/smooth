//! Air conditioner module: talking to a service with a key, and keeping that key.
//!
//! Kept apart from `web` and `vault`, so that new versions of those come in without touching this.
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::{LocalFree, E_INVALIDARG, HLOCAL};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::*;

struct Handle(*mut c_void);
impl Handle {
    fn new(p: *mut c_void) -> Result<Handle> {
        if p.is_null() {
            Err(Error::from_thread())
        } else {
            Ok(Handle(p))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

/// Nothing a service answers here has a reason to be longer.
const LIMIT: usize = 4 << 20;

/// A request to a service over HTTPS. `headers` are lines with `\r\n` between them. Returns the status and the text, whatever they are.
pub fn ask(verb: &str, url: &str, headers: &str, body: &str) -> Result<(u32, String)> {
    unsafe {
        let wide: Vec<u16> = url.encode_utf16().collect();
        if wide.is_empty() {
            return Err(E_INVALIDARG.into());
        }
        let mut u = URL_COMPONENTS { dwStructSize: size_of::<URL_COMPONENTS>() as u32, dwHostNameLength: u32::MAX, dwUrlPathLength: u32::MAX, dwExtraInfoLength: u32::MAX, ..Default::default() };
        WinHttpCrackUrl(&wide, 0, &mut u)?;
        // A key never travels unencrypted.
        if u.nScheme != WINHTTP_INTERNET_SCHEME_HTTPS {
            return Err(E_INVALIDARG.into());
        }
        let part = |p: PWSTR, n: u32| if p.0.is_null() { vec![] } else { std::slice::from_raw_parts(p.0, n as usize).to_vec() };
        let host = HSTRING::from_wide(&part(u.lpszHostName, u.dwHostNameLength));
        let mut path = part(u.lpszUrlPath, u.dwUrlPathLength);
        if path.is_empty() {
            path.push(b'/' as u16);
        }
        path.extend(part(u.lpszExtraInfo, u.dwExtraInfoLength).into_iter().take_while(|c| *c != b'#' as u16));
        let agent = HSTRING::from(concat!("Smooth/", env!("CARGO_PKG_VERSION")));
        let s = Handle::new(WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        WinHttpSetTimeouts(s.0, 5000, 5000, 5000, 10000)?;
        let c = Handle::new(WinHttpConnect(s.0, &host, u.nPort, 0))?;
        let r = Handle::new(WinHttpOpenRequest(c.0, &HSTRING::from(verb), &HSTRING::from_wide(&path), None, None, std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        let headers: Vec<u16> = headers.encode_utf16().collect();
        let data = (!body.is_empty()).then_some(body.as_ptr() as *const c_void);
        // SAFETY: `body` and `headers` outlive the answer, which is read below.
        WinHttpSendRequest(r.0, (!headers.is_empty()).then_some(&headers[..]), data, body.len() as u32, body.len() as u32, 0)?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut())?;
        let (mut code, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut code as *mut _ as _), &mut n, std::ptr::null_mut())?;
        let mut out = vec![];
        let mut b = [0u8; 16384];
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, b.as_mut_ptr() as _, b.len() as u32, &mut n)?;
            if n == 0 || out.len() + n as usize > LIMIT {
                break;
            }
            out.extend_from_slice(&b[..n as usize]);
        }
        Ok((code, String::from_utf8_lossy(&out).into_owned()))
    }
}

/// Encrypts something so that only this user on this computer can read it. Unlike `vault::seal`, never leaves it plain.
pub fn seal(b: &[u8]) -> Option<Vec<u8>> {
    crypt(b, true)
}
pub fn unseal(b: &[u8]) -> Option<Vec<u8>> {
    crypt(b, false)
}
fn crypt(b: &[u8], seal: bool) -> Option<Vec<u8>> {
    unsafe {
        let from = CRYPT_INTEGER_BLOB { cbData: b.len().try_into().ok()?, pbData: b.as_ptr() as _ };
        let mut to = CRYPT_INTEGER_BLOB::default();
        if seal { CryptProtectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to) } else { CryptUnprotectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to) }
            .ok()?;
        let out = if to.pbData.is_null() { vec![] } else { std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec() };
        LocalFree(Some(HLOCAL(to.pbData as _)));
        Some(out)
    }
}
/// 32 digits nobody can guess.
pub fn random_hex() -> Option<String> {
    let mut b = [0u8; 16];
    unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.is_ok().then(|| b.iter().map(|b| format!("{b:02x}")).collect())
}
pub fn base64(b: &[u8]) -> Option<String> {
    let how = CRYPT_STRING(CRYPT_STRING_BASE64.0 | CRYPT_STRING_NOCRLF);
    let mut out = vec![0u16; b.len() * 4 / 3 + 8];
    let mut n = out.len() as u32;
    unsafe { CryptBinaryToStringW(b, how, Some(PWSTR(out.as_mut_ptr())), &mut n) }.as_bool().then(|| String::from_utf16_lossy(&out[..n as usize]))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_is_sealed_comes_back() {
        let sealed = seal(b"a key").unwrap();
        assert!(!sealed.windows(5).any(|w| w == b"a key"));
        assert_eq!(unseal(&sealed).unwrap(), b"a key");
        assert!(unseal(b"something else").is_none());
        assert_eq!(base64(b"id:secret").unwrap(), "aWQ6c2VjcmV0");
        assert_ne!(random_hex().unwrap(), random_hex().unwrap());
    }
}
