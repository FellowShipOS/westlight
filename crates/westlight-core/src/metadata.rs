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
//! XMP and IPTC are sorted the same way (`xmp`, `iptc`) and carried in
//! the types that hold them (`packets`). Colour profiles are separate:
//! `decode::source` keeps the profile's bytes, and saving embeds them again.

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
    /// Photo details in the EXIF, XMP and IPTC together.
    pub details: usize,
    /// GPS coordinates, from the EXIF or else the XMP.
    pub location: Option<(f64, f64)>,
    /// A named place (city, state, country) from the XMP or IPTC.
    pub place: Option<String>,
    /// Any location at all: coordinates, a named place, or other location
    /// fields.
    pub located: bool,
    pub maker_notes: bool,
    /// XMP fields Westlight doesn't recognise (edit history, raw settings,
    /// other makers' fields): kept only on a lossless save.
    pub unrecognised: bool,
    pub xmp: bool,
    pub iptc: bool,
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

/// What the file `bytes` carries: its EXIF, XMP and IPTC.
pub fn look(bytes: &[u8]) -> Carried {
    let mut c = Carried::default();
    if let Some(exif) = read_bytes(bytes) {
        c.details = exif.fields().filter(|f| !is_location(f) && !is_derived(f) && !is_maker_note(f)).count();
        c.maker_notes = exif.fields().any(is_maker_note);
        c.location = crate::details::location_of(&exif);
    }
    let extra = crate::packets::read(bytes);
    if let Some(x) = &extra.xmp {
        let s = crate::xmp::survey(x);
        c.xmp = true;
        c.details += s.details;
        c.unrecognised = s.unrecognised;
        c.location = c.location.or(s.at);
        c.place = s.place;
        c.located |= s.location;
    }
    if let Some(i) = &extra.iptc {
        let (details, location, place) = crate::iptc::survey(i);
        c.iptc = true;
        c.details += details;
        c.place = c.place.take().or(place);
        c.located |= location;
    }
    c.located |= c.location.is_some();
    c
}

/// The XMP packet and IPTC block of the file `bytes` to save with it, as
/// `keep` says. `everything` is a lossless save keeping all: only then do
/// unrecognised fields go too.
pub fn extra(bytes: &[u8], keep: Keep, everything: bool) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let found = crate::packets::read(bytes);
    (
        found.xmp.and_then(|x| crate::xmp::rewrite(&x, keep, everything)),
        found.iptc.and_then(|i| crate::iptc::rewrite(&i, keep, everything)),
    )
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
pub(crate) mod tests {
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

    /// A little EXIF (a camera's name), as TIFF bytes.
    pub(crate) fn small_tiff() -> Vec<u8> {
        let mut w = exif::experimental::Writer::new();
        let model = Field { tag: Tag::Model, ifd_num: In::PRIMARY, value: Value::Ascii(vec![b"Canon EOS R6".to_vec()]) };
        w.push_field(&model);
        let mut tiff = std::io::Cursor::new(Vec::new());
        w.write(&mut tiff, false).unwrap();
        tiff.into_inner()
    }

    fn reread(tiff: Vec<u8>) -> Exif {
        exif::Reader::new().read_raw(tiff).unwrap()
    }

    #[test]
    fn details_and_location_are_kept_and_removed_separately() {
        let src = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(tagged_jpeg())).unwrap();
        let c = look(&tagged_jpeg());
        assert!(c.details >= 3 && c.maker_notes);
        assert!(c.location.is_some() && !c.xmp && !c.iptc);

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
