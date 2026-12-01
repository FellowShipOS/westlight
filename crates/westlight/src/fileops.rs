//! Renaming a picture and changing who may read or change it, from
//! Properties (what Ristretto gets from the file manager's dialog).

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use westlight_core::Format;

/// Rename within the same folder. Refuses a name that is empty, has a
/// slash, is taken, or would stop the file being a picture Westlight knows.
pub fn rename(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    let name = new_name.trim();
    if name.is_empty() || name == "." || name == ".." {
        return Err("Type a name for the picture.".into());
    }
    if name.contains('/') {
        return Err("A name can't contain \u{201c}/\u{201d}.".into());
    }
    let target = path.with_file_name(name);
    if target == path {
        return Ok(target);
    }
    if Format::of(&target).is_none() {
        let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        return Err(format!("Keep the picture's ending ({ext}) so it still opens as a picture."));
    }
    // Same name in another case is a rename on case-folding disks, so
    // only a different file counts as taken.
    if target.symlink_metadata().is_ok() && !same_file(path, &target) {
        return Err(format!("There is already a file called \u{201c}{name}\u{201d} here."));
    }
    std::fs::rename(path, &target).map_err(|e| format!("\u{201c}{}\u{201d} couldn't be renamed: {e}", file_name(path)))?;
    Ok(target)
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino(),
        _ => false,
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    Owner,
    Group,
    Others,
}

impl Who {
    pub const ALL: [Who; 3] = [Who::Owner, Who::Group, Who::Others];

    fn shift(self) -> u32 {
        match self {
            Who::Owner => 6,
            Who::Group => 3,
            Who::Others => 0,
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Who::Owner => "Owner",
            Who::Group => "Group",
            Who::Others => "Others",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    None,
    Read,
    ReadWrite,
}

impl Access {
    pub const ALL: [Access; 3] = [Access::None, Access::Read, Access::ReadWrite];

    pub fn words(self) -> &'static str {
        match self {
            Access::None => "None",
            Access::Read => "Read",
            Access::ReadWrite => "Read and change",
        }
    }
}

pub fn access(mode: u32, who: Who) -> Access {
    let bits = (mode >> who.shift()) & 0o6;
    match (bits & 0o4 != 0, bits & 0o2 != 0) {
        (true, true) => Access::ReadWrite,
        (true, false) => Access::Read,
        // Write without read can't be shown as one of three; it reads as
        // "None", and choosing any option replaces it.
        _ => Access::None,
    }
}

/// The mode with one person's read and write bits set, the rest kept.
pub fn with_access(mode: u32, who: Who, to: Access) -> u32 {
    let bits = match to {
        Access::None => 0,
        Access::Read => 0o4,
        Access::ReadWrite => 0o6,
    };
    (mode & !(0o6 << who.shift())) | (bits << who.shift())
}

/// The file's permission bits, and whether it belongs to the person
/// running Westlight (only they, or root, may change them).
pub fn read(path: &Path) -> Option<(u32, bool)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.mode() & 0o7777, meta.uid() == unsafe { libc::getuid() }))
}

pub fn set_access(path: &Path, who: Who, to: Access) -> Result<u32, String> {
    let (mode, _) = read(path).ok_or_else(|| format!("\u{201c}{}\u{201d} can't be read.", file_name(path)))?;
    let new = with_access(mode, who, to);
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(new))
        .map_err(|e| format!("The permissions of \u{201c}{}\u{201d} couldn't be changed: {e}", file_name(path)))?;
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("westlight-fileops-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn renaming_keeps_it_a_picture_and_never_overwrites() {
        let d = scratch("rename");
        let a = d.join("a.jpg");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(d.join("taken.jpg"), b"y").unwrap();
        assert!(rename(&a, "taken.jpg").is_err());
        assert!(rename(&a, "notes.txt").is_err());
        assert!(rename(&a, "a/b.jpg").is_err());
        assert!(rename(&a, "  ").is_err());
        let b = rename(&a, "Holiday.JPG").unwrap();
        assert!(b.exists() && !a.exists());
        assert_eq!(std::fs::read(d.join("taken.jpg")).unwrap(), b"y");
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn access_is_read_and_set_per_person_keeping_the_other_bits() {
        assert_eq!(access(0o644, Who::Owner), Access::ReadWrite);
        assert_eq!(access(0o644, Who::Group), Access::Read);
        assert_eq!(access(0o640, Who::Others), Access::None);
        assert_eq!(with_access(0o4755, Who::Others, Access::None), 0o4751);
        assert_eq!(with_access(0o600, Who::Group, Access::ReadWrite), 0o660);
        let d = scratch("perm");
        let f = d.join("p.png");
        std::fs::write(&f, b"x").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(set_access(&f, Who::Others, Access::None).unwrap(), 0o640);
        assert_eq!(read(&f), Some((0o640, true)));
        std::fs::remove_dir_all(d).ok();
    }
}
