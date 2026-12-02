//! CLI behaviour of the lanmixer binary (SPEC §3.1).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn example(name: &str) -> PathBuf {
    root().join("config").join(name)
}

/// A fresh empty directory under the cargo target tmp dir.
fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config_cli_{name}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lanmixer"))
        .args(args)
        .current_dir(cwd)
        .env("APPDATA", cwd.join("appdata"))
        .env("XDG_CONFIG_HOME", cwd.join("xdg"))
        .env("HOME", cwd.join("home"))
        .env("USERPROFILE", cwd.join("home"))
        .output()
        .unwrap()
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn client_example_validates() {
    let d = scratch("client_ok");
    let o = run(
        &d,
        &[
            "--validate-config",
            "--config",
            example("client.example.toml").to_str().unwrap(),
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert_eq!(out(&o).trim(), "ok");
}

#[test]
fn server_example_platform_dependent() {
    let d = scratch("server_ex");
    let o = run(
        &d,
        &[
            "--validate-config",
            "--config",
            example("server.example.toml").to_str().unwrap(),
        ],
    );
    if cfg!(windows) {
        assert_eq!(o.status.code(), Some(0), "{}", err(&o));
        assert_eq!(out(&o).trim(), "ok");
    } else {
        assert_eq!(o.status.code(), Some(2));
        assert!(err(&o).contains("server.output_backend"), "{}", err(&o));
    }
}

#[test]
fn invalid_config_exits_2_with_all_errors() {
    let d = scratch("invalid");
    let f = d.join("bad.toml");
    std::fs::write(
        &f,
        "role = \"server\"\n[network]\nbind_ip = \"0.0.0.0\"\n[server]\nmax_clients = 40\nsilence_gate_db = -60\n",
    )
    .unwrap();
    let o = run(&d, &["--validate-config", "--config", f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(2));
    let e = err(&o);
    assert!(e.contains("network.bind_ip"), "{e}");
    assert!(
        e.contains("server.max_clients: 40 is out of range 1..=16"),
        "{e}"
    );
    assert!(e.contains("server.silence_gate_db: unknown key"), "{e}");
    assert!(out(&o).is_empty());
}

#[test]
fn missing_config_file_exits_2() {
    let d = scratch("missing");
    let f = d.join("nope.toml");
    let o = run(&d, &["--validate-config", "--config", f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("nope.toml"), "{}", err(&o));
}

#[test]
fn no_config_found_lists_paths_tried() {
    let d = scratch("nofile");
    let o = run(&d, &["--validate-config"]);
    assert_eq!(o.status.code(), Some(2));
    let e = err(&o);
    assert!(e.contains("lanmixer.toml"), "{e}");
    assert!(e.contains("paths tried"), "{e}");
    assert!(
        e.lines().filter(|l| l.contains("lanmixer.toml")).count() >= 2,
        "{e}"
    );
}

#[test]
fn cwd_lookup_is_used() {
    let d = scratch("cwd");
    std::fs::copy(example("client.example.toml"), d.join("lanmixer.toml")).unwrap();
    let o = run(&d, &["--validate-config"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
}

#[test]
fn list_devices_is_a_stub() {
    let d = scratch("list");
    let c = example("client.example.toml");
    let o = run(&d, &["--list-devices", "--config", c.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert_eq!(out(&o).trim(), "not supported on this platform/backend");
    // Still validates the config first.
    let f = d.join("bad.toml");
    std::fs::write(&f, "role = \"nope\"\n").unwrap();
    let o = run(&d, &["--list-devices", "--config", f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn list_devices_conflicts_with_validate_config() {
    let d = scratch("conflict");
    let o = run(&d, &["--list-devices", "--validate-config"]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn client_role_without_a_capture_backend_exits_1() {
    // The example uses capture_mode = "auto"; only "mock" exists so far.
    let d = scratch("runtime");
    let c = example("client.example.toml");
    let o = run(&d, &["--config", c.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("client.capture_mode"), "{}", err(&o));
}

#[test]
fn client_server_addr_auto_fails_at_runtime_with_exit_1() {
    let d = scratch("auto");
    let f = d.join("auto.toml");
    std::fs::write(
        &f,
        "role = \"client\"
[network]
bind_ip = \"127.0.0.1\"
server_addr = \"auto\"
         [client]
name = \"c\"
capture_mode = \"mock\"
",
    )
    .unwrap();
    let o = run(&d, &["--validate-config", "--config", f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "passes validation: {}", err(&o));
    let o = run(&d, &["--config", f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("network.server_addr"), "{}", err(&o));
}

#[test]
fn version_and_help_exit_0() {
    let d = scratch("help");
    assert_eq!(run(&d, &["--version"]).status.code(), Some(0));
    assert_eq!(run(&d, &["--help"]).status.code(), Some(0));
}
