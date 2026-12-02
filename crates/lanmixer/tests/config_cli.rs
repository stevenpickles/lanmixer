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
fn client_role_is_not_available_yet() {
    let d = scratch("runtime");
    let c = example("client.example.toml");
    let o = run(&d, &["--config", c.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("client role"), "{}", err(&o));
}

/// A free localhost port for `kind` ("tcp" or "udp"), released at once.
fn free_port(udp: bool) -> u16 {
    if udp {
        std::net::UdpSocket::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    } else {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }
}

fn wav_server_config(dir: &Path, wav: &Path) -> PathBuf {
    let f = dir.join("server.toml");
    let text = format!(
        "role = \"server\"\n[network]\nbind_ip = \"127.0.0.1\"\ncontrol_port = {}\n\
         audio_port = {}\nmdns_enabled = false\n[server]\noutput_backend = \"wav\"\n\
         [server.wav]\npath = '{}'\n",
        free_port(false),
        free_port(true),
        wav.display()
    );
    std::fs::write(&f, text).unwrap();
    f
}

#[test]
fn server_wav_open_failure_exits_1_naming_the_key() {
    let d = scratch("wav_fail");
    let f = wav_server_config(&d, &d.join("no-such-dir").join("out.wav"));
    let o = run(&d, &["--config", f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1), "{}", err(&o));
    assert!(err(&o).contains("server.wav.path"), "{}", err(&o));
}

/// `lanmixer --config <server.toml>` runs until Ctrl-C, which finalizes
/// the WAV. SIGINT is sent with `kill` on Unix; on Windows a console
/// control event cannot be sent to the child from a test, so the process
/// is only checked to run and then killed.
#[test]
fn server_runs_until_ctrl_c() {
    use std::io::BufRead;
    use std::process::Stdio;

    let d = scratch("server_run");
    let wav = d.join("out.wav");
    let f = wav_server_config(&d, &wav);
    let mut child = Command::new(env!("CARGO_BIN_EXE_lanmixer"))
        .args(["--config", f.to_str().unwrap()])
        .current_dir(&d)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = child.stderr.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut all = String::new();
        for line in std::io::BufReader::new(stderr).lines() {
            let line = line.unwrap_or_default();
            if line.contains("server listening") {
                let _ = tx.send(());
            }
            all.push_str(&line);
            all.push('\n');
        }
        all
    });
    let up = rx.recv_timeout(std::time::Duration::from_secs(10)).is_ok();
    if !up {
        let _ = child.kill();
        let _ = child.wait();
        panic!("server did not start:\n{}", reader.join().unwrap());
    }
    // Let it render a little.
    std::thread::sleep(std::time::Duration::from_millis(300));

    if cfg!(unix) {
        let pid = child.id().to_string();
        let k = Command::new("kill").args(["-INT", &pid]).status().unwrap();
        assert!(k.success());
        let t = std::time::Instant::now();
        let status = loop {
            if let Some(s) = child.try_wait().unwrap() {
                break s;
            }
            assert!(
                t.elapsed() < std::time::Duration::from_secs(5),
                "no exit after SIGINT"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        let log = reader.join().unwrap();
        assert_eq!(status.code(), Some(0), "{log}");
        assert!(log.contains("server stopped"), "{log}");
        let b = std::fs::read(&wav).unwrap();
        let riff = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
        let data = u32::from_le_bytes(b[54..58].try_into().unwrap()) as usize;
        assert_eq!((riff, data), (b.len() - 8, b.len() - 58), "WAV finalized");
        assert!(data > 0);
    } else {
        assert!(child.try_wait().unwrap().is_none(), "still running");
        child.kill().unwrap();
        let _ = child.wait();
        let _ = reader.join();
        assert!(wav.is_file());
    }
}

#[test]
fn version_and_help_exit_0() {
    let d = scratch("help");
    assert_eq!(run(&d, &["--version"]).status.code(), Some(0));
    assert_eq!(run(&d, &["--help"]).status.code(), Some(0));
}
