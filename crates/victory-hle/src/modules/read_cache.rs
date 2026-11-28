//! A cache of what DirectStorage reads, on a disk of the player's choice
//! (`VICTORY_READ_CACHE`): `1` puts it in the game's folder, a path puts it
//! there, unset or `0` leaves it out.
//!
//! In the world the title reads again, over and over, what it read while
//! loading: 81-87% of its requests are ranges it read before (run av49s,
//! 2026-11-26; 3.8 GB told apart in a run, 6 GB read). The host's file
//! cache keeps none of it when the title's memory fills the PC's, so each
//! goes back to the disk. From a USB disk that took 15-35 ms a read and
//! queued requests 170 ms (p50); a fast disk answers in 0.1-0.3 ms. The
//! game's files never change, so what is kept serves later runs too.
//!
//! What it gives, as measured: the world comes about 80 s sooner and the
//! DirectStorage queue's p50 goes from 170 to about 50 ms (runs av51b/c), but
//! frame times in the world do not change (run av52ab, the cache's use
//! switched every 10 s, `VICTORY_AB=10,VICTORY_READ_CACHE_USE`: medians
//! 35-68 ms on and 34-64 off). So it stays off by default.
//!
//! Each source file has a sparse file of the same layout (`<name>-<key>.bin`:
//! the bytes at their own offsets, holes elsewhere) and a log of the ranges
//! kept (`.ranges`: pairs of little-endian u64, start and end). The key is
//! of the source's path, size and time of writing: a changed file is a new
//! one. The bytes are written through to the disk before their range is
//! logged. `VICTORY_READ_CACHE_GB` (32) bounds what all files keep.

use std::collections::BTreeMap;
use std::io::{Read, Seek, Write};
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

/// Ranges of a file, disjoint and apart (touching ones are one): start to end.
#[derive(Default)]
struct Ranges(BTreeMap<u64, u64>);

impl Ranges {
    /// Whether `[start, end)` lies in one range.
    fn holds(&self, start: u64, end: u64) -> bool {
        self.0.range(..=start).next_back().is_some_and(|(_, &e)| e >= end)
    }

    /// Adds `[start, end)`; the bytes it adds.
    fn add(&mut self, start: u64, end: u64) -> u64 {
        if start >= end {
            return 0;
        }
        let (mut from, mut to, mut had) = (start, end, 0);
        // Those it touches: from the last that starts at or before `start`.
        let first = self.0.range(..=start).next_back().map_or(start, |(&s, _)| s);
        let touched: Vec<(u64, u64)> = self.0.range(first..=end).map(|(&s, &e)| (s, e)).collect();
        for (s, e) in touched {
            if e < start {
                continue;
            }
            self.0.remove(&s);
            had += e.min(end).saturating_sub(s.max(start));
            from = from.min(s);
            to = to.max(e);
        }
        self.0.insert(from, to);
        (end - start) - had
    }
}

/// What all files keep, and the bound (bytes).
static KEPT: AtomicU64 = AtomicU64::new(0);
static HITS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn bound() -> u64 {
    static BOUND: OnceLock<u64> = OnceLock::new();
    *BOUND.get_or_init(|| {
        let gb = std::env::var("VICTORY_READ_CACHE_GB").ok().and_then(|v| v.trim().parse::<f64>().ok());
        (gb.unwrap_or(32.0).max(0.0) * 1e9) as u64
    })
}

/// The cache's folder, as `VICTORY_READ_CACHE` asks; `None` when off.
fn folder() -> Option<&'static Path> {
    static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOLDER
        .get_or_init(|| {
            let asked = std::env::var_os("VICTORY_READ_CACHE")?;
            let asked = asked.to_string_lossy().trim().to_owned();
            let folder = match asked.as_str() {
                "" | "0" => return None,
                "1" => super::files::root_of('G')?.join("victory-read-cache"),
                path => PathBuf::from(path),
            };
            match std::fs::create_dir_all(&folder) {
                Ok(()) => {
                    tracing::info!(folder = %folder.display(), bound_gb = bound() / 1_000_000_000, "read cache");
                    Some(folder)
                }
                Err(error) => {
                    tracing::warn!(folder = %folder.display(), %error, "read cache: no folder, left out");
                    None
                }
            }
        })
        .as_deref()
}

/// The cache of one source file.
pub(crate) struct Cache {
    /// The kept bytes, at their source offsets.
    file: std::fs::File,
    /// Handles to `file` for reading, one for each worker that reads, made
    /// when it first does. Reads through one synchronous handle wait for
    /// each other (the system holds the handle's lock for each), and the
    /// workers read nearly everything from here: in run av114str a read
    /// took 2.7 ms in the median while 20 workers streamed, at 80 MB/s.
    /// The source files have such handles for the same reason
    /// (`dstorage::Files`). `VICTORY_CACHE_HANDLES` (A/B) off: `file` alone.
    readers: Box<[OnceLock<Option<std::fs::File>>]>,
    ranges: Mutex<Ranges>,
    /// The log of the ranges, appended to.
    log: Mutex<std::fs::File>,
}

