//! Saving a picture (spec, "Save" and "Saving and recovery"): encoding to
//! JPEG, PNG or WebP with the photo details and colour profile asked for,
//! and writing so that a failure never leaves a half-written file or harms
//! the one already there.

use std::io::Write;
use std::path::{Path, PathBuf};

use image::ImageEncoder;

use crate::decode::Picture;
use crate::format::Format;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    Jpeg,
    Png,
    /// WebP, lossless or lossy (`Request::lossy`).
    Webp,
}

impl Output {
    pub const ALL: [Output; 3] = [Output::Jpeg, Output::Png, Output::Webp];

    pub fn label(self) -> &'static str {
        match self {
            Output::Jpeg => "JPEG",
            Output::Png => "PNG",
            Output::Webp => "WebP",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Output::Jpeg => "jpg",
            Output::Png => "png",
            Output::Webp => "webp",
        }
    }

    /// What a picture of this type is saved as by default: its own type
    /// where Westlight can write it, else PNG (which loses nothing).
    pub fn for_format(format: Format) -> Output {
        match format {
            Format::Jpeg => Output::Jpeg,
            Format::Webp => Output::Webp,
            _ => Output::Png,
        }
    }

    pub fn keeps_transparency(self) -> bool {
        self != Output::Jpeg
    }
}

/// What to save.
pub struct Request<'a> {
    pub picture: &'a Picture,
    pub output: Output,
    /// JPEG and lossy WebP quality, 1 to 100.
    pub quality: u8,
    /// WebP stored lossy (libwebp, `crate::webp`) rather than lossless.
    pub lossy: bool,
    /// EXIF as TIFF bytes (from `metadata::rewrite`).
    pub exif: Option<Vec<u8>>,
    /// The colour profile to embed.
    pub icc: Option<Vec<u8>>,
    /// What transparent parts become in a format without transparency.
    pub background: [u8; 3],
    /// The XMP packet to carry (from `metadata::extra`); every output holds it.
    pub xmp: Option<Vec<u8>>,
    /// The IPTC block (an APP13 payload); only JPEG holds it.
    pub iptc: Option<Vec<u8>>,
}

pub fn has_transparency(p: &Picture) -> bool {
    p.rgba.as_chunks::<4>().0.iter().any(|c| c[3] != 255)
}

/// The picture's pixels laid over a colour, without alpha.
fn flatten(p: &Picture, bg: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::with_capacity(p.rgba.len() / 4 * 3);
    for c in p.rgba.as_chunks::<4>().0 {
        let a = c[3] as u32;
        for i in 0..3 {
            out.push(((c[i] as u32 * a + bg[i] as u32 * (255 - a) + 127) / 255) as u8);
        }
    }
    out
}

fn failed(e: impl std::fmt::Display) -> String {
    format!("The picture couldn't be made into the chosen type: {e}")
}

/// The saved file's bytes.
pub fn encode(req: &Request) -> Result<Vec<u8>, String> {
    let p = req.picture;
    let mut out = Vec::new();
    match req.output {
        Output::Jpeg => {
            let rgb = flatten(p, req.background);
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, req.quality.clamp(1, 100));
            if let Some(icc) = &req.icc {
                let _ = enc.set_icc_profile(icc.clone());
            }
            if let Some(exif) = &req.exif {
                let _ = enc.set_exif_metadata(exif.clone());
            }
            enc.write_image(&rgb, p.width, p.height, image::ExtendedColorType::Rgb8).map_err(failed)?;
        }
        Output::Png => {
            let mut enc = image::codecs::png::PngEncoder::new(&mut out);
            if let Some(icc) = &req.icc {
                let _ = enc.set_icc_profile(icc.clone());
            }
            if let Some(exif) = &req.exif {
                let _ = enc.set_exif_metadata(exif.clone());
            }
            if has_transparency(p) {
                enc.write_image(&p.rgba, p.width, p.height, image::ExtendedColorType::Rgba8).map_err(failed)?;
            } else {
                let rgb = flatten(p, [0, 0, 0]);
                enc.write_image(&rgb, p.width, p.height, image::ExtendedColorType::Rgb8).map_err(failed)?;
            }
        }
        Output::Webp if req.lossy => {
            let plain = crate::webp::encode_lossy(p, req.quality)?;
            out = crate::packets::webp_with(&plain, req.icc.as_deref(), req.exif.as_deref(), (p.width, p.height));
        }
        Output::Webp => {
            let mut enc = image::codecs::webp::WebPEncoder::new_lossless(&mut out);
            if let Some(icc) = &req.icc {
                let _ = enc.set_icc_profile(icc.clone());
            }
            if let Some(exif) = &req.exif {
                let _ = enc.set_exif_metadata(exif.clone());
            }
            enc.write_image(&p.rgba, p.width, p.height, image::ExtendedColorType::Rgba8).map_err(failed)?;
        }
    }
    let alpha = req.output.keeps_transparency() && has_transparency(p);
    Ok(crate::packets::insert(out, req.output, req.xmp.as_deref(), req.iptc.as_deref(), (p.width, p.height), alpha))
}

