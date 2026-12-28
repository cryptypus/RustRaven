use rustraven_platform::{Hive, RegistryKey, RegistryView};

use crate::RegistryError;

/// A key by its hive and the path below it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Location {
    pub hive: Hive,
    pub path: String,
}

const HIVES: [(&str, &str, Hive); 5] = [
    ("HKLM", "HKEY_LOCAL_MACHINE", Hive::LocalMachine),
    ("HKCU", "HKEY_CURRENT_USER", Hive::CurrentUser),
    ("HKU", "HKEY_USERS", Hive::Users),
    ("HKCR", "HKEY_CLASSES_ROOT", Hive::ClassesRoot),
    ("HKCC", "HKEY_CURRENT_CONFIG", Hive::CurrentConfig),
];

impl Location {
    pub(crate) fn parse(key: &str) -> Result<Self, RegistryError> {
        let key = key.trim().trim_end_matches('\\');
        let (hive, path) = key.split_once('\\').unwrap_or((key, ""));
        HIVES
            .iter()
            .find(|(short, long, _)| {
                hive.eq_ignore_ascii_case(short) || hive.eq_ignore_ascii_case(long)
            })
            .map(|(.., hive)| Self {
                hive: *hive,
                path: path.to_owned(),
            })
            .ok_or_else(|| RegistryError::NotAKey(key.to_owned()))
    }

    pub(crate) fn open(&self) -> Result<RegistryKey, rustraven_platform::RegistryError> {
        RegistryKey::open(self.hive, &self.path, RegistryView::Bits64)
    }

    pub(crate) fn child(&self, name: &str) -> Self {
        let path = if self.path.is_empty() {
            name.to_owned()
        } else {
            format!(r"{}\{name}", self.path)
        };
        Self {
            hive: self.hive,
            path,
        }
    }

    /// Starts with the full name of the hive. Null characters, which some malware uses to
    /// hide keys, are made visible.
    pub(crate) fn shown(&self) -> String {
        let hive = HIVES.iter().find(|(.., hive)| *hive == self.hive);
        let hive = hive.map_or("", |(_, long, _)| long);
        format!(r"{hive}\{}", self.path)
            .trim_end_matches('\\')
            .replace('\0', "\u{2400}")
    }

    /// This key, and the separate copy that 32-bit programs see if there is one.
    pub(crate) fn with_32_bit_copy(self) -> Vec<Self> {
        let copy = self.copy_for_32_bit();
        std::iter::once(self).chain(copy).collect()
    }

    fn copy_for_32_bit(&self) -> Option<Self> {
        let copy = RegistryKey::open(self.hive, &self.path, RegistryView::Bits32).ok()?;
        let copy = copy.kernel_name().ok()?;
        let same = |key: RegistryKey| key.kernel_name().ok().is_some_and(|name| name == copy);
        if self.open().is_ok_and(same) {
            return None;
        }
        let mut parts = copy.trim_start_matches('\\').splitn(3, '\\').skip(1);
        let (root, rest) = (parts.next()?, parts.next()?);
        let path = match self.hive {
            Hive::LocalMachine if root.eq_ignore_ascii_case("MACHINE") => rest.to_owned(),
            // Below `USER` follows the user's identifier.
            Hive::CurrentUser => {
                let (user, rest) = rest.split_once('\\')?;
                if user.to_ascii_lowercase().ends_with("_classes") {
                    format!(r"Software\Classes\{rest}")
                } else {
                    rest.to_owned()
                }
            }
            _ => return None,
        };
        Some(Self {
            hive: self.hive,
            path,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hives_are_accepted_in_both_forms() {
        let shown = |key: &str| Location::parse(key).map(|l| l.shown());
        assert_eq!(
            shown(r"hklm\Software\"),
            Ok(r"HKEY_LOCAL_MACHINE\Software".into())
        );
        assert_eq!(
            shown(r"HKEY_CURRENT_USER\A\B"),
            Ok(r"HKEY_CURRENT_USER\A\B".into())
        );
        assert_eq!(shown("HKLM"), Ok("HKEY_LOCAL_MACHINE".into()));
        assert!(shown(r"C:\Windows").is_err());
    }

    #[test]
    fn copies_for_32_bit_programs_are_found_where_they_exist() {
        let all = |key: &str| {
            let all = Location::parse(key).unwrap().with_32_bit_copy();
            all.iter()
                .map(|l| l.shown().to_lowercase())
                .collect::<Vec<_>>()
        };
        let run = r"Microsoft\Windows\CurrentVersion\Run";
        assert_eq!(
            all(&format!(r"HKLM\SOFTWARE\{run}")),
            [
                format!(r"hkey_local_machine\software\{run}").to_lowercase(),
                format!(r"hkey_local_machine\software\wow6432node\{run}").to_lowercase()
            ]
        );
        // Both kinds of program share these.
        assert_eq!(all(&format!(r"HKCU\Software\{run}")).len(), 1);
        assert_eq!(all(r"HKLM\SYSTEM\CurrentControlSet\Services").len(), 1);
    }
}
