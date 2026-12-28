use crate::{Diagnostic, Rule};

macro_rules! builtin {
    ($($id:literal),+ $(,)?) => {
        /// ID and text of every built-in rule.
        pub const BUILTIN: &[(&str, &str)] = &[
            $(($id, include_str!(concat!("../../../rules/", $id, ".yaml")))),+
        ];
    };
}

builtin![
    "account-locked-out",
    "administrator-added",
    "administrator-added-by-command",
    "antivirus-check-bypassed",
    "audit-policy-changed",
    "audit-policy-reduced-by-command",
    "autorun-value-changed",
    "autostart-added-by-command",
    "backup-catalog-deleted",
    "boot-recovery-disabled",
    "browser-starts-downloaded-program",
    "burst-of-process-starts",
    "certutil-decodes-file",
    "consent-prompt-avoided",
    "defender-exclusion-added",
    "defender-found-malware",
    "defender-protection-off",
    "defender-turned-off-by-command",
    "directory-database-copied",
    "drive-errors",
    "event-log-cleared",
    "event-log-cleared-by-command",
    "failed-logons-many-accounts",
    "file-sharing-to-internet",
    "firewall-turned-off-by-command",
    "hidden-powershell-connects-out",
    "hosts-file-changed",
    "many-failed-logons",
    "mining-pool-looked-up",
    "mshta-runs-script",
    "office-child-connects-out",
    "office-starts-script-host",
    "password-hives-saved",
    "pdf-reader-starts-shell",
    "permission-question-disabled",
    "port-forwarding-added",
    "powershell-encoded-command",
    "powershell-old-version",
    "powershell-runs-downloaded-text",
    "process-memory-dumped",
    "program-in-unusual-folder",
    "program-named-like-document",
    "program-start-redirected",
    "regsvr32-runs-script",
    "remote-command-tool",
    "remote-control-program-started",
    "rundll32-runs-script",
    "scheduled-task-in-user-folder",
    "script-asks-public-text-store",
    "script-from-download-folder",
    "script-host-connects-out",
    "security-service-disabled",
    "security-service-stopped-by-command",
    "service-in-user-folder",
    "service-starts-shell",
    "shadow-copies-deleted",
    "sign-in-process-dumped",
    "sign-in-program-changed",
    "startup-folder-changed",
    "system-name-outside-system-folder",
    "system-tool-connects-out",
    "system-tool-with-web-address",
    "tor-address-looked-up",
    "tunnel-service-used",
    "unexpected-shutdown",
    "user-account-added-by-command",
    "user-account-created",
    "web-server-starts-shell",
    "wifi-password-shown",
    "wmi-starts-shell",
];

/// All built-in rules. An error means that this build is broken; it names the rule.
pub fn builtin_rules() -> Result<Vec<Rule>, (String, Vec<Diagnostic>)> {
    BUILTIN
        .iter()
        .map(|(id, text)| Rule::parse(text).map_err(|errors| ((*id).to_owned(), errors)))
        .collect()
}
