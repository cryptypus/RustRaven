//! Answers requests. Each group of methods is one function.

use std::path::Path;

use rustraven_core::Timestamp;
use rustraven_detection::Rule;
use rustraven_files::FileError;
use rustraven_ipc::{
    AlertDetail, ErrorCode, FoundConnection, InvestigationId, IpcError, ProcessHistory, Request,
    Response, SwitchRequest, VerifyResult,
};
use rustraven_storage::StorageError;

use crate::{
    Runtime, console, extensions, graph, intelligence, investigations, live_log, rules,
    runtime::{blocking, connections, platform, storage},
    search,
};

const MAX_ALERTS: u32 = 1_000;
const MAX_ENDED: u32 = 1_000;

fn invalid(message: impl ToString) -> IpcError {
    IpcError::new(ErrorCode::InvalidInput, message)
}

fn missing(what: &'static str) -> IpcError {
    storage(StorageError::Missing(what))
}

async fn file<T: Send + 'static>(
    path: String,
    work: fn(&Path) -> Result<T, FileError>,
) -> Result<T, IpcError> {
    blocking(move || work(Path::new(&path)))
        .await?
        .map_err(|error| {
            let code = match error {
                FileError::NotAPath(_) | FileError::Folder(_) => ErrorCode::InvalidInput,
                FileError::Missing(_) => ErrorCode::NotFound,
                _ => ErrorCode::Platform,
            };
            IpcError::new(code, error)
        })
}

impl Runtime {
    pub async fn handle(&self, request: Request) -> Result<Response, IpcError> {
        self.notice_repaired_settings().await;
        use Request as Q;
        match request {
            Q::SystemStatus
            | Q::HardwareRead
            | Q::ConfigGet
            | Q::ConfigUpdate(_)
            | Q::DatabaseCheck
            | Q::AppRestart(_)
            | Q::AppAction(_)
            | Q::LogsRead(_)
            | Q::ConsoleRun(_) => self.handle_system(request).await,
            Q::ProcessList
            | Q::ProcessDetails(_)
            | Q::ProcessHistory(_)
            | Q::ProcessEnded(_)
            | Q::NetworkList
            | Q::NetworkConnections(_)
            | Q::ServiceList
            | Q::RegistryRead(_) => self.handle_live(request).await,
            Q::FileProperties(_)
            | Q::FileAnalyze(_)
            | Q::FileSignature(_)
            | Q::FileHash(_)
            | Q::FileReveal(_)
            | Q::FileIcon(_) => handle_file(request).await,
            Q::WorkspaceList
            | Q::WorkspaceOpen(_)
            | Q::WorkspaceCreate(_)
            | Q::WorkspaceSave(_)
            | Q::WorkspaceRename(_)
            | Q::WorkspaceDelete(_)
            | Q::SearchSaved
            | Q::SearchSave(_)
            | Q::SearchDelete(_) => self.handle_saved(request).await.map_err(storage),
            Q::CollectorList
            | Q::CollectorSwitch(_)
            | Q::CollectorChannels
            | Q::EventQuery(_)
            | Q::EventGet(_)
            | Q::EventActivity(_)
            | Q::AlertList(_)
            | Q::AlertGet(_)
            | Q::AlertStatus(_)
            | Q::AlertIncidents
            | Q::GraphAround(_)
            | Q::SearchRun(_) => self.handle_events(request).await,
            Q::RuleList
            | Q::RuleGet(_)
            | Q::RuleCheck(_)
            | Q::RuleSave(_)
            | Q::RuleDelete(_)
            | Q::RuleSwitch(_)
            | Q::RuleVersions(_)
            | Q::RuleTest(_)
            | Q::RuleImport(_)
            | Q::RuleExport(_) => self.handle_rules(request).await,
            Q::InvestigationList
            | Q::InvestigationGet(_)
            | Q::InvestigationCreate(_)
            | Q::InvestigationUpdate(_)
            | Q::InvestigationDelete(_)
            | Q::EvidenceAdd(_)
            | Q::EvidenceRemove(_)
            | Q::NoteSave(_)
            | Q::NoteDelete(_)
            | Q::InvestigationExport(_)
            | Q::ExportVerify(_) => self.handle_investigations(request).await.map_err(storage),
            Q::IndicatorLists
            | Q::IndicatorImport(_)
            | Q::IndicatorDownload(_)
            | Q::IndicatorDelete(_)
            | Q::ExtensionList
            | Q::ExtensionInstall(_)
            | Q::ExtensionApprove(_)
            | Q::ExtensionRemove(_) => self.handle_library(request).await.map_err(storage),
            Q::HttpStatus
            | Q::HttpStart(_)
            | Q::HttpStop
            | Q::HttpConfigure(_)
            | Q::HttpSessions
            | Q::HttpDelete(_)
            | Q::HttpDeleteRequests(_)
            | Q::HttpList(_)
            | Q::HttpGet(_)
            | Q::HttpAnswer(_)
            | Q::HttpHold(_)
            | Q::HttpCompose(_)
            | Q::HttpReplay(_)
            | Q::HttpTryRule(_)
            | Q::HttpRules
            | Q::HttpRulesSave(_)
            | Q::HttpExport(_)
            | Q::HttpCertificateCreate
            | Q::HttpCertificateTrust
            | Q::HttpCertificateRemove => self.handle_http(request).await,
            Q::PacketStatus
            | Q::PacketSources
            | Q::PacketStart(_)
            | Q::PacketStop
            | Q::PacketSessions
            | Q::PacketDelete(_)
            | Q::PacketList(_)
            | Q::PacketGet(_)
            | Q::PacketExport(_) => self.handle_packets(request).await,
        }
    }

