//! Hand-written 32-bit float WAV writer (no external crates).
//!
//! Layout (58-byte header, all little-endian):
//!
//! | Offset | Bytes | Field |
//! | :--- | :--- | :--- |
//! | 0 | 4 | `RIFF` |
//! | 4 | 4 | RIFF size = file length − 8 (finalized on stop) |
//! | 8 | 4 | `WAVE` |
//! | 12 | 4 | `fmt ` |
//! | 16 | 4 | 18 (fmt chunk size) |
//! | 20 | 2 | 3 (`WAVE_FORMAT_IEEE_FLOAT`) |
//! | 22 | 2 | channels |
//! | 24 | 4 | sample rate |
//! | 28 | 4 | byte rate |
//! | 32 | 2 | block align |
//! | 34 | 2 | 32 (bits per sample) |
//! | 36 | 2 | 0 (cbSize) |
//! | 38 | 4 | `fact` |
//! | 42 | 4 | 4 (fact chunk size) |
//! | 46 | 4 | frame count (finalized on stop) |
//! | 50 | 4 | `data` |
//! | 54 | 4 | data size in bytes (finalized on stop) |
//! | 58 | … | interleaved `f32` samples |
//!
//! Non-PCM WAV files carry a `fact` chunk, and the `fmt ` chunk of a
//! non-PCM format includes `cbSize`.

use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

/// Header length in bytes; sample data starts here.
pub(crate) const HEADER_LEN: u64 = 58;
const RIFF_SIZE_OFFSET: u64 = 4;
const FACT_FRAMES_OFFSET: u64 = 46;
const DATA_SIZE_OFFSET: u64 = 54;
/// Largest data chunk whose RIFF size still fits in a `u32`.
const MAX_DATA_BYTES: u64 = u32::MAX as u64 - (HEADER_LEN - 8);
const BUFFER_BYTES: usize = 64 * 1024;

/// Streaming WAV writer. Allocates its buffer when it opens; `write_block`
/// does not allocate.
pub(crate) struct WavWriter {
    out: BufWriter<File>,
    channels: u16,
    data_bytes: u64,
    /// First write error; later writes are skipped and `finalize` reports it.
    error: Option<io::Error>,
    /// Set once a block was skipped because the 4 GiB size limit was hit.
    truncated: bool,
}

impl WavWriter {
    /// Creates (truncates) `path` and writes the header with zero sizes.
    pub(crate) fn create(path: &Path, sample_rate: u32, channels: u16) -> io::Result<Self> {
        let file = File::create(path)?;
        let mut out = BufWriter::with_capacity(BUFFER_BYTES, file);
        let block_align = u32::from(channels) * 4;
        let mut h = Vec::with_capacity(HEADER_LEN as usize);
        h.extend_from_slice(b"RIFF");
        h.extend_from_slice(&((HEADER_LEN - 8) as u32).to_le_bytes());
        h.extend_from_slice(b"WAVE");
        h.extend_from_slice(b"fmt ");
        h.extend_from_slice(&18u32.to_le_bytes());
        h.extend_from_slice(&3u16.to_le_bytes());
        h.extend_from_slice(&channels.to_le_bytes());
        h.extend_from_slice(&sample_rate.to_le_bytes());
        h.extend_from_slice(&(sample_rate * block_align).to_le_bytes());
        h.extend_from_slice(&(block_align as u16).to_le_bytes());
        h.extend_from_slice(&32u16.to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        h.extend_from_slice(b"fact");
        h.extend_from_slice(&4u32.to_le_bytes());
        h.extend_from_slice(&0u32.to_le_bytes());
        h.extend_from_slice(b"data");
        h.extend_from_slice(&0u32.to_le_bytes());
        debug_assert_eq!(h.len() as u64, HEADER_LEN);
        out.write_all(&h)?;
        out.flush()?;
        Ok(Self {
            out,
            channels,
            data_bytes: 0,
            error: None,
            truncated: false,
        })
    }

    /// Appends interleaved samples. Errors are latched and reported by
    /// [`finalize`](Self::finalize). Blocks that would push the data chunk
    /// past the 4 GiB WAV limit are dropped (about 3 h at 48 kHz stereo).
    pub(crate) fn write_block(&mut self, samples: &[f32]) {
        if self.error.is_some() {
            return;
        }
        let bytes = samples.len() as u64 * 4;
        if self.data_bytes + bytes > MAX_DATA_BYTES {
            self.truncated = true;
            return;
        }
        for s in samples {
            if let Err(e) = self.out.write_all(&s.to_le_bytes()) {
                self.error = Some(e);
                return;
            }
        }
        self.data_bytes += bytes;
    }

    /// Flushes, writes the final RIFF, `fact` and `data` sizes, and syncs.
    ///
    /// If blocks were dropped at the 4 GiB limit, the header is still
    /// finalized (the file is valid) and an error reports the truncation.
    pub(crate) fn finalize(mut self) -> io::Result<()> {
        if let Some(e) = self.error.take() {
            return Err(e);
        }
        let frames = self.data_bytes / (u64::from(self.channels) * 4);
        let riff = HEADER_LEN - 8 + self.data_bytes;
        let out = &mut self.out;
        out.flush()?;
        for (offset, value) in [
            (RIFF_SIZE_OFFSET, riff),
            (FACT_FRAMES_OFFSET, frames),
            (DATA_SIZE_OFFSET, self.data_bytes),
        ] {
            out.seek(SeekFrom::Start(offset))?;
            // Fits: data_bytes <= MAX_DATA_BYTES keeps every field <= u32::MAX.
            out.write_all(&(value as u32).to_le_bytes())?;
        }
        out.seek(SeekFrom::End(0))?;
        out.flush()?;
        out.get_ref().sync_all()?;
        if self.truncated {
            return Err(io::Error::other(
                "WAV data reached the 4 GiB limit; later blocks were dropped",
            ));
        }
        Ok(())
    }
}
