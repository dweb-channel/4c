use super::*;
use crate::connect_peer::tests::fixture;

fn hint(addresses: &[&str], lifetime: i64) -> ConnectLanHint {
    ConnectLanHint {
        v: CONNECT_LAN_HINT_VERSION,
        addresses: addresses.iter().map(|a| a.to_string()).collect(),
        expires_at: (Utc::now() + chrono::Duration::seconds(lifetime))
            .to_rfc3339_opts(SecondsFormat::Millis, true),
    }
}

#[test]
fn the_setting_is_on_by_default_and_a_fixed_port_is_not_replaced_by_a_bind() {
    let (_temp, homes, _) = fixture();
    let home = &homes[0];
    assert_eq!(load_settings(home).expect("default"), Settings::default());
    assert!(load_settings(home).expect("default").enabled);

    record_bound_port(home, 41000).expect("record");
    assert_eq!(load_settings(home).expect("bound").port, Some(41000));

    save_settings(
        home,
        &Settings {
            enabled: true,
            port: Some(42000),
            port_fixed: true,
        },
    )
    .expect("fix");
    record_bound_port(home, 43000).expect("ignored");
    assert_eq!(load_settings(home).expect("fixed").port, Some(42000));
}

#[test]
fn a_saved_off_setting_stays_off_and_unreadable_settings_do_not_turn_it_on() {
    let (_temp, homes, _) = fixture();
    let home = &homes[0];
    save_settings(
        home,
        &Settings {
            enabled: false,
            ..Settings::default()
        },
    )
    .expect("off");
    assert!(!effective_settings(home).enabled);

    std::fs::write(settings_path(home), "{").expect("damage");
    assert!(!effective_settings(home).enabled);
}

#[test]
fn hints_reject_undialable_expired_and_long_lived_values() {
    assert_eq!(
        validate_hint(&hint(&["192.168.1.9:4100", "127.0.0.1:4100"], 300))
            .expect("valid")
            .len(),
        2
    );
    assert!(validate_hint(&hint(&[], 300)).expect("empty").is_empty());
    for bad in [
        hint(&["0.0.0.0:4100"], 300),
        hint(&["224.0.0.1:4100"], 300),
        hint(&["169.254.1.1:4100"], 300),
        hint(&["[fe80::1]:4100"], 300),
        hint(&["192.168.1.9:0"], 300),
        hint(&["not-an-address"], 300),
        hint(&["192.168.1.9:4100"], -1),
        hint(&["192.168.1.9:4100"], 3600),
        hint(&vec!["192.168.1.9:4100"; 17], 300),
    ] {
        assert!(validate_hint(&bad).is_err(), "{bad:?}");
    }
    let mut future = hint(&["192.168.1.9:4100"], 300);
    future.v = 2;
    assert!(validate_hint(&future).is_err());
}

#[test]
fn a_cached_hint_only_serves_its_own_binding() {
    let (_temp, homes, instances) = fixture();
    let home = &homes[0];
    let binding = connect_peer::binding(home, &instances[1].instance_id).expect("binding");
    save_hint(
        home,
        &PeerHint::bind(&binding, hint(&["192.168.1.9:4100"], 300)),
    )
    .expect("save");
    assert_eq!(
        current_addresses(home, &binding).expect("cached"),
        vec!["192.168.1.9:4100".parse::<SocketAddr>().expect("addr")]
    );

    let other = connect_peer::binding(home, &instances[2].instance_id).expect("other");
    assert!(current_addresses(home, &other).is_none());

    let mut rotated = binding.clone();
    rotated.remote.device_id = "device-replaced".into();
    assert!(current_addresses(home, &rotated).is_none());
    // A mismatched read discards the stored hint.
    assert!(current_addresses(home, &binding).is_none());
}

#[test]
fn advertised_addresses_are_bounded_and_include_loopback() {
    let addresses = advertised(4100);
    assert!(addresses.len() <= CONNECT_LAN_MAX_ADDRESSES);
    assert!(addresses.contains(&"127.0.0.1:4100".to_string()));
    assert!(validate_hint(&issue(addresses)).is_ok());
}
