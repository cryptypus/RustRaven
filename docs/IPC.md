# IPC

The interface has one Tauri command, `ipc_request`. It takes a `Request` and returns the `Response` with the same `method`, or an `IpcError`.

| Method | Parameters | Result | Notes |
|---|---|---|---|
| `system.status` | none | `SystemStatus` |  |
| `app.restart` | `RestartRequest` | `bool` | Starts RustRaven again with other rights. `false` when the user declined. |
| `app.action` | `NameRequest` | nothing | Names something the user did, for the live log of debug builds. |
| `hardware.read` | none | `HardwareReport` |  |
| `config.get` | none | `ConfigView` |  |
| `config.update` | `Config` | `ConfigView` |  |
| `database.check` | none | `IntegrityReport` |  |
| `search.run` | `SearchRequest` | `SearchResults` |  |
| `search.saved` | none | `Vec<SavedSearch>` |  |
| `search.save` | `SavedSearch` | `Vec<SavedSearch>` |  |
| `search.delete` | `NameRequest` | `Vec<SavedSearch>` |  |
| `console.run` | `ConsoleRequest` | `ConsoleOutput` |  |
| `logs.read` | `LogsRequest` | `Vec<LogLine>` |  |
| `workspace.list` | none | `Vec<WorkspaceSummary>` |  |
| `workspace.open` | `WorkspaceOpen` | `Workspace` |  |
| `workspace.create` | `Workspace` | `Vec<WorkspaceSummary>` |  |
| `workspace.save` | `Workspace` | nothing |  |
| `workspace.rename` | `WorkspaceRename` | `Vec<WorkspaceSummary>` |  |
| `workspace.delete` | `NameRequest` | `Vec<WorkspaceSummary>` |  |
| `process.list` | none | `ProcessSnapshot` |  |
| `process.details` | `ProcessRequest` | `ProcessDetails` | What Windows tells about a running process. |
| `process.history` | `ProcessRequest` | `ProcessHistory` | What was recorded about a process, whether it still runs or not. |
| `process.ended` | `EndedRequest` | `Vec<ProcessRecord>` |  |
| `network.list` | none | `Vec<FoundConnection>` | Every connection with its process. |
| `network.connections` | `ConnectionsRequest` | `Vec<Connection>` | Connections of one process. |
| `service.list` | none | `Vec<ServiceInfo>` |  |
| `registry.read` | `RegistryRequest` | `Snapshot` |  |
| `file.properties` | `FileRequest` | `FileProperties` |  |
| `file.analyze` | `FileRequest` | `FileAnalysis` |  |
| `file.signature` | `FileRequest` | `Signature` |  |
| `file.hash` | `FileRequest` | `String` | SHA-256 in hexadecimal. |
| `file.icon` | `FileRequest` | `Option<Vec<u8>>` | The program's icon as a PNG image, or nothing when the file has none. |
| `file.reveal` | `FileRequest` | nothing | Shows the file in its folder. |
| `collector.list` | none | `Vec<CollectorStatus>` |  |
| `collector.switch` | `SwitchRequest` | `Vec<CollectorStatus>` |  |
| `collector.channels` | none | `Vec<String>` |  |
| `event.query` | `EventsRequest` | `EventPage` |  |
| `event.get` | `IdRequest` | `StoredEvent` |  |
| `event.activity` | `ActivityRequest` | `Vec<EventActivity>` | Number of events by kind and quarter of an hour. |
| `alert.list` | `AlertsRequest` | `Vec<Alert>` |  |
| `alert.get` | `IdRequest` | `AlertDetail` |  |
| `alert.status` | `AlertStatusRequest` | nothing |  |
| `alert.incidents` | none | `Vec<IncidentView>` | Alerts that belong together, with the reason. |
| `rule.list` | none | `Vec<RuleSummary>` |  |
| `rule.get` | `RuleRequest` | `RuleDetail` |  |
| `rule.check` | `RuleSource` | `Vec<Diagnostic>` |  |
| `rule.save` | `RuleSource` | `RuleSummary` |  |
| `rule.delete` | `RuleRequest` | nothing | Deletes the user's rule or the user's changes to a built-in one. |
| `rule.switch` | `SwitchRequest` | `Vec<RuleSummary>` |  |
| `rule.versions` | `RuleRequest` | `Vec<RuleVersion>` |  |
| `rule.test` | `RuleTest` | `RuleTestResult` |  |
| `rule.import` | `FileRequest` | `ImportResult` |  |
| `rule.export` | `FolderRequest` | `ExportResult` |  |
| `graph.around` | `GraphRequest` | `Subgraph` | What is known to be connected with an entity. |
| `investigation.list` | none | `Vec<InvestigationSummary>` |  |
| `investigation.get` | `IdRequest` | `InvestigationDetail` |  |
| `investigation.create` | `NewInvestigation` | `InvestigationId` |  |
| `investigation.update` | `InvestigationChange` | nothing |  |
| `investigation.delete` | `IdRequest` | nothing |  |
| `evidence.add` | `EvidenceRequest` | nothing |  |
| `evidence.remove` | `IdRequest` | nothing |  |
| `note.save` | `NoteRequest` | nothing |  |
| `note.delete` | `IdRequest` | nothing |  |
| `investigation.export` | `InvestigationExport` | `ExportResult` |  |
| `export.verify` | `FolderRequest` | `VerifyResult` | Compares an exported folder with its manifest. |
| `indicator.lists` | none | `Vec<IndicatorListInfo>` |  |
| `indicator.import` | `FileRequest` | `Vec<IndicatorListInfo>` |  |
| `indicator.download` | `DownloadRequest` | `Vec<IndicatorListInfo>` | Downloads a list. The interface asks the user first and shows the address. |
| `indicator.delete` | `NameRequest` | `Vec<IndicatorListInfo>` |  |
| `extension.list` | none | `Vec<ExtensionInfo>` |  |
| `extension.install` | `FolderRequest` | `Vec<ExtensionInfo>` |  |
| `extension.approve` | `ApproveRequest` | `Vec<ExtensionInfo>` | Allows exactly the content that is there now, or withdraws that. |
| `extension.remove` | `NameRequest` | `Vec<ExtensionInfo>` |  |
| `http.status` | none | `HttpStatus` |  |
| `http.start` | `HttpSettings` | `HttpStatus` | Starts the proxy on this computer, and points Windows at it if asked to. |
| `http.stop` | none | `HttpStatus` |  |
| `http.configure` | `HttpSettings` | `HttpStatus` | Keeps settings for the next start, or applies them at once while the proxy runs. |
| `http.sessions` | none | `Vec<HttpSessionInfo>` | Finished sessions, latest first. |
| `http.delete` | `TrafficSessionRequest` | nothing |  |
| `http.delete_requests` | `HttpDeleteRequest` | `u32` | Deletes requests for good. Returns how many, because those in progress stay. |
| `http.list` | `TrafficListRequest` | `ExchangePage` | Requests that are new, changed or deleted since a version. |
| `http.get` | `TrafficItemRequest` | `ExchangeDetail` |  |
| `http.answer` | `HttpAnswerRequest` | nothing | Decides about a message that a breakpoint holds. |
| `http.hold` | `HttpHoldRequest` | `HttpStatus` | Holds every request or every response until the user decides. |
| `http.compose` | `ComposedRequest` | `u32` | Sends a request that the user wrote. Returns its number in the running session. |
| `http.replay` | `TrafficItemRequest` | `u32` | Sends a recorded request again. |
| `http.try_rule` | `HttpTryRuleRequest` | `RuleMatches` | Counts the recorded requests that a rule would have applied to. |
| `http.rules` | none | `Vec<HttpRule>` |  |
| `http.rules_save` | `HttpRulesRequest` | `Vec<HttpRule>` | Replaces all rules. |
| `http.export` | `HttpExportRequest` | `String` | Writes a HAR file and returns its path. |
| `http.certificate_create` | none | `HttpStatus` |  |
| `http.certificate_trust` | none | `HttpStatus` | Windows asks the user before it trusts the certificate. |
| `http.certificate_remove` | none | `HttpStatus` |  |
| `packet.status` | none | `PacketStatus` |  |
| `packet.sources` | none | `Vec<PacketSource>` | Network interfaces that can be captured. Needs administrator rights. |
| `packet.start` | `PacketStartRequest` | `PacketStatus` |  |
| `packet.stop` | none | `PacketStatus` |  |
| `packet.sessions` | none | `Vec<CaptureInfo>` |  |
| `packet.delete` | `TrafficSessionRequest` | nothing |  |
| `packet.list` | `TrafficListRequest` | `PacketPage` |  |
| `packet.get` | `TrafficItemRequest` | `PacketDetail` |  |
| `packet.export` | `TrafficExportRequest` | `String` | Writes a pcapng file and returns its path. |

```json
{ "method": "config.update", "params": { "appearance": { "theme": "light" } } }
```

Omitted settings take their default values, so send the complete object. Unknown methods, unknown fields and values of the wrong type are rejected before any handler runs. Ranges are checked by `Config::validate`.

## Errors

| Code | Meaning |
|---|---|
| `invalid_input` | Values are outside the allowed range |
| `config_needs_repair` | `config.toml` must be fixed before settings can be saved |
| `not_found` | The named item does not exist |
| `conflict` | The change clashes with something that exists |
| `storage` | Reading or writing local data failed |
| `platform` | Windows refused or failed to provide the information |
| `startup` | RustRaven could not start; every request returns this |
| `internal` | A defect in RustRaven |

## Adding a method

1. Add a line to the `methods!` list in `crates/rustraven-ipc/src/lib.rs`. It creates the variants of `Request` and `Response`.
2. Handle it in `Runtime::handle`. The compiler points to the place.
3. Run `cargo test` to regenerate `desktop/src/ipc/bindings`.
4. Call it with `request("the.method", params)`. Parameters and result are typed from the method name.

## Boundary

Everything runs in the desktop process with the user's own rights. There is no service and no pipe, so no other program can send requests.
