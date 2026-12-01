//! Replace original and the way back (spec, "Saving and recovery").
//!
//! Before Westlight writes over a picture, a recovery provider keeps the
//! original. [`Recovery`] is the interface; [`Store`] is Westlight's own
//! store, used standalone and until the Rewind service exists. Rewind will be
//! a second provider, and can import this store's records.
//!
//! The store is `$XDG_DATA_HOME/westlight/originals/` (mode 0700). Each
//! original is two files, both mode 0600: the original's bytes as
//! `<id>.<ext>`, and its record as `<id>.json`:
//!
//! ```json
//! {
//!   "format": "westlight-original",
//!   "version": 1,
//!   "id": "1764582000-123456789-4242",
//!   "app": "org.fellowship.Westlight",
//!   "path": "/home/chris/Pictures/IMG_1.jpg",
//!   "file": "1764582000-123456789-4242.jpg",
//!   "captured": 1764582000,
//!   "state": "kept",
//!   "before": { "size": 812345, "sha256": "…" },
//!   "after": { "size": 790111, "sha256": "…" },
//!   "mode": 420,
//!   "modified": 1764500000
//! }
//! ```
//!
//! `state` is `capturing` from the moment the original is kept until the
//! replacement is written and read back, then `kept`. A record still
//! `capturing` on the next start is put right (spec, "Crash recovery"):
//! if the file is still the original, nothing was replaced and the record
//! goes; otherwise the replacement happened and the record is kept.

use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const FORMAT: &str = "westlight-original";
pub const VERSION: u32 = 1;
const APP: &str = "org.fellowship.Westlight";
/// Room left on the disk beyond the copy itself.
const MARGIN: u64 = 16 * 1024 * 1024;
const DAY: u64 = 24 * 60 * 60;

/// A file's size and SHA-256: what it was when opened, before and after a
/// replacement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub size: u64,
    pub sha256: String,
}

impl Stamp {
    pub fn of(bytes: &[u8]) -> Stamp {
        let digest = Sha256::digest(bytes);
        let mut hex = String::with_capacity(64);
        for b in digest {
            hex.push_str(&format!("{b:02x}"));
        }
        Stamp { size: bytes.len() as u64, sha256: hex }
    }

    pub fn of_file(path: &Path) -> Result<Stamp, String> {
        std::fs::read(path).map(|b| Stamp::of(&b)).map_err(|e| format!("\u{201c}{}\u{201d} couldn't be read: {e}", name_of(path)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Capturing,
    Kept,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub format: String,
    pub version: u32,
    pub id: String,
    pub app: String,
    pub path: PathBuf,
    pub file: String,
    /// Seconds since 1970.
    pub captured: u64,
    pub state: State,
    pub before: Stamp,
    pub after: Option<Stamp>,
    pub mode: u32,
    pub modified: u64,
}

/// How long and how much the store keeps (Chris, 2026-11-30: 30 days and
/// 2 GB, both settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub days: u64,
    pub bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { days: 30, bytes: 2 * 1024 * 1024 * 1024 }
    }
}

/// What the store holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    pub count: usize,
    pub bytes: u64,
    /// The last original of a file, past the days kept: removed only when
    /// asked (spec: never without warning).
    pub overdue: usize,
}

/// Where a restored original went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Restored {
    /// Over the file, which was still the one Westlight wrote (or gone).
    InPlace(PathBuf),
    /// The file had changed since, so the original was put beside it.
    Beside(PathBuf),
}

/// A recovery provider (spec, "Recovery providers"): keeps an original
/// before a replacement, and gives it back.
pub trait Recovery {
    /// Room for an original of `size` bytes, or why not.
    fn room_for(&self, size: u64) -> Result<(), String>;
    /// Keep `bytes`, the original of `path`, before it is replaced.
    fn capture(&self, path: &Path, bytes: &[u8], mode: u32, modified: u64) -> Result<Record, String>;
    /// The replacement is written and read back: `after` is what it is.
    fn kept(&self, record: &Record, after: Stamp) -> Result<Record, String>;
    /// The replacement didn't happen: let the original go.
    fn abandon(&self, record: &Record);
    /// The originals kept of `path`, newest first.
    fn originals(&self, path: &Path) -> Vec<Record>;
    fn restore(&self, id: &str) -> Result<Restored, String>;
}