/// FNV-1a, 64 bits.
fn key(parts: &[&[u8]]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for &b in *part {
            h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
        h = (h ^ 0xff).wrapping_mul(0x100_0000_01b3);
    }
    h
}

impl Cache {
    /// The cache of `source`, which the title opened as `name`, if the cache
    /// is on and its files can be made.
    pub(crate) fn of(source: &std::fs::File, name: &str) -> Option<Arc<Cache>> {
        Cache::open_in(folder()?, source, name)
    }

    fn open_in(folder: &Path, source: &std::fs::File, name: &str) -> Option<Arc<Cache>> {
        let meta = source.metadata().ok()?;
        let written = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos() as u64);
        let k = key(&[name.to_lowercase().as_bytes(), &meta.len().to_le_bytes(), &written.to_le_bytes()]);
        let short: String = name
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(name)
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '_' { c } else { '_' })
            .collect();
        let base = format!("{short}-{k:016x}");
        let (bin, ranges_path) = (folder.join(format!("{base}.bin")), folder.join(format!("{base}.ranges")));
        match Cache::open_files(&bin, &ranges_path) {
            Ok(cache) => Some(Arc::new(cache)),
            Err(error) => {
                tracing::warn!(file = %bin.display(), %error, "read cache: a file could not be opened");
                None
            }
        }
    }

    fn open_files(bin: &Path, ranges_path: &Path) -> std::io::Result<Cache> {
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_WRITE_THROUGH;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(FILE_FLAG_WRITE_THROUGH)
            .open(bin)?;
        sparse(&file);
        let length = file.metadata()?.len();
        let mut log =
            std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(ranges_path)?;
        let mut bytes = Vec::new();
        log.read_to_end(&mut bytes)?;
        let mut ranges = Ranges::default();
        let mut kept = 0;
        for pair in bytes.chunks_exact(16) {
            let start = u64::from_le_bytes(pair[..8].try_into().unwrap_or_default());
            let end = u64::from_le_bytes(pair[8..].try_into().unwrap_or_default());
            // Not past what the file holds (a run that ended before its
            // bytes were in).
            kept += ranges.add(start, end.min(length));
        }
        if bytes.len() % 16 != 0 {
            // A record cut short: the log goes on from the whole ones.
            let whole = (bytes.len() / 16 * 16) as u64;
            log.set_len(whole)?;
        }
        log.seek(std::io::SeekFrom::End(0))?;
        KEPT.fetch_add(kept, Relaxed);
        let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
        let readers = (0..workers).map(|_| OnceLock::new()).collect();
        Ok(Cache { file, readers, ranges: Mutex::new(ranges), log: Mutex::new(log) })
    }

    /// Fills `out` from offset `at` if all of it is kept.
    pub(crate) fn read(&self, out: &mut [u8], at: u64) -> bool {
        let end = at + out.len() as u64;
        if out.is_empty() || !self.ranges.lock().unwrap_or_else(|e| e.into_inner()).holds(at, end) {
            HITS[1].fetch_add(1, Relaxed);
            return false;
        }
        let file = self.reader();
        let mut done = 0;
        while done < out.len() {
            match file.seek_read(&mut out[done..], at + done as u64) {
                Ok(0) | Err(_) => return false,
                Ok(n) => done += n,
            }
        }
        HITS[0].fetch_add(1, Relaxed);
        HITS[2].fetch_add(out.len() as u64, Relaxed);
        report();
        true
    }

    /// This thread's handle for reading ([`Cache::readers`]).
    fn reader(&self) -> &std::fs::File {
        #[cfg(all(windows, feature = "diagnostics"))]
        if victory_gpu::switched("VICTORY_CACHE_HANDLES") == Some(false) {
            return &self.file;
        }
        let n = super::dstorage::this_thread() % self.readers.len();
        self.readers[n].get_or_init(|| super::dstorage::reopen_shared(&self.file)).as_ref().unwrap_or(&self.file)
    }

    /// Keeps `bytes`, read from offset `at` of the source.
    pub(crate) fn keep(&self, bytes: &[u8], at: u64) {
        if bytes.is_empty() || KEPT.load(Relaxed) + bytes.len() as u64 > bound() {
            return;
        }
        let end = at + bytes.len() as u64;
        if self.ranges.lock().unwrap_or_else(|e| e.into_inner()).holds(at, end) {
            return;
        }
        let mut done = 0;
        while done < bytes.len() {
            match self.file.seek_write(&bytes[done..], at + done as u64) {
                Ok(0) | Err(_) => return,
                Ok(n) => done += n,
            }
        }
        let added = self.ranges.lock().unwrap_or_else(|e| e.into_inner()).add(at, end);
        KEPT.fetch_add(added, Relaxed);
        HITS[3].fetch_add(bytes.len() as u64, Relaxed);
        let mut record = [0; 16];
        record[..8].copy_from_slice(&at.to_le_bytes());
        record[8..].copy_from_slice(&end.to_le_bytes());
        let _ = self.log.lock().unwrap_or_else(|e| e.into_inner()).write_all(&record);
    }
}

