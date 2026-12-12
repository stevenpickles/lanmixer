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

/// The binary in `cwd`, with every per-user directory it could use (the
/// config lookup of SPEC §3.1 and the default `server.state_dir`) moved
/// under `cwd`: no test reads or writes the user's profile.
fn lanmixer(cwd: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_lanmixer"));
    c.current_dir(cwd)
        .env("APPDATA", cwd.join("appdata"))
        .env("XDG_CONFIG_HOME", cwd.join("xdg"))
        .env("LOCALAPPDATA", cwd.join("localappdata"))
        .env("XDG_STATE_HOME", cwd.join("xdg-state"))
        .env("HOME", cwd.join("home"))
        .env("USERPROFILE", cwd.join("home"));
    c
}

fn run(cwd: &Path, args: &[&str]) -> Output {
    lanmixer(cwd).args(args).output().unwrap()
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

/// c11f29: `server.max_target_ms` through `--validate-config`. The wav
/// backend keeps the check OS-independent (no platform check fails).
#[test]
fn max_target_ms_validation() {
    let d = scratch("max_target");
    let server = |extra: &str| {
        format!(
            "role = \"server\"\n[network]\nbind_ip = \"127.0.0.1\"\n[server]\n\
             output_backend = \"wav\"\n{extra}\n[server.wav]\npath = \"out.wav\"\n"
        )
    };
    let check = |name: &str, text: &str| {
        let f = d.join(format!("{name}.toml"));
        std::fs::write(&f, text).unwrap();
        run(&d, &["--validate-config", "--config", f.to_str().unwrap()])
    };
    for (name, v) in [("lo", "10.0"), ("hi", "120.0")] {
        let o = check(name, &server(&format!("max_target_ms = {v}")));
        assert_eq!(o.status.code(), Some(0), "{v}: {}", err(&o));
        assert_eq!(out(&o).trim(), "ok");
    }
    for (name, extra) in [
        ("below", "max_target_ms = 9.9"),
        ("above", "max_target_ms = 120.1"),
        ("nan", "max_target_ms = nan"),
        ("inf", "max_target_ms = inf"),
        ("floor", "target_latency_ms = 30.0\nmax_target_ms = 20.0"),
    ] {
        let o = check(name, &server(extra));
        assert_eq!(o.status.code(), Some(2), "{extra}");
        assert!(
            err(&o).contains("server.max_target_ms"),
            "{extra}: {}",
            err(&o)
        );
    }
    let o = check(
        "client",
        "role = \"client\"\n[network]\nbind_ip = \"127.0.0.1\"\nserver_addr = \"127.0.0.1:5\"\n\
         [client]\nname = \"a\"\n[server]\nmax_target_ms = 30.0\n",
    );
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("server.max_target_ms"), "{}", err(&o));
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

const STUB: &str = "not supported on this platform/backend";

/// Test backends use no device on every OS (SPEC §3.1).
#[test]
fn list_devices_with_test_backends_uses_no_device() {
    let d = scratch("list_none");
    let wav = d.join("wav.toml");
    std::fs::write(
        &wav,
        "role = \"server\"\n[network]\nbind_ip = \"127.0.0.1\"\n[server]\n\
         output_backend = \"wav\"\n[server.wav]\npath = \"out.wav\"\n",
    )
    .unwrap();
    let o = run(&d, &["--list-devices", "--config", wav.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert_eq!(
        out(&o).trim(),
        "no audio devices: server.output_backend = \"wav\" uses no device"
    );
    let mock = d.join("mock.toml");
    std::fs::write(
        &mock,
        "role = \"client\"\n[network]\nbind_ip = \"127.0.0.1\"\nserver_addr = \"127.0.0.1:5\"\n\
         [client]\nname = \"a\"\ncapture_mode = \"mock\"\n[client.mock]\n",
    )
    .unwrap();
    let o = run(&d, &["--list-devices", "--config", mock.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert_eq!(
        out(&o).trim(),
        "no audio devices: client.capture_mode = \"mock\" uses no device"
    );
}

#[test]
fn list_devices_still_validates_the_config_first() {
    let d = scratch("list_bad");
    let f = d.join("bad.toml");
    std::fs::write(&f, "role = \"nope\"\n").unwrap();
    let o = run(&d, &["--list-devices", "--config", f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(2));
    assert!(out(&o).is_empty());
}

/// Off Windows the client example (`auto`) still prints the stub: the
/// PipeWire and CoreAudio listings are later stories.
#[cfg(not(windows))]
#[test]
fn list_devices_prints_the_stub_off_windows() {
    let d = scratch("list_stub");
    let c = example("client.example.toml");
    let o = run(&d, &["--list-devices", "--config", c.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert_eq!(out(&o).trim(), STUB);
}

/// The lines after the heading of a listing (SPEC §3.1): the one line
/// `  (none)`, or groups of exactly four lines (a name line, `id`, `mix
/// format` and a period line), at most one name line marked `* `.
#[cfg(windows)]
fn check_listing_body(stdout: &str) {
    let body: Vec<&str> = stdout.lines().skip(1).collect();
    if body == ["  (none)"] {
        return;
    }
    assert!(
        !body.is_empty() && body.len().is_multiple_of(4),
        "{} body lines: {stdout}",
        body.len()
    );
    let mut defaults = 0;
    for group in body.chunks(4) {
        let name = group[0];
        assert!(
            (name.starts_with("* ") || name.starts_with("  "))
                && name.get(2..).is_some_and(|n| !n.is_empty()),
            "name line {name:?}: {stdout}"
        );
        defaults += usize::from(name.starts_with("* "));
        assert!(group[1].starts_with("    id: "), "{:?}: {stdout}", group[1]);
        assert!(
            group[2].starts_with("    mix format: "),
            "{:?}: {stdout}",
            group[2]
        );
        assert!(
            group[3].starts_with("    engine period (frames): ")
                || group[3].starts_with("    device period: "),
            "{:?}: {stdout}",
            group[3]
        );
    }
    assert!(defaults <= 1, "{defaults} default endpoints: {stdout}");
}

/// Windows: the real listing, or exit 1 with `error:` when the runner has
/// no audio service (as `open_unknown_device_fails_promptly` allows).
#[cfg(windows)]
#[test]
fn list_devices_lists_render_endpoints_on_windows() {
    for (name, example_file, heading) in [
        (
            "list_srv",
            "server.example.toml",
            "render endpoints (server.output_device):",
        ),
        (
            "list_cli",
            "client.example.toml",
            "render endpoints (client.capture_device, loopback):",
        ),
    ] {
        let d = scratch(name);
        let c = example(example_file);
        let o = run(&d, &["--list-devices", "--config", c.to_str().unwrap()]);
        let stdout = out(&o);
        assert_ne!(stdout.trim(), STUB, "{example_file}");
        match o.status.code() {
            Some(0) => {
                assert_eq!(stdout.lines().next(), Some(heading), "{stdout}");
                check_listing_body(&stdout);
                eprintln!("{example_file}: {} lines", stdout.lines().count());
            }
            Some(1) => assert!(err(&o).contains("error:"), "{}", err(&o)),
            c => panic!("{example_file}: exit {c:?}: {}", err(&o)),
        }
    }
}

#[test]
fn list_devices_conflicts_with_validate_config() {
    let d = scratch("conflict");
    let o = run(&d, &["--list-devices", "--validate-config"]);
    assert_eq!(o.status.code(), Some(2));
}

/// Off Windows the example's `capture_mode = "auto"` has no capture
/// backend yet (PipeWire and CoreAudio are later stories): exit 1 naming
/// `client.capture_mode`.
#[cfg(not(windows))]
#[test]
fn client_role_without_a_capture_backend_exits_1() {
    let d = scratch("runtime");
    let c = example("client.example.toml");
    let o = run(&d, &["--config", c.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("client.capture_mode"), "{}", err(&o));
}

/// On Windows `capture_mode = "loopback"` (and `"auto"`) opens WASAPI
/// loopback on `client.capture_device`; a name no endpoint has exits 1
/// promptly naming `client.capture_device` (story 534d97; also on runners
/// without an audio service). Only the read-only endpoint enumeration
/// runs: no stream is started.
#[cfg(windows)]
#[test]
fn client_loopback_unknown_device_exits_1_naming_the_key() {
    let d = scratch("loopback_unknown");
    for mode in ["loopback", "auto"] {
        let f = d.join(format!("client-{mode}.toml"));
        let text = format!(
            "role = \"client\"\n[network]\nbind_ip = \"127.0.0.1\"\nserver_addr = \"127.0.0.1:{}\"\n\
             [client]\nname = \"c\"\ncapture_mode = \"{mode}\"\n\
             capture_device = \"lanmixer-test-no-such-endpoint-6d1f0c\"\n",
            free_port(false),
        );
        std::fs::write(&f, text).unwrap();
        let t = std::time::Instant::now();
        let o = run(&d, &["--config", f.to_str().unwrap()]);
        let took = t.elapsed();
        let e = err(&o);
        assert_eq!(o.status.code(), Some(1), "{mode}: {e}");
        assert!(e.contains("error: client.capture_device: "), "{mode}: {e}");
        assert!(!e.contains("not implemented"), "{mode}: {e}");
        assert!(took < std::time::Duration::from_secs(15), "took {took:?}");
    }
}

#[test]
fn client_server_addr_auto_fails_at_runtime_with_exit_1() {
    let d = scratch("auto");
    let f = d.join("auto.toml");
    std::fs::write(
        &f,
        "role = \"client\"\n[network]\nbind_ip = \"127.0.0.1\"\nserver_addr = \"auto\"\n\
         [client]\nname = \"c\"\ncapture_mode = \"mock\"\n",
    )
    .unwrap();
    let o = run(&d, &["--validate-config", "--config", f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "passes validation: {}", err(&o));
    let o = run(&d, &["--config", f.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("network.server_addr"), "{}", err(&o));
    assert!(err(&o).contains("planned for 1.0"), "{}", err(&o));
    assert!(!err(&o).contains("M5"), "{}", err(&o));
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

/// The default state file under [`lanmixer`]'s environment for `cwd`.
fn default_state_file(cwd: &Path) -> String {
    let dir = if cfg!(windows) {
        cwd.join("localappdata")
    } else if cfg!(target_os = "macos") {
        cwd.join("home").join("Library").join("Application Support")
    } else {
        cwd.join("xdg-state")
    };
    dir.join("lanmixer")
        .join("burst-memory.toml")
        .display()
        .to_string()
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

/// `output_backend = "wasapi"` with an `output_device` no endpoint has:
/// the server exits 1 promptly and stderr names `server.output_device`
/// (story 9e27ae; also on runners without an audio service). Only the
/// read-only endpoint enumeration runs.
#[cfg(windows)]
#[test]
fn server_wasapi_unknown_device_exits_1_naming_the_key() {
    let d = scratch("wasapi_unknown");
    let f = d.join("server.toml");
    let text = format!(
        "role = \"server\"\n[network]\nbind_ip = \"127.0.0.1\"\ncontrol_port = {}\n\
         audio_port = {}\nmdns_enabled = false\n[server]\noutput_backend = \"wasapi\"\n\
         output_device = \"lanmixer-test-no-such-endpoint-6d1f0c\"\n",
        free_port(false),
        free_port(true),
    );
    std::fs::write(&f, text).unwrap();
    let t = std::time::Instant::now();
    let o = run(&d, &["--config", f.to_str().unwrap()]);
    let took = t.elapsed();
    let e = err(&o);
    assert_eq!(o.status.code(), Some(1), "{e}");
    assert!(e.contains("error: server.output_device: "), "{e}");
    assert!(!e.contains("not implemented"), "{e}");
    assert!(took < std::time::Duration::from_secs(15), "took {took:?}");
}

/// `lanmixer --config <server.toml>` runs until Ctrl-C, which finalizes
/// the WAV. SIGINT is sent with `kill` on Unix; on Windows a console
/// control event cannot be sent to the child from a test, so the process
/// is only checked to run and then killed. The config leaves
/// `server.state_dir` at `"default"`: the CLI resolves it to the per-user
/// state directory of the (redirected) environment (9c2f1b).
#[test]
fn server_runs_until_ctrl_c() {
    use std::io::BufRead;
    use std::process::Stdio;

    let d = scratch("server_run");
    let wav = d.join("out.wav");
    let f = wav_server_config(&d, &wav);
    let mut child = lanmixer(&d)
        .args(["--config", f.to_str().unwrap()])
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
        assert!(log.contains("no burst memory state file"), "{log}");
        assert!(log.contains(&default_state_file(&d)), "{log}");
        let b = std::fs::read(&wav).unwrap();
        let riff = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
        let data = u32::from_le_bytes(b[54..58].try_into().unwrap()) as usize;
        assert_eq!((riff, data), (b.len() - 8, b.len() - 58), "WAV finalized");
        assert!(data > 0);
    } else {
        assert!(child.try_wait().unwrap().is_none(), "still running");
        child.kill().unwrap();
        let _ = child.wait();
        let log = reader.join().unwrap();
        assert!(log.contains("no burst memory state file"), "{log}");
        assert!(log.contains(&default_state_file(&d)), "{log}");
        assert!(wav.is_file());
    }
}

/// `lanmixer --config <client.toml>` runs until Ctrl-C, which ends the
/// session with `goodbye shutdown` and exits 0. As for the server, SIGINT
/// is only sent on Unix; on Windows the process is checked to run and then
/// killed.
#[test]
fn client_runs_until_ctrl_c() {
    use lanmixer_protocol::control::{
        ControlMessage, FrameDecoder, GoodbyeReason, ServerWelcome, encode_frame,
    };
    use std::io::{Read, Write};
    use std::time::{Duration, Instant};

    fn next(s: &mut std::net::TcpStream, d: &mut FrameDecoder, b: &mut Vec<u8>) -> ControlMessage {
        loop {
            let mut input = b.as_slice();
            let m = d.decode(&mut input).unwrap();
            let used = b.len() - input.len();
            b.drain(..used);
            if let Some(m) = m {
                return m;
            }
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap();
            assert!(n > 0, "client closed the connection");
            b.extend_from_slice(&buf[..n]);
        }
    }

    let d = scratch("client_run");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let f = d.join("client.toml");
    std::fs::write(
        &f,
        format!(
            "role = \"client\"\n[network]\nbind_ip = \"127.0.0.1\"\nserver_addr = \"{}\"\n\
             [client]\nname = \"c\"\ncapture_mode = \"mock\"\n",
            listener.local_addr().unwrap()
        ),
    )
    .unwrap();
    let mut child = lanmixer(&d)
        .args(["--config", f.to_str().unwrap()])
        .spawn()
        .unwrap();
    listener.set_nonblocking(true).unwrap();
    let t = Instant::now();
    let mut s = loop {
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(_) if t.elapsed() < Duration::from_secs(10) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("client did not connect: {e}");
            }
        }
    };
    s.set_nonblocking(false).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let (mut dec, mut buf) = (FrameDecoder::new(), Vec::new());
    let hello = next(&mut s, &mut dec, &mut buf);
    assert!(matches!(hello, ControlMessage::ClientHello(_)), "{hello:?}");
    let welcome = ControlMessage::ServerWelcome(ServerWelcome {
        protocol_version: 1,
        client_id: 0,
        session_id: 7,
        udp_port: udp.local_addr().unwrap().port(),
        server_sample_rate: 48_000,
        heartbeat_interval_ms: 10_000,
    });
    s.write_all(&encode_frame(&welcome).unwrap()).unwrap();
    let ping = next(&mut s, &mut dec, &mut buf);
    assert!(matches!(ping, ControlMessage::Ping(_)), "{ping:?}");

    if cfg!(unix) {
        let pid = child.id().to_string();
        let k = Command::new("kill").args(["-INT", &pid]).status().unwrap();
        assert!(k.success());
        match next(&mut s, &mut dec, &mut buf) {
            ControlMessage::Goodbye(g) => assert_eq!(g.reason, GoodbyeReason::Shutdown),
            other => panic!("expected goodbye, got {other:?}"),
        }
        drop(s); // ends the client's goodbye linger
        let t = Instant::now();
        let status = loop {
            if let Some(st) = child.try_wait().unwrap() {
                break st;
            }
            assert!(t.elapsed() < Duration::from_secs(5), "no exit after SIGINT");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(status.code(), Some(0));
    } else {
        assert!(child.try_wait().unwrap().is_none(), "still running");
        child.kill().unwrap();
        let _ = child.wait();
    }
}

#[test]
fn version_and_help_exit_0() {
    let d = scratch("help");
    assert_eq!(run(&d, &["--version"]).status.code(), Some(0));
    assert_eq!(run(&d, &["--help"]).status.code(), Some(0));
}
