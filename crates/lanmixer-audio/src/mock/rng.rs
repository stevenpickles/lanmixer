//! Hand-written SplitMix64 pseudo-random generator (no external crates).

/// SplitMix64 pseudo-random generator (Steele, Lea and Flood, 2014).
///
/// Small, fast, allocation-free and fully deterministic on every platform:
/// the same seed always yields the same sequence. Not cryptographic. Used by
/// the mock for sine phase, variable block lengths and callback jitter; tests may use it for other
/// seeded decisions (for example loss injection).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// Creates a generator from a seed. Every `u64`, including 0, is valid.
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Returns the next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Returns a uniform `f64` in `[0, 1)` with 53 random bits.
    pub fn next_f64(&mut self) -> f64 {
        const SCALE: f64 = 1.0 / (1u64 << 53) as f64;
        (self.next_u64() >> 11) as f64 * SCALE
    }

    /// Returns a uniform integer in `0..=max` (Lemire's multiply-shift; the
    /// bias is below 2⁻⁶⁴·`max` and irrelevant for tests). Draws one value,
    /// even when `max` is 0, so the sequence position never depends on the
    /// range.
    pub fn next_at_most(&mut self, max: u64) -> u64 {
        let r = u128::from(self.next_u64());
        match max.checked_add(1) {
            Some(n) => ((r * u128::from(n)) >> 64) as u64,
            None => r as u64,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SplitMix64;

    #[test]
    fn known_answer_seed_zero() {
        let mut r = SplitMix64::new(0);
        assert_eq!(r.next_u64(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(r.next_u64(), 0x6E78_9E6A_A1B9_65F4);
        assert_eq!(r.next_u64(), 0x06C4_5D18_8009_454F);
    }

    #[test]
    fn ranges() {
        let mut r = SplitMix64::new(42);
        for _ in 0..10_000 {
            let f = r.next_f64();
            assert!((0.0..1.0).contains(&f));
            assert!(r.next_at_most(7) <= 7);
            assert_eq!(r.next_at_most(0), 0);
        }
        let _ = r.next_at_most(u64::MAX);
    }

    #[test]
    fn at_most_covers_range() {
        let mut r = SplitMix64::new(7);
        let mut seen = [false; 4];
        for _ in 0..1000 {
            seen[r.next_at_most(3) as usize] = true;
        }
        assert_eq!(seen, [true; 4]);
    }
}
