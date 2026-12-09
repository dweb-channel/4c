use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Echoes `proof|operation` and rejects proofs that say "deny".
#[derive(Default)]
struct Echo {
    handled: AtomicUsize,
    keys: std::sync::Mutex<Vec<[u8; 32]>>,
}

impl ConnectLanInbound for Echo {
    fn authorize(&self, peer_key: [u8; 32], proof: &[u8]) -> Result<(), String> {
        self.keys.lock().expect("keys").push(peer_key);
        (proof != b"deny").then_some(()).ok_or("denied".into())
    }

    fn handle(
        &self,
        _peer_key: [u8; 32],
        proof: Vec<u8>,
        operation: Vec<u8>,
    ) -> BoxFuture<'static, Result<Vec<u8>, String>> {
        self.handled.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { Ok([proof, b"|".to_vec(), operation].concat()) })
    }
}

fn home(temp: &tempfile::TempDir, name: &str) -> HomeLayout {
    let home = HomeLayout::from_path(temp.path().join(name)).expect("home");
    home.initialize().expect("initialize");
    home
}

fn public(seed: [u8; 32]) -> [u8; 32] {
    *SecretKey::from_bytes(&seed).public().as_bytes()
}

#[tokio::test]
async fn requests_reach_the_pinned_key_and_unauthorized_proofs_get_no_response() {
    let temp = tempfile::tempdir().expect("temp");
    let (a, b) = (home(&temp, "a"), home(&temp, "b"));
    let (seed_a, seed_b) = ([1_u8; 32], [2_u8; 32]);
    let echo = Arc::new(Echo::default());
    let host = LanHost;
    host.start(a.clone(), seed_a, 0, Arc::new(Echo::default()))
        .await
        .expect("start a");
    let port_b = host
        .start(b.clone(), seed_b, 0, echo.clone())
        .await
        .expect("start b");
    let at_b = vec![SocketAddr::from((Ipv4Addr::LOCALHOST, port_b))];

    let response = host
        .send(
            a.clone(),
            public(seed_b),
            at_b.clone(),
            b"proof".to_vec(),
            b"op".to_vec(),
            1024,
        )
        .await
        .expect("delivered");
    assert_eq!(response, b"proof|op");
    assert_eq!(echo.keys.lock().expect("keys")[0], public(seed_a));

    // The connection is reused for the next request.
    host.send(
        a.clone(),
        public(seed_b),
        at_b.clone(),
        b"again".to_vec(),
        b"op".to_vec(),
        1024,
    )
    .await
    .expect("reused");
    assert_eq!(echo.handled.load(Ordering::SeqCst), 2);

    let denied = host
        .send(
            a.clone(),
            public(seed_b),
            at_b.clone(),
            b"deny".to_vec(),
            b"op".to_vec(),
            1024,
        )
        .await;
    assert!(matches!(denied, Err(LanSendError::Unconfirmed(_))));
    assert_eq!(echo.handled.load(Ordering::SeqCst), 2);

    // Another key at the same address fails the handshake before anything is sent.
    let impostor = host
        .send(
            a.clone(),
            public([3_u8; 32]),
            at_b,
            b"proof".to_vec(),
            b"op".to_vec(),
            1024,
        )
        .await;
    assert!(matches!(impostor, Err(LanSendError::NotSent(_))));

    host.stop(b.clone()).await;
    host.stop(a.clone()).await;
    let stopped = host
        .send(a, public(seed_b), Vec::new(), Vec::new(), Vec::new(), 1024)
        .await;
    assert!(matches!(stopped, Err(LanSendError::NotSent(_))));
}

#[tokio::test]
async fn an_oversized_response_is_unconfirmed() {
    let temp = tempfile::tempdir().expect("temp");
    let (a, b) = (home(&temp, "a"), home(&temp, "b"));
    let host = LanHost;
    host.start(a.clone(), [4_u8; 32], 0, Arc::new(Echo::default()))
        .await
        .expect("start a");
    let port_b = host
        .start(b.clone(), [5_u8; 32], 0, Arc::new(Echo::default()))
        .await
        .expect("start b");
    let result = host
        .send(
            a.clone(),
            public([5_u8; 32]),
            vec![SocketAddr::from((Ipv4Addr::LOCALHOST, port_b))],
            vec![b'p'; 64],
            b"op".to_vec(),
            16,
        )
        .await;
    assert!(matches!(result, Err(LanSendError::Unconfirmed(_))));
    host.stop(a).await;
    host.stop(b).await;
}
