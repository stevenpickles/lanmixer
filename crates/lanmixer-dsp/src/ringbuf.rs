//! Lock-free SPSC ring buffer wrappers for audio threads.
//!
//! Thin, frame-granular wrappers over [`rtrb`]'s safe chunk API (SPEC 5.1,
//! 5.3.1). Nothing here allocates after construction, locks, or panics.
//!
//! * [`frame_ring`] builds the per-slot stereo frame ring (`[f32; 2]`
//!   elements). Its capacity is exactly the requested number of frames, and
//!   every multi-frame write is all-or-nothing: either all frames become
//!   visible to the consumer or none do.
//! * [`event_queue`] builds the per-slot event queue for any `Copy` payload.
//!
//! # Memory ordering
//!
//! Ordering is delegated to `rtrb`: the producer publishes its tail index
//! with `Release` after writing the slots and the consumer reads it with
//! `Acquire` before reading them (and symmetrically for the head index when
//! freeing space). The wrappers add no atomics of their own. Cumulative
//! write/read indices (SPEC 5.4) are not kept here.

use rtrb::{Consumer, Producer, RingBuffer};

/// Slot frame ring capacity in frames: 300 ms at 192 kHz (SPEC 5.3.1).
pub const SLOT_RING_FRAMES: usize = 57_600;

/// Slot event queue capacity in entries (SPEC 5.3.1).
pub const SLOT_EVENT_CAPACITY: usize = 256;

/// One stereo frame.
pub type Frame = [f32; 2];

/// Creates a frame ring holding exactly `capacity_frames` frames.
///
/// Allocates once, here. Use [`SLOT_RING_FRAMES`] for slot rings.
#[must_use]
pub fn frame_ring(capacity_frames: usize) -> (FrameProducer, FrameConsumer) {
    let (p, c) = RingBuffer::new(capacity_frames);
    (FrameProducer { inner: p }, FrameConsumer { inner: c })
}

/// Producing half of a frame ring. Not `Clone`; exactly one producer thread.
#[derive(Debug)]
pub struct FrameProducer {
    inner: Producer<Frame>,
}

impl FrameProducer {
    /// Total capacity in frames.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.inner.buffer().capacity()
    }

    /// Frames that can currently be pushed. The consumer can only increase
    /// this value concurrently.
    #[must_use]
    pub fn free_frames(&self) -> usize {
        self.inner.slots()
    }

    /// Pushes all of `frames`, or nothing. Returns `false` (and writes
    /// nothing) if there is not enough free space.
    #[must_use = "false means no frame was written"]
    pub fn push_frames(&mut self, frames: &[Frame]) -> bool {
        self.inner.push_entire_slice(frames).is_ok()
    }

    /// Pushes `n` frames produced by `f(i)` for `i` in `0..n`, or nothing.
    /// `f` is called exactly `n` times, in order, only if the space exists.
    ///
    /// Each slot is written twice: the underlying `rtrb` chunk is
    /// default-filled (`[0.0, 0.0]`) and `f`'s value then overwrites it.
    #[must_use = "false means no frame was written"]
    pub fn push_with(&mut self, n: usize, mut f: impl FnMut(usize) -> Frame) -> bool {
        let Ok(mut chunk) = self.inner.write_chunk(n) else {
            return false;
        };
        let (a, b) = chunk.as_mut_slices();
        for (i, slot) in a.iter_mut().chain(b.iter_mut()).enumerate() {
            *slot = f(i);
        }
        chunk.commit_all();
        true
    }

    /// Pushes `n` silent frames, or nothing.
    #[must_use = "false means no frame was written"]
    pub fn push_zeros(&mut self, n: usize) -> bool {
        self.push_with(n, |_| [0.0, 0.0])
    }
}

/// Consuming half of a frame ring. Not `Clone`; exactly one consumer thread.
#[derive(Debug)]
pub struct FrameConsumer {
    inner: Consumer<Frame>,
}

impl FrameConsumer {
    /// Total capacity in frames.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.inner.buffer().capacity()
    }

    /// Frames currently available to pop.
    #[must_use]
    pub fn available_frames(&self) -> usize {
        self.inner.slots()
    }

    /// Pops up to `out.len()` frames into the front of `out`, oldest first.
    /// Returns how many were written; the rest of `out` is untouched.
    pub fn pop_frames(&mut self, out: &mut [Frame]) -> usize {
        let n = out.len().min(self.inner.slots());
        let Ok(chunk) = self.inner.read_chunk(n) else {
            return 0;
        };
        let (a, b) = chunk.as_slices();
        if let Some((head, rest)) = out.split_at_mut_checked(a.len()) {
            head.copy_from_slice(a);
            if let Some(tail) = rest.get_mut(..b.len()) {
                tail.copy_from_slice(b);
            }
        }
        chunk.commit_all();
        n
    }

    /// Discards up to `n` of the oldest frames. Returns how many were
    /// discarded.
    pub fn skip(&mut self, n: usize) -> usize {
        let n = n.min(self.inner.slots());
        match self.inner.read_chunk(n) {
            Ok(chunk) => {
                chunk.commit_all();
                n
            }
            Err(_) => 0,
        }
    }
}

/// Creates an SPSC event queue holding exactly `capacity` entries.
///
/// Allocates once, here. Use [`SLOT_EVENT_CAPACITY`] for slot queues.
#[must_use]
pub fn event_queue<T: Copy>(capacity: usize) -> (EventProducer<T>, EventConsumer<T>) {
    let (p, c) = RingBuffer::new(capacity);
    (EventProducer { inner: p }, EventConsumer { inner: c })
}

/// Producing half of an event queue.
#[derive(Debug)]
pub struct EventProducer<T> {
    inner: Producer<T>,
}

impl<T: Copy> EventProducer<T> {
    /// Pushes one event. Returns `false` if the queue is full.
    #[must_use = "false means the event was dropped"]
    pub fn push(&mut self, event: T) -> bool {
        self.inner.push(event).is_ok()
    }

    /// Free entries.
    #[must_use]
    pub fn free(&self) -> usize {
        self.inner.slots()
    }
}

/// Consuming half of an event queue.
#[derive(Debug)]
pub struct EventConsumer<T> {
    inner: Consumer<T>,
}

impl<T: Copy> EventConsumer<T> {
    /// Pops the oldest event, if any.
    pub fn pop(&mut self) -> Option<T> {
        self.inner.pop().ok()
    }

    /// Queued entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.inner.slots()
    }

    /// True if no event is queued.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }
}
