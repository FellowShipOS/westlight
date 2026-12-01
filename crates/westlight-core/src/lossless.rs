//! Lossless JPEG rotate and flip (spec, "Lossless JPEG rotate and flip"),
//! through libturbojpeg (Chris, 2026-11-30): the picture's blocks are moved,
//! not decoded and encoded again, so nothing of the photo's quality is lost.
//!
//! The file's orientation tag and the edits are folded into one of the eight
//! turns and flips. When the picture's size isn't a whole number of JPEG
//! blocks, that turn can't be exact: the partial blocks at the edge are
//! trimmed (a few pixels), or the picture is encoded again instead; the save
//! dialog says which before anything is written.
//!
//! The file's other parts are carried as they are: the colour profile, XMP,
//! and the EXIF, which is patched in place (orientation set to 1, sizes
//! written, the stale thumbnail let go) so even the camera's own notes stay.
//! When the save removes photo details or location, the EXIF is replaced by
//! `metadata::rewrite`'s, and XMP and IPTC, which can hold the same things,
//! are dropped.

use turbojpeg::{Transform, TransformOp};

use crate::edit::Op;
use crate::metadata::Keep;

/// A turn or flip as a 2×2 matrix acting on (x, y), y pointing down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct M([[i8; 2]; 2]);

const IDENTITY: M = M([[1, 0], [0, 1]]);

impl M {
    fn of(op: Op) -> Option<M> {
        Some(match op {
            Op::RotateRight => M([[0, -1], [1, 0]]),
            Op::RotateLeft => M([[0, 1], [-1, 0]]),
            Op::FlipHorizontal => M([[-1, 0], [0, 1]]),
            Op::FlipVertical => M([[1, 0], [0, -1]]),
            _ => return None,
        })
    }

    /// `self` after `before`.
    fn after(self, before: M) -> M {
        let (a, b) = (self.0, before.0);
        let mut out = [[0i8; 2]; 2];
        for (i, row) in out.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell = a[i][0] * b[0][j] + a[i][1] * b[1][j];
            }
        }
        M(out)
    }

    fn turbojpeg(self) -> TransformOp {
        match self.0 {
            [[1, 0], [0, 1]] => TransformOp::None,
            [[0, -1], [1, 0]] => TransformOp::Rot90,
            [[-1, 0], [0, -1]] => TransformOp::Rot180,
            [[0, 1], [-1, 0]] => TransformOp::Rot270,
            [[-1, 0], [0, 1]] => TransformOp::Hflip,
            [[1, 0], [0, -1]] => TransformOp::Vflip,
            [[0, 1], [1, 0]] => TransformOp::Transpose,
            _ => TransformOp::Transverse,
        }
    }
}

/// The turns that bring a stored picture upright, for EXIF orientation 1–8.
fn upright(orientation: u16) -> Vec<Op> {
    use Op::*;
    match orientation {
        2 => vec![FlipHorizontal],
        3 => vec![RotateRight, RotateRight],
        4 => vec![FlipVertical],
        5 => vec![RotateRight, FlipHorizontal],
        6 => vec![RotateRight],
        7 => vec![RotateLeft, FlipHorizontal],
        8 => vec![RotateLeft],
        _ => vec![],
    }
}

/// The one turn or flip that takes the file as stored to the edited picture,
/// or `None` when an edit isn't a turn or a flip.
pub fn plan(orientation: u16, ops: &[Op]) -> Option<TransformOp> {
    let mut m = IDENTITY;
    for op in upright(orientation).iter().chain(ops) {
        m = M::of(*op)?.after(m);
    }
    Some(m.turbojpeg())
}

/// Whether the turn fits the picture's blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fit {
    /// Exact: nothing is lost.
    Perfect,
    /// The partial blocks at the edges must go: this many columns and rows.
    Trim { columns: u32, rows: u32 },
    /// libturbojpeg can't do it (an unusual JPEG); encode again instead.
    No(String),
}

fn size_of(jpeg: &[u8]) -> Option<(u32, u32)> {
    let h = turbojpeg::read_header(jpeg).ok()?;
    Some((h.width as u32, h.height as u32))
}

fn with(op: TransformOp, perfect: bool, trim: bool) -> Transform {
    let mut t = Transform::op(op);
    t.perfect = perfect;
    t.trim = trim;
    t
}

