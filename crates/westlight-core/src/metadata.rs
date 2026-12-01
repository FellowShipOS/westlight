//! Photo details on save (spec, "Metadata"), written by our own code over
//! kamadak-exif's reader and writer (Chris, 2026-11-30): the original EXIF is
//! carried, sorted into the spec's categories, and written again.
//!
//! - **Orientation** is always 1: saved pixels are upright.
//! - **Photo details** (camera, lens, exposure, dates, author, copyright,
//!   description) are kept or removed together.
//! - **Location** (the GPS fields) is kept or removed on its own.
//! - **Derived data** is never carried: the embedded thumbnail, and sizes,
//!   which are written for the saved picture.
//! - **Maker notes** are dropped on re-encode, as the save dialog says; they
//!   describe the camera's own encoding of the original.
//!
//! XMP and IPTC are not carried yet; the save dialog says so when a picture
//! has them. Colour profiles are separate: `decode::source` keeps the
//! profile's bytes, and saving embeds them again.

use std::path::Path;

use exif::{Context, Exif, Field, In, Tag, Value};

/// What the save keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keep {
    pub details: bool,
    pub location: bool,
}

impl Default for Keep {
    /// Save copy's defaults: both kept (location kept, Chris, 2026-11-30).
    fn default() -> Self {
        Keep { details: true, location: true }
    }
}

/// What a picture carries, for the save dialog to list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Carried {
    pub details: usize,
    pub location: Option<(f64, f64)>,
    pub maker_notes: bool,
}

fn is_location(f: &Field) -> bool {
    matches!(f.tag, Tag(Context::Gps, _))
}

fn is_derived(f: &Field) -> bool {
    f.ifd_num != In::PRIMARY
        || matches!(
            f.tag,
            Tag::Orientation
                | Tag::PixelXDimension
                | Tag::PixelYDimension
                | Tag::ImageWidth
                | Tag::ImageLength
                | Tag::BitsPerSample
                | Tag::Compression
                | Tag::PhotometricInterpretation
                | Tag::SamplesPerPixel
                | Tag::PlanarConfiguration
                | Tag::RowsPerStrip
                | Tag::XResolution
                | Tag::YResolution
                | Tag::ResolutionUnit
                | Tag::YCbCrPositioning
                | Tag::YCbCrSubSampling
                | Tag::ColorSpace
                | Tag::ComponentsConfiguration
                | Tag::CompressedBitsPerPixel
        )
}

fn is_maker_note(f: &Field) -> bool {
    f.tag == Tag::MakerNote
}

/// The picture's EXIF, if it has any that can be read.
pub fn read(path: &Path) -> Option<Exif> {
    let file = std::fs::File::open(path).ok()?;
    exif::Reader::new().read_from_container(&mut std::io::BufReader::new(file)).ok()
}

/// EXIF from a file's bytes.
pub fn read_bytes(bytes: &[u8]) -> Option<Exif> {
    exif::Reader::new().read_from_container(&mut std::io::Cursor::new(bytes)).ok()
}

pub fn carried(exif: &Exif) -> Carried {
    let details = exif.fields().filter(|f| !is_location(f) && !is_derived(f) && !is_maker_note(f)).count();
    let maker_notes = exif.fields().any(is_maker_note);
    Carried { details, location: crate::details::location_of(exif), maker_notes }
}

