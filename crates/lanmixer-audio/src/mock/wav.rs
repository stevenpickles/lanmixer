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
    /// The sizes are always patched, best effort, even after a write error,
    /// so the file stays as readable as possible: they cover the complete
    /// frames that are both counted and actually on disk. The error
    /// returned is, in order of priority: the first latched write error, a
    /// flush error, an error while patching, or the 4 GiB truncation (the
    /// file is then valid but incomplete).
    pub(crate) fn finalize(self) -> io::Result<()> {
        let Self {
            out,
            channels,
            data_bytes,
            error,
            truncated,
        } = self;
        // On a flush failure, keep the file and discard the unwritten buffer
        // (a later drop must not write it at the wrong position).
        let (mut file, flushed) = match out.into_inner() {
            Ok(file) => (file, Ok(())),
            Err(e) => {
                let (err, out) = e.into_parts();
                (out.into_parts().0, Err(err))
            }
        };
        let patched = patch_sizes(&mut file, channels, data_bytes);
        if let Some(e) = error {
            return Err(e);
        }
        flushed?;
        patched?;
        if truncated {
            return Err(io::Error::other(
                "WAV data reached the 4 GiB limit; later blocks were dropped",
            ));
        }
        Ok(())
    }
}

/// Writes the RIFF, `fact` and `data` sizes for the complete frames that
/// are both counted (`data_bytes`) and present in the file, then syncs.
fn patch_sizes(file: &mut File, channels: u16, data_bytes: u64) -> io::Result<()> {
    let frame_bytes = u64::from(channels) * 4;
    let on_disk = file.metadata()?.len().saturating_sub(HEADER_LEN);
    let data = data_bytes.min(on_disk) / frame_bytes * frame_bytes;
    if on_disk > data {
        // Drop the partial block left by a mid-block write error so the file
        // holds only complete frames. Best effort: the sizes below already
        // exclude the tail, so a failure here only leaves trailing bytes.
        let _ = file.set_len(HEADER_LEN + data);
    }
    for (offset, value) in [
        (RIFF_SIZE_OFFSET, HEADER_LEN - 8 + data),
        (FACT_FRAMES_OFFSET, data / frame_bytes),
        (DATA_SIZE_OFFSET, data),
    ] {
        file.seek(SeekFrom::Start(offset))?;
        // Fits: data <= data_bytes <= MAX_DATA_BYTES keeps every field
        // <= u32::MAX.
        file.write_all(&(value as u32).to_le_bytes())?;
    }
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::{HEADER_LEN, WavWriter};
    use std::fs::File;
    use std::io::{self, BufWriter, Write};

    fn u32_at(b: &[u8], i: usize) -> u32 {
        u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
    }

    #[test]
    fn latched_error_still_patches_sizes() {
        let dir = std::env::temp_dir().join("lanmixer-audio-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("latched-{}.wav", std::process::id()));
        let mut w = WavWriter::create(&path, 48_000, 2).unwrap();
        w.write_block(&[0.5; 2 * 100]);
        // Simulate a write failure on a later block.
        w.error = Some(io::Error::other("disk full"));
        w.write_block(&[0.25; 2 * 100]);
        let err = w.finalize().unwrap_err();
        assert_eq!(
            err.to_string(),
            "disk full",
            "the latched error is returned"
        );

        let b = std::fs::read(&path).unwrap();
        let data = 100 * 2 * 4;
        assert_eq!(b.len() as u64, HEADER_LEN + data);
        assert_eq!(u64::from(u32_at(&b, 4)), HEADER_LEN - 8 + data, "RIFF size");
        assert_eq!(u32_at(&b, 46), 100, "fact frames");
        assert_eq!(u64::from(u32_at(&b, 54)), data, "data size");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn partial_block_after_error_is_truncated() {
        let dir = std::env::temp_dir().join("lanmixer-audio-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("partial-{}.wav", std::process::id()));
        let mut w = WavWriter::create(&path, 48_000, 2).unwrap();
        w.write_block(&[0.5; 2 * 100]);
        // Simulate a mid-block failure: 3 stray bytes after the data.
        w.out.flush().unwrap();
        w.out.get_mut().write_all(&[1, 2, 3]).unwrap();
        w.finalize().unwrap();

        let b = std::fs::read(&path).unwrap();
        let data = 100 * 2 * 4;
        assert_eq!(b.len() as u64, HEADER_LEN + data, "tail truncated");
        assert_eq!(u64::from(u32_at(&b, 54)), data);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn flush_failure_is_reported_and_file_stays_intact() {
        let dir = std::env::temp_dir().join("lanmixer-audio-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("flushfail-{}.wav", std::process::id()));
        let mut w = WavWriter::create(&path, 48_000, 2).unwrap();
        // Swap in a read-only handle: buffered writes succeed, the flush
        // in `finalize` fails, and so does the patching.
        w.out = BufWriter::new(File::open(&path).unwrap());
        w.write_block(&[0.5; 2 * 100]);
        assert!(w.error.is_none(), "the block is only buffered");
        assert!(w.finalize().is_err(), "flush failure is reported");

        let b = std::fs::read(&path).unwrap();
        assert_eq!(
            b.len() as u64,
            HEADER_LEN,
            "unflushed buffer is discarded, not written at a wrong position"
        );
        let _ = std::fs::remove_file(path);
    }
}
