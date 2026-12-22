//! One Kasic at a time: a second start brings the open one to the front. With an invite from the browser (kasic://join/TOKEN, installer.nsi says so), that one takes it over.
use std::{fs::{File, OpenOptions}, io::Write, os::windows::{fs::OpenOptionsExt, io::AsRawHandle}, ptr::{null, null_mut}, sync::mpsc::Sender, thread, time::Duration};
use windows_sys::Win32::{Foundation::{CloseHandle, INVALID_HANDLE_VALUE}, Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND, ReadFile, SECURITY_IDENTIFICATION}, System::{Pipes::*, RemoteDesktop::ProcessIdToSessionId}, UI::WindowsAndMessaging::AllowSetForegroundWindow};

/// Each person signed in to this PC has their own.
fn pipe() -> String { format!(r"\\.\pipe\kasic-invite-{}", std::env::var("USERNAME").unwrap_or_default()) }

/// Whether the other end runs in this sign-in to Windows. Someone else on this PC could have taken the name first.
fn ours(pipe: &File) -> bool {
    let (mut theirs, mut mine) = (0, 0);
    // SAFETY: the handle is open, and both numbers outlive the calls
    unsafe { GetNamedPipeServerSessionId(pipe.as_raw_handle(), &mut theirs) != 0 && ProcessIdToSessionId(std::process::id(), &mut mine) != 0 && theirs == mine }
}

/// Gives the invite, or just a line end, to the Kasic that's open. False when there's none.
pub fn hand_over(link: &str) -> bool {
    // any window may come to the front now: this one was just started by a click
    unsafe { AllowSetForegroundWindow(u32::MAX); } // SAFETY: takes no pointers
    for _ in 0..10 {
        match OpenOptions::new().write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(pipe()) {
            Ok(mut p) => return ours(&p) && p.write_all(link.as_bytes()).is_ok(),
            Err(e) if e.raw_os_error() == Some(231) => thread::sleep(Duration::from_millis(50)), // ERROR_PIPE_BUSY: another start got there first
            Err(_) => return false,
        }
    }
    true // it's there, only busy
}

/// Waits for invites from other starts of Kasic.
pub fn listen(got: Sender<String>) {
    let name: Vec<u16> = pipe().encode_utf16().chain([0]).collect();
    thread::spawn(move || loop {
        // SAFETY: the name ends in 0 and outlives the call; the handle is checked, and closed once
        let h = unsafe { CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 0, 1024, 0, null()) };
        if h == INVALID_HANDLE_VALUE { return } // another Kasic already listens
        // SAFETY: `h` is open until the end of this block, and `size` is within `text`
        unsafe {
            // a caller that came first counts too: reading then works, or gives nothing
            ConnectNamedPipe(h, null_mut());
            let (mut text, mut size) = ([0u8; 512], 0u32);
            if ReadFile(h, text.as_mut_ptr(), text.len() as u32, &mut size, null_mut()) != 0 { let _ = got.send(String::from_utf8_lossy(&text[..size as usize]).into_owned()); }
            CloseHandle(h);
        }
    });
}