/// Westlight's own store.
#[derive(Debug, Clone)]
pub struct Store {
    pub dir: PathBuf,
    pub limits: Limits,
}

/// `$XDG_DATA_HOME/westlight/originals`.
pub fn default_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|d| d.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .map(|d| d.join("westlight/originals"))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Write a private file whole: a hidden file synced, then renamed.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_file_name(format!(".{}.part", name_of(path)));
    let written = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if written.is_err() {
        // A full disk leaves no part-written file taking the space.
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Free bytes on the disk holding `dir`.
fn free_space(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid C string and `st` a valid statvfs to fill.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    Some(st.f_bavail as u64 * st.f_frsize as u64)
}

/// Whether this process may write `path`.
fn may_write(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
    // SAFETY: `c` is a valid C string.
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

impl Store {
    pub fn new(dir: PathBuf, limits: Limits) -> Store {
        Store { dir, limits }
    }

    fn ensure(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("Westlight's store of originals couldn't be made: {e}"))?;
        let _ = std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o700));
        Ok(())
    }

    fn record_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn save_record(&self, r: &Record) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(r).map_err(|e| e.to_string())?;
        write_private(&self.record_path(&r.id), &text).map_err(|e| format!("Westlight couldn't note the original it kept: {e}"))
    }

    /// Every record in the store, oldest first.
    pub fn records(&self) -> Vec<Record> {
        let Ok(dir) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut found: Vec<Record> = dir
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".json") && !e.file_name().to_string_lossy().starts_with('.'))
            .filter_map(|e| std::fs::read(e.path()).ok())
            .filter_map(|b| serde_json::from_slice::<Record>(&b).ok())
            .filter(|r| r.format == FORMAT && r.version <= VERSION)
            .collect();
        found.sort_by(|a, b| (a.captured, &a.id).cmp(&(b.captured, &b.id)));
        found
    }

    fn remove(&self, r: &Record) {
        let _ = std::fs::remove_file(self.dir.join(&r.file));
        let _ = std::fs::remove_file(self.record_path(&r.id));
    }

    /// Whether `r` is the newest original of its file.
    fn latest(records: &[Record], r: &Record) -> bool {
        !records.iter().any(|o| o.path == r.path && (o.captured, &o.id) > (r.captured, &r.id))
    }

    /// Put right what a crash left (records still capturing), then let go
    /// of originals past the limits that aren't the last of their file.
    pub fn tidy(&self, now: u64) -> Usage {
        for r in self.records().into_iter().filter(|r| r.state == State::Capturing) {
            match Stamp::of_file(&r.path) {
                // Still the original: nothing was replaced.
                Ok(s) if s == r.before => self.remove(&r),
                Ok(s) => {
                    let _ = self.save_record(&Record { state: State::Kept, after: Some(s), ..r });
                }
                Err(_) => {
                    let _ = self.save_record(&Record { state: State::Kept, after: None, ..r });
                }
            }
        }
        let mut records = self.records();
        let old = |r: &Record| now.saturating_sub(r.captured) > self.limits.days * DAY;
        for r in records.clone() {
            if old(&r) && !Self::latest(&records, &r) {
                self.remove(&r);
            }
        }
        records = self.records();
        self.shrink(&mut records, 0);
        self.usage_of(&records, now)
    }

    /// Let go of the oldest originals that aren't the last of their file
    /// until `extra` more bytes fit.
    fn shrink(&self, records: &mut Vec<Record>, extra: u64) {
        loop {
            let total: u64 = records.iter().map(|r| r.before.size).sum();
            if total + extra <= self.limits.bytes {
                return;
            }
            let Some(i) = (0..records.len()).find(|i| !Self::latest(records, &records[*i])) else { return };
            let r = records.remove(i);
            self.remove(&r);
        }
    }

    fn usage_of(&self, records: &[Record], now: u64) -> Usage {
        Usage {
            count: records.len(),
            bytes: records.iter().map(|r| r.before.size).sum(),
            overdue: records.iter().filter(|r| now.saturating_sub(r.captured) > self.limits.days * DAY && Self::latest(records, r)).count(),
        }
    }

    pub fn usage(&self) -> Usage {
        self.usage_of(&self.records(), now())
    }

    /// Remove the last originals past the days kept: asked for in
    /// Preferences, after a warning.
    pub fn remove_overdue(&self, now: u64) -> usize {
        let records = self.records();
        let gone: Vec<&Record> =
            records.iter().filter(|r| now.saturating_sub(r.captured) > self.limits.days * DAY && Self::latest(&records, r)).collect();
        for r in &gone {
            self.remove(r);
        }
        gone.len()
    }

    /// The name beside `path` for a restored original: "name (original).ext",
    /// then "(original 2)" and on.
    fn beside(path: &Path) -> PathBuf {
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        (1..)
            .map(|n| {
                let tag = if n == 1 { "original".to_string() } else { format!("original {n}") };
                path.with_file_name(format!("{stem} ({tag}){ext}"))
            })
            .find(|p| p.symlink_metadata().is_err())
            .expect("a free name")
    }
}

