//! Flush-to-zero and denormals-are-zero for the calling thread (SPEC §5.2).
//!
//! The render thread sets FTZ and DAZ before it processes audio, so a
//! filter or limiter tail that decays into the subnormal range costs no
//! more than any other sample. The render host calls [`enable`] at the top
//! of every device callback: a callback may run on a thread the backend
//! created or re-created, and the call is cheap when the bits are already
//! set (one control-register read).
//!
//! | Target | Register | Bits |
//! | :--- | :--- | :--- |
//! | x86-64 | MXCSR | FTZ (bit 15) and DAZ (bit 6) |
//! | aarch64 | FPCR | FZ (bit 24; flushes inputs and outputs) |
//! | other | none | [`enable`] does nothing, [`is_enabled`] is false |
//!
//! The registers are read and written with `core::arch::asm!` in `unsafe`
//! blocks. The crate's other `unsafe` code is the Windows FFI
//! (`win_common`, `win_playback`).
//!
//! # Deliberate deviation from Rust's floating-point model
//!
//! Rust assumes every thread runs with the default floating-point
//! environment. Its documentation (`_mm_setcsr`) states that changing the
//! denormal or rounding-mode flags is immediate undefined behaviour, and
//! the MXCSR control bits are callee-saved under the Win64 and SysV ABIs.
//! Using `asm!` instead of the deprecated intrinsics does **not** avoid
//! this: [`enable`] is a deliberate deviation from Rust's rules.
//!
//! It is accepted (project owner decision, 2026-12-01, story 5380bb;
//! PLAN §6 item 17) because flushing subnormals on the render thread is
//! standard real-time audio practice and SPEC §5.2 requires it. The
//! practical exposure: the compiler may fold constant expressions that
//! involve subnormals at compile time with IEEE semantics, so such a
//! result can differ from what the same expression gives at run time
//! (zero). No memory safety in lanmixer depends on floating-point results.
//!
//! The flags are left set on the callback thread after the callback
//! returns, intentionally: the render path is the thread's only job, and
//! the next callback needs them again.
//!
//! The aarch64 path is compiled and tested only by the `macos-nightly` CI
//! job.

/// Sets flush-to-zero and denormals-are-zero on the calling thread.
///
/// Real-time safe: no allocation, no lock, no system call. Writes the
/// control register only when a bit is missing.
#[inline]
pub fn enable() {
    imp::enable();
}

/// True when flush-to-zero and denormals-are-zero are both set on the
/// calling thread (FPCR.FZ on aarch64). Always false on other targets.
#[inline]
#[must_use]
pub fn is_enabled() -> bool {
    imp::is_enabled()
}

#[cfg(target_arch = "x86_64")]
mod imp {
    use core::arch::asm;

    /// MXCSR.FTZ: results that would be subnormal are flushed to zero.
    const FTZ: u32 = 1 << 15;
    /// MXCSR.DAZ: subnormal inputs are treated as zero.
    const DAZ: u32 = 1 << 6;
    const BITS: u32 = FTZ | DAZ;

    fn read() -> u32 {
        let mut csr: u32 = 0;
        let p: *mut u32 = &mut csr;
        // SAFETY: `stmxcsr` stores the 32-bit MXCSR to `[p]`. `p` points
        // to `csr`, a live, aligned, writable `u32` on this stack frame,
        // and the instruction writes exactly 4 bytes there. SSE is part of
        // the x86-64 baseline, so the instruction exists on every target
        // this compiles for. It changes no register and no flag.
        unsafe {
            asm!("stmxcsr [{p}]", p = in(reg) p, options(nostack, preserves_flags));
        }
        csr
    }

