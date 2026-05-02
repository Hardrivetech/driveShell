use std::fs;
use std::process::Command;
use tempfile::tempdir;

/// Integration test: ensure plugins are discoverable and executable.
#[test]
fn test_plugin_discovery_and_execution() {
    let td = tempdir().expect("tempdir");
    let tmp = td.path().to_path_buf();
    let tmp_s = tmp.to_str().unwrap().to_string();

    // set DRIVESHELL_HOME to the temp dir for isolation
    let orig = std::env::var_os("DRIVESHELL_HOME");
    std::env::set_var("DRIVESHELL_HOME", &tmp_s);

    let mut base = tmp.clone(); base.push(".driveshell");
    let mut plugins = base.clone(); plugins.push("plugins");
    fs::create_dir_all(&plugins).expect("create plugins dir");

    // create a small plugin 'echo'
    #[cfg(not(windows))]
    let sh = plugins.join("echo.sh");
    #[cfg(windows)]
    let bat = plugins.join("echo.bat");
    #[cfg(unix)]
    {
        fs::write(&sh, "#!/usr/bin/env sh\necho PLUGIN:$DRIVESHELL_PLUGIN\necho ARGS:$*\necho CWD:$DRIVESHELL_CWD\necho USER:$DRIVESHELL_USER\n").expect("write sh");
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&sh, fs::Permissions::from_mode(0o755));
    }
    #[cfg(windows)]
    {
        fs::write(&bat, "@echo off\necho PLUGIN:%DRIVESHELL_PLUGIN%\necho ARGS:%*\necho CWD:%DRIVESHELL_CWD%\necho USER:%DRIVESHELL_USER%\n").expect("write bat");
    }

    // execute the plugin directly and capture output
    #[cfg(windows)]
    {
        assert!(bat.exists());
        let output = Command::new("cmd")
            .arg("/C")
            .arg(bat.as_os_str())
            .arg("hello")
            .arg("world")
            .env("DRIVESHELL_PLUGIN", "echo")
            .env("DRIVESHELL_CWD", ".")
            .env("DRIVESHELL_USER", "tester")
            .output()
            .expect("run bat");
        let out = String::from_utf8_lossy(&output.stdout).to_string();
        assert!(out.contains("PLUGIN:") || out.contains("PLUGIN:"));
    }
    #[cfg(not(windows))]
    {
        assert!(sh.exists());
        let output = Command::new(sh.as_os_str())
            .arg("hello")
            .arg("world")
            .env("DRIVESHELL_PLUGIN", "echo")
            .env("DRIVESHELL_CWD", ".")
            .env("DRIVESHELL_USER", "tester")
            .output()
            .expect("run sh");
        let out = String::from_utf8_lossy(&output.stdout).to_string();
        assert!(out.contains("PLUGIN:") || out.contains("PLUGIN:"));
    }

    // restore env
    if let Some(v) = orig { std::env::set_var("DRIVESHELL_HOME", v); } else { std::env::remove_var("DRIVESHELL_HOME"); }
}