impl Recovery for Store {
    fn room_for(&self, size: u64) -> Result<(), String> {
        if size > self.limits.bytes {
            return Err(format!(
                "The picture is larger than Westlight's store of originals ({}), so its original can't be kept. Raise the limit in Preferences, or save a copy.",
                size_words(self.limits.bytes)
            ));
        }
        let mut records = self.records();
        self.shrink(&mut records, size);
        let total: u64 = records.iter().map(|r| r.before.size).sum();
        if total + size > self.limits.bytes {
            return Err(format!(
                "Westlight's store of originals is full ({} of {}). Remove old originals or raise the limit in Preferences, or save a copy.",
                size_words(total),
                size_words(self.limits.bytes)
            ));
        }
        self.ensure()?;
        match free_space(&self.dir) {
            Some(free) if free < size + MARGIN => Err("There isn't room on the disk to keep the original first, so it isn't replaced. Save a copy elsewhere, or make room.".into()),
            _ => Ok(()),
        }
    }

    fn capture(&self, path: &Path, bytes: &[u8], mode: u32, modified: u64) -> Result<Record, String> {
        self.room_for(bytes.len() as u64)?;
        let when = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let id = format!("{}-{:09}-{}", when.as_secs(), when.subsec_nanos(), std::process::id());
        let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let record = Record {
            format: FORMAT.into(),
            version: VERSION,
            id: id.clone(),
            app: APP.into(),
            path: path.to_path_buf(),
            file: format!("{id}{ext}"),
            captured: when.as_secs(),
            state: State::Capturing,
            before: Stamp::of(bytes),
            after: None,
            mode,
            modified,
        };
        write_private(&self.dir.join(&record.file), bytes).map_err(|e| {
            let _ = std::fs::remove_file(self.dir.join(&record.file));
            match e.kind() {
                std::io::ErrorKind::StorageFull => "There isn't room on the disk to keep the original first, so it isn't replaced.".to_string(),
                _ => format!("The original couldn't be kept first ({e}), so it isn't replaced."),
            }
        })?;
        if let Err(why) = self.save_record(&record) {
            let _ = std::fs::remove_file(self.dir.join(&record.file));
            return Err(why);
        }
        // Synced into the folder before the original is touched.
        if let Ok(d) = std::fs::File::open(&self.dir) {
            let _ = d.sync_all();
        }
        Ok(record)
    }

    fn kept(&self, record: &Record, after: Stamp) -> Result<Record, String> {
        let r = Record { state: State::Kept, after: Some(after), ..record.clone() };
        self.save_record(&r)?;
        Ok(r)
    }

    fn abandon(&self, record: &Record) {
        self.remove(record);
    }

