//! Real-time DSP for lanmixer: ring buffers, clock recovery, resampling, concealment and limiting.

#![forbid(unsafe_code)]

pub mod asrc;
pub mod channel;
pub mod clock;
pub mod ingest;
pub mod limiter;
pub mod plc;
pub mod ringbuf;
pub mod slot;

pub fn ci_proof_lint() -> usize {
    let v: Vec<u8> = Vec::new();
    if v.len() == 0 {
        return 1;
    }
    0
}
