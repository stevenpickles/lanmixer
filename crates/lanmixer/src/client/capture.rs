//! Capture ring: the SPSC path from the capture callback to the sender
//! (SPEC §6.5, §5.1).
//!
//! [`capture_ring`] allocates everything up front and returns three ends:
//!
//! * [`CaptureProducer`], owned by the capture callback (an audio thread).
//!   [`CaptureProducer::push_block`] only copies whole frames into the
//!   frame ring, counts dropped frames in an atomic, and unparks the
//!   current sender thread. It never allocates, frees, locks or logs.
//! * [`CaptureConsumer`], owned by the sender thread of the current session
//!   and handed back to the session thread when the sender is joined
//!   (Gate 1 decision 2).
//! * [`WakeRegistrar`], owned by the session thread. It tells the callback
//!   which thread to unpark: a new sender thread starts with each session.
//!
//! # Gaps
//!
//! When the frame ring is full, the callback drops frames. The sender must
//! know exactly where they were lost to apply the §4.B.4 discontinuity rule
//! (skip `frame_index` ahead, or `RESET_STREAM`). The callback therefore
//! publishes each run of dropped frames as a [`Gap`] on a second small SPSC
//! ring, tagged with the frame position (frames written to the ring since
//! it was created) at which the loss happened. The gap is published *before*
//! any frame after it is written, so a sender that sees a frame also sees
//! every gap in front of it. If the gap ring is full, the callback writes no
//! frames either and keeps growing the pending gap, so no frame is ever
//! written past an unpublished gap.
//!
//! # Wake mailbox
//!
//! `std::thread::Thread` handles are reference counted, and dropping the
//! last reference frees memory. The callback must never do that, so the
//! wake target is swapped through two small rings: the session thread
//! pushes the new sender's handle into an inbox, the callback adopts it and
//! pushes the previous handle into an outbox, and the session thread drops
//! the old handles on its next registration. If the outbox were ever full,
//! the callback leaks the handle (`mem::forget`) rather than free it.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::Thread;

use rtrb::{Consumer, Producer, PushError, RingBuffer};

use super::ClientStats;

/// Capacity of the frame ring in milliseconds at `fs_in` (SPEC §6.5).
pub const RING_MS: u32 = 100;
/// Capacity of the gap ring (runs of dropped frames not yet seen by the
/// sender).
const GAP_RING: usize = 64;
/// Capacity of the wake inbox.
const WAKE_INBOX: usize = 4;
/// Capacity of the wake outbox (old handles waiting to be dropped off the
/// audio thread). At most `WAKE_INBOX` handles are retired per callback,
/// and the session thread drains the outbox before each registration.
const WAKE_OUTBOX: usize = 2 * WAKE_INBOX;

/// A run of `len` frames dropped at frame position `pos`: the frames before
/// `pos` were written to the ring, the next written frame follows the gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    /// Frame position (frames written to the ring since creation).
    pub pos: u64,
    /// Number of frames lost.
    pub len: u64,
}

/// Allocates the capture ring for `fs_in` Hz and `channels` channels: a
/// frame ring of [`RING_MS`] ms, the gap ring and the wake mailbox.
pub fn capture_ring(
    fs_in: u32,
    channels: u16,
    stats: Arc<ClientStats>,
) -> (CaptureProducer, CaptureConsumer, WakeRegistrar) {
    let channels = usize::from(channels.max(1));
    let frames = (u64::from(fs_in) * u64::from(RING_MS) / 1000).max(1);
    let capacity = usize::try_from(frames)
        .unwrap_or(usize::MAX)
        .saturating_mul(channels);
    let (frames_tx, frames_rx) = RingBuffer::new(capacity);
    let (gaps_tx, gaps_rx) = RingBuffer::new(GAP_RING);
    let (inbox_tx, inbox_rx) = RingBuffer::new(WAKE_INBOX);
    let (outbox_tx, outbox_rx) = RingBuffer::new(WAKE_OUTBOX);
    (
        CaptureProducer {
            frames: frames_tx,
            gaps: gaps_tx,
            wake_in: inbox_rx,
            wake_out: outbox_tx,
            wake: None,
            channels,
            written: 0,
            pending_gap: 0,
            stats,
        },
        CaptureConsumer {
            frames: frames_rx,
            gaps: gaps_rx,
            channels,
            read: 0,
            capacity,
        },
        WakeRegistrar {
            inbox: inbox_tx,
            outbox: outbox_rx,
        },
    )
}

/// Capture-callback end of the ring. See the [module docs](self).
pub struct CaptureProducer {
    frames: Producer<f32>,
    gaps: Producer<Gap>,
    wake_in: Consumer<Thread>,
    wake_out: Producer<Thread>,
    wake: Option<Thread>,
    channels: usize,
    /// Frames written to the frame ring since creation.
    written: u64,
    /// Frames dropped since the last published gap.
    pending_gap: u64,
    stats: Arc<ClientStats>,
}

