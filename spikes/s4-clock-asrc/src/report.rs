//! Markdown and CSV table output.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

pub struct Table {
    pub name: String,
    pub title: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub notes: Vec<String>,
}

impl Table {
    pub fn new(name: &str, title: &str, headers: &[&str]) -> Self {
        Self {
            name: name.to_string(),
            title: title.to_string(),
            headers: headers.iter().map(|s| s.to_string()).collect(),
            rows: Vec::new(),
            notes: Vec::new(),
        }
    }

    pub fn row(&mut self, cells: Vec<String>) {
        assert_eq!(
            cells.len(),
            self.headers.len(),
            "row width in {}",
            self.name
        );
        self.rows.push(cells);
    }

    pub fn note(&mut self, s: &str) {
        self.notes.push(s.to_string());
    }

    pub fn markdown(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "### {}\n", self.title);
        let _ = writeln!(s, "| {} |", self.headers.join(" | "));
        let _ = writeln!(
            s,
            "|{}",
            self.headers.iter().map(|_| " :--- |").collect::<String>()
        );
        for r in &self.rows {
            let _ = writeln!(s, "| {} |", r.join(" | "));
        }
        if !self.notes.is_empty() {
            s.push('\n');
            for n in &self.notes {
                let _ = writeln!(s, "{n}");
            }
        }
        s
    }

    pub fn csv(&self) -> String {
        let esc = |c: &str| {
            let c = c.replace('`', "").replace("**", "");
            if c.contains(',') || c.contains('"') {
                format!("\"{}\"", c.replace('"', "\"\""))
            } else {
                c
            }
        };
        let mut s = String::new();
        let _ = writeln!(
            s,
            "{}",
            self.headers
                .iter()
                .map(|h| esc(h))
                .collect::<Vec<_>>()
                .join(",")
        );
        for r in &self.rows {
            let _ = writeln!(
                s,
                "{}",
                r.iter().map(|c| esc(c)).collect::<Vec<_>>().join(",")
            );
        }
        s
    }
}

/// Write every table as `<name>.csv` and all of them into `<file>.md`.
pub fn write_all(dir: &Path, file: &str, header: &str, tables: &[Table]) {
    fs::create_dir_all(dir).expect("create output dir");
    let mut md = String::new();
    md.push_str(header);
    md.push('\n');
    for t in tables {
        md.push_str(&t.markdown());
        md.push('\n');
        fs::write(dir.join(format!("{}.csv", t.name)), t.csv()).expect("write csv");
    }
    fs::write(dir.join(format!("{file}.md")), md).expect("write md");
}

pub fn f(x: f64, prec: usize) -> String {
    if x.is_nan() {
        "n/a".to_string()
    } else {
        format!("{x:.prec$}")
    }
}

pub fn pass(ok: bool) -> String {
    if ok { "pass".into() } else { "**FAIL**".into() }
}