/// "IMG_1 (edited).jpg": a name for the copy beside the original, numbered
/// when taken.
pub fn copy_name(original: &Path, output: Output) -> PathBuf {
    let dir = original.parent().unwrap_or(Path::new("."));
    let stem = original.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "picture".into());
    let ext = output.extension();
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("{stem} (edited).{ext}") } else { format!("{stem} (edited {n}).{ext}") };
        let path = dir.join(name);
        if path.symlink_metadata().is_err() {
            return path;
        }
        n += 1;
    }
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

/// Write bytes to `dest` whole or not at all: into a hidden file beside it,
/// synced to disk, then moved into place. Without `replace`, an existing
/// file is never touched. A failure removes the hidden file and leaves
/// whatever was at `dest` as it was.
pub fn write_whole(dest: &Path, bytes: &[u8], replace: bool) -> Result<(), String> {
    write_with(dest, bytes, replace, None)
}

/// Write `bytes` over `dest` whole, the new file taking the permission
/// bits `mode` (the file it replaces keeps its own, spec "Replace
/// original").
pub fn write_replacing(dest: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    write_with(dest, bytes, true, Some(mode))
}

/// Write a new file `dest` whole with the permission bits `mode`; never
/// over a file already there.
pub fn write_new_with_mode(dest: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    write_with(dest, bytes, false, Some(mode))
}

fn write_with(dest: &Path, bytes: &[u8], replace: bool, mode: Option<u32>) -> Result<(), String> {
    let dir = dest.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = name_of(dest);
    if !replace && dest.symlink_metadata().is_ok() {
        return Err(format!("There is already a file called \u{201c}{name}\u{201d} there."));
    }
    let tmp = dir.join(format!(".{name}.westlight-{}", std::process::id()));
    let written = (|| -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(bytes)?;
        if let Some(mode) = mode {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(mode & 0o7777))?;
        }
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(match e.kind() {
            std::io::ErrorKind::PermissionDenied => format!("Westlight isn't allowed to write in {}.", dir.display()),
            std::io::ErrorKind::StorageFull => format!("There isn't room on the disk for \u{201c}{name}\u{201d}."),
            _ => format!("\u{201c}{name}\u{201d} couldn't be written: {e}"),
        });
    }
    let placed = if replace {
        std::fs::rename(&tmp, dest)
    } else {
        place_new_atomic(&tmp, dest)
    };
    if let Err(e) = placed {
        let _ = std::fs::remove_file(&tmp);
        if !replace && e.kind() == std::io::ErrorKind::AlreadyExists {
            return Err(format!("There is already a file called \u{201c}{name}\u{201d} there."));
        }
        return Err(format!("\u{201c}{name}\u{201d} couldn't be put in place: {e}"));
    }
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Atomically place `tmp` at `dest` without replacing any existing file
/// (SR-05): uses Linux `renameat2(..., RENAME_NOREPLACE)`, falling back only to
/// atomic `hard_link` + `remove_file` if the filesystem does not implement
/// `RENAME_NOREPLACE`. Never falls back to replacing `rename`.
fn place_new_atomic(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    place_new_with(tmp, dest, renameat2_noreplace, |src, dst| {
        std::fs::hard_link(src, dst)?;
        std::fs::remove_file(src)
    })
}