/// Makes `file` sparse: what is not written takes no room.
fn sparse(file: &std::fs::File) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::IO::DeviceIoControl;
    const FSCTL_SET_SPARSE: u32 = 0x0009_00c4;
    let mut returned = 0;
    // SAFETY: a file we hold open; no buffers.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_SPARSE,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        tracing::warn!(error = %std::io::Error::last_os_error(), "read cache: a file could not be made sparse");
    }
}

/// Every 30 s, what the cache did.
fn report() {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let Ok(mut last) = LAST.try_lock() else {
        return;
    };
    let now = std::time::Instant::now();
    match *last {
        None => *last = Some(now),
        Some(at) if now.duration_since(at).as_secs() >= 30 => {
            *last = Some(now);
            let [hits, misses, read, kept_now] = [0, 1, 2, 3].map(|i| HITS[i].swap(0, Relaxed));
            tracing::info!(
                hits,
                misses,
                hit_mb = read / 1_000_000,
                kept_mb = kept_now / 1_000_000,
                kept_in_all_mb = KEPT.load(Relaxed) / 1_000_000,
                "read cache: the last 30 s"
            );
        }
        Some(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_merge_and_hold() {
        let mut r = Ranges::default();
        assert_eq!(r.add(10, 20), 10);
        assert_eq!(r.add(30, 40), 10);
        assert!(r.holds(10, 20) && r.holds(12, 18) && !r.holds(15, 25) && !r.holds(0, 5));
        assert_eq!(r.add(15, 35), 10, "only the gap is new");
        assert!(r.holds(10, 40));
        assert_eq!(r.0.len(), 1);
        assert_eq!(r.add(40, 50), 10, "touching joins");
        assert_eq!(r.0.len(), 1);
        assert_eq!(r.add(0, 100), 60);
        assert_eq!(r.0.iter().collect::<Vec<_>>(), [(&0, &100)]);
        assert_eq!(r.add(5, 5), 0);
    }

    fn source(dir: &Path, bytes: &[u8]) -> std::fs::File {
        let path = dir.join("levels.rpf");
        std::fs::write(&path, bytes).unwrap();
        std::fs::File::open(path).unwrap()
    }

    #[test]
    fn keeps_and_serves_across_opens() {
        let dir = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..200_000u32).map(|i| (i * 7) as u8).collect();
        let src = source(dir.path(), &data);
        let folder = dir.path().join("cache");
        std::fs::create_dir_all(&folder).unwrap();
        let cache = Cache::open_in(&folder, &src, "G:\\levels.rpf").unwrap();
        let mut out = vec![0; 1000];
        assert!(!cache.read(&mut out, 150_000), "nothing kept yet");
        cache.keep(&data[150_000..151_000], 150_000);
        assert!(cache.read(&mut out, 150_000));
        assert_eq!(out, data[150_000..151_000]);
        let mut part = vec![0; 100];
        assert!(cache.read(&mut part, 150_500));
        assert_eq!(part, data[150_500..150_600]);
        assert!(!cache.read(&mut out, 150_500), "partly kept is not kept");
        drop(cache);
        // Another run: the same file, the same key.
        let again = Cache::open_in(&folder, &src, "G:\\levels.rpf").unwrap();
        let mut out = vec![0; 1000];
        assert!(again.read(&mut out, 150_000));
        assert_eq!(out, data[150_000..151_000]);
        // A file of another size is another file.
        let other = source(dir.path(), &data[..100_000]);
        let fresh = Cache::open_in(&folder, &other, "G:\\levels.rpf").unwrap();
        assert!(!fresh.read(&mut out, 150_000));
    }

    #[test]
    fn a_cut_log_keeps_its_whole_records() {
        let dir = tempfile::tempdir().unwrap();
        let data = vec![9u8; 10_000];
        let src = source(dir.path(), &data);
        let folder = dir.path().join("cache");
        std::fs::create_dir_all(&folder).unwrap();
        let cache = Cache::open_in(&folder, &src, "G:\\x.rpf").unwrap();
        cache.keep(&data[100..200], 100);
        drop(cache);
        let log = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().is_some_and(|e| e == "ranges"))
            .unwrap();
        let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        f.write_all(&[1, 2, 3]).unwrap();
        drop(f);
        let again = Cache::open_in(&folder, &src, "G:\\x.rpf").unwrap();
        let mut out = vec![0; 100];
        assert!(again.read(&mut out, 100));
        assert_eq!(std::fs::metadata(&log).unwrap().len(), 16);
    }
}