    async fn handle_system(&self, request: Request) -> Result<Response, IpcError> {
        Ok(match request {
            Request::SystemStatus => Response::SystemStatus(Box::new(self.status().await?)),
            Request::HardwareRead => Response::HardwareRead(Box::new(self.hardware().await?)),
            Request::ConfigGet => Response::ConfigGet(self.config_view()),
            Request::ConfigUpdate(config) => {
                Response::ConfigUpdate(self.update_config(config).await?)
            }
            Request::DatabaseCheck => {
                Response::DatabaseCheck(self.database().check_integrity().await.map_err(storage)?)
            }
            Request::AppRestart(request) => {
                blocking(move || rustraven_platform::relaunch(request.elevated))
                    .await?
                    .map(Response::AppRestart)
                    .map_err(platform)?
            }
            Request::AppAction(request) => {
                live_log::action(&request.name);
                Response::AppAction(())
            }
            Request::LogsRead(request) => Response::LogsRead(self.logs(request.after)),
            Request::ConsoleRun(request) => {
                Response::ConsoleRun(console::run(self, &request.line).await)
            }
            _ => return Err(misrouted()),
        })
    }

    async fn handle_live(&self, request: Request) -> Result<Response, IpcError> {
        Ok(match request {
            Request::ProcessList => Response::ProcessList(self.processes().await?),
            Request::ProcessDetails(request) => {
                let snapshot = self.processes().await?;
                if !snapshot.processes.iter().any(|p| p.key == request.key) {
                    return Err(missing("the process"));
                }
                let pid = request.key.pid;
                Response::ProcessDetails(
                    blocking(move || rustraven_platform::process_details(pid)).await?,
                )
            }
            Request::ProcessHistory(request) => {
                let database = self.database();
                Response::ProcessHistory(ProcessHistory {
                    record: database.process(request.key).await.map_err(storage)?,
                    children: database
                        .recorded_children(request.key)
                        .await
                        .map_err(storage)?,
                })
            }
            Request::ProcessEnded(request) => Response::ProcessEnded(
                self.database()
                    .ended_processes(
                        &request.text,
                        self.seen_before(),
                        request.limit.min(MAX_ENDED),
                    )
                    .await
                    .map_err(storage)?,
            ),
            Request::NetworkList => {
                let (snapshot, connections) = tokio::try_join!(self.processes(), connections())?;
                let found = connections.into_iter().map(|connection| FoundConnection {
                    process: snapshot
                        .find(connection.pid)
                        .filter(|p| p.key.pid != 0)
                        .cloned(),
                    connection,
                });
                Response::NetworkList(found.collect())
            }
            Request::NetworkConnections(request) => {
                let mut connections = connections().await?;
                // PID 0 stands for closed connections, which belong to no process.
                connections.retain(|c| c.pid == request.pid && c.pid != 0);
                Response::NetworkConnections(connections)
            }
            Request::ServiceList => Response::ServiceList(
                blocking(rustraven_services::services)
                    .await?
                    .map_err(platform)?,
            ),
            Request::RegistryRead(request) => Response::RegistryRead(
                blocking(move || rustraven_registry::snapshot(&request.key))
                    .await?
                    .map_err(|e| IpcError::new(ErrorCode::Platform, e))?,
            ),
            _ => return Err(misrouted()),
        })
    }

