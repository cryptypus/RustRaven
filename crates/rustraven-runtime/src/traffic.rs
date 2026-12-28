//! Answers requests of the traffic inspector.

use std::{path::Path, sync::Arc};

use rustraven_ipc::{ErrorCode, IpcError, PacketSource, Request, Response};
use rustraven_traffic::{TrafficError, http::HttpInspector, packets::Captures};

use crate::{
    Runtime,
    runtime::{blocking, platform, storage},
};

/// Packets in one answer.
const PAGE: u32 = 2_000;

pub(crate) struct Traffic {
    pub(crate) http: HttpInspector,
    pub(crate) packets: Arc<Captures>,
}

fn traffic(error: TrafficError) -> IpcError {
    match error {
        TrafficError::Invalid(message) => IpcError::new(ErrorCode::InvalidInput, message),
        TrafficError::Missing(_) => IpcError::new(ErrorCode::NotFound, error),
        TrafficError::Platform(error) => platform(error),
        TrafficError::Storage(error) => storage(error),
        TrafficError::Io(_) | TrafficError::Certificate(_) => {
            IpcError::new(ErrorCode::Platform, error)
        }
    }
}

impl Runtime {
    async fn captures<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Captures) -> Result<T, TrafficError> + Send + 'static,
    ) -> Result<T, IpcError> {
        let captures = Arc::clone(&self.traffic.packets);
        blocking(move || work(&captures)).await?.map_err(traffic)
    }

    pub(crate) async fn handle_http(&self, request: Request) -> Result<Response, IpcError> {
        let http = &self.traffic.http;
        let answer = async {
            Ok(match request {
                Request::HttpStatus => Response::HttpStatus(http.status().await?),
                Request::HttpStart(r) => {
                    http.start(r).await?;
                    Response::HttpStart(http.status().await?)
                }
                Request::HttpStop => {
                    http.stop().await?;
                    Response::HttpStop(http.status().await?)
                }
                Request::HttpConfigure(r) => {
                    http.configure(r).await?;
                    Response::HttpConfigure(http.status().await?)
                }
                Request::HttpSessions => Response::HttpSessions(http.sessions().await?),
                Request::HttpDelete(r) => Response::HttpDelete(http.delete(r.session).await?),
                Request::HttpDeleteRequests(r) => {
                    Response::HttpDeleteRequests(http.delete_requests(r.session, &r.ids).await?)
                }
                Request::HttpList(r) => {
                    Response::HttpList(http.list(r.session, &r.filter, r.after).await?)
                }
                Request::HttpGet(r) => {
                    Response::HttpGet(Box::new(http.get(r.session, r.id).await?))
                }
                Request::HttpAnswer(r) => Response::HttpAnswer(http.answer(r.id, r.answer).await?),
                Request::HttpHold(r) => {
                    http.hold(r.message).await?;
                    Response::HttpHold(http.status().await?)
                }
                Request::HttpCompose(r) => Response::HttpCompose(http.compose(r).await?),
                Request::HttpReplay(r) => Response::HttpReplay(http.replay(r.session, r.id).await?),
                Request::HttpTryRule(r) => {
                    Response::HttpTryRule(http.try_rule(r.session, &r.rule).await?)
                }
                Request::HttpRules => Response::HttpRules(http.rules()),
                Request::HttpRulesSave(r) => {
                    http.save_rules(r.rules).await?;
                    Response::HttpRulesSave(http.rules())
                }
                Request::HttpExport(r) => {
                    let folder = Path::new(&r.folder);
                    let path = http
                        .export(r.session, &r.filter, r.ids.as_deref(), folder)
                        .await?;
                    Response::HttpExport(path.to_string_lossy().into_owned())
                }
                Request::HttpCertificateCreate => {
                    http.create_authority().await?;
                    Response::HttpCertificateCreate(http.status().await?)
                }
                Request::HttpCertificateTrust => {
                    http.trust_authority().await?;
                    Response::HttpCertificateTrust(http.status().await?)
                }
                Request::HttpCertificateRemove => {
                    http.remove_authority().await?;
                    Response::HttpCertificateRemove(http.status().await?)
                }
                other => {
                    let message = format!("{other:?} is not about HTTP");
                    return Err(TrafficError::Invalid(message));
                }
            })
        };
        answer.await.map_err(traffic)
    }

    pub(crate) async fn handle_packets(&self, request: Request) -> Result<Response, IpcError> {
        self.captures(move |packets| {
            Ok(match request {
                Request::PacketStatus => Response::PacketStatus(packets.status()),
                Request::PacketSources => {
                    let sources = Captures::sources()?.into_iter();
                    let sources = sources.map(|s| PacketSource {
                        id: s.id,
                        name: s.name,
                    });
                    Response::PacketSources(sources.collect())
                }
                Request::PacketStart(r) => {
                    packets.start(r.source, r.megabytes)?;
                    Response::PacketStart(packets.status())
                }
                Request::PacketStop => {
                    packets.stop();
                    Response::PacketStop(packets.status())
                }
                Request::PacketSessions => Response::PacketSessions(packets.sessions()?),
                Request::PacketDelete(r) => Response::PacketDelete(packets.delete(r.session)?),
                Request::PacketList(r) => {
                    let after = u32::try_from(r.after).unwrap_or(u32::MAX);
                    Response::PacketList(packets.list(r.session, &r.filter, after, PAGE)?)
                }
                Request::PacketGet(r) => {
                    Response::PacketGet(Box::new(packets.get(r.session, r.id)?))
                }
                Request::PacketExport(r) => {
                    let path = packets.export(r.session, &r.filter, Path::new(&r.folder))?;
                    Response::PacketExport(path.to_string_lossy().into_owned())
                }
                other => {
                    let message = format!("{other:?} is not about packets");
                    return Err(TrafficError::Invalid(message));
                }
            })
        })
        .await
    }

    /// Ends the proxy and any capture, and stores what they recorded.
    pub(crate) async fn stop_traffic(&self) {
        if let Err(error) = self.traffic.http.stop().await {
            tracing::error!(%error, "could not store the HTTP session");
        }
        let packets = Arc::clone(&self.traffic.packets);
        if blocking(move || packets.stop()).await.is_err() {
            tracing::error!("could not end the packet capture");
        }
    }
}
