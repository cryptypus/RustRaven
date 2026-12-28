//! Names of the fields in [`NewEvent::normalized`](crate::NewEvent).
//!
//! `normalized` is a flat JSON object whose keys are these names, such as
//! `{"process.name": "cmd.exe", "process.pid": 4820}`. Values are strings, numbers or
//! booleans. A field that is not known is left out, never empty or guessed. Detection
//! rules use the same names.

pub const PROCESS_PID: &str = "process.pid";
/// File name, such as `cmd.exe`.
pub const PROCESS_NAME: &str = "process.name";
/// Complete path with a drive letter where it can be determined.
pub const PROCESS_PATH: &str = "process.path";
pub const PROCESS_COMMAND_LINE: &str = "process.command_line";
/// `DOMAIN\user`.
pub const PROCESS_USER: &str = "process.user";
pub const PROCESS_EXIT_CODE: &str = "process.exit_code";
pub const PARENT_PID: &str = "process.parent_pid";
/// Raw creation `FILETIME` of the parent as a string, when it is known.
pub const PARENT_FILETIME: &str = "process.parent_filetime";
pub const PARENT_NAME: &str = "process.parent_name";
pub const PARENT_PATH: &str = "process.parent_path";

pub const FILE_PATH: &str = "file.path";
pub const FILE_NAME: &str = "file.name";
/// `created`, `modified`, `deleted` or `renamed`.
pub const FILE_CHANGE: &str = "file.change";
pub const FILE_OLD_PATH: &str = "file.old_path";
pub const FILE_SHA256: &str = "file.sha256";
/// `true` when Windows verified the publisher's signature.
pub const FILE_SIGNED: &str = "file.signed";
pub const FILE_SIGNER: &str = "file.signer";

/// `tcp` or `udp`.
pub const NETWORK_PROTOCOL: &str = "network.protocol";
pub const LOCAL_ADDRESS: &str = "network.local_address";
pub const LOCAL_PORT: &str = "network.local_port";
pub const REMOTE_ADDRESS: &str = "network.remote_address";
pub const REMOTE_PORT: &str = "network.remote_port";

pub const DNS_NAME: &str = "dns.name";
/// Addresses separated by a comma and a space.
pub const DNS_ADDRESSES: &str = "dns.addresses";

/// Complete key starting with the hive, such as `HKEY_LOCAL_MACHINE\SOFTWARE`.
pub const REGISTRY_KEY: &str = "registry.key";
/// Empty name means the key's default value.
pub const REGISTRY_VALUE: &str = "registry.value";
/// `created`, `modified` or `deleted`.
pub const REGISTRY_CHANGE: &str = "registry.change";
pub const REGISTRY_OLD: &str = "registry.old";
pub const REGISTRY_NEW: &str = "registry.new";

pub const SERVICE_NAME: &str = "service.name";
pub const SERVICE_DISPLAY_NAME: &str = "service.display_name";
pub const SERVICE_PATH: &str = "service.path";
/// `running`, `stopped`, `paused` or `changing`.
pub const SERVICE_STATE: &str = "service.state";
/// `automatic`, `manual`, `disabled`, `boot` or `system`.
pub const SERVICE_START: &str = "service.start";
/// `created`, `deleted`, `state`, `start` or `path`.
pub const SERVICE_CHANGE: &str = "service.change";

pub const LOG_CHANNEL: &str = "log.channel";
pub const LOG_COMPUTER: &str = "log.computer";
pub const USER_NAME: &str = "user.name";
pub const USER_SID: &str = "user.sid";
/// Prefix for values of a log record's own fields, such as `data.TargetUserName`.
pub const DATA_PREFIX: &str = "data.";

/// Every fixed name, for checking and completing rules.
pub const ALL: &[&str] = &[
    PROCESS_PID,
    PROCESS_NAME,
    PROCESS_PATH,
    PROCESS_COMMAND_LINE,
    PROCESS_USER,
    PROCESS_EXIT_CODE,
    PARENT_PID,
    PARENT_FILETIME,
    PARENT_NAME,
    PARENT_PATH,
    FILE_PATH,
    FILE_NAME,
    FILE_CHANGE,
    FILE_OLD_PATH,
    FILE_SHA256,
    FILE_SIGNED,
    FILE_SIGNER,
    NETWORK_PROTOCOL,
    LOCAL_ADDRESS,
    LOCAL_PORT,
    REMOTE_ADDRESS,
    REMOTE_PORT,
    DNS_NAME,
    DNS_ADDRESSES,
    REGISTRY_KEY,
    REGISTRY_VALUE,
    REGISTRY_CHANGE,
    REGISTRY_OLD,
    REGISTRY_NEW,
    SERVICE_NAME,
    SERVICE_DISPLAY_NAME,
    SERVICE_PATH,
    SERVICE_STATE,
    SERVICE_START,
    SERVICE_CHANGE,
    LOG_CHANNEL,
    LOG_COMPUTER,
    USER_NAME,
    USER_SID,
];
