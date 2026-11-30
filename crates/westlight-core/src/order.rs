//! The order of a folder's images, the same as Strider's (spec, "Navigation
//! order"): its sort keys, folders' remembered direction, natural names, and
//! the hidden-file rule. Westlight lists only images, so Strider's
//! folders-first rule never comes into it.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::format::Format;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Type,
    Modified,
}

impl SortKey {
    /// Strider's name for the key in its saved settings.
    pub fn from_strider(name: &str) -> Option<SortKey> {
        Some(match name {
            "Name" => SortKey::Name,
            "Size" => SortKey::Size,
            "Type" => SortKey::Type,
            "Modified" => SortKey::Modified,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Order {
    pub key: SortKey,
    pub reverse: bool,
    pub show_hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub format: Format,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl Entry {
    pub fn read(path: &Path) -> Option<Entry> {
        let format = Format::of(path)?;
        let name = path.file_name()?.to_string_lossy().into_owned();
        let meta = std::fs::metadata(path).ok();
        Some(Entry {
            path: path.to_path_buf(),
            name,
            format,
            size: meta.as_ref().map_or(0, |m| m.len()),
            modified: meta.and_then(|m| m.modified().ok()),
        })
    }
}

pub fn compare(a: &Entry, b: &Entry, key: SortKey) -> Ordering {
    let names = || natural_order::natural(&a.name, &b.name);
    match key {
        SortKey::Name => names(),
        SortKey::Size => a.size.cmp(&b.size).then_with(names),
        SortKey::Type => a.format.description().cmp(b.format.description()).then_with(names),
        SortKey::Modified => a.modified.cmp(&b.modified).then_with(names),
    }
}

pub fn sort(entries: &mut [Entry], order: Order) {
    entries.sort_by(|a, b| {
        let by_key = compare(a, b, order.key);
        if order.reverse { by_key.reverse() } else { by_key }
    });
}

/// The images in `dir`, in `order`. A hidden image is listed only when
/// hidden files are shown or it is the one being opened (`opened`).
pub fn list_folder(dir: &Path, order: Order, opened: Option<&Path>) -> std::io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for item in std::fs::read_dir(dir)? {
        let Ok(item) = item else { continue };
        let path = item.path();
        let hidden = item.file_name().to_string_lossy().starts_with('.');
        if hidden && !order.show_hidden && opened != Some(path.as_path()) {
            continue;
        }
        // Follow links, as Strider does; skip folders named like images.
        if !path.is_file() {
            continue;
        }
        if let Some(entry) = Entry::read(&path) {
            entries.push(entry);
        }
    }
    sort(&mut entries, order);
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn entry(name: &str, size: u64, secs: u64) -> Entry {
        Entry {
            path: PathBuf::from(name),
            name: name.into(),
            format: Format::of(Path::new(name)).unwrap(),
            size,
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs)),
        }
    }

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn each_key_and_direction_matches_strider() {
        let all = vec![entry("b10.png", 5, 1), entry("B2.jpg", 9, 3), entry("a.gif", 5, 2)];
        let mut e = all.clone();
        sort(&mut e, Order::default());
        assert_eq!(names(&e), ["a.gif", "B2.jpg", "b10.png"]);
        sort(&mut e, Order { reverse: true, ..Order::default() });
        assert_eq!(names(&e), ["b10.png", "B2.jpg", "a.gif"]);
        sort(&mut e, Order { key: SortKey::Size, ..Order::default() });
        assert_eq!(names(&e), ["a.gif", "b10.png", "B2.jpg"]);
        sort(&mut e, Order { key: SortKey::Type, ..Order::default() });
        assert_eq!(names(&e), ["a.gif", "B2.jpg", "b10.png"]);
        sort(&mut e, Order { key: SortKey::Modified, ..Order::default() });
        assert_eq!(names(&e), ["b10.png", "a.gif", "B2.jpg"]);
    }

    #[test]
    fn a_folder_lists_only_images_and_hides_dot_files_unless_opened() {
        let dir = std::env::temp_dir().join(format!("westlight-order-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub.png")).unwrap();
        for name in ["img10.png", "img9.JPG", ".secret.png", "notes.txt"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let listed = list_folder(&dir, Order::default(), None).unwrap();
        assert_eq!(names(&listed), ["img9.JPG", "img10.png"]);
        let hidden = dir.join(".secret.png");
        let listed = list_folder(&dir, Order::default(), Some(&hidden)).unwrap();
        assert_eq!(names(&listed), ["img9.JPG", "img10.png", ".secret.png"]);
        let listed = list_folder(&dir, Order { show_hidden: true, ..Order::default() }, None).unwrap();
        assert_eq!(listed.len(), 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