    async fn handle_saved(&self, request: Request) -> Result<Response, StorageError> {
        let database = self.database();
        Ok(match request {
            Request::WorkspaceList => Response::WorkspaceList(database.workspaces().await?),
            Request::WorkspaceOpen(request) => {
                Response::WorkspaceOpen(database.open_workspace(request.name.as_deref()).await?)
            }
            Request::WorkspaceCreate(new) => {
                database
                    .create_workspace(&new.name, new.layout.as_ref())
                    .await?;
                Response::WorkspaceCreate(database.workspaces().await?)
            }
            Request::WorkspaceSave(workspace) => {
                let layout = workspace.layout.unwrap_or_default();
                Response::WorkspaceSave(database.save_workspace(&workspace.name, &layout).await?)
            }
            Request::WorkspaceRename(request) => {
                database
                    .rename_workspace(&request.from, &request.to)
                    .await?;
                Response::WorkspaceRename(database.workspaces().await?)
            }
            Request::WorkspaceDelete(request) => {
                database.delete_workspace(&request.name).await?;
                Response::WorkspaceDelete(database.workspaces().await?)
            }
            Request::SearchSaved => Response::SearchSaved(database.saved_searches().await?),
            Request::SearchSave(search) => {
                database.save_search(&search).await?;
                Response::SearchSave(database.saved_searches().await?)
            }
            Request::SearchDelete(request) => {
                database.delete_search(&request.name).await?;
                Response::SearchDelete(database.saved_searches().await?)
            }
            _ => return Err(StorageError::Refused(misrouted().message)),
        })
    }

    async fn handle_events(&self, request: Request) -> Result<Response, IpcError> {
        let database = self.database();
        Ok(match request {
            Request::CollectorList => Response::CollectorList(self.collection().status()),
            Request::CollectorSwitch(SwitchRequest { id, enabled }) => {
                if !self.collection().exists(&id) {
                    return Err(missing("the collector"));
                }
                let mut config = self.config_view().config;
                config
                    .collection
                    .disabled
                    .retain(|disabled| *disabled != id);
                if !enabled {
                    config.collection.disabled.push(id);
                }
                self.update_config(config).await?;
                Response::CollectorSwitch(self.collection().status())
            }
            Request::CollectorChannels => Response::CollectorChannels(
                blocking(rustraven_eventlog::channels)
                    .await?
                    .map_err(|e| IpcError::new(ErrorCode::Platform, e))?,
            ),
            Request::EventQuery(request) => Response::EventQuery(
                database
                    .events(&request.filter, request.after, request.limit)
                    .await
                    .map_err(storage)?,
            ),
            Request::EventActivity(request) => Response::EventActivity(
                database
                    .event_activity(request.since)
                    .await
                    .map_err(storage)?,
            ),
            Request::EventGet(request) => {
                let event = database.event(request.id).await.map_err(storage)?;
                Response::EventGet(event.ok_or_else(|| missing("the event"))?)
            }
            Request::AlertList(request) => Response::AlertList(
                database
                    .alerts(&request.filter, request.limit.min(MAX_ALERTS))
                    .await
                    .map_err(storage)?,
            ),
            Request::AlertGet(request) => {
                let alert = database.alert(request.id).await.map_err(storage)?;
                let ids: Vec<i64> = alert
                    .finding
                    .get("event_ids")
                    .and_then(|ids| serde_json::from_value(ids.clone()).ok())
                    .unwrap_or_default();
                // A count can rest on thousands of events. The first ones explain it.
                let shown = &ids[..ids.len().min(200)];
                let events = database.events_by_id(shown).await.map_err(storage)?;
                Response::AlertGet(Box::new(AlertDetail { alert, events }))
            }
            Request::AlertStatus(request) => Response::AlertStatus(
                database
                    .set_alert_status(request.id, request.status)
                    .await
                    .map_err(storage)?,
            ),
            Request::AlertIncidents => {
                Response::AlertIncidents(graph::incidents(database).await.map_err(storage)?)
            }
            Request::GraphAround(request) => Response::GraphAround(
                graph::around(database, &request.entity, request.depth)
                    .await
                    .map_err(storage)?,
            ),
            Request::SearchRun(request) => {
                let query = search::Query::parse(&request.query).map_err(invalid)?;
                let (snapshot, connections) = if query.needs_connections() {
                    tokio::try_join!(self.processes(), connections())?
                } else {
                    (self.processes().await?, Vec::new())
                };
                let mut results = query.run(snapshot, connections, request.limit);
                if let Some(filter) = query.events() {
                    let page = database.events(&filter, None, request.limit.min(100));
                    results.events = page.await.map_err(storage)?.events;
                }
                if let Some(filter) = query.alerts() {
                    let alerts = database.alerts(&filter, request.limit.min(100));
                    results.alerts = alerts.await.map_err(storage)?;
                }
                Response::SearchRun(results)
            }
            _ => return Err(misrouted()),
        })
    }

