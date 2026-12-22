//! One POST over HTTP/2, by Windows itself: Google Translate turns HTTP/1.1 away (429), and that's all ureq speaks.
use std::ptr::{null, null_mut};
use windows_sys::Win32::Networking::WinHttp::*;

/// Closed when dropped, also halfway.
struct Handle(*mut core::ffi::c_void);
impl Handle { fn new(h: *mut core::ffi::c_void) -> Option<Self> { (!h.is_null()).then_some(Handle(h)) } }
impl Drop for Handle { fn drop(&mut self) { unsafe { WinHttpCloseHandle(self.0); } } } // SAFETY: open until here, and only this one closes it

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

/// Sends a form over https. The status and the body; None when the server can't be reached.
pub fn post(host: &str, path: &str, form: &str) -> Option<(u32, Vec<u8>)> {
    const MOST: usize = 4 << 20;
    let (agent, host, path, verb) = (wide("Kasic"), wide(host), wide(path), wide("POST"));
    let kind = wide("Content-Type: application/x-www-form-urlencoded; charset=utf-8");
    let size = form.len().try_into().ok()?;
    // SAFETY: every string ends in 0 and outlives the call, every length is the buffer's own, and each handle is checked before it's used
    unsafe {
        let session = Handle::new(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 20_000);
        let to = Handle::new(WinHttpConnect(session.0, host.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let ask = Handle::new(WinHttpOpenRequest(to.0, verb.as_ptr(), path.as_ptr(), null(), null(), null(), WINHTTP_FLAG_SECURE))?;
        let two = WINHTTP_PROTOCOL_FLAG_HTTP2;
        WinHttpSetOption(ask.0, WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, (&raw const two).cast(), 4);
        if WinHttpSendRequest(ask.0, kind.as_ptr(), u32::MAX, form.as_ptr().cast(), size, size, 0) == 0 || WinHttpReceiveResponse(ask.0, null_mut()) == 0 { return None }
        let (mut status, mut four) = (0u32, 4u32);
        if WinHttpQueryHeaders(ask.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, null(), (&raw mut status).cast(), &mut four, null_mut()) == 0 { return None }
        let (mut body, mut part) = (vec![], [0u8; 16384]);
        loop {
            let mut got = 0;
            if WinHttpReadData(ask.0, part.as_mut_ptr().cast(), part.len() as u32, &mut got) == 0 || body.len() > MOST { return None }
            if got == 0 { return Some((status, body)) }
            body.extend_from_slice(&part[..got as usize]);
        }
    }
}

/// Text as it goes in a form or an address.
pub fn encode(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    #[test] fn encodes() { assert_eq!(super::encode("a b&c=日\n"), "a%20b%26c%3D%E6%97%A5%0A"); }
}