    fn write(csr: u32) {
        let p: *const u32 = &csr;
        // SAFETY: `ldmxcsr` loads MXCSR from `[p]`, a live, aligned `u32`
        // on this stack frame, read-only. `csr` is the value `read`
        // returned with FTZ and DAZ or-ed in: every reserved bit keeps the
        // value the CPU reported, so the load cannot fault (#GP is raised
        // only for set reserved bits; DAZ is supported by every x86-64
        // CPU). Exception masks and the rounding mode are unchanged.
        // Setting FTZ/DAZ is, by Rust's rules, a change of the assumed
        // floating-point environment and therefore UB, and the bits are
        // callee-saved but deliberately left set on return. This is the
        // accepted deviation documented in the module docs (owner
        // decision, SPEC §5.2, PLAN §6 item 17): standard real-time audio
        // practice, whose practical exposure is that compile-time folding
        // of subnormal constants may differ from the flushed run-time
        // result. No memory safety depends on floating-point results.
        unsafe {
            asm!("ldmxcsr [{p}]", p = in(reg) p, options(nostack, preserves_flags, readonly));
        }
    }

    pub(super) fn enable() {
        let csr = read();
        if csr & BITS != BITS {
            write(csr | BITS);
        }
    }

    pub(super) fn is_enabled() -> bool {
        read() & BITS == BITS
    }
}

#[cfg(target_arch = "aarch64")]
mod imp {
    use core::arch::asm;

    /// FPCR.FZ: subnormal inputs and results are flushed to zero
    /// (single and double precision).
    const FZ: u64 = 1 << 24;

    fn read() -> u64 {
        let fpcr: u64;
        // SAFETY: `mrs` copies FPCR, which EL0 may read, into a general
        // register. It touches no memory, no stack and no flag.
        unsafe {
            asm!("mrs {}, fpcr", out(reg) fpcr, options(nomem, nostack, preserves_flags));
        }
        fpcr
    }

    fn write(fpcr: u64) {
        // SAFETY: `msr fpcr` is permitted at EL0. `fpcr` is the value
        // `read` returned with FZ or-ed in, so every other field (rounding
        // mode, trap enables, reserved bits) keeps its current value. It
        // touches no memory, no stack and no NZCV flag. Setting FZ is, by
        // Rust's rules, a change of the assumed floating-point environment
        // and therefore UB, and it is deliberately left set on return.
        // This is the accepted deviation documented in the module docs
        // (owner decision, SPEC §5.2, PLAN §6 item 17): standard real-time
        // audio practice, whose practical exposure is that compile-time
        // folding of subnormal constants may differ from the flushed
        // run-time result. No memory safety depends on floating-point
        // results.
        unsafe {
            asm!("msr fpcr, {}", in(reg) fpcr, options(nomem, nostack, preserves_flags));
        }
    }

    pub(super) fn enable() {
        let fpcr = read();
        if fpcr & FZ == 0 {
            write(fpcr | FZ);
        }
    }

    pub(super) fn is_enabled() -> bool {
        read() & FZ != 0
    }
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
mod imp {
    pub(super) fn enable() {}

    pub(super) fn is_enabled() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{enable, is_enabled};
    use std::hint::black_box;

    /// Bits of a normal input times 0.5 whose result is subnormal: 0 only
    /// with FTZ (the input is normal, so DAZ cannot zero it). `to_bits`
    /// also rejects `-0.0` and any non-zero result.
    fn ftz_product() -> u32 {
        (black_box(f32::MIN_POSITIVE) * 0.5).to_bits()
    }

    /// Bits of the largest subnormal times 4.0: the result is normal, so
    /// FTZ cannot flush it; it is 0 only with DAZ (FZ on inputs on
    /// aarch64).
    fn daz_product() -> u32 {
        (black_box(f32::from_bits(0x007F_FFFF)) * black_box(4.0f32)).to_bits()
    }

    /// Runs on a fresh thread so the test runner's thread keeps its
    /// default floating-point environment.
    #[test]
    fn enable_sets_ftz_and_daz_on_a_fresh_thread() {
        std::thread::spawn(|| {
            assert!(!is_enabled(), "a new thread starts with IEEE subnormals");
            assert_ne!(ftz_product(), 0, "subnormal result kept before enable");
            assert_ne!(daz_product(), 0, "subnormal input kept before enable");
            enable();
            if cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
                assert!(is_enabled());
                assert_eq!(ftz_product(), 0, "FTZ");
                assert_eq!(daz_product(), 0, "DAZ");
                enable();
                assert!(is_enabled(), "idempotent");
            } else {
                assert!(!is_enabled());
            }
        })
        .join()
        .unwrap();
    }
}