    async fn handle_rules(&self, request: Request) -> Result<Response, IpcError> {
        let database = self.database();
        let parse = |source: &str| Rule::parse(source).map_err(|e| invalid(rules::first_line(&e)));
        Ok(match request {
            Request::RuleList => Response::RuleList(self.rules().await.list()),
            Request::RuleGet(request) => {
                let detail = self.rules().await.get(&request.id);
                Response::RuleGet(detail.ok_or_else(|| missing("the rule"))?)
            }
            Request::RuleCheck(request) => {
                Response::RuleCheck(rustraven_detection::check(&request.source))
            }
            Request::RuleSave(request) => {
                let id = parse(&request.source)?.info().id;
                database
                    .save_rule(&id, &request.source)
                    .await
                    .map_err(storage)?;
                self.reload_rules().await.map_err(storage)?;
                let detail = self.rules().await.get(&id);
                Response::RuleSave(detail.ok_or_else(|| missing("the rule"))?.info)
            }
            Request::RuleDelete(request) => {
                database.delete_rule(&request.id).await.map_err(storage)?;
                self.reload_rules().await.map_err(storage)?;
                Response::RuleDelete(())
            }
            Request::RuleSwitch(SwitchRequest { id, enabled }) => {
                if self.rules().await.get(&id).is_none() {
                    return Err(missing("the rule"));
                }
                database.switch_rule(&id, enabled).await.map_err(storage)?;
                self.reload_rules().await.map_err(storage)?;
                Response::RuleSwitch(self.rules().await.list())
            }
            Request::RuleVersions(request) => {
                Response::RuleVersions(database.rule_versions(&request.id).await.map_err(storage)?)
            }
            Request::RuleTest(request) => {
                let rule = parse(&request.source)?;
                let result = rules::test(database, &rule, request.since).await;
                Response::RuleTest(result.map_err(storage)?)
            }
            Request::RuleImport(request) => {
                let result = rules::import(database, Path::new(&request.path)).await;
                self.reload_rules().await.map_err(storage)?;
                Response::RuleImport(result.map_err(storage)?)
            }
            Request::RuleExport(request) => {
                let result = rules::export(&*self.rules().await, Path::new(&request.folder));
                Response::RuleExport(result.map_err(storage)?)
            }
            _ => return Err(misrouted()),
        })
    }

