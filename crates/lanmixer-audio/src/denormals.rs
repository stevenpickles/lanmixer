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
//! The registers are read and written with `core::arch::asm!`; this module
//! holds the crate's only `unsafe` blocks. The deprecated
//! `_mm_getcsr`/`_mm_setcsr` intrinsics are not used.
//!
//! The setting is per thread and stays set after the callback returns.
//! Only subnormal operands and results change (they become zero), which
//! is the intended numerics of the render path; no memory safety depends
//! on floating-point results anywhere in lanmixer.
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
        // CPU). Only the flush behaviour of SSE/AVX arithmetic on this
        // thread changes: subnormal operands and results become zero,
        // which is the documented intent and affects no memory safety.
        // Exception masks and the rounding mode are unchanged.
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
        // mode, trap enables, reserved bits) keeps its current value. Only
        // the flush behaviour of floating-point arithmetic on this thread
        // changes: subnormal operands and results become zero, which is
        // the documented intent and affects no memory safety. It touches
        // no memory, no stack and no NZCV flag.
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

    /// Runs on a fresh thread so the test runner's thread keeps its
    /// default floating-point environment.
    #[test]
    fn enable_sets_ftz_and_daz_on_a_fresh_thread() {
        std::thread::spawn(|| {
            assert!(!is_enabled(), "a new thread starts with IEEE subnormals");
            let half = black_box(f32::MIN_POSITIVE) * 0.5;
            assert!(half > 0.0, "subnormal result kept before enable");
            enable();
            if cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
                assert!(is_enabled());
                assert_eq!(black_box(f32::MIN_POSITIVE) * 0.5, 0.0, "FTZ");
                // DAZ (x86-64) / FZ on inputs (aarch64): a subnormal
                // operand reads as zero.
                let sub = black_box(f32::from_bits(1));
                assert_eq!(sub * black_box(2.0f32), 0.0, "DAZ");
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
