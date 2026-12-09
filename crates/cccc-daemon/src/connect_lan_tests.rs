use super::*;
use cccc_contracts::connect::ConnectInstance;
use cccc_core::connect_peer::PeerBinding;

fn binding(instance: &str) -> PeerBinding {
    let remote = ConnectInstance {
        instance_id: instance.into(),
        device_id: "device-remote".into(),
        public_key: base64::engine::general_purpose::STANDARD.encode([7_u8; 32]),
        public_origin: Some("https://remote.test".into()),
        client_version: "0.0.0".into(),
        display_name: "remote".into(),
        registered_at: cccc_contracts::utc_now(),
    };
    PeerBinding {
        group: None,
        account_origin: "https://account.test".into(),
        account_id: "account".into(),
        local: ConnectInstance {
            instance_id: "local".into(),
            device_id: "device-local".into(),
            ..remote.clone()
        },
        remote,
    }
}

fn home() -> (tempfile::TempDir, HomeLayout) {
    let temp = tempfile::tempdir().expect("temp");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    (temp, home)
}

#[test]
fn a_home_that_is_not_listening_offers_an_empty_hint() {
    let (_temp, home) = home();
    let hint = local_hint(&home);
    assert!(hint.addresses.is_empty());
    assert!(connect_lan::validate_hint(&hint).is_ok());

    with_state(&home, |state| state.port = Some(4100));
    assert!(
        local_hint(&home)
            .addresses
            .contains(&"127.0.0.1:4100".to_string())
    );
    with_state(&home, |state| state.port = None);
}

#[test]
fn failures_cool_a_peer_down_with_a_capped_backoff_and_lan_success_resets_it() {
    let (_temp, home) = home();
    let peer = binding("peerpeerpeerpeer01");
    assert!(!cooling(&home, &peer));
    cool_down(&home, &peer);
    assert!(cooling(&home, &peer));
    for _ in 0..10 {
        cool_down(&home, &peer);
    }
    let until = with_state(&home, |state| {
        state.peers[&peer.remote.instance_id].cool_until
    })
    .expect("cooling");
    assert!(until <= Instant::now() + Duration::from_secs(300));

    record_route(&home, &peer, "lan");
    assert!(!cooling(&home, &peer));
    assert_eq!(
        status(&home)["routes"][&peer.remote.instance_id]["route"],
        "lan"
    );
}

#[test]
fn an_unsupported_peer_is_not_asked_for_a_hint_again_soon() {
    let (_temp, home) = home();
    let peer = binding("peerpeerpeerpeer02");
    assert!(
        !wants_hint(&home, &peer),
        "a home that is not listening asks nobody"
    );
    with_state(&home, |state| state.port = Some(4100));
    assert!(wants_hint(&home, &peer));
    mark_http_only(&home, &peer);
    assert!(!wants_hint(&home, &peer));
}

#[test]
fn the_status_reports_the_off_by_default_setting() {
    let (_temp, home) = home();
    let status = status(&home);
    assert_eq!(status["enabled"], false);
    assert_eq!(status["listening"], false);
    assert_eq!(status["addresses"], json!([]));
}
