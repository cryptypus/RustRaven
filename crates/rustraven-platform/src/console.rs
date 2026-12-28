//! The console window of debug builds.

use windows::Win32::System::{
    Console::{
        CONSOLE_MODE, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetStdHandle,
        STD_OUTPUT_HANDLE, SetConsoleMode, SetConsoleTitleW,
    },
    SystemInformation::GetLocalTime,
};
use windows::core::HSTRING;

/// Names the console window and turns on colour codes. Returns `false` when the output is
/// not a console, for example when it goes to a file.
pub fn prepare_console(title: &str) -> bool {
    let mut mode = CONSOLE_MODE::default();
    // SAFETY: the calls only take a standard handle, a writable mode and a valid string. A
    // missing console makes them fail.
    unsafe {
        let Ok(output) = GetStdHandle(STD_OUTPUT_HANDLE) else {
            return false;
        };
        if GetConsoleMode(output, &mut mode).is_err() {
            return false;
        }
        // Only the window's name is lost if this fails.
        let _ = SetConsoleTitleW(&HSTRING::from(title));
        SetConsoleMode(output, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING).is_ok()
    }
}

/// The time on the user's clock, such as `23:08:01`.
pub fn local_time() -> String {
    // SAFETY: the call takes nothing and cannot fail.
    let time = unsafe { GetLocalTime() };
    format!("{:02}:{:02}:{:02}", time.wHour, time.wMinute, time.wSecond)
}
