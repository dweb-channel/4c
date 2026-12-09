//! End-to-end daemon policy over an in-memory LAN endpoint: hint exchange over HTTP, then
//! signed peer operations over the LAN path, then HTTP fallback when the peer stops listening.
use super::*;
use crate::connect_lan::{ConnectLanHost, ConnectLanInbound, LanSendError};
use futures_util::future::BoxFuture;
use std::{net::SocketAddr, path::PathBuf, sync::Mutex as StdMutex};

struct Endpoint {
    key: [u8; 32],
    port: u16,
    inbound: Arc<dyn ConnectLanInbound>,
}

#[derive(Default)]
struct MemoryHost {
    endpoints: StdMutex<HashMap<PathBuf, Endpoint>>,
    next_port: AtomicUsize,
    /// Handle the request, then lose the response.
    lose_responses: AtomicBool,
}

/// The instance key stands in for the endpoint key, as in the real endpoint.
fn public(home: &HomeLayout) -> [u8; 32] {
    base64::engine::general_purpose::STANDARD
        .decode(
            InstanceIdentity::load(home)
                .expect("identity")
                .public_key_b64,
        )
        .expect("key")
        .try_into()
        .expect("32 bytes")
}

impl ConnectLanHost for MemoryHost {
    fn start(
        &self,
        home: HomeLayout,
        _seed: [u8; 32],
        _port: u16,
        inbound: Arc<dyn ConnectLanInbound>,
    ) -> BoxFuture<'static, anyhow::Result<u16>> {
        let port = 40000 + self.next_port.fetch_add(1, Ordering::AcqRel) as u16;
        self.endpoints.lock().expect("endpoints").insert(
            home.root().to_path_buf(),
            Endpoint {
                key: public(&home),
                port,
                inbound,
            },
        );
        Box::pin(async move { Ok(port) })
    }

    fn stop(&self, home: HomeLayout) -> BoxFuture<'static, ()> {
        self.endpoints
            .lock()
            .expect("endpoints")
            .remove(home.root());
        Box::pin(async {})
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
        let endpoints = self.endpoints.lock().expect("endpoints");
        let source = endpoints.get(home.root()).map(|endpoint| endpoint.key);
        let target = endpoints
            .values()
            .find(|endpoint| {
                endpoint.key == peer_key
                    && addresses
                        .iter()
                        .any(|address| address.port() == endpoint.port)
            })
            .map(|endpoint| endpoint.inbound.clone());
        drop(endpoints);
        let lose_response = self.lose_responses.load(Ordering::Acquire);
        Box::pin(async move {
            let (Some(source), Some(target)) = (source, target) else {
                return Err(LanSendError::NotSent("no endpoint".into()));
            };
            target
                .authorize(source, &proof)
                .map_err(LanSendError::Unconfirmed)?;
            let response = target
                .handle(source, proof, operation)
                .await
                .map_err(LanSendError::Unconfirmed)?;
            if lose_response {
                return Err(LanSendError::Unconfirmed("response lost".into()));
            }
            if response.len() > maximum {
                return Err(LanSendError::Unconfirmed("too large".into()));
            }
            Ok(response)
        })
    }
}

fn host() -> Arc<MemoryHost> {
    static HOST: std::sync::OnceLock<Arc<MemoryHost>> = std::sync::OnceLock::new();
    HOST.get_or_init(|| {
        let host = Arc::new(MemoryHost::default());
        crate::connect_lan::register(host.clone());
        host
    })
    .clone()
}

async fn wait_listening(home: &HomeLayout) {
    for _ in 0..50 {
        if crate::connect_lan::listening(home) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("LAN listener did not start");
}

#[tokio::test]
async fn peer_operations_move_to_the_lan_path_and_fall_back_to_http_when_it_stops() {
    let host = host();
    let (_temp, state, peer, server) = setup().await;
    GroupStore::new(state.target.clone())
        .expect("store")
        .create("Peer workspace", "")
        .expect("group");
    let enabled = cccc_core::connect_lan::Settings {
        enabled: true,
        ..Default::default()
    };
    let mut listeners = Vec::new();
    for home in [&state.source, &state.target] {
        cccc_core::connect_lan::save_settings(home, &enabled).expect("enable");
        listeners.push(tokio::spawn(crate::connect_lan::run(
            home.clone(),
            Default::default(),
        )));
    }
    wait_listening(&state.source).await;
    wait_listening(&state.target).await;
    let client = client();

    // The first refresh learns the hint over HTTP: catalog plus transport.
    refresh_catalog(&state.source, &client, &peer)
        .await
        .expect("http refresh");
    assert_eq!(state.requests.load(Ordering::Acquire), 2);
    let binding = connect_peer::binding(&state.source, &peer).expect("binding");
    assert!(cccc_core::connect_lan::current_addresses(&state.source, &binding).is_some());

    // The next refresh, including its identity check, never touches HTTP.
    refresh_catalog(&state.source, &client, &peer)
        .await
        .expect("lan refresh");
    assert_eq!(state.requests.load(Ordering::Acquire), 2);
    let status = crate::connect_lan::status(&state.source);
    assert_eq!(status["routes"][&peer]["route"], "lan");

    // A request that may have been received is not repeated over HTTP; the caller sees
    // an interruption and the outbox recovers it.
    host.lose_responses.store(true, Ordering::Release);
    refresh_catalog(&state.source, &client, &peer)
        .await
        .expect_err("unconfirmed");
    assert_eq!(state.requests.load(Ordering::Acquire), 2);
    host.lose_responses.store(false, Ordering::Release);

    // The peer stops listening: the request was never sent, so HTTP carries it.
    host.stop(state.target.clone()).await;
    refresh_catalog(&state.source, &client, &peer)
        .await
        .expect("http fallback");
    assert!(state.requests.load(Ordering::Acquire) > 2);
    assert_eq!(
        crate::connect_lan::status(&state.source)["routes"][&peer]["route"],
        "http"
    );

    for listener in listeners {
        listener.abort();
    }
    for home in [&state.source, &state.target] {
        crate::connect_lan::shutdown(home).await;
    }
    server.abort();
}
