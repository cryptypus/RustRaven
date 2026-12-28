//! Starting this program again with other rights. Windows cannot change the rights of a
//! program that is already running.

use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, ERROR_INVALID_PARAMETER, HANDLE, STILL_ACTIVE},
        Security::{
            DuplicateTokenEx, SecurityImpersonation, TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_SESSIONID,
            TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY, TokenPrimary,
        },
        System::Threading::{
            CREATE_UNICODE_ENVIRONMENT, CreateProcessWithTokenW, GetExitCodeProcess, OpenProcess,
            OpenProcessToken, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
        },
        UI::{
            Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId, SW_SHOWNORMAL},
        },
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

use crate::{
    PlatformError,
    windows_impl::{OwnedHandle, failed},
};

const AFTER: &str = "--after=";
const LONGEST_WAIT: Duration = Duration::from_secs(15);

/// Starts this program again, as administrator or as a standard user. The new instance
/// waits for this one to end. Returns `false` when the user declined Windows' question.
pub fn relaunch(elevated: bool) -> Result<bool, PlatformError> {
    let program = std::env::current_exe().map_err(|error| PlatformError {
        operation: "Finding this program",
        message: error.to_string(),
    })?;
    let argument = format!("{AFTER}{}", std::process::id());
    if elevated {
        start_as_administrator(&program, &argument)
    } else {
        start_as_shell_user(&program, &argument).map(|()| true)
    }
}

/// Waits until the instance that started this one has ended, so that both never use the
/// database at once. Does nothing after a normal start.
pub fn wait_for_previous_instance() {
    let Some(pid) = std::env::args().find_map(|argument| previous(&argument)) else {
        return;
    };
    let started = Instant::now();
    while is_running(pid) && started.elapsed() < LONGEST_WAIT {
        thread::sleep(Duration::from_millis(50));
    }
}

fn previous(argument: &str) -> Option<u32> {
    argument.strip_prefix(AFTER)?.parse().ok()
}

fn is_running(pid: u32) -> bool {
    // SAFETY: opening by PID has no memory requirements; failure is returned.
    match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(handle) => {
            let handle = OwnedHandle(handle);
            let mut code = 0;
            // SAFETY: the handle is open and `code` is writable.
            let read = unsafe { GetExitCodeProcess(handle.0, &mut code) };
            read.is_ok() && code == STILL_ACTIVE.0 as u32
        }
        // Any other error, such as denied access, means that it exists.
        Err(error) => error.code() != ERROR_INVALID_PARAMETER.to_hresult(),
    }
}

fn start_as_administrator(program: &Path, argument: &str) -> Result<bool, PlatformError> {
    let program = HSTRING::from(program);
    let argument = HSTRING::from(argument);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(argument.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `info` carries its own size and its strings outlive the call.
    match unsafe { ShellExecuteExW(&mut info) } {
        Ok(()) => Ok(true),
        Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => Ok(false),
        Err(error) => Err(failed("Restarting as administrator")(error)),
    }
}

/// Uses the rights of the desktop, which runs as the user without administrator rights.
fn start_as_shell_user(program: &Path, argument: &str) -> Result<(), PlatformError> {
    let token = shell_token()?;
    let mut command: Vec<u16> = format!("\"{}\" {argument}", program.display())
        .encode_utf16()
        .chain([0])
        .collect();
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    // SAFETY: the token is open, `command` is null-terminated and writable, and both
    // structures outlive the call.
    unsafe {
        CreateProcessWithTokenW(
            token.0,
            Default::default(),
            &HSTRING::from(program),
            Some(PWSTR(command.as_mut_ptr())),
            CREATE_UNICODE_ENVIRONMENT,
            None,
            PCWSTR::null(),
            &startup,
            &mut process,
        )
    }
    .map_err(failed("Restarting as standard user"))?;
    drop(OwnedHandle(process.hThread));
    drop(OwnedHandle(process.hProcess));
    Ok(())
}

fn shell_token() -> Result<OwnedHandle, PlatformError> {
    let failed = failed("Finding the desktop's rights");
    let mut pid = 0;
    // SAFETY: both calls only read; without a desktop the PID stays zero.
    unsafe { GetWindowThreadProcessId(GetShellWindow(), Some(&mut pid)) };
    // SAFETY: opening by PID has no memory requirements; failure is returned.
    let shell = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) };
    let shell = OwnedHandle(shell.map_err(&failed)?);
    let mut token = HANDLE::default();
    // SAFETY: the process is open and `token` is writable.
    unsafe { OpenProcessToken(shell.0, TOKEN_DUPLICATE, &mut token) }.map_err(&failed)?;
    let token = OwnedHandle(token);
    let mut primary = HANDLE::default();
    // SAFETY: the token is open and `primary` is writable.
    unsafe {
        DuplicateTokenEx(
            token.0,
            TOKEN_QUERY
                | TOKEN_ASSIGN_PRIMARY
                | TOKEN_DUPLICATE
                | TOKEN_ADJUST_DEFAULT
                | TOKEN_ADJUST_SESSIONID,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &mut primary,
        )
    }
    .map_err(&failed)?;
    Ok(OwnedHandle(primary))
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn only_the_own_argument_names_a_previous_instance() {
        assert_eq!(previous("--after=4820"), Some(4820));
        assert_eq!(previous("--after=x"), None);
        assert_eq!(previous("4820"), None);
    }

    #[test]
    fn a_process_counts_as_running_until_it_ends() {
        assert!(is_running(std::process::id()));
        // The handle that `Command` keeps must not make an ended process look alive.
        let mut child = Command::new("cmd").args(["/C", "exit"]).spawn().unwrap();
        child.wait().unwrap();
        assert!(!is_running(child.id()));
    }

    #[test]
    fn the_rights_of_the_desktop_can_be_borrowed() {
        assert!(shell_token().is_ok());
    }
}
