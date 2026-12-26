#![cfg(unix)]

use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct TestEnvironment {
    directory: tempfile::TempDir,
    config: PathBuf,
}

impl TestEnvironment {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let config = directory.path().join("config.toml");
        Self { directory, config }
    }

    fn ws(&self, arguments: &[&str]) -> Output {
        self.ws_with_config(&self.config, arguments)
    }

    fn ws_with_config(&self, config: &Path, arguments: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ws"))
            .arg("--config")
            .arg(config)
            .args(arguments)
            .env("HOME", self.directory.path())
            .env("XDG_CONFIG_HOME", self.directory.path())
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.directory.path().display()),
            )
            .env("MOCK_DIR", self.directory.path())
            .output()
            .unwrap()
    }

    fn success(&self, arguments: &[&str]) -> String {
        let output = self.ws(arguments);
        assert!(
            output.status.success(),
            "command {arguments:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }
}

fn executable(path: &Path, contents: &str) {
    fs::write(path, contents).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn target() -> &'static str {
    match (std::env::consts::ARCH, std::env::consts::OS) {
        ("aarch64", "macos") => "aarch64-apple-darwin",
        ("x86_64", "macos") => "x86_64-apple-darwin",
        ("aarch64", "linux") => "aarch64-unknown-linux-gnu",
        ("x86_64", "linux") => "x86_64-unknown-linux-gnu",
        _ => panic!("unsupported test platform"),
    }
}

#[test]
fn workspace_list_shows_names_and_root_paths() {
    let test = TestEnvironment::new();
    let root = test.directory.path().join("project");
    fs::create_dir(&root).unwrap();
    test.success(&["config", "profile", "add", "dev", root.to_str().unwrap()]);

    for arguments in [
        vec!["list", "--workspace"],
        vec!["list", "-w"],
        vec!["list", "--workspace", root.to_str().unwrap()],
        vec!["list", "-w", root.to_str().unwrap()],
    ] {
        let output = test.success(&arguments);
        assert!(output.contains("NAME"));
        assert!(output.contains("FOLDER"));
        assert!(output.contains("dev"));
        assert!(output.contains("project"));
    }
}

#[test]
fn plugin_installation_verifies_assets_and_manages_lifecycle() {
    let test = TestEnvironment::new();
    let root = test.directory.path();
    let asset = root.join("asset");
    executable(
        &asset,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$MOCK_DIR/arguments\"\n",
    );
    let digest = format!("{:x}", Sha256::digest(fs::read(&asset).unwrap()));
    let response = serde_json::json!({
        "tag_name": "v1.2.3",
        "assets": [{
            "name": format!("ws-plugin-sample-{}", target()),
            "browser_download_url": "https://github.com/example/sample/releases/download/v1.2.3/asset",
            "digest": format!("sha256:{digest}"),
        }]
    });
    fs::write(root.join("response.json"), response.to_string()).unwrap();
    executable(
        &root.join("curl"),
        "#!/bin/sh\nwhile [ \"$#\" -gt 0 ]; do\n  if [ \"$1\" = '--output' ]; then /bin/cp \"$MOCK_DIR/asset\" \"$2\"; exit $?; fi\n  shift\ndone\n/bin/cat \"$MOCK_DIR/response.json\"\n",
    );

    test.success(&[
        "plugin",
        "install",
        "sample",
        "--repo",
        "example/sample",
        "--version",
        "v1.2.3",
    ]);
    let listed = test.success(&["list", "plugin"]);
    assert!(listed.contains("sample") && listed.contains("enabled"));
    test.success(&["sample", "hello", "--flag"]);
    assert_eq!(
        fs::read_to_string(root.join("arguments")).unwrap(),
        format!("--config\n{}\nhello\n--flag\n", test.config.display())
    );
    test.success(&["plugin", "disable", "sample"]);
    let disabled = test.ws(&["sample", "hello"]);
    assert!(!disabled.status.success());
    assert!(String::from_utf8_lossy(&disabled.stderr).contains("disabled"));
    test.success(&["plugin", "enable", "sample"]);
    let other_config = root.join("other.toml");
    let other_install = test.ws_with_config(
        &other_config,
        &[
            "plugin",
            "install",
            "sample",
            "--repo",
            "example/sample",
            "--latest",
        ],
    );
    assert!(
        other_install.status.success(),
        "{}",
        String::from_utf8_lossy(&other_install.stderr)
    );
    test.success(&["plugin", "uninstall", "sample"]);
    assert!(
        test.ws_with_config(&other_config, &["sample", "hello"])
            .status
            .success()
    );
    assert!(
        test.success(&["list", "plugin"])
            .contains("No plugins installed")
    );

    let mut bad = response;
    bad["assets"][0]["digest"] = format!("sha256:{}", "0".repeat(64)).into();
    fs::write(root.join("response.json"), bad.to_string()).unwrap();
    let output = test.ws(&[
        "plugin",
        "install",
        "sample",
        "--repo",
        "example/sample",
        "--latest",
    ]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("SHA-256 mismatch"));
    assert!(
        test.success(&["list", "plugin"])
            .contains("No plugins installed")
    );
}