/// Try the turn exactly, then trimmed, and say which works.
pub fn fit(jpeg: &[u8], op: TransformOp) -> Fit {
    if turbojpeg::transform(&with(op, true, false), jpeg).is_ok() {
        return Fit::Perfect;
    }
    match turbojpeg::transform(&with(op, false, true), jpeg) {
        Ok(out) => {
            let (Some(before), Some(after)) = (size_of(jpeg), size_of(&out)) else {
                return Fit::No("its size couldn't be read".into());
            };
            // Compare in the turned picture's frame.
            let turned = if matches!(op, TransformOp::Rot90 | TransformOp::Rot270 | TransformOp::Transpose | TransformOp::Transverse) {
                (before.1, before.0)
            } else {
                before
            };
            Fit::Trim { columns: turned.0.saturating_sub(after.0), rows: turned.1.saturating_sub(after.1) }
        }
        Err(e) => Fit::No(e.to_string()),
    }
}

/// The saved file: the blocks turned (trimmed if asked), the details as
/// `keep` says, everything else carried.
pub fn save(jpeg: &[u8], op: TransformOp, trim: bool, keep: Keep) -> Result<Vec<u8>, String> {
    let out = turbojpeg::transform(&with(op, !trim, trim), jpeg).map_err(|e| format!("The picture couldn't be turned without loss: {e}"))?;
    let (w, h) = size_of(&out).ok_or("The turned picture couldn't be read back.")?;
    let mut bytes = out.to_vec();
    let everything = keep.details && keep.location;
    // XMP and IPTC sorted as on any save, but with everything kept the
    // unrecognised fields stay too; the XMP's own orientation and sizes go
    // either way, so nothing turns the picture twice.
    let (xmp, iptc) = crate::metadata::extra(jpeg, keep, true);
    let bytes = if everything {
        patch_exif(&mut bytes, (w, h));
        crate::packets::strip_jpeg(&bytes, false)
    } else {
        let exif = crate::metadata::read_bytes(jpeg);
        replace_exif(&bytes, crate::metadata::rewrite(exif.as_ref(), keep, (w, h)))
    };
    Ok(crate::packets::insert_jpeg(&bytes, xmp.as_deref(), iptc.as_deref()))
}

use crate::packets::{is_jpeg_exif as is_exif, jpeg_segments as segments};

