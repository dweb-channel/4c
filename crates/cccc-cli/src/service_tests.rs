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
        r#""C:\Program Files\CCCC\cccc.exe" "--cccc-service-headless""#
    );
    spec.port = Some(9000);
    assert!(managed_run_value(&windows_run_value(&spec)));
    assert_eq!(
        windows_run_value(&spec),
        r#""C:\Program Files\CCCC\cccc.exe" "--port" "9000" "--cccc-service-headless""#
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
fn service_prepares_a_clean_home_and_respects_foreign_directories() {
    let root = tempfile::tempdir().unwrap();
    let home = HomeLayout::from_path(root.path().join("fresh")).unwrap();
    prepare_home(&home).unwrap();
    home.initialize().unwrap();
    assert!(home.marker().is_file() && home.groups_dir().is_dir());

    let other = HomeLayout::from_path(root.path()).unwrap();
    assert!(prepare_home(&other).is_err());
    assert!(!other.daemon_dir().exists());
}

#[test]
fn file_registrations_reinstall_and_remove_only_owned_entries() {
    let root = tempfile::tempdir().unwrap();
    let spec = spec("/path/cccc", "/home/ima/.cccc");
    for (platform, content) in [
        (Platform::Macos, launchd_plist(&spec)),
        (Platform::Linux, systemd_unit(&spec)),
    ] {
        let path = root.path().join("dir").join("registration");
        write_registration(platform, &path, &content).unwrap();
        write_registration(platform, &path, &content).unwrap();
        let moved = content.replace("/path/", "/new/");
        write_registration(platform, &path, &moved).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), moved);
        assert!(remove_registration(platform, &path, || bail!("offline")).is_err());
        assert!(path.is_file());
        assert!(remove_registration(platform, &path, || Ok(())).unwrap());
        assert!(!remove_registration(platform, &path, || panic!()).unwrap());

        let foreign = format!("custom config including {MARKER}");
        std::fs::write(&path, &foreign).unwrap();
        assert!(write_registration(platform, &path, &content).is_err());
        assert!(remove_registration(platform, &path, || panic!()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), foreign);
        std::fs::remove_file(&path).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn install_and_uninstall_never_follow_registration_links() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("target");
    let path = root.path().join("dir").join(UNIT_NAME);
    std::fs::create_dir(path.parent().unwrap()).unwrap();
    symlink(&target, &path).unwrap();
    let content = systemd_unit(&spec("/path/cccc", "/home/ima/.cccc"));
    assert!(write_registration(Platform::Linux, &path, &content).is_err());
    assert!(!target.exists());
    std::fs::write(&target, &content).unwrap();
    assert!(write_registration(Platform::Linux, &path, "other").is_err());
    assert!(remove_registration(Platform::Linux, &path, || panic!()).is_err());
    assert!(path.is_symlink());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), content);

    let dir = path.parent().unwrap().join("default.target.wants");
    std::fs::create_dir(&dir).unwrap();
    let link = dir.join(UNIT_NAME);
    symlink(&target, &link).unwrap();
    assert!(enable_link(&path).is_err());
    std::fs::remove_file(&link).unwrap();
    symlink("../cccc.service", &link).unwrap();
    assert_eq!(enable_link(&path).unwrap(), Some(link));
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
        spec(
            std::env::current_exe().unwrap().to_str().unwrap(),
            "/home/ima/.cccc"
        )
        .validate()
        .is_ok()
    );
}

#[test]
fn windows_only_accepts_our_managed_run_command() {
    use clap::Parser;
    let cli = crate::args::Cli::try_parse_from(["cccc", "--cccc-service-headless"]).unwrap();
    assert!(cli.headless && cli.command.is_none());
    let value = windows_run_value(&spec(
        r"C:\Program Files\CCCC\cccc.exe",
        r"C:\Users\ima\.cccc",
    ));
    let stdout = format!("    CCCC    REG_SZ    {value}\r\n");
    assert_eq!(parse_reg_query(&stdout).unwrap(), Some(value));
    assert_eq!(parse_reg_query("Other REG_SZ other.exe").unwrap(), None);
    for foreign in [
        r#"cccc REG_SZ "C:\CCCC\other.exe" "--headless""#,
        "CCCC REG_EXPAND_SZ x",
        "CCCC REG_SZ cccc",
        r#"CCCC REG_SZ "other" "x" "--cccc-service-headless""#,
    ] {
        assert!(parse_reg_query(foreign).is_err());
    }
}

#[test]
fn registered_exe_is_none_for_foreign_content() {
    assert_eq!(registered_exe(Platform::Linux, "[Unit]\n"), None);
    assert_eq!(registered_exe(Platform::Macos, "<plist/>"), None);
    assert_eq!(registered_exe(Platform::Windows, "not quoted"), None);
}
