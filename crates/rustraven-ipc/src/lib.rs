//! The contract between RustRaven front ends and the runtime.
//!
//! Every request is a variant of [`Request`] and is answered by the [`Response`]
//! variant with the same method name, or by an [`IpcError`]. The TypeScript types used
//! by the desktop UI are generated from this crate.

mod analysis;
mod basic;
mod error;
mod library;
mod traffic;

use rustraven_core::{Config, StoredEvent};
use rustraven_correlation::Subgraph;
use rustraven_detection::Diagnostic;
use rustraven_files::{FileAnalysis, FileProperties, Signature};
use rustraven_platform::{Connection, HardwareReport, ProcessDetails};
use rustraven_process::ProcessSnapshot;
use rustraven_registry::Snapshot;
use rustraven_services::ServiceInfo;
use rustraven_storage::{
    Alert, EventPage, IntegrityReport, InvestigationSummary, ProcessRecord, RuleVersion,
    SavedSearch, Workspace, WorkspaceSummary,
};
use rustraven_telemetry::CollectorStatus;
use rustraven_traffic::{
    http::{
        ComposedRequest, ExchangeDetail, ExchangePage, HttpRule, HttpSessionInfo, HttpSettings,
        HttpStatus, RuleMatches,
    },
    packets::{CaptureInfo, PacketDetail, PacketPage, PacketStatus},
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub use analysis::*;
pub use basic::*;
pub use error::{ErrorCode, IpcError};
pub use library::*;
pub use traffic::*;

/// Defines the two enums from one list, so that a method cannot have only one half.
macro_rules! methods {
    ($($(#[$doc:meta])* $name:ident $text:literal $(($params:ty))? -> $result:ty;)+) => {
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
        #[serde(tag = "method", content = "params", deny_unknown_fields)]
        #[ts(export)]
        pub enum Request {
            $($(#[$doc])* #[serde(rename = $text)] $name $(($params))?,)+
        }

        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
        #[serde(tag = "method", content = "result")]
        #[ts(export)]
        pub enum Response {
            $(#[serde(rename = $text)] $name($result),)+
        }
    };
}

methods! {
    SystemStatus "system.status" -> Box<SystemStatus>;
    /// Starts RustRaven again with other rights. `false` when the user declined.
    AppRestart "app.restart" (RestartRequest) -> bool;
    /// Names something the user did, for the live log of debug builds.
    AppAction "app.action" (NameRequest) -> ();
    HardwareRead "hardware.read" -> Box<HardwareReport>;
    ConfigGet "config.get" -> ConfigView;
    ConfigUpdate "config.update" (Config) -> ConfigView;
    DatabaseCheck "database.check" -> IntegrityReport;
    SearchRun "search.run" (SearchRequest) -> SearchResults;
    SearchSaved "search.saved" -> Vec<SavedSearch>;
    SearchSave "search.save" (SavedSearch) -> Vec<SavedSearch>;
    SearchDelete "search.delete" (NameRequest) -> Vec<SavedSearch>;
    ConsoleRun "console.run" (ConsoleRequest) -> ConsoleOutput;
    LogsRead "logs.read" (LogsRequest) -> Vec<LogLine>;

    WorkspaceList "workspace.list" -> Vec<WorkspaceSummary>;
    WorkspaceOpen "workspace.open" (WorkspaceOpen) -> Workspace;
    WorkspaceCreate "workspace.create" (Workspace) -> Vec<WorkspaceSummary>;
    WorkspaceSave "workspace.save" (Workspace) -> ();
    WorkspaceRename "workspace.rename" (WorkspaceRename) -> Vec<WorkspaceSummary>;
    WorkspaceDelete "workspace.delete" (NameRequest) -> Vec<WorkspaceSummary>;

    ProcessList "process.list" -> ProcessSnapshot;
    /// What Windows tells about a running process.
    ProcessDetails "process.details" (ProcessRequest) -> ProcessDetails;
    /// What was recorded about a process, whether it still runs or not.
    ProcessHistory "process.history" (ProcessRequest) -> ProcessHistory;
    ProcessEnded "process.ended" (EndedRequest) -> Vec<ProcessRecord>;
    /// Every connection with its process.
    NetworkList "network.list" -> Vec<FoundConnection>;
    /// Connections of one process.
    NetworkConnections "network.connections" (ConnectionsRequest) -> Vec<Connection>;
    ServiceList "service.list" -> Vec<ServiceInfo>;
    RegistryRead "registry.read" (RegistryRequest) -> Snapshot;

    FileProperties "file.properties" (FileRequest) -> FileProperties;
    FileAnalyze "file.analyze" (FileRequest) -> Box<FileAnalysis>;
    FileSignature "file.signature" (FileRequest) -> Signature;
    /// SHA-256 in hexadecimal.
    FileHash "file.hash" (FileRequest) -> String;
    /// The program's icon as a PNG image, or nothing when the file has none.
    FileIcon "file.icon" (FileRequest) -> Option<Vec<u8>>;
    /// Shows the file in its folder.
    FileReveal "file.reveal" (FileRequest) -> ();

    CollectorList "collector.list" -> Vec<CollectorStatus>;
    CollectorSwitch "collector.switch" (SwitchRequest) -> Vec<CollectorStatus>;
    CollectorChannels "collector.channels" -> Vec<String>;

    EventQuery "event.query" (EventsRequest) -> EventPage;
    EventGet "event.get" (IdRequest) -> StoredEvent;
    /// Number of events by kind and quarter of an hour.
    EventActivity "event.activity" (ActivityRequest) -> Vec<rustraven_storage::EventActivity>;

    AlertList "alert.list" (AlertsRequest) -> Vec<Alert>;
    AlertGet "alert.get" (IdRequest) -> Box<AlertDetail>;
    AlertStatus "alert.status" (AlertStatusRequest) -> ();
    /// Alerts that belong together, with the reason.
    AlertIncidents "alert.incidents" -> Vec<IncidentView>;

    RuleList "rule.list" -> Vec<RuleSummary>;
    RuleGet "rule.get" (RuleRequest) -> RuleDetail;
    RuleCheck "rule.check" (RuleSource) -> Vec<Diagnostic>;
    RuleSave "rule.save" (RuleSource) -> RuleSummary;
    /// Deletes the user's rule or the user's changes to a built-in one.
    RuleDelete "rule.delete" (RuleRequest) -> ();
    RuleSwitch "rule.switch" (SwitchRequest) -> Vec<RuleSummary>;
    RuleVersions "rule.versions" (RuleRequest) -> Vec<RuleVersion>;
    RuleTest "rule.test" (RuleTest) -> RuleTestResult;
    RuleImport "rule.import" (FileRequest) -> ImportResult;
    RuleExport "rule.export" (FolderRequest) -> ExportResult;

    /// What is known to be connected with an entity.
    GraphAround "graph.around" (GraphRequest) -> Subgraph;

    InvestigationList "investigation.list" -> Vec<InvestigationSummary>;
    InvestigationGet "investigation.get" (IdRequest) -> Box<InvestigationDetail>;
    InvestigationCreate "investigation.create" (NewInvestigation) -> InvestigationId;
    InvestigationUpdate "investigation.update" (InvestigationChange) -> ();
    InvestigationDelete "investigation.delete" (IdRequest) -> ();
    EvidenceAdd "evidence.add" (EvidenceRequest) -> ();
    EvidenceRemove "evidence.remove" (IdRequest) -> ();
    NoteSave "note.save" (NoteRequest) -> ();
    NoteDelete "note.delete" (IdRequest) -> ();
    InvestigationExport "investigation.export" (InvestigationExport) -> ExportResult;
    /// Compares an exported folder with its manifest.
    ExportVerify "export.verify" (FolderRequest) -> VerifyResult;

    IndicatorLists "indicator.lists" -> Vec<IndicatorListInfo>;
    IndicatorImport "indicator.import" (FileRequest) -> Vec<IndicatorListInfo>;
    /// Downloads a list. The interface asks the user first and shows the address.
    IndicatorDownload "indicator.download" (DownloadRequest) -> Vec<IndicatorListInfo>;
    IndicatorDelete "indicator.delete" (NameRequest) -> Vec<IndicatorListInfo>;

    ExtensionList "extension.list" -> Vec<ExtensionInfo>;
    ExtensionInstall "extension.install" (FolderRequest) -> Vec<ExtensionInfo>;
    /// Allows exactly the content that is there now, or withdraws that.
    ExtensionApprove "extension.approve" (ApproveRequest) -> Vec<ExtensionInfo>;
    ExtensionRemove "extension.remove" (NameRequest) -> Vec<ExtensionInfo>;

    HttpStatus "http.status" -> HttpStatus;
    /// Starts the proxy on this computer, and points Windows at it if asked to.
    HttpStart "http.start" (HttpSettings) -> HttpStatus;
    HttpStop "http.stop" -> HttpStatus;
    /// Keeps settings for the next start, or applies them at once while the proxy runs.
    HttpConfigure "http.configure" (HttpSettings) -> HttpStatus;
    /// Finished sessions, latest first.
    HttpSessions "http.sessions" -> Vec<HttpSessionInfo>;
    HttpDelete "http.delete" (TrafficSessionRequest) -> ();
    /// Deletes requests for good. Returns how many, because those in progress stay.
    HttpDeleteRequests "http.delete_requests" (HttpDeleteRequest) -> u32;
    /// Requests that are new, changed or deleted since a version.
    HttpList "http.list" (TrafficListRequest) -> ExchangePage;
    HttpGet "http.get" (TrafficItemRequest) -> Box<ExchangeDetail>;
    /// Decides about a message that a breakpoint holds.
    HttpAnswer "http.answer" (HttpAnswerRequest) -> ();
    /// Holds every request or every response until the user decides.
    HttpHold "http.hold" (HttpHoldRequest) -> HttpStatus;
    /// Sends a request that the user wrote. Returns its number in the running session.
    HttpCompose "http.compose" (ComposedRequest) -> u32;
    /// Sends a recorded request again.
    HttpReplay "http.replay" (TrafficItemRequest) -> u32;
    /// Counts the recorded requests that a rule would have applied to.
    HttpTryRule "http.try_rule" (HttpTryRuleRequest) -> RuleMatches;
    HttpRules "http.rules" -> Vec<HttpRule>;
    /// Replaces all rules.
    HttpRulesSave "http.rules_save" (HttpRulesRequest) -> Vec<HttpRule>;
    /// Writes a HAR file and returns its path.
    HttpExport "http.export" (HttpExportRequest) -> String;
    HttpCertificateCreate "http.certificate_create" -> HttpStatus;
    /// Windows asks the user before it trusts the certificate.
    HttpCertificateTrust "http.certificate_trust" -> HttpStatus;
    HttpCertificateRemove "http.certificate_remove" -> HttpStatus;

    PacketStatus "packet.status" -> PacketStatus;
    /// Network interfaces that can be captured. Needs administrator rights.
    PacketSources "packet.sources" -> Vec<PacketSource>;
    PacketStart "packet.start" (PacketStartRequest) -> PacketStatus;
    PacketStop "packet.stop" -> PacketStatus;
    PacketSessions "packet.sessions" -> Vec<CaptureInfo>;
    PacketDelete "packet.delete" (TrafficSessionRequest) -> ();
    PacketList "packet.list" (TrafficListRequest) -> PacketPage;
    PacketGet "packet.get" (TrafficItemRequest) -> Box<PacketDetail>;
    /// Writes a pcapng file and returns its path.
    PacketExport "packet.export" (TrafficExportRequest) -> String;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_use_the_documented_json_form() {
        let parse = serde_json::from_str::<Request>;
        assert_eq!(
            parse(r#"{"method":"system.status"}"#).unwrap(),
            Request::SystemStatus
        );
        assert_eq!(
            parse(r#"{"method":"config.update","params":{}}"#).unwrap(),
            Request::ConfigUpdate(Config::default())
        );
    }

    #[test]
    fn malformed_requests_are_rejected() {
        for json in [
            r#"{"method":"system.shutdown"}"#,
            r#"{"method":"config.update"}"#,
            r#"{"method":"config.update","params":{"storage":{"unknown":1}}}"#,
            r#"{"method":"config.update","params":{"storage":{"write_batch_size":-1}}}"#,
            r#"{"method":"system.status","extra":1}"#,
        ] {
            assert!(serde_json::from_str::<Request>(json).is_err(), "{json}");
        }
    }
}
