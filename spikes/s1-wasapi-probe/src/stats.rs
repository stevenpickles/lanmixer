//! Small statistics helpers: percentiles, histograms, least-squares fits.

use std::collections::BTreeMap;
use std::fmt::Write as _;

#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub n: usize,
    pub min: f64,
    pub p50: f64,
    pub p99: f64,
    pub p999: f64,
    pub max: f64,
    pub mean: f64,
    pub sd: f64,
}

/// Nearest-rank percentile summary. Empty input gives an all-zero summary.
pub fn summarize(xs: &[f64]) -> Summary {
    if xs.is_empty() {
        return Summary::default();
    }
    let mut v = xs.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let pct = |p: f64| v[(((p / 100.0) * n as f64).ceil() as usize).clamp(1, n) - 1];
    let mean = v.iter().sum::<f64>() / n as f64;
    let var = v.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / n as f64;
    Summary {
        n,
        min: v[0],
        p50: pct(50.0),
        p99: pct(99.0),
        p999: pct(99.9),
        max: v[n - 1],
        mean,
        sd: var.sqrt(),
    }
}

impl Summary {
    pub fn line(&self, unit: &str) -> String {
        format!(
            "n={} min={:.1} p50={:.1} p99={:.1} p99.9={:.1} max={:.1} mean={:.1} sd={:.1} {unit}",
            self.n, self.min, self.p50, self.p99, self.p999, self.max, self.mean, self.sd
        )
    }
}

/// Histogram of signed deviations (µs) from a nominal interval.
pub fn deviation_histogram(intervals_us: &[f64], nominal_us: f64) -> String {
    const EDGES: [f64; 12] = [
        -2000.0, -1000.0, -500.0, -250.0, -100.0, -50.0, 50.0, 100.0, 250.0, 500.0, 1000.0, 2000.0,
    ];
    let mut counts = [0usize; EDGES.len() + 1];
    for &x in intervals_us {
        let d = x - nominal_us;
        let i = EDGES.iter().position(|&e| d < e).unwrap_or(EDGES.len());
        counts[i] += 1;
    }
    let total = intervals_us.len().max(1);
    let mut s = String::new();
    let _ = writeln!(s, "| deviation from {nominal_us:.0} us | count | % |");
    let _ = writeln!(s, "| :--- | ---: | ---: |");
    for (i, c) in counts.iter().enumerate() {
        let label = if i == 0 {
            format!("< {:.0}", EDGES[0])
        } else if i == EDGES.len() {
            format!(">= {:.0}", EDGES[EDGES.len() - 1])
        } else {
            format!("[{:.0}, {:.0})", EDGES[i - 1], EDGES[i])
        };
        let _ = writeln!(
            s,
            "| {label} | {c} | {:.2} |",
            100.0 * *c as f64 / total as f64
        );
    }
    s
}

/// Frequency table of integer values (e.g. frames per GetBuffer).
pub fn counts(xs: &[u32]) -> BTreeMap<u32, usize> {
    let mut m = BTreeMap::new();
    for &x in xs {
        *m.entry(x).or_insert(0) += 1;
    }
    m
}

pub fn mode(m: &BTreeMap<u32, usize>) -> Option<u32> {
    m.iter()
        .max_by_key(|(k, c)| (**c, std::cmp::Reverse(**k)))
        .map(|(k, _)| *k)
}

/// Least-squares fit `t = a + b·x`. Returns (b, residuals) with residuals in t's unit.
pub fn linear_fit(x: &[f64], t: &[f64]) -> Option<(f64, Vec<f64>)> {
    let n = x.len();
    if n < 3 || n != t.len() {
        return None;
    }
    let mx = x.iter().sum::<f64>() / n as f64;
    let mt = t.iter().sum::<f64>() / n as f64;
    let (mut sxx, mut sxt) = (0.0, 0.0);
    for i in 0..n {
        let dx = x[i] - mx;
        sxx += dx * dx;
        sxt += dx * (t[i] - mt);
    }
    if sxx == 0.0 {
        return None;
    }
    let b = sxt / sxx;
    let r = (0..n).map(|i| (t[i] - mt) - b * (x[i] - mx)).collect();
    Some((b, r))
}

/// Residual statistics: (rms, p99 |r|, max |r|).
pub fn residual_stats(r: &[f64]) -> (f64, f64, f64) {
    let rms = (r.iter().map(|v| v * v).sum::<f64>() / r.len().max(1) as f64).sqrt();
    let abs: Vec<f64> = r.iter().map(|v| v.abs()).collect();
    let s = summarize(&abs);
    (rms, s.p99, s.max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_nearest_rank() {
        let xs: Vec<f64> = (1..=100).map(f64::from).collect();
        let s = summarize(&xs);
        assert_eq!(s.p50, 50.0);
        assert_eq!(s.p99, 99.0);
        assert_eq!(s.max, 100.0);
    }

    #[test]
    fn fit_recovers_slope() {
        let x: Vec<f64> = (0..100).map(f64::from).collect();
        let t: Vec<f64> = x.iter().map(|v| 5.0 + 2.5 * v).collect();
        let (b, r) = linear_fit(&x, &t).unwrap();
        assert!((b - 2.5).abs() < 1e-12);
        assert!(r.iter().all(|v| v.abs() < 1e-9));
    }

    #[test]
    fn mode_prefers_most_frequent() {
        let m = counts(&[480, 480, 441, 480, 441]);
        assert_eq!(mode(&m), Some(480));
    }
}