/// Orientation 1, the sizes written, the thumbnail let go: in place, so
/// every other byte (maker notes included) stays as the camera wrote it.
fn patch_exif(jpeg: &mut [u8], (w, h): (u32, u32)) {
    let Some(&(_, start, end)) = segments(jpeg).iter().find(|s| is_exif(jpeg, **s)) else { return };
    let tiff = &mut jpeg[start + 10..end];
    let little = tiff.starts_with(b"II");
    let get16 = |t: &[u8], at: usize| -> Option<u16> {
        let b = t.get(at..at + 2)?;
        Some(if little { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })
    };
    let get32 = |t: &[u8], at: usize| -> Option<u32> {
        let b = t.get(at..at + 4)?;
        let b = [b[0], b[1], b[2], b[3]];
        Some(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    };
    let put16 = |t: &mut [u8], at: usize, v: u16| {
        if let Some(b) = t.get_mut(at..at + 2) {
            b.copy_from_slice(&if little { v.to_le_bytes() } else { v.to_be_bytes() });
        }
    };
    let put32 = |t: &mut [u8], at: usize, v: u32| {
        if let Some(b) = t.get_mut(at..at + 4) {
            b.copy_from_slice(&if little { v.to_le_bytes() } else { v.to_be_bytes() });
        }
    };
    // Set a SHORT or LONG entry's value, in an IFD at `ifd`.
    let set = |t: &mut [u8], ifd: usize, tag: u16, value: u32| -> Option<()> {
        let count = get16(t, ifd)? as usize;
        for i in 0..count {
            let e = ifd + 2 + i * 12;
            if get16(t, e)? == tag {
                match get16(t, e + 2)? {
                    3 => put16(t, e + 8, value as u16),
                    4 => put32(t, e + 8, value),
                    _ => {}
                }
            }
        }
        Some(())
    };
    let Some(ifd0) = get32(tiff, 4).map(|v| v as usize) else { return };
    let _ = set(tiff, ifd0, 0x0112, 1);
    // The Exif IFD's sizes.
    if let Some(count) = get16(tiff, ifd0) {
        for i in 0..count as usize {
            let e = ifd0 + 2 + i * 12;
            if get16(tiff, e) == Some(0x8769)
                && let Some(exif_ifd) = get32(tiff, e + 8)
            {
                let _ = set(tiff, exif_ifd as usize, 0xA002, w);
                let _ = set(tiff, exif_ifd as usize, 0xA003, h);
            }
        }
        // IFD0's link to IFD1 (the thumbnail) is cut: the thumbnail shows
        // the picture as it was.
        put32(tiff, ifd0 + 2 + count as usize * 12, 0);
    }
}

/// The EXIF swapped for a rewritten one, or none (XMP and IPTC are
/// handled apart).
fn replace_exif(jpeg: &[u8], exif: Option<Vec<u8>>) -> Vec<u8> {
    let bare = crate::packets::strip_jpeg(jpeg, true);
    let mut out = Vec::with_capacity(bare.len() + exif.as_ref().map_or(0, Vec::len) + 10);
    out.extend_from_slice(&bare[..2]);
    if let Some(tiff) = exif {
        let len = tiff.len() + 8;
        if len <= u16::MAX as usize {
            out.extend_from_slice(&[0xFF, 0xE1]);
            out.extend_from_slice(&(len as u16).to_be_bytes());
            out.extend_from_slice(b"Exif\0\0");
            out.extend_from_slice(&tiff);
        }
    }
    out.extend_from_slice(&bare[2..]);
    out
}

/// The orientation tag of a JPEG, 1 when there is none.
pub fn orientation_of(jpeg: &[u8]) -> u16 {
    exif::Reader::new()
        .read_from_container(&mut std::io::Cursor::new(jpeg))
        .ok()
        .and_then(|e| e.get_field(exif::Tag::Orientation, exif::In::PRIMARY).and_then(|f| f.value.get_uint(0)))
        .map(|v| v as u16)
        .unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::Picture;
    use image::ImageEncoder;

    /// A picture with four coloured quarters, so a wrong turn shows.
    fn quarters(w: u32, h: u32) -> Picture {
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let c = match (x < w / 2, y < h / 2) {
                    (true, true) => [220, 40, 40],
                    (false, true) => [40, 200, 40],
                    (true, false) => [40, 40, 220],
                    (false, false) => [230, 230, 60],
                };
                rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        Picture { width: w, height: h, rgba }
    }

    fn jpeg_of(p: &Picture, orientation: u16) -> Vec<u8> {
        let rgb: Vec<u8> = p.rgba.chunks(4).flat_map(|c| [c[0], c[1], c[2]]).collect();
        let mut out = Vec::new();
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95);
        let fields = [
            exif::Field { tag: exif::Tag::Orientation, ifd_num: exif::In::PRIMARY, value: exif::Value::Short(vec![orientation]) },
            exif::Field { tag: exif::Tag::Model, ifd_num: exif::In::PRIMARY, value: exif::Value::Ascii(vec![b"Test".to_vec()]) },
            exif::Field { tag: exif::Tag::PixelXDimension, ifd_num: exif::In::PRIMARY, value: exif::Value::Long(vec![p.width]) },
            exif::Field { tag: exif::Tag::PixelYDimension, ifd_num: exif::In::PRIMARY, value: exif::Value::Long(vec![p.height]) },
        ];
        let mut w = exif::experimental::Writer::new();
        for f in &fields {
            w.push_field(f);
        }
        let mut tiff = std::io::Cursor::new(Vec::new());
        w.write(&mut tiff, true).unwrap();
        enc.set_exif_metadata(tiff.into_inner()).unwrap();
        enc.write_image(&rgb, p.width, p.height, image::ExtendedColorType::Rgb8).unwrap();
        out
    }

    fn decoded(jpeg: &[u8]) -> Picture {
        let img = image::load_from_memory(jpeg).unwrap().to_rgba8();
        Picture { width: img.width(), height: img.height(), rgba: img.into_raw() }
    }

    /// The largest colour difference between two pictures of one size.
    fn worst(a: &Picture, b: &Picture) -> u8 {
        assert_eq!((a.width, a.height), (b.width, b.height));
        a.rgba.iter().zip(&b.rgba).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0)
    }

    #[test]
    fn a_lossless_turn_carries_xmp_and_iptc_without_their_stale_parts() {
        let p = quarters(64, 32);
        let jpeg = crate::packets::insert_jpeg(&jpeg_of(&p, 6), Some(crate::xmp::tests::PACKET.as_bytes()), Some(&crate::iptc::tests::payload()));
        let op = plan(6, &[Op::RotateRight]).unwrap();
        let before = crate::metadata::look(&jpeg);
        assert!(before.xmp && before.iptc && before.unrecognised && before.located, "{before:?}");
        assert_eq!(before.place.as_deref(), Some("Oxford, United Kingdom"));

        let all = crate::packets::read(&save(&jpeg, op, false, Keep::default()).unwrap());
        let xmp = String::from_utf8(all.xmp.unwrap()).unwrap();
        assert!(xmp.contains("xmpMM:DocumentID=") && xmp.contains("drone-dji:GpsLatitude=") && xmp.contains("photoshop:City="), "everything kept:\n{xmp}");
        assert!(!xmp.contains("tiff:Orientation=") && !xmp.contains("GCamera:MotionPhoto="), "but never the old orientation:\n{xmp}");
        let iptc = all.iptc.unwrap();
        assert!(iptc.windows(6).any(|w| w == b"Oxford") && !iptc.windows(4).any(|w| w == [1, 2, 3, 0]), "IPTC kept, its thumbnail not");

        let private = save(&jpeg, op, false, Keep { details: true, location: false }).unwrap();
        let some = crate::packets::read(&private);
        let xmp = String::from_utf8(some.xmp.unwrap()).unwrap();
        assert!(xmp.contains("tiff:Model=") && !xmp.contains("photoshop:City=") && !xmp.contains("drone-dji:GpsLatitude=") && !xmp.contains("xmpMM:DocumentID="), "{xmp}");
        assert!(!some.iptc.unwrap().windows(6).any(|w| w == b"Oxford"));
        assert_eq!(orientation_of(&private), 1);
        let c = crate::metadata::look(&private);
        assert!(!c.located && c.place.is_none(), "{c:?}");
        image::load_from_memory(&private).unwrap();
    }

    #[test]
    fn every_turn_and_flip_matches_the_same_edit_on_the_pixels() {
        let p = quarters(64, 32);
        let jpeg = jpeg_of(&p, 1);
        let base = decoded(&jpeg);
        use Op::*;
        for ops in [
            vec![RotateRight],
            vec![RotateLeft],
            vec![RotateRight, RotateRight],
            vec![FlipHorizontal],
            vec![FlipVertical],
            vec![RotateRight, FlipHorizontal],
            vec![RotateLeft, FlipHorizontal],
        ] {
            let op = plan(1, &ops).unwrap();
            assert_eq!(fit(&jpeg, op), Fit::Perfect, "{ops:?}");
            let turned = save(&jpeg, op, false, Keep::default()).unwrap();
            let expected = crate::edit::apply(&base, &ops);
            // Moving blocks doesn't decode the colours again: what differs is
            // only the decoder's smoothing at block edges.
            assert!(worst(&decoded(&turned), &expected) <= 24, "{ops:?}");
            assert_eq!(orientation_of(&turned), 1, "{ops:?}");
        }
    }

    #[test]
    fn a_picture_stored_on_its_side_comes_out_upright() {
        // Stored turned left with orientation 6 ("turn right to view").
        let upright_pic = quarters(32, 64);
        let stored = crate::edit::apply_one(&upright_pic, Op::RotateLeft);
        let jpeg = jpeg_of(&stored, 6);
        let op = plan(6, &[]).unwrap();
        assert_eq!(op, TransformOp::Rot90);
        let out = save(&jpeg, op, false, Keep::default()).unwrap();
        assert_eq!(size_of(&out), Some((32, 64)));
        assert!(worst(&decoded(&out), &decoded(&jpeg_of(&upright_pic, 1))) <= 24);
        // Sizes and orientation patched; the model, untouched, is still there.
        let ex = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(&out)).unwrap();
        assert_eq!(ex.get_field(exif::Tag::Orientation, exif::In::PRIMARY).unwrap().value.get_uint(0), Some(1));
        assert_eq!(ex.get_field(exif::Tag::PixelXDimension, exif::In::PRIMARY).unwrap().value.get_uint(0), Some(32));
        assert!(ex.get_field(exif::Tag::Model, exif::In::PRIMARY).is_some());
    }

    #[test]
    fn a_size_off_the_blocks_needs_trimming_and_says_how_much() {
        // This encoder writes 8-pixel blocks: 70 × 42 has partial blocks
        // both ways, and a quarter turn moves the bottom ones to the left.
        let jpeg = jpeg_of(&quarters(70, 42), 1);
        match fit(&jpeg, TransformOp::Rot90) {
            Fit::Trim { columns, rows } => {
                assert!(columns > 0 && columns < 16 && rows < 16, "{columns} {rows}");
                let out = save(&jpeg, TransformOp::Rot90, true, Keep::default()).unwrap();
                let (w, h) = size_of(&out).unwrap();
                assert_eq!((w + columns, h + rows), (42, 70));
            }
            other => panic!("expected a trim, got {other:?}"),
        }
        // Upside down moves rows only, so only the height is trimmed.
        assert!(matches!(fit(&jpeg, TransformOp::Vflip), Fit::Trim { columns: 0, .. }));
    }

    #[test]
    fn removing_details_replaces_the_exif() {
        let jpeg = jpeg_of(&quarters(32, 32), 1);
        let keep = Keep { details: false, location: true };
        let out = save(&jpeg, TransformOp::Hflip, false, keep).unwrap();
        let back = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(&out));
        assert!(back.is_err() || back.unwrap().get_field(exif::Tag::Model, exif::In::PRIMARY).is_none());
        assert!(image::load_from_memory(&out).is_ok());
    }
}