/// The EXIF to write with the saved picture, as TIFF bytes (what the image
/// encoders take); `None` when nothing is kept.
pub fn rewrite(exif: Option<&Exif>, keep: Keep, size: (u32, u32)) -> Option<Vec<u8>> {
    let exif = exif?;
    let kept: Vec<&Field> = exif
        .fields()
        .filter(|f| !is_derived(f) && !is_maker_note(f))
        .filter(|f| if is_location(f) { keep.location } else { keep.details })
        .collect();
    if kept.is_empty() {
        return None;
    }
    let upright = Field { tag: Tag::Orientation, ifd_num: In::PRIMARY, value: Value::Short(vec![1]) };
    let width = Field { tag: Tag::PixelXDimension, ifd_num: In::PRIMARY, value: Value::Long(vec![size.0]) };
    let height = Field { tag: Tag::PixelYDimension, ifd_num: In::PRIMARY, value: Value::Long(vec![size.1]) };
    let mut writer = exif::experimental::Writer::new();
    writer.push_field(&upright);
    if keep.details {
        writer.push_field(&width);
        writer.push_field(&height);
    }
    for f in &kept {
        writer.push_field(f);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    writer.write(&mut out, exif.little_endian()).ok()?;
    Some(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;

    /// A JPEG with camera, date, orientation 6 and a location.
    fn tagged_jpeg() -> Vec<u8> {
        let fields = [
            Field { tag: Tag::Make, ifd_num: In::PRIMARY, value: Value::Ascii(vec![b"Canon".to_vec()]) },
            Field { tag: Tag::Model, ifd_num: In::PRIMARY, value: Value::Ascii(vec![b"Canon EOS R6".to_vec()]) },
            Field { tag: Tag::Orientation, ifd_num: In::PRIMARY, value: Value::Short(vec![6]) },
            Field { tag: Tag::DateTimeOriginal, ifd_num: In::PRIMARY, value: Value::Ascii(vec![b"2026:11:30 17:00:00".to_vec()]) },
            Field { tag: Tag::GPSLatitudeRef, ifd_num: In::PRIMARY, value: Value::Ascii(vec![b"N".to_vec()]) },
            Field {
                tag: Tag::GPSLatitude,
                ifd_num: In::PRIMARY,
                value: Value::Rational(vec![(51, 1).into(), (45, 1).into(), (72, 10).into()]),
            },
            Field { tag: Tag::GPSLongitudeRef, ifd_num: In::PRIMARY, value: Value::Ascii(vec![b"W".to_vec()]) },
            Field {
                tag: Tag::GPSLongitude,
                ifd_num: In::PRIMARY,
                value: Value::Rational(vec![(1, 1).into(), (15, 1).into(), (28, 1).into()]),
            },
            Field { tag: Tag::MakerNote, ifd_num: In::PRIMARY, value: Value::Undefined(vec![1, 2, 3], 0) },
        ];
        let mut w = exif::experimental::Writer::new();
        for f in &fields {
            w.push_field(f);
        }
        let mut tiff = std::io::Cursor::new(Vec::new());
        w.write(&mut tiff, false).unwrap();
        let mut jpeg = Vec::new();
        let mut enc = image::codecs::jpeg::JpegEncoder::new(&mut jpeg);
        enc.set_exif_metadata(tiff.into_inner()).unwrap();
        enc.write_image(&[100u8; 4 * 2 * 3], 4, 2, image::ExtendedColorType::Rgb8).unwrap();
        jpeg
    }

    fn reread(tiff: Vec<u8>) -> Exif {
        exif::Reader::new().read_raw(tiff).unwrap()
    }

    #[test]
    fn details_and_location_are_kept_and_removed_separately() {
        let src = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(tagged_jpeg())).unwrap();
        let c = carried(&src);
        assert!(c.details >= 3 && c.maker_notes);
        assert!(c.location.is_some());

        let both = reread(rewrite(Some(&src), Keep::default(), (2, 4)).unwrap());
        assert_eq!(both.get_field(Tag::Orientation, In::PRIMARY).unwrap().value.get_uint(0), Some(1));
        assert_eq!(both.get_field(Tag::PixelXDimension, In::PRIMARY).unwrap().value.get_uint(0), Some(2));
        assert!(both.get_field(Tag::Model, In::PRIMARY).is_some());
        assert!(both.get_field(Tag::GPSLatitude, In::PRIMARY).is_some());
        assert!(both.get_field(Tag::MakerNote, In::PRIMARY).is_none(), "maker notes are dropped on re-encode");

        let no_location = reread(rewrite(Some(&src), Keep { details: true, location: false }, (2, 4)).unwrap());
        assert!(no_location.get_field(Tag::Model, In::PRIMARY).is_some());
        assert!(no_location.fields().all(|f| !matches!(f.tag, Tag(Context::Gps, _))));

        let location_only = reread(rewrite(Some(&src), Keep { details: false, location: true }, (2, 4)).unwrap());
        assert!(location_only.get_field(Tag::Model, In::PRIMARY).is_none());
        assert!(location_only.get_field(Tag::GPSLatitude, In::PRIMARY).is_some());

        assert!(rewrite(Some(&src), Keep { details: false, location: false }, (2, 4)).is_none());
        assert!(rewrite(None, Keep::default(), (2, 4)).is_none());
    }
}