fn place_new_with<R, L>(tmp: &Path, dest: &Path, rename_no_replace: R, hard_link_place: L) -> std::io::Result<()>
where
    R: FnOnce(&Path, &Path) -> std::io::Result<()>,
    L: FnOnce(&Path, &Path) -> std::io::Result<()>,
{
    match rename_no_replace(tmp, dest) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e),
        Err(e) if matches!(e.raw_os_error(), Some(libc::ENOSYS | libc::EINVAL | libc::EOPNOTSUPP)) => {
            hard_link_place(tmp, dest)
        }
        Err(e) => Err(e),
    }
}

fn renameat2_noreplace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    const RENAME_NOREPLACE: libc::c_uint = 1;
    let c_from = CString::new(from.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid source path"))?;
    let c_to = CString::new(to.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid destination path"))?;
    let rc = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            c_from.as_ptr(),
            libc::AT_FDCWD,
            c_to.as_ptr(),
            RENAME_NOREPLACE,
        )
    };
    if rc == 0 {
        return Ok(());
    }
    let err = std::io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::EEXIST) {
        Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, err))
    } else {
        Err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("westlight-save-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn half_clear() -> Picture {
        // Two pixels: opaque red, and see-through blue.
        Picture { width: 2, height: 1, rgba: vec![255, 0, 0, 255, 0, 0, 255, 0] }
    }

    fn request(p: &Picture, output: Output) -> Request<'_> {
        Request { picture: p, output, quality: 92, lossy: false, exif: None, icc: None, background: [255, 255, 255], xmp: None, iptc: None }
    }

    #[test]
    fn every_output_reopens_at_its_size_and_jpeg_flattens_onto_the_background() {
        let p = half_clear();
        for output in Output::ALL {
            let bytes = encode(&request(&p, output)).unwrap();
            let back = image::load_from_memory(&bytes).unwrap().to_rgba8();
            assert_eq!(back.dimensions(), (2, 1), "{output:?}");
            if output.keeps_transparency() {
                assert_eq!(back.get_pixel(1, 0)[3], 0, "{output:?} keeps the clear pixel");
            } else {
                assert!(back.get_pixel(1, 0)[0] > 200, "JPEG puts white under the clear pixel");
            }
        }
    }

    #[test]
    fn exif_and_profile_go_into_each_output() {
        let p = half_clear();
        let mut w = exif::experimental::Writer::new();
        let model = exif::Field {
            tag: exif::Tag::Model,
            ifd_num: exif::In::PRIMARY,
            value: exif::Value::Ascii(vec![b"Test".to_vec()]),
        };
        w.push_field(&model);
        let mut tiff = std::io::Cursor::new(Vec::new());
        w.write(&mut tiff, false).unwrap();
        let icc = moxcms::ColorProfile::new_display_p3().encode().unwrap();
        for output in Output::ALL {
            let mut req = request(&p, output);
            req.exif = Some(tiff.get_ref().clone());
            req.icc = Some(icc.clone());
            let bytes = encode(&req).unwrap();
            let exif = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(&bytes)).unwrap();
            assert!(exif.get_field(exif::Tag::Model, exif::In::PRIMARY).is_some(), "{output:?} carries EXIF");
            let mut dec = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().unwrap().into_decoder().unwrap();
            assert_eq!(image::ImageDecoder::icc_profile(&mut dec).unwrap(), Some(icc.clone()), "{output:?} carries the profile");
        }
    }

    #[test]
    fn a_copy_never_overwrites_and_a_failed_write_leaves_the_old_file() {
        let d = scratch("write");
        let dest = d.join("a.jpg");
        write_whole(&dest, b"first", false).unwrap();
        assert!(write_whole(&dest, b"second", false).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"first");
        write_whole(&dest, b"third", true).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"third");
        // A folder Westlight may not write in: the error says so, nothing is left behind.
        use std::os::unix::fs::PermissionsExt;
        let locked = d.join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::write(locked.join("b.png"), b"old").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
        let refused = write_whole(&locked.join("b.png"), b"new", true);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        if unsafe { libc_getuid() } != 0 {
            assert!(refused.unwrap_err().contains("isn't allowed"));
            assert_eq!(std::fs::read(locked.join("b.png")).unwrap(), b"old");
        }
        let left: Vec<_> = std::fs::read_dir(&locked).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 1, "no hidden file left behind: {left:?}");
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn a_full_disk_leaves_the_old_file_and_nothing_half_written() {
        crate::smalldisk::with_small_disks("save::tests::a_full_disk_leaves_the_old_file_and_nothing_half_written", &[256], |disks| {
            let d = &disks[0];
            let dest = d.join("a.png");
            let old = vec![7u8; 64 * 1024];
            write_whole(&dest, &old, false).unwrap();
            crate::smalldisk::fill(d, "filler");
            let big = vec![9u8; 128 * 1024];
            // Over the existing file, and as a new one.
            let over = write_whole(&dest, &big, true).unwrap_err();
            assert!(over.contains("isn't room on the disk"), "{over}");
            let new = write_whole(&d.join("b.png"), &big, false).unwrap_err();
            assert!(new.contains("isn't room on the disk"), "{new}");
            assert_eq!(std::fs::read(&dest).unwrap(), old, "the old file is as it was");
            assert_eq!(crate::smalldisk::names(d), ["a.png", "filler"], "no hidden or part-written file left");
            // With room again, the same save goes through.
            std::fs::remove_file(d.join("filler")).unwrap();
            write_whole(&dest, &big, true).unwrap();
            assert_eq!(std::fs::read(&dest).unwrap(), big);
        });
    }

    unsafe extern "C" {
        #[link_name = "getuid"]
        fn libc_getuid() -> u32;
    }

    #[test]
    fn copies_are_named_beside_the_original() {
        let d = scratch("names");
        let orig = d.join("IMG_1.jpg");
        assert_eq!(copy_name(&orig, Output::Png), d.join("IMG_1 (edited).png"));
        std::fs::write(d.join("IMG_1 (edited).png"), b"x").unwrap();
        assert_eq!(copy_name(&orig, Output::Png), d.join("IMG_1 (edited 2).png"));
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn place_new_atomic_refuses_concurrent_destination_without_overwrite() {
        let d = scratch("noreplace");
        let tmp = d.join(".photo.jpg.westlight-tmp");
        let dest = d.join("photo.jpg");
        std::fs::write(&tmp, b"new-bytes").unwrap();
        std::fs::write(&dest, b"existing-bytes").unwrap();
        let err = place_new_atomic(&tmp, &dest).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&dest).unwrap(), b"existing-bytes");
        assert_eq!(std::fs::read(&tmp).unwrap(), b"new-bytes");

        // Moving onto an unoccupied destination succeeds atomically.
        let dest2 = d.join("photo-2.jpg");
        place_new_atomic(&tmp, &dest2).unwrap();
        assert!(!tmp.exists());
        assert_eq!(std::fs::read(&dest2).unwrap(), b"new-bytes");
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn place_new_never_falls_back_to_replacing_rename_when_noreplace_and_hardlink_fail() {
        let d = scratch("no-fallback-rename");
        let tmp = d.join(".a.png.westlight-tmp");
        let dest = d.join("a.png");
        std::fs::write(&tmp, b"new-bytes").unwrap();
        std::fs::write(&dest, b"existing-bytes").unwrap();

        let err = place_new_with(
            &tmp,
            &dest,
            |_, _| Err(std::io::Error::from_raw_os_error(libc::ENOSYS)),
            |_, _| Err(std::io::Error::from_raw_os_error(libc::EPERM)),
        )
        .unwrap_err();
        assert_eq!(err.raw_os_error(), Some(libc::EPERM));
        assert_eq!(std::fs::read(&dest).unwrap(), b"existing-bytes", "destination must remain untouched");
        assert_eq!(std::fs::read(&tmp).unwrap(), b"new-bytes");

        // When RENAME_NOREPLACE is unsupported, atomic hard_link fallback still refuses existing dest.
        let err2 = place_new_with(
            &tmp,
            &dest,
            |_, _| Err(std::io::Error::from_raw_os_error(libc::ENOTSUP)),
            |src, dst| {
                std::fs::hard_link(src, dst)?;
                std::fs::remove_file(src)
            },
        )
        .unwrap_err();
        assert_eq!(err2.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&dest).unwrap(), b"existing-bytes");
        std::fs::remove_dir_all(d).ok();
    }
}
