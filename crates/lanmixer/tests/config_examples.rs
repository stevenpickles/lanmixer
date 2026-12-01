//! The example configs must equal the fenced blocks in docs/SPEC.md §3.4/§3.5.

use std::path::PathBuf;

use lanmixer::config::Config;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn norm(s: &str) -> String {
    s.replace("\r\n", "\n")
}

/// The first ```toml block after the heading line starting with `heading`.
fn spec_block(spec: &str, heading: &str) -> String {
    let mut lines = spec.lines().skip_while(|l| !l.starts_with(heading));
    assert!(lines.next().is_some(), "heading {heading} not found");
    let mut lines = lines.skip_while(|l| l.trim_end() != "```toml");
    assert!(lines.next().is_some(), "no toml block after {heading}");
    let mut out = String::new();
    for l in lines {
        if l.trim_end() == "```" {
            return out;
        }
        out.push_str(l);
        out.push('\n');
    }
    panic!("unterminated block after {heading}");
}

fn check(heading: &str, file: &str) {
    let spec = norm(&std::fs::read_to_string(root().join("docs/SPEC.md")).unwrap());
    let want = spec_block(&spec, heading);
    let got = norm(&std::fs::read_to_string(root().join("config").join(file)).unwrap());
    assert!(!want.is_empty());
    assert_eq!(got, want, "{file} differs from SPEC {heading}");
    Config::parse(&got).unwrap();
}

#[test]
fn server_example_matches_spec() {
    check("### 3.4 ", "server.example.toml");
}

#[test]
fn client_example_matches_spec() {
    check("### 3.5 ", "client.example.toml");
}
