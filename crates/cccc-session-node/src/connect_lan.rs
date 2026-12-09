//! QUIC endpoint for the Connect LAN peer transport (CCCC_CONNECT_V1 "LAN peer transport").
//! The daemon owns policy and authorization; this module only moves length-prefixed frames
//! between endpoints whose keys are the instance keys. Direct IP paths only, no relay.
use anyhow::{Context, Result, ensure};
use cccc_contracts::connect::CONNECT_LAN_ALPN;
use cccc_core::HomeLayout;
use cccc_daemon::connect_lan::{
    ConnectLanHost, ConnectLanInbound, LanSendError, MAX_OPERATION_FRAME, MAX_PROOF_FRAME,
};
use futures_util::future::BoxFuture;
use iroh::{
    Endpoint, EndpointAddr, PublicKey, SecretKey,
    endpoint::{Connection, RecvStream, SendStream, presets},
};
use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::{
    sync::{Mutex, Semaphore},
    task::JoinHandle,
    time::Instant,
};

#[cfg(test)]
#[path = "connect_lan_tests.rs"]
mod tests;

const CONNECT_BUDGET: Duration = Duration::from_secs(3);
const REQUEST_BUDGET: Duration = Duration::from_secs(10);
const IDLE_CLOSE: Duration = Duration::from_secs(45);
const STREAMS_PER_PEER: u32 = 8;
const MAX_INBOUND_CONNECTIONS: usize = 64;

struct Outbound {
    connection: Connection,
    last_used: Instant,
}

struct Running {
    endpoint: Endpoint,
    accept: JoinHandle<()>,
    outbound: Arc<Mutex<HashMap<PublicKey, Outbound>>>,
    streams: Arc<Mutex<HashMap<PublicKey, Arc<Semaphore>>>>,
}

fn running() -> &'static Mutex<HashMap<PathBuf, Running>> {
    static RUNNING: OnceLock<Mutex<HashMap<PathBuf, Running>>> = OnceLock::new();
    RUNNING.get_or_init(Default::default)
}

/// Registered by the `cccc` binary before the daemon starts.
pub struct LanHost;

impl ConnectLanHost for LanHost {
    fn start(
        &self,
        home: HomeLayout,
        seed: [u8; 32],
        port: u16,
        inbound: Arc<dyn ConnectLanInbound>,
    ) -> BoxFuture<'static, Result<u16>> {
        Box::pin(async move {
            let mut all = running().lock().await;
            if let Some(previous) = all.remove(home.root()) {
                close(previous).await;
            }
            let endpoint = Endpoint::builder(presets::Minimal)
                .secret_key(SecretKey::from_bytes(&seed))
                .alpns(vec![CONNECT_LAN_ALPN.to_vec()])
                .clear_ip_transports()
                .bind_addr((Ipv4Addr::UNSPECIFIED, port))?
                .bind()
                .await
                .context("Could not bind the Connect LAN UDP port")?;
            let bound = endpoint
                .bound_sockets()
                .into_iter()
                .find(SocketAddr::is_ipv4)
                .context("Connect LAN UDP socket is unavailable")?
                .port();
            let accept = tokio::spawn(accept(endpoint.clone(), inbound));
            all.insert(
                home.root().to_path_buf(),
                Running {
                    endpoint,
                    accept,
                    outbound: Default::default(),
                    streams: Default::default(),
                },
            );
            Ok(bound)
        })
    }

    fn stop(&self, home: HomeLayout) -> BoxFuture<'static, ()> {
        Box::pin(async move {
            let previous = running().lock().await.remove(home.root());
            if let Some(previous) = previous {
                close(previous).await;
            }
        })
    }

    fn send(
        &self,
        home: HomeLayout,
        peer_key: [u8; 32],
        addresses: Vec<SocketAddr>,
        proof: Vec<u8>,
        operation: Vec<u8>,
        maximum: usize,
    ) -> BoxFuture<'static, Result<Vec<u8>, LanSendError>> {
        Box::pin(async move {
            let not_sent = |error: &dyn std::fmt::Display| LanSendError::NotSent(error.to_string());
            let (endpoint, outbound, streams) = {
                let all = running().lock().await;
                let running = all.get(home.root()).ok_or_else(|| {
                    LanSendError::NotSent("Connect LAN endpoint is stopped".into())
                })?;
                (
                    running.endpoint.clone(),
                    running.outbound.clone(),
                    running.streams.clone(),
                )
            };
            let key = PublicKey::from_bytes(&peer_key).map_err(|e| not_sent(&e))?;
            let permit = {
                let semaphore = streams
                    .lock()
                    .await
                    .entry(key)
                    .or_insert_with(|| Arc::new(Semaphore::new(STREAMS_PER_PEER as usize)))
                    .clone();
                semaphore
                    .try_acquire_owned()
                    .map_err(|_| LanSendError::NotSent("Connect LAN peer is busy".into()))?
            };
            let connection = connection(&endpoint, &outbound, key, addresses)
                .await
                .map_err(|e| not_sent(&e))?;
            let (mut send, mut recv) = tokio::time::timeout(CONNECT_BUDGET, connection.open_bi())
                .await
                .map_err(|e| not_sent(&e))?
                .map_err(|e| not_sent(&e))?;
            let result = tokio::time::timeout(REQUEST_BUDGET, async {
                write_frame(&mut send, &proof)
                    .await
                    .map_err(|e| not_sent(&e))?;
                write_frame(&mut send, &operation)
                    .await
                    .map_err(|e| not_sent(&e))?;
                // From here the peer may hold a complete request.
                send.finish()
                    .map_err(|e| LanSendError::Unconfirmed(e.to_string()))?;
                read_frame(&mut recv, maximum)
                    .await
                    .map_err(|e| LanSendError::Unconfirmed(e.to_string()))
            })
            .await
            .unwrap_or_else(|_| {
                Err(LanSendError::Unconfirmed(
                    "Connect LAN request timed out".into(),
                ))
            });
            drop(permit);
            if result.is_err() {
                outbound.lock().await.remove(&key);
            }
            result
        })
    }
}