    fn originals(&self, path: &Path) -> Vec<Record> {
        let mut found: Vec<Record> = self.records().into_iter().filter(|r| r.path == path && r.state == State::Kept).collect();
        found.reverse();
        found
    }

    fn restore(&self, id: &str) -> Result<Restored, String> {
        let record: Record = std::fs::read(self.record_path(id))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or("That original is no longer in Westlight's store.")?;
        let bytes = std::fs::read(self.dir.join(&record.file)).map_err(|e| format!("The original couldn't be read from Westlight's store: {e}"))?;
        if Stamp::of(&bytes) != record.before {
            return Err("The original in Westlight's store is damaged, so it isn't put back.".into());
        }
        let now = Stamp::of_file(&record.path).ok();
        let restored = match now {
            // Still what Westlight wrote, or gone: put the original back.
            Some(s) if Some(&s) == record.after.as_ref() => {
                crate::save::write_replacing(&record.path, &bytes, record.mode)?;
                Restored::InPlace(record.path.clone())
            }
            None => {
                crate::save::write_replacing(&record.path, &bytes, record.mode)?;
                Restored::InPlace(record.path.clone())
            }
            // Changed since: never over someone's newer work.
            Some(_) => {
                let to = Self::beside(&record.path);
                crate::save::write_new_with_mode(&to, &bytes, record.mode)?;
                Restored::Beside(to)
            }
        };
        self.remove(&record);
        Ok(restored)
    }
}

/// "340 MB", "2 GB": binary units, as the limits are set.
pub fn size_words(bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * MB;
    if bytes >= GB && bytes.is_multiple_of(GB) {
        format!("{} GB", bytes / GB)
    } else if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else {
        format!("{} MB", bytes.div_ceil(MB))
    }
}

/// Why `path` can't be replaced now, if it can't: it changed since it was
/// opened (`opened`), Westlight may not write it or its folder, or the
/// original can't be kept first.
pub fn check(store: &dyn Recovery, path: &Path, opened: &Stamp) -> Result<(), String> {
    let name = name_of(path);
    let now = Stamp::of_file(path)?;
    if now != *opened {
        return Err(format!("\u{201c}{name}\u{201d} has changed on disk since Westlight opened it, so it isn't replaced. Save a copy instead."));
    }
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if !may_write(path) || !may_write(dir) {
        return Err(format!("Westlight isn't allowed to change \u{201c}{name}\u{201d}. Save a copy instead."));
    }
    store.room_for(now.size)
}