    async fn handle_investigations(&self, request: Request) -> Result<Response, StorageError> {
        let database = self.database();
        Ok(match request {
            Request::InvestigationList => {
                Response::InvestigationList(database.investigations().await?)
            }
            Request::InvestigationGet(request) => Response::InvestigationGet(Box::new(
                investigations::detail(database, request.id).await?,
            )),
            Request::InvestigationCreate(new) => {
                let id = database
                    .create_investigation(&new.name, &new.description)
                    .await?;
                Response::InvestigationCreate(InvestigationId { id })
            }
            Request::InvestigationUpdate(change) => Response::InvestigationUpdate(
                database
                    .update_investigation(
                        change.id,
                        &change.name,
                        &change.description,
                        change.status,
                    )
                    .await?,
            ),
            Request::InvestigationDelete(request) => {
                Response::InvestigationDelete(database.delete_investigation(request.id).await?)
            }
            Request::EvidenceAdd(request) => {
                let evidence = investigations::collect(database, request.source).await?;
                database
                    .add_evidence(request.investigation, &evidence)
                    .await?;
                Response::EvidenceAdd(())
            }
            Request::EvidenceRemove(request) => {
                Response::EvidenceRemove(database.remove_evidence(request.id).await?)
            }
            Request::NoteSave(request) => Response::NoteSave(
                database
                    .save_note(request.investigation, request.note, &request.text)
                    .await?,
            ),
            Request::NoteDelete(request) => {
                Response::NoteDelete(database.delete_note(request.id).await?)
            }
            Request::InvestigationExport(request) => {
                let folder = Path::new(&request.folder);
                let computer = rustraven_platform::host_info()
                    .map_or_else(|_| "Unknown".to_owned(), |host| host.computer_name);
                Response::InvestigationExport(
                    investigations::export(database, request.id, folder, computer).await?,
                )
            }
            Request::ExportVerify(request) => {
                let folder = request.folder;
                let problems = rustraven_forensics::verify(Path::new(&folder))
                    .map_err(|e| StorageError::Refused(format!("{folder}: {e}")))?;
                Response::ExportVerify(VerifyResult {
                    intact: problems.is_empty(),
                    problems,
                })
            }
            _ => return Err(StorageError::Refused(misrouted().message)),
        })
    }

    async fn handle_library(&self, request: Request) -> Result<Response, StorageError> {
        let database = self.database();
        let root = self.extension_folder();
        Ok(match request {
            Request::IndicatorLists => Response::IndicatorLists(self.intelligence().lists()),
            Request::IndicatorImport(request) => {
                intelligence::import(database, Path::new(&request.path)).await?;
                self.reload_library().await?;
                Response::IndicatorImport(self.intelligence().lists())
            }
            Request::IndicatorDownload(request) => {
                intelligence::download(database, &request.address).await?;
                self.reload_library().await?;
                Response::IndicatorDownload(self.intelligence().lists())
            }
            Request::IndicatorDelete(request) => {
                database.delete_indicator_list(&request.name).await?;
                self.reload_library().await?;
                Response::IndicatorDelete(self.intelligence().lists())
            }
            Request::ExtensionList => Response::ExtensionList(self.reload_library().await?),
            Request::ExtensionInstall(request) => {
                extensions::install(&root, Path::new(&request.folder))?;
                Response::ExtensionInstall(self.reload_library().await?)
            }
            Request::ExtensionApprove(request) => {
                extensions::approve(database, &root, &request.id, request.allow).await?;
                Response::ExtensionApprove(self.reload_library().await?)
            }
            Request::ExtensionRemove(request) => {
                extensions::remove(database, &root, &request.name).await?;
                Response::ExtensionRemove(self.reload_library().await?)
            }
            _ => return Err(StorageError::Refused(misrouted().message)),
        })
    }

    /// A process not seen since then has ended, even if nothing reported it.
    fn seen_before(&self) -> Timestamp {
        Timestamp::now().saturating_sub(crate::runtime::PRESENCE_INTERVAL * 3)
    }
}

async fn handle_file(request: Request) -> Result<Response, IpcError> {
    Ok(match request {
        Request::FileProperties(r) => {
            Response::FileProperties(file(r.path, rustraven_files::properties).await?)
        }
        Request::FileAnalyze(r) => {
            Response::FileAnalyze(Box::new(file(r.path, rustraven_files::analyze).await?))
        }
        Request::FileSignature(r) => Response::FileSignature(
            file(r.path, |path| {
                rustraven_files::properties(path).map(|_| rustraven_platform::signature(path))
            })
            .await?,
        ),
        Request::FileHash(r) => Response::FileHash(file(r.path, rustraven_files::sha256).await?),
        Request::FileReveal(r) => {
            Response::FileReveal(file(r.path, rustraven_files::reveal).await?)
        }
        Request::FileIcon(r) => Response::FileIcon(file(r.path, rustraven_files::icon).await?),
        _ => return Err(misrouted()),
    })
}

/// Only reachable if a method is listed under the wrong group in `handle`.
fn misrouted() -> IpcError {
    IpcError::new(ErrorCode::Internal, "the request reached the wrong handler")
}