async fn connection(
    endpoint: &Endpoint,
    outbound: &Mutex<HashMap<PublicKey, Outbound>>,
    key: PublicKey,
    addresses: Vec<SocketAddr>,
) -> Result<Connection> {
    let mut all = outbound.lock().await;
    all.retain(|_, entry| {
        entry.last_used.elapsed() < IDLE_CLOSE && entry.connection.close_reason().is_none()
    });
    if let Some(entry) = all.get_mut(&key) {
        entry.last_used = Instant::now();
        return Ok(entry.connection.clone());
    }
    drop(all);
    ensure!(!addresses.is_empty(), "No LAN address for this peer");
    let mut destination = EndpointAddr::new(key);
    for address in addresses {
        destination = destination.with_ip_addr(address);
    }
    let connection = tokio::time::timeout(
        CONNECT_BUDGET,
        endpoint.connect(destination, CONNECT_LAN_ALPN),
    )
    .await
    .context("Connect LAN connection timed out")??;
    ensure!(
        connection.remote_id() == key,
        "Connect LAN peer key does not match"
    );
    outbound.lock().await.insert(
        key,
        Outbound {
            connection: connection.clone(),
            last_used: Instant::now(),
        },
    );
    Ok(connection)
}

async fn close(running: Running) {
    running.accept.abort();
    for (_, entry) in running.outbound.lock().await.drain() {
        entry.connection.close(0u32.into(), b"Connect LAN stopped");
    }
    running.endpoint.close().await;
}

async fn accept(endpoint: Endpoint, inbound: Arc<dyn ConnectLanInbound>) {
    let permits = Arc::new(Semaphore::new(MAX_INBOUND_CONNECTIONS));
    let mut tasks = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
            incoming = endpoint.accept() => {
                let Some(incoming) = incoming else { break };
                let Ok(permit) = permits.clone().try_acquire_owned() else {
                    incoming.refuse();
                    continue;
                };
                let inbound = inbound.clone();
                tasks.spawn(async move {
                    let _permit = permit;
                    let Ok(Ok(connection)) = tokio::time::timeout(CONNECT_BUDGET, incoming).await else {
                        return;
                    };
                    serve(connection, inbound).await;
                });
            }
        }
    }
    tasks.abort_all();
}

async fn serve(connection: Connection, inbound: Arc<dyn ConnectLanInbound>) {
    connection.set_max_concurrent_bi_streams(STREAMS_PER_PEER.into());
    let peer_key = *connection.remote_id().as_bytes();
    let mut streams = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            Some(_) = streams.join_next(), if !streams.is_empty() => {}
            stream = tokio::time::timeout(IDLE_CLOSE, connection.accept_bi()) => {
                let Ok(Ok((send, recv))) = stream else { break };
                let inbound = inbound.clone();
                streams.spawn(async move {
                    if let Err(error) = request(peer_key, send, recv, inbound).await {
                        // Proofs and request bodies are never logged.
                        tracing::debug!(error_class = %error.root_cause(), "Connect LAN request failed");
                    }
                });
            }
        }
    }
    streams.abort_all();
    connection.close(0u32.into(), b"Connect LAN idle");
}

async fn request(
    peer_key: [u8; 32],
    mut send: SendStream,
    mut recv: RecvStream,
    inbound: Arc<dyn ConnectLanInbound>,
) -> Result<()> {
    let response = tokio::time::timeout(REQUEST_BUDGET, async {
        let proof = read_frame(&mut recv, MAX_PROOF_FRAME).await?;
        if let Err(error) = inbound.authorize(peer_key, &proof) {
            anyhow::bail!("Connect LAN proof rejected: {error}");
        }
        let operation = read_frame(&mut recv, MAX_OPERATION_FRAME).await?;
        inbound
            .handle(peer_key, proof, operation)
            .await
            .map_err(anyhow::Error::msg)
    })
    .await
    .context("Connect LAN request timed out")??;
    tokio::time::timeout(REQUEST_BUDGET, async {
        write_frame(&mut send, &response).await?;
        send.finish()?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("Connect LAN response timed out")??;
    Ok(())
}

pub(crate) async fn write_frame(send: &mut SendStream, bytes: &[u8]) -> Result<()> {
    let length = u32::try_from(bytes.len()).context("Connect LAN frame is too large")?;
    send.write_all(&length.to_be_bytes()).await?;
    send.write_all(bytes).await?;
    Ok(())
}

pub(crate) async fn read_frame(recv: &mut RecvStream, maximum: usize) -> Result<Vec<u8>> {
    let mut length = [0_u8; 4];
    recv.read_exact(&mut length).await?;
    let length = u32::from_be_bytes(length) as usize;
    ensure!(length <= maximum, "Connect LAN frame exceeds its limit");
    let mut bytes = vec![0_u8; length];
    recv.read_exact(&mut bytes).await?;
    Ok(bytes)
}