/// Replace `path` with `bytes` (spec, "Replace original"): check it is
/// still the file opened, keep the original first, write the new file
/// whole with the original's permissions, read it back, and note it.
/// Whatever fails, the file is either the original or the complete
/// replacement with its original kept.
pub fn replace(store: &dyn Recovery, path: &Path, opened: &Stamp, bytes: &[u8]) -> Result<Record, String> {
    let name = name_of(path);
    let original = std::fs::read(path).map_err(|e| format!("\u{201c}{name}\u{201d} couldn't be read: {e}"))?;
    if Stamp::of(&original) != *opened {
        return Err(format!("\u{201c}{name}\u{201d} has changed on disk since Westlight opened it, so it isn't replaced. Save a copy instead."));
    }
    let meta = std::fs::metadata(path).map_err(|e| format!("\u{201c}{name}\u{201d} couldn't be read: {e}"))?;
    let mode = meta.permissions().mode() & 0o7777;
    let modified = meta.modified().ok().and_then(|m| m.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    let record = store.capture(path, &original, mode, modified)?;
    if let Err(why) = crate::save::write_replacing(path, bytes, mode) {
        store.abandon(&record);
        return Err(why);
    }
    if crate::decode::source(path).is_err() {
        let back = crate::save::write_replacing(path, &original, mode);
        return match back {
            Ok(()) => {
                store.abandon(&record);
                Err(format!("The new \u{201c}{name}\u{201d} couldn't be read back, so the original was put back."))
            }
            Err(_) => {
                let _ = store.kept(&record, Stamp::of(bytes));
                Err(format!("The new \u{201c}{name}\u{201d} couldn't be read back; its original is kept in Westlight's store, to restore from Properties."))
            }
        };
    }
    // The picture is replaced and its original kept; if the note can't be
    // brought up to date (the store's disk filled meanwhile), the start
    // after puts it right, as after a crash, so this still counts as done.
    let after = Stamp::of(bytes);
    Ok(store.kept(&record, after.clone()).unwrap_or(Record { state: State::Kept, after: Some(after), ..record }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("westlight-recovery-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn png(colour: [u8; 3]) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(4, 3, image::Rgb(colour));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn setup(name: &str) -> (PathBuf, Store, PathBuf) {
        let d = scratch(name);
        let store = Store::new(d.join("originals"), Limits::default());
        let pic = d.join("pic.png");
        std::fs::write(&pic, png([200, 0, 0])).unwrap();
        std::fs::set_permissions(&pic, std::fs::Permissions::from_mode(0o640)).unwrap();
        (d, store, pic)
    }

    #[test]
    fn replacing_keeps_the_original_first_and_restore_puts_it_back() {
        let (_d, store, pic) = setup("roundtrip");
        let before = std::fs::read(&pic).unwrap();
        let opened = Stamp::of(&before);
        check(&store, &pic, &opened).unwrap();
        let new = png([0, 0, 200]);
        let record = replace(&store, &pic, &opened, &new).unwrap();
        assert_eq!(std::fs::read(&pic).unwrap(), new);
        assert_eq!(std::fs::metadata(&pic).unwrap().permissions().mode() & 0o777, 0o640, "the permissions stay");
        // Private, and noted in the versioned format.
        assert_eq!(std::fs::metadata(&store.dir).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(std::fs::metadata(store.dir.join(&record.file)).unwrap().permissions().mode() & 0o777, 0o600);
        let text = std::fs::read_to_string(store.dir.join(format!("{}.json", record.id))).unwrap();
        assert!(text.contains("\"format\": \"westlight-original\"") && text.contains("\"state\": \"kept\""), "{text}");
        assert_eq!(store.originals(&pic).len(), 1);
        // Restored over the file Westlight wrote.
        assert_eq!(store.restore(&record.id).unwrap(), Restored::InPlace(pic.clone()));
        assert_eq!(std::fs::read(&pic).unwrap(), before);
        assert!(store.originals(&pic).is_empty());
    }

    #[test]
    fn a_file_changed_since_is_neither_replaced_nor_restored_over() {
        let (_d, store, pic) = setup("changed");
        let opened = Stamp::of_file(&pic).unwrap();
        std::fs::write(&pic, png([1, 2, 3])).unwrap();
        assert!(check(&store, &pic, &opened).unwrap_err().contains("changed on disk"));
        assert!(replace(&store, &pic, &opened, &png([9, 9, 9])).is_err());
        assert!(store.records().is_empty(), "nothing kept for a replacement that didn't happen");
        // Replaced, then changed by someone else: the original goes beside.
        let opened = Stamp::of_file(&pic).unwrap();
        let record = replace(&store, &pic, &opened, &png([0, 200, 0])).unwrap();
        let theirs = png([5, 5, 5]);
        std::fs::write(&pic, &theirs).unwrap();
        let beside = pic.with_file_name("pic (original).png");
        assert_eq!(store.restore(&record.id).unwrap(), Restored::Beside(beside.clone()));
        assert_eq!(std::fs::read(&pic).unwrap(), theirs, "their work stays");
        assert_eq!(Stamp::of_file(&beside).unwrap(), record.before);
    }

    #[test]
    fn a_replacement_that_cant_be_read_back_puts_the_original_back() {
        let (_d, store, pic) = setup("unreadable");
        let before = std::fs::read(&pic).unwrap();
        let err = replace(&store, &pic, &Stamp::of(&before), b"not a picture").unwrap_err();
        assert!(err.contains("put back"), "{err}");
        assert_eq!(std::fs::read(&pic).unwrap(), before);
        assert!(store.records().is_empty());
    }

    /// A picture of `kib` KiB that decodes (noise, so PNG can't shrink it).
    fn png_of(kib: usize, seed: u32) -> Vec<u8> {
        let side = ((kib * 1024 / 3) as f64).sqrt() as u32 + 1;
        let mut x = seed.wrapping_mul(2654435761).max(1);
        let img = image::RgbImage::from_fn(side, side, |_, _| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            image::Rgb([x as u8, (x >> 8) as u8, (x >> 16) as u8])
        });
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn a_full_disk_while_replacing_leaves_the_original_and_keeps_nothing() {
        crate::smalldisk::with_small_disks("recovery::tests::a_full_disk_while_replacing_leaves_the_original_and_keeps_nothing", &[512], |disks| {
            let d = &disks[0];
            let store = Store::new(scratch("fulldisk-replace").join("originals"), Limits::default());
            let pic = d.join("pic.png");
            let before = png_of(100, 1);
            std::fs::write(&pic, &before).unwrap();
            let opened = Stamp::of(&before);
            crate::smalldisk::fill(d, "filler");
            let err = replace(&store, &pic, &opened, &png_of(200, 2)).unwrap_err();
            assert!(err.contains("isn't room on the disk"), "{err}");
            assert_eq!(std::fs::read(&pic).unwrap(), before, "the original is as it was");
            assert_eq!(crate::smalldisk::names(d), ["filler", "pic.png"], "nothing half-written beside it");
            assert!(store.records().is_empty(), "no original kept for a replacement that didn't happen");
            assert!(crate::smalldisk::names(&store.dir).is_empty(), "and no copy of it left in the store");
        });
    }

    #[test]
    fn a_full_disk_while_restoring_leaves_the_replacement_and_its_original() {
        crate::smalldisk::with_small_disks("recovery::tests::a_full_disk_while_restoring_leaves_the_replacement_and_its_original", &[512], |disks| {
            let d = &disks[0];
            let store = Store::new(scratch("fulldisk-restore").join("originals"), Limits::default());
            let pic = d.join("pic.png");
            let before = png_of(150, 3);
            std::fs::write(&pic, &before).unwrap();
            let smaller = png_of(20, 4);
            let record = replace(&store, &pic, &Stamp::of(&before), &smaller).unwrap();
            crate::smalldisk::fill(d, "filler");
            let err = store.restore(&record.id).unwrap_err();
            assert!(err.contains("isn't room on the disk"), "{err}");
            assert_eq!(std::fs::read(&pic).unwrap(), smaller, "the replacement stays whole");
            assert_eq!(crate::smalldisk::names(d), ["filler", "pic.png"]);
            assert_eq!(store.originals(&pic).len(), 1, "the original is still kept");
            // With room again, it goes back.
            std::fs::remove_file(d.join("filler")).unwrap();
            assert_eq!(store.restore(&record.id).unwrap(), Restored::InPlace(pic.clone()));
            assert_eq!(std::fs::read(&pic).unwrap(), before);
        });
    }

    #[test]
    fn a_full_store_disk_refuses_before_the_picture_is_touched() {
        crate::smalldisk::with_small_disks("recovery::tests::a_full_store_disk_refuses_before_the_picture_is_touched", &[256], |disks| {
            let store = Store::new(disks[0].join("originals"), Limits::default());
            let d = scratch("fulldisk-store");
            let pic = d.join("pic.png");
            let before = png_of(30, 5);
            std::fs::write(&pic, &before).unwrap();
            let opened = Stamp::of(&before);
            crate::smalldisk::fill(&disks[0], "filler");
            let err = check(&store, &pic, &opened).unwrap_err();
            assert!(err.contains("isn't room on the disk to keep the original"), "{err}");
            assert!(replace(&store, &pic, &opened, &png_of(30, 6)).is_err());
            assert_eq!(std::fs::read(&pic).unwrap(), before);
            assert!(crate::smalldisk::names(&store.dir).is_empty(), "nothing part-written in the store");
        });
    }

    /// The store, except that the note after replacing can't be written.
    struct NoteFails(Store);

    impl Recovery for NoteFails {
        fn room_for(&self, size: u64) -> Result<(), String> {
            self.0.room_for(size)
        }
        fn capture(&self, path: &Path, bytes: &[u8], mode: u32, modified: u64) -> Result<Record, String> {
            self.0.capture(path, bytes, mode, modified)
        }
        fn kept(&self, _: &Record, _: Stamp) -> Result<Record, String> {
            Err("No space left on device".into())
        }
        fn abandon(&self, record: &Record) {
            self.0.abandon(record)
        }
        fn originals(&self, path: &Path) -> Vec<Record> {
            self.0.originals(path)
        }
        fn restore(&self, id: &str) -> Result<Restored, String> {
            self.0.restore(id)
        }
    }

    #[test]
    fn a_replacement_whose_note_cant_be_written_still_counts_and_is_put_right() {
        let (_d, store, pic) = setup("note-fails");
        let before = std::fs::read(&pic).unwrap();
        let new = png([0, 9, 0]);
        let failing = NoteFails(Store::new(store.dir.clone(), Limits::default()));
        let record = replace(&failing, &pic, &Stamp::of(&before), &new).unwrap();
        assert_eq!(record.state, State::Kept, "the replacement happened, so it isn't reported as failed");
        assert_eq!(std::fs::read(&pic).unwrap(), new);
        // The next start notes it kept, and Restore puts the original back.
        store.tidy(now());
        assert_eq!(store.originals(&pic).len(), 1);
        assert_eq!(store.restore(&record.id).unwrap(), Restored::InPlace(pic.clone()));
        assert_eq!(std::fs::read(&pic).unwrap(), before);
    }

    #[test]
    fn a_crash_mid_replacement_is_put_right_on_the_next_start() {
        let (_d, store, pic) = setup("crash");
        let before = std::fs::read(&pic).unwrap();
        // Kept, then a crash before writing: the file is still the original.
        store.capture(&pic, &before, 0o644, 0).unwrap();
        store.tidy(now());
        assert!(store.records().is_empty());
        // Kept, written, then a crash before noting it: the record stays.
        store.capture(&pic, &before, 0o644, 0).unwrap();
        std::fs::write(&pic, png([0, 0, 1])).unwrap();
        store.tidy(now());
        let r = store.records();
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].state, r[0].after.clone()), (State::Kept, Some(Stamp::of_file(&pic).unwrap())));
    }

    #[test]
    fn old_and_extra_originals_go_but_never_the_last_of_a_file_unasked() {
        let (d, mut store, pic) = setup("limits");
        let other = d.join("other.png");
        std::fs::write(&other, png([7, 7, 7])).unwrap();
        let size = std::fs::metadata(&pic).unwrap().len();
        let mut ids = Vec::new();
        for _ in 0..3 {
            let opened = Stamp::of_file(&pic).unwrap();
            ids.push(replace(&store, &pic, &opened, &png([ids.len() as u8, 0, 0])).unwrap().id);
        }
        let opened = Stamp::of_file(&other).unwrap();
        replace(&store, &other, &opened, &png([8, 8, 8])).unwrap();
        // Forty days on: the two older originals of pic go; the last of
        // each file stays, counted as overdue.
        let later = now() + 40 * DAY;
        let usage = store.tidy(later);
        assert_eq!((usage.count, usage.overdue), (2, 2));
        assert_eq!(store.originals(&pic)[0].id, ids[2]);
        // Too little room for another: full, and says so.
        store.limits.bytes = size * 2;
        let err = store.room_for(size).unwrap_err();
        assert!(err.contains("full"), "{err}");
        // Removing the overdue ones, when asked, makes room.
        assert_eq!(store.remove_overdue(later), 2);
        store.room_for(size).unwrap();
    }

    #[test]
    fn sizes_read_plainly() {
        assert_eq!(size_words(2 * 1024 * 1024 * 1024), "2 GB");
        assert_eq!(size_words(340 * 1024 * 1024), "340 MB");
        assert_eq!(size_words(1), "1 MB");
    }
}
