//! The Windows providers that are read, and which of their events.

use windows::core::GUID;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Provider {
    Process,
    Dns,
    Network,
}

pub(crate) mod event {
    pub(crate) const PROCESS_START: u16 = 1;
    pub(crate) const PROCESS_STOP: u16 = 2;
    pub(crate) const IMAGE_LOAD: u16 = 5;
    pub(crate) const DNS_COMPLETED: u16 = 3008;
    pub(crate) const CONNECT_V4: u16 = 12;
    pub(crate) const ACCEPT_V4: u16 = 15;
    pub(crate) const CONNECT_V6: u16 = 28;
    pub(crate) const ACCEPT_V6: u16 = 31;
}

impl Provider {
    pub(crate) const ALL: [Self; 3] = [Self::Process, Self::Dns, Self::Network];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Process => "Microsoft-Windows-Kernel-Process",
            Self::Dns => "Microsoft-Windows-DNS-Client",
            Self::Network => "Microsoft-Windows-Kernel-Network",
        }
    }

    pub(crate) const fn guid(self) -> GUID {
        match self {
            Self::Process => GUID::from_u128(0x22fb2cd6_0e7b_422b_a0c7_2fad1fd0e716),
            Self::Dns => GUID::from_u128(0x1c95126e_7eea_49a9_a3fe_a378b03ddb4d),
            Self::Network => GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88),
        }
    }

    pub(crate) fn from_guid(guid: &GUID) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.guid() == *guid)
    }

    /// Only events with one of these keywords are sent. Zero means all.
    pub(crate) const fn keywords(self) -> u64 {
        match self {
            // Processes and images, leaving out threads, priorities and jobs.
            Self::Process => 0x10 | 0x40,
            Self::Dns => 0,
            // IPv4 and IPv6.
            Self::Network => 0x10 | 0x20,
        }
    }

    /// Windows drops all other events before they reach the session. Without this, every
    /// packet sent would pass through it.
    pub(crate) const fn events(self) -> &'static [u16] {
        match self {
            Self::Process => &[event::PROCESS_START, event::PROCESS_STOP, event::IMAGE_LOAD],
            Self::Dns => &[event::DNS_COMPLETED],
            Self::Network => &[
                event::CONNECT_V4,
                event::ACCEPT_V4,
                event::CONNECT_V6,
                event::ACCEPT_V6,
            ],
        }
    }
}
