//! The proxy that Windows tells programs to use, for the current user.

use std::ptr;

use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::{GlobalFree, HGLOBAL},
        Networking::WinInet::{
            INTERNET_OPTION_PER_CONNECTION_OPTION, INTERNET_OPTION_REFRESH,
            INTERNET_OPTION_SETTINGS_CHANGED, INTERNET_PER_CONN, INTERNET_PER_CONN_AUTOCONFIG_URL,
            INTERNET_PER_CONN_FLAGS, INTERNET_PER_CONN_OPTION_LISTW, INTERNET_PER_CONN_OPTIONW,
            INTERNET_PER_CONN_OPTIONW_0, INTERNET_PER_CONN_PROXY_BYPASS,
            INTERNET_PER_CONN_PROXY_SERVER, InternetQueryOptionW, InternetSetOptionW,
        },
    },
    core::PWSTR,
};

use crate::{PlatformError, windows_impl::failed};

const DIRECT: u32 = 1;
const PROXY: u32 = 2;
const SCRIPT: u32 = 4;

/// All four settings, so that they can be put back exactly.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxySettings {
    flags: u32,
    /// `host:port`, or one for each protocol such as `http=host:port;https=host:port`.
    pub server: String,
    /// Hosts that are contacted directly, separated by semicolons.
    pub bypass: String,
    script: String,
}

impl ProxySettings {
    pub fn fixed(server: String, bypass: String) -> Self {
        Self {
            flags: DIRECT | PROXY,
            server,
            bypass,
            script: String::new(),
        }
    }

    /// The server, if one is in use.
    pub fn active_server(&self) -> Option<&str> {
        (self.flags & PROXY != 0 && !self.server.is_empty()).then_some(&*self.server)
    }

    /// Whether a script decides about the proxy.
    pub fn uses_script(&self) -> bool {
        self.flags & SCRIPT != 0 && !self.script.is_empty()
    }
}

const OPTIONS: [INTERNET_PER_CONN; 4] = [
    INTERNET_PER_CONN_FLAGS,
    INTERNET_PER_CONN_PROXY_SERVER,
    INTERNET_PER_CONN_PROXY_BYPASS,
    INTERNET_PER_CONN_AUTOCONFIG_URL,
];

fn list(
    connection: Option<&mut Vec<u16>>,
    options: &mut [INTERNET_PER_CONN_OPTIONW],
) -> INTERNET_PER_CONN_OPTION_LISTW {
    INTERNET_PER_CONN_OPTION_LISTW {
        dwSize: size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32,
        // Null stands for the normal network connection.
        pszConnection: PWSTR(connection.map_or(ptr::null_mut(), |name| name.as_mut_ptr())),
        dwOptionCount: options.len() as u32,
        dwOptionError: 0,
        pOptions: options.as_mut_ptr(),
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// `connection` names a dial-up connection. `None` is what programs normally use.
pub fn proxy_settings(connection: Option<&str>) -> Result<ProxySettings, PlatformError> {
    let mut name = connection.map(wide);
    let mut options = OPTIONS.map(|option| INTERNET_PER_CONN_OPTIONW {
        dwOption: option,
        ..Default::default()
    });
    let mut query = list(name.as_mut(), &mut options);
    let mut size = query.dwSize;
    // SAFETY: the list and everything it points to live through the call.
    unsafe {
        InternetQueryOptionW(
            None,
            INTERNET_OPTION_PER_CONNECTION_OPTION,
            Some((&raw mut query).cast()),
            &mut size,
        )
    }
    .map_err(failed("Reading the proxy of Windows"))?;
    let take = |option: &INTERNET_PER_CONN_OPTIONW| {
        // SAFETY: Windows filled this option with a string or null.
        let text = unsafe { option.Value.pszValue };
        if text.is_null() {
            return String::new();
        }
        // SAFETY: the string is null-terminated and has to be freed by the caller.
        unsafe {
            let copy = text.to_string().unwrap_or_default();
            let _ = GlobalFree(Some(HGLOBAL(text.as_ptr().cast())));
            copy
        }
    };
    Ok(ProxySettings {
        // SAFETY: the flags are a number.
        flags: unsafe { options[0].Value.dwValue },
        server: take(&options[1]),
        bypass: take(&options[2]),
        script: take(&options[3]),
    })
}

/// Changes the proxy and tells running programs about it.
pub fn set_proxy_settings(
    connection: Option<&str>,
    settings: &ProxySettings,
) -> Result<(), PlatformError> {
    let failed = failed("Changing the proxy of Windows");
    let mut name = connection.map(wide);
    let mut texts = [&settings.server, &settings.bypass, &settings.script].map(|t| wide(t));
    let mut options = OPTIONS.map(|option| INTERNET_PER_CONN_OPTIONW {
        dwOption: option,
        ..Default::default()
    });
    options[0].Value = INTERNET_PER_CONN_OPTIONW_0 {
        dwValue: settings.flags,
    };
    for (option, text) in options[1..].iter_mut().zip(&mut texts) {
        option.Value = INTERNET_PER_CONN_OPTIONW_0 {
            pszValue: PWSTR(text.as_mut_ptr()),
        };
    }
    let change = list(name.as_mut(), &mut options);
    // SAFETY: the list and everything it points to live through the call.
    unsafe {
        InternetSetOptionW(
            None,
            INTERNET_OPTION_PER_CONNECTION_OPTION,
            Some((&raw const change).cast()),
            change.dwSize,
        )
    }
    .map_err(&failed)?;
    for notice in [INTERNET_OPTION_SETTINGS_CHANGED, INTERNET_OPTION_REFRESH] {
        // SAFETY: both only send a message and take no data.
        unsafe { InternetSetOptionW(None, notice, None, 0) }.map_err(&failed)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uses a connection of its own, so that the computer's real proxy is not touched.
    #[test]
    fn settings_are_changed_and_put_back_exactly() {
        let connection = Some("RustRavenTest");
        let before = proxy_settings(connection).unwrap_or_else(|e| panic!("{e}"));
        let real = proxy_settings(None);
        let changed =
            ProxySettings::fixed("http=127.0.0.1:1;https=127.0.0.1:1".into(), "a;b".into());
        set_proxy_settings(connection, &changed).unwrap_or_else(|e| panic!("{e}"));
        let read = proxy_settings(connection).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            read.active_server(),
            Some("http=127.0.0.1:1;https=127.0.0.1:1")
        );
        assert_eq!(read.bypass, "a;b");
        set_proxy_settings(connection, &before).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(proxy_settings(connection), Ok(before));
        assert_eq!(proxy_settings(None), real);
    }
}