impl CaptureProducer {
    /// The capture-callback body: copies the whole frames of `samples`
    /// (interleaved) into the ring, drops and counts what does not fit, and
    /// unparks the sender. A trailing partial frame is ignored (the
    /// callback contract never delivers one).
    ///
    /// Real-time safe: no allocation, no deallocation, no lock, no logging,
    /// no panicking index.
    pub fn push_block(&mut self, samples: &[f32]) {
        self.adopt_wake_target();
        let ch = self.channels;
        let frames = samples.len() / ch;
        let mut take = frames.min(self.frames.slots() / ch);
        if take > 0 && self.pending_gap > 0 {
            let gap = Gap {
                pos: self.written,
                len: self.pending_gap,
            };
            if self.gaps.push(gap).is_ok() {
                self.pending_gap = 0;
            } else {
                // No room to record the gap: write nothing past it.
                take = 0;
            }
        }
        if take > 0 {
            let ok = samples
                .get(..take * ch)
                .is_some_and(|src| self.frames.push_entire_slice(src).is_ok());
            if ok {
                self.written = self.written.wrapping_add(take as u64);
            } else {
                take = 0;
            }
        }
        let lost = (frames - take) as u64;
        if lost > 0 {
            self.pending_gap = self.pending_gap.saturating_add(lost);
            self.stats.dropped_frames.fetch_add(lost, Ordering::Relaxed);
        }
        self.stats
            .captured_frames
            .fetch_add(frames as u64, Ordering::Relaxed);
        if let Some(t) = &self.wake {
            t.unpark();
        }
    }

    /// Adopts the newest registered sender thread. Retired handles go to
    /// the outbox so they are dropped on the session thread.
    fn adopt_wake_target(&mut self) {
        while let Ok(t) = self.wake_in.pop() {
            if let Some(old) = self.wake.replace(t)
                && let Err(PushError::Full(old)) = self.wake_out.push(old)
            {
                // Never free on the audio thread; leaking one handle is
                // harmless and cannot happen with the documented sizes.
                std::mem::forget(old);
            }
        }
    }
}

/// Sender end of the ring. See the [module docs](self).
pub struct CaptureConsumer {
    frames: Consumer<f32>,
    gaps: Consumer<Gap>,
    channels: usize,
    /// Frames read from the frame ring since creation.
    read: u64,
    /// Frame ring capacity in samples.
    capacity: usize,
}

impl CaptureConsumer {
    /// Channels per frame.
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Frame ring capacity in samples (a scratch buffer of this size holds
    /// everything the ring can hold).
    pub fn capacity_samples(&self) -> usize {
        self.capacity
    }

    /// Frame position of the next frame [`pop_frames`](Self::pop_frames)
    /// returns.
    pub fn position(&self) -> u64 {
        self.read
    }

    /// Pops as many whole frames as are available and fit in `dst`, and
    /// returns the number of frames. Does not allocate.
    pub fn pop_frames(&mut self, dst: &mut [f32]) -> usize {
        let ch = self.channels;
        let n = (self.frames.slots() / ch).min(dst.len() / ch);
        if n == 0 {
            return 0;
        }
        let ok = dst
            .get_mut(..n * ch)
            .is_some_and(|d| self.frames.pop_entire_slice(d).is_ok());
        if !ok {
            return 0;
        }
        self.read = self.read.wrapping_add(n as u64);
        n
    }

    /// Pops the next gap if it lies before frame position `end` (that is,
    /// in front of a frame already popped). Gaps at or after `end` stay
    /// queued for a later block. Does not allocate.
    pub fn take_gap_before(&mut self, end: u64) -> Option<Gap> {
        let gap = *self.gaps.peek().ok()?;
        if gap.pos < end {
            self.gaps.pop().ok()
        } else {
            None
        }
    }

    /// Discards everything queued: frames and every gap at or before the
    /// resulting position. A new session starts with this (Gate 1
    /// decision 2), so stale audio from before the session is never sent.
    /// Returns the number of frames discarded.
    pub fn discard_stale(&mut self, scratch: &mut [f32]) -> u64 {
        let mut discarded = 0u64;
        loop {
            let n = self.pop_frames(scratch);
            if n == 0 {
                break;
            }
            discarded += n as u64;
        }
        while self.take_gap_before(self.read.wrapping_add(1)).is_some() {}
        discarded
    }
}

/// Session-thread end of the wake mailbox.
pub struct WakeRegistrar {
    inbox: Producer<Thread>,
    outbox: Consumer<Thread>,
}

impl WakeRegistrar {
    /// Makes `thread` the callback's wake target from its next block on.
    /// Drops handles the callback retired. Returns false if the inbox is
    /// full (the callback has not run since the last few
    /// registrations); the sender's bounded park then covers the wake.
    pub fn register(&mut self, thread: Thread) -> bool {
        while self.outbox.pop().is_ok() {}
        self.inbox.push(thread).is_ok()
    }
}
