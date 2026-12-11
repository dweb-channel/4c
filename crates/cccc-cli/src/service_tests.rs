use super::*;

fn spec(exe: &str, home: &str) -> ServiceSpec {
    ServiceSpec {
        exe: PathBuf::from(exe),
        home: PathBuf::from(home),
        host: None,
        port: None,
    }
}

#[test]
fn plist_registers_headless_with_home_and_restart_on_failure() {
    let plist = launchd_plist(&spec("/usr/local/bin/cccc", "/Users/ima/.cccc"));
    assert!(plist.contains("<string>ai.dweb.cccc</string>"));
    assert!(plist.contains("<string>/usr/local/bin/cccc</string>"));
    assert!(plist.contains("<string>--headless</string>"));
    assert!(plist.contains("<key>CCCC_HOME</key>"));
    assert!(plist.contains("<string>/Users/ima/.cccc</string>"));
    assert!(plist.contains("<key>RunAtLoad</key>"));
    // Restart after a crash, not after a clean `cccc daemon stop`.
    assert!(plist.contains("<key>SuccessfulExit</key>\n    <false/>"));
    assert!(plist.contains("/Users/ima/.cccc/daemon/autostart.log"));
    assert!(plist.contains(MARKER));
}

#[test]
fn plist_escapes_xml_in_paths() {
    let plist = launchd_plist(&spec("/opt/a&b/<cccc>/cccc", "/Users/ima \"quoted\"/.cccc"));
    assert!(plist.contains("/opt/a&amp;b/&lt;cccc&gt;/cccc"));
    assert!(plist.contains("&quot;quoted&quot;"));
    assert!(!plist.contains("<cccc>"));
    // And the registered executable round-trips back out.
    assert_eq!(
        registered_exe(Platform::Macos, &plist).as_deref(),
        Some("/opt/a&b/<cccc>/cccc")
    );
}

#[test]
fn unit_registers_headless_with_home_and_restart_on_failure() {
    let unit = systemd_unit(&spec("/home/ima/.local/bin/cccc", "/home/ima/.cccc"));
    assert!(unit.contains("ExecStart=\"/home/ima/.local/bin/cccc\" \"--headless\""));
    assert!(unit.contains("Environment=\"CCCC_HOME=/home/ima/.cccc\""));
    assert!(unit.contains("Restart=on-failure"));
    assert!(unit.contains("WantedBy=default.target"));
    assert!(unit.contains("StandardOutput=append:/home/ima/.cccc/daemon/autostart.log"));
    assert!(unit.contains(MARKER));
}

#[test]
fn unit_escapes_spaces_quotes_backslashes_and_specifiers() {
    let unit = systemd_unit(&spec("/home/ima/my apps/100%/cccc", "/home/ima/.cccc"));
    // % must be doubled or systemd would expand it as a specifier.
    assert!(unit.contains("ExecStart=\"/home/ima/my apps/100%%/cccc\""));
    assert_eq!(
        registered_exe(Platform::Linux, &unit).as_deref(),
        Some("/home/ima/my apps/100%/cccc")
    );

    let quoted = systemd_quote("a\"b\\c%d");
    assert_eq!(quoted, "\"a\\\"b\\\\c%%d\"");
    assert_eq!(first_quoted(&quoted).as_deref(), Some("a\"b\\c%%d"));
}

#[test]
fn windows_run_value_quotes_exe_and_args() {
    let mut spec = spec(r"C:\Program Files\CCCC\cccc.exe", r"C:\Users\ima\.cccc");
    assert_eq!(
        windows_run_value(&spec),
        r#""C:\Program Files\CCCC\cccc.exe" "--headless""#
    );
    spec.port = Some(9000);
    assert_eq!(
        windows_run_value(&spec),
        r#""C:\Program Files\CCCC\cccc.exe" "--port" "9000" "--headless""#
    );
    assert_eq!(
        registered_exe(Platform::Windows, &windows_run_value(&spec)).as_deref(),
        Some(r"C:\Program Files\CCCC\cccc.exe")
    );
}

#[test]
fn host_and_port_overrides_are_carried_into_the_registration() {
    let mut spec = spec("/usr/local/bin/cccc", "/home/ima/.cccc");
    spec.host = Some("0.0.0.0".to_owned());
    spec.port = Some(9000);
    let unit = systemd_unit(&spec);
    assert!(unit.contains(
        "ExecStart=\"/usr/local/bin/cccc\" \"--host\" \"0.0.0.0\" \"--port\" \"9000\" \"--headless\""
    ));
}

#[test]
fn generation_is_deterministic_so_reinstall_is_idempotent() {
    let spec = spec("/usr/local/bin/cccc", "/home/ima/.cccc");
    assert_eq!(systemd_unit(&spec), systemd_unit(&spec));
    assert_eq!(launchd_plist(&spec), launchd_plist(&spec));
    assert_eq!(windows_run_value(&spec), windows_run_value(&spec));
}

#[test]
fn validate_rejects_relative_exe_and_control_characters() {
    assert!(spec("cccc", "/home/ima/.cccc").validate().is_err());
    assert!(
        spec("/usr/local/bin/cccc\nExecStart=/bin/sh", "/home/ima/.cccc")
            .validate()
            .is_err()
    );
    assert!(
        spec("/usr/local/bin/cccc", "/home/ima/.cccc\0")
            .validate()
            .is_err()
    );
    let mut bad_host = spec("/usr/local/bin/cccc", "/home/ima/.cccc");
    bad_host.host = Some("127.0.0.1\n[Service]".to_owned());
    assert!(bad_host.validate().is_err());
    assert!(
        spec("/usr/local/bin/cccc", "/home/ima/.cccc")
            .validate()
            .is_ok()
    );
}

#[test]
fn reg_query_output_parses_to_the_registered_value() {
    let stdout = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\r\n    CCCC    REG_SZ    \"C:\\Program Files\\CCCC\\cccc.exe\" \"--headless\"\r\n\r\n";
    assert_eq!(
        parse_reg_query(stdout).as_deref(),
        Some(r#""C:\Program Files\CCCC\cccc.exe" "--headless""#)
    );
    assert_eq!(parse_reg_query(""), None);
    assert_eq!(
        parse_reg_query("    Other    REG_SZ    \"C:\\other.exe\""),
        None
    );
}

#[test]
fn registered_exe_is_none_for_foreign_content() {
    assert_eq!(registered_exe(Platform::Linux, "[Unit]\n"), None);
    assert_eq!(registered_exe(Platform::Macos, "<plist/>"), None);
    assert_eq!(registered_exe(Platform::Windows, "not quoted"), None);
}
