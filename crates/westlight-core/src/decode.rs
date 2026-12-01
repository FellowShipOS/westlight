//! Decoding a file into RGBA pixels, the right way up.
//!
//! Orientation metadata is applied here, before anything is shown or
//! measured (spec, "Local editing requirements"). Sizes are checked before
//! the big allocations, so an oversized or damaged file fails with a message
//! instead of taking the machine's memory. Animated GIF and WebP keep their
//! frames, up to a memory budget; past it, the first frame is shown and the
//! note says why.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::time::Duration;

use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageReader, Limits};

use crate::format::Format;

/// The most pixels one picture may have (about 268 megapixels, 1 GiB of RGBA).
pub const MAX_PIXELS: u64 = 1 << 28;
/// The most memory all of an animation's frames may take together.
pub const MAX_ANIMATION_BYTES: u64 = 512 << 20;
/// The longest side an SVG is drawn at.
const SVG_LONGEST: f32 = 4096.0;

/// An RGBA picture.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    /// The picture as a PNG file's bytes.
    pub fn png(&self) -> Result<Vec<u8>, String> {
        use image::ImageEncoder;
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(&self.rgba, self.width, self.height, image::ExtendedColorType::Rgba8)
            .map_err(|e| format!("The picture couldn't be made into a PNG: {e}"))?;
        Ok(out)
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}×{})", self.width, self.height)
    }
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub picture: Picture,
    pub delay: Duration,
}

#[derive(Debug, Clone)]
pub enum Decoded {
    Still(Picture),
    /// Two or more frames.
    Animated(Vec<Frame>),
}

impl Decoded {
    pub fn size(&self) -> (u32, u32) {
        match self {
            Decoded::Still(p) => (p.width, p.height),
            Decoded::Animated(frames) => (frames[0].picture.width, frames[0].picture.height),
        }
    }
}

/// What came out of a file: the picture, and anything the person should
/// know about how it is shown.
#[derive(Debug, Clone)]
pub struct Opened {
    pub decoded: Decoded,
    pub note: Option<String>,
    /// A drawing's own size, when it is drawn at another (SVG).
    pub stated_size: Option<(u32, u32)>,
    /// Whether the file's orientation tag turned it to show it upright, so
    /// a program that ignores the tag would show it the wrong way round.
    pub turned: bool,
    /// The embedded colour profile's name, when there is one; its colours
    /// have been converted to sRGB for the screen.
    pub profile: Option<String>,
}

pub fn decode(path: &Path) -> Result<Opened, String> {
    let format = Format::of(path).ok_or_else(|| "Westlight can't open this type of file.".to_string())?;
    match format {
        Format::Svg => svg(path),
        Format::Gif | Format::Webp => match animation(path, format)? {
            Some(opened) => Ok(opened),
            None => still(path),
        },
        _ => still(path),
    }
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(1 << 16);
    limits.max_image_height = Some(1 << 16);
    limits.max_alloc = Some(MAX_PIXELS * 4 + (64 << 20));
    limits
}

fn too_big(width: u32, height: u32) -> Option<String> {
    (width as u64 * height as u64 > MAX_PIXELS).then(|| {
        format!("This picture is {width} × {height} pixels, more than Westlight can open ({} megapixels at most).", MAX_PIXELS / 1_000_000)
    })
}

fn readable(e: impl std::fmt::Display) -> String {
    format!("This picture couldn't be opened. The file may be damaged, or not the type its name says.\n\n({e})")
}

fn still(path: &Path) -> Result<Opened, String> {
    let mut reader = ImageReader::open(path).map_err(readable)?.with_guessed_format().map_err(readable)?;
    reader.limits(limits());
    let mut decoder = reader.into_decoder().map_err(readable)?;
    let (width, height) = decoder.dimensions();
    if let Some(why) = too_big(width, height) {
        return Err(why);
    }
    let orientation = decoder.orientation().ok().filter(|o| *o != image::metadata::Orientation::NoTransforms);
    let icc = decoder.icc_profile().ok().flatten();
    let mut image = DynamicImage::from_decoder(decoder).map_err(readable)?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    let (width, height) = (image.width(), image.height());
    let mut rgba = image.into_rgba8().into_raw();
    let mut note = None;
    let profile = match icc.as_deref().map(to_srgb_profile) {
        None => None,
        Some(Ok(source)) => {
            let name = profile_name(&source);
            if let Err(why) = convert_to_srgb(&source, &name, &mut rgba) {
                note = Some(why);
            }
            Some(name)
        }
        Some(Err(why)) => {
            note = Some(why);
            None
        }
    };
    Ok(Opened {
        decoded: Decoded::Still(Picture { width, height, rgba }),
        note,
        stated_size: None,
        turned: orientation.is_some(),
        profile,
    })
}

/// The upright, full-size pixels as stored, without colour conversion, and
/// the colour profile's bytes: what editing works on and saving writes, so
/// a photo keeps its own colours and profile (spec, "Metadata").
pub fn source(path: &Path) -> Result<(Picture, Option<Vec<u8>>), String> {
    let mut reader = ImageReader::open(path).map_err(readable)?.with_guessed_format().map_err(readable)?;
    reader.limits(limits());
    let mut decoder = reader.into_decoder().map_err(readable)?;
    let (width, height) = decoder.dimensions();
    if let Some(why) = too_big(width, height) {
        return Err(why);
    }
    let orientation = decoder.orientation().ok().filter(|o| *o != image::metadata::Orientation::NoTransforms);
    let icc = decoder.icc_profile().ok().flatten();
    let mut image = DynamicImage::from_decoder(decoder).map_err(readable)?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    let (width, height) = (image.width(), image.height());
    Ok((Picture { width, height, rgba: image.into_rgba8().into_raw() }, icc))
}

/// A copy for the screen: converted from the picture's profile to sRGB.
pub fn to_screen(picture: &Picture, icc: Option<&[u8]>) -> Picture {
    let mut shown = picture.clone();
    if let Some(Ok(profile)) = icc.map(to_srgb_profile) {
        let name = profile_name(&profile);
        let _ = convert_to_srgb(&profile, &name, &mut shown.rgba);
    }
    shown
}

fn to_srgb_profile(icc: &[u8]) -> Result<moxcms::ColorProfile, String> {
    moxcms::ColorProfile::new_from_slice(icc).map_err(|e| format!("The picture's colour profile couldn't be read ({e:?}); its colours may look off."))
}

/// A profile's name, as its description gives it.
pub fn profile_name(profile: &moxcms::ColorProfile) -> String {
    let text = match &profile.description {
        Some(moxcms::ProfileText::PlainString(s)) => s.clone(),
        Some(moxcms::ProfileText::Localizable(all)) => {
            all.iter().find(|l| l.language == "en").or(all.first()).map(|l| l.value.clone()).unwrap_or_default()
        }
        Some(moxcms::ProfileText::Description(d)) => {
            if d.unicode_string.is_empty() { d.ascii_string.clone() } else { d.unicode_string.clone() }
        }
        None => String::new(),
    };
    let text = text.trim_matches(char::from(0)).trim().to_string();
    if text.is_empty() { "Unnamed profile".into() } else { text }
}

/// Convert pixels in a profile to sRGB, in place; sRGB itself is left alone.
fn convert_to_srgb(source: &moxcms::ColorProfile, name: &str, rgba: &mut Vec<u8>) -> Result<(), String> {
    if name.to_ascii_lowercase().contains("srgb") {
        return Ok(());
    }
    let srgb = moxcms::ColorProfile::new_srgb();
    let transform = source
        .create_transform_8bit(moxcms::Layout::Rgba, &srgb, moxcms::Layout::Rgba, moxcms::TransformOptions::default())
        .map_err(|e| format!("The colours of \u{201c}{name}\u{201d} couldn't be converted for the screen ({e:?}); they may look off."))?;
    let mut out = vec![0u8; rgba.len()];
    transform.transform(rgba, &mut out).map_err(|e| format!("The colours couldn't be converted for the screen ({e:?})."))?;
    *rgba = out;
    Ok(())
}

/// The frames of an animated GIF or WebP; `None` when it has only one.
fn animation(path: &Path, format: Format) -> Result<Option<Opened>, String> {
    let file = BufReader::new(File::open(path).map_err(readable)?);
    let (width, height, frames) = match format {
        Format::Gif => {
            let decoder = image::codecs::gif::GifDecoder::new(file).map_err(readable)?;
            let (w, h) = decoder.dimensions();
            (w, h, decoder.into_frames())
        }
        Format::Webp => {
            let decoder = image::codecs::webp::WebPDecoder::new(file).map_err(readable)?;
            if !decoder.has_animation() {
                return Ok(None);
            }
            let (w, h) = decoder.dimensions();
            (w, h, decoder.into_frames())
        }
        _ => return Ok(None),
    };
    if let Some(why) = too_big(width, height) {
        return Err(why);
    }
    let frame_bytes = width as u64 * height as u64 * 4;
    let mut out: Vec<Frame> = Vec::new();
    let mut over_budget = false;
    for frame in frames {
        if (out.len() as u64 + 1) * frame_bytes > MAX_ANIMATION_BYTES {
            over_budget = true;
            break;
        }
        let frame = match frame {
            Ok(frame) => frame,
            // A damaged later frame: play what came before it.
            Err(e) if !out.is_empty() => {
                return Ok(Some(Opened { decoded: animated(out), note: Some(format!("Only the first frames could be read: {e}")), stated_size: None, turned: false, profile: None }));
            }
            Err(e) => return Err(readable(e)),
        };
        let (num, den) = frame.delay().numer_denom_ms();
        let ms = num.checked_div(den).unwrap_or(100);
        // Browsers treat very short delays as 100 ms; so does Westlight.
        let delay = Duration::from_millis(if ms < 20 { 100 } else { ms as u64 });
        let buffer = frame.into_buffer();
        let (w, h) = buffer.dimensions();
        out.push(Frame { picture: Picture { width: w, height: h, rgba: buffer.into_raw() }, delay });
    }
    match out.len() {
        0 => Err("This picture has no frames to show.".into()),
        1 => Ok(Some(Opened { decoded: Decoded::Still(out.remove(0).picture), note: None, stated_size: None, turned: false, profile: None })),
        _ if over_budget => Ok(Some(Opened {
            decoded: Decoded::Still(out.remove(0).picture),
            note: Some("This animation is too large to play; its first frame is shown.".into()),
            stated_size: None,
            turned: false,
            profile: None,
        })),
        _ => Ok(Some(Opened { decoded: animated(out), note: None, stated_size: None, turned: false, profile: None })),
    }
}

fn animated(frames: Vec<Frame>) -> Decoded {
    if frames.len() == 1 { Decoded::Still(frames.into_iter().next().unwrap().picture) } else { Decoded::Animated(frames) }
}

fn svg(path: &Path) -> Result<Opened, String> {
    use resvg::{tiny_skia, usvg};
    let data = std::fs::read(path).map_err(readable)?;
    let mut options = usvg::Options { resources_dir: path.parent().map(Path::to_path_buf), ..Default::default() };
    options.fontdb_mut().load_system_fonts();
    let tree = usvg::Tree::from_data(&data, &options).map_err(readable)?;
    let size = tree.size();
    // Drawn at its own size, or larger up to a limit for small drawings, so
    // zooming in stays sharp for a while.
    let longest = size.width().max(size.height()).max(1.0);
    let scale = (SVG_LONGEST.min(longest.max(1024.0))) / longest;
    let width = (size.width() * scale).round().max(1.0) as u32;
    let height = (size.height() * scale).round().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or_else(|| "This drawing has no size to show.".to_string())?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for pixel in pixmap.pixels() {
        let c = pixel.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    let stated = (size.width().round().max(1.0) as u32, size.height().round().max(1.0) as u32);
    Ok(Opened { decoded: Decoded::Still(Picture { width, height, rgba }), note: None, stated_size: Some(stated), turned: false, profile: None })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageEncoder, Rgba, RgbaImage};

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("westlight-decode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn a_png_decodes_to_its_pixels() {
        let path = temp("two.png");
        let mut img = RgbaImage::new(2, 1);
        img.put_pixel(1, 0, Rgba([255, 0, 0, 255]));
        img.save(&path).unwrap();
        let opened = decode(&path).unwrap();
        let Decoded::Still(p) = opened.decoded else { panic!("still") };
        assert_eq!((p.width, p.height), (2, 1));
        assert_eq!(&p.rgba[4..8], &[255, 0, 0, 255]);
        assert!(!opened.turned);
        // And back out as a PNG with the same pixels.
        let again = temp("again.png");
        std::fs::write(&again, p.png().unwrap()).unwrap();
        let Decoded::Still(q) = decode(&again).unwrap().decoded else { panic!("still") };
        assert_eq!(q.rgba, p.rgba);
    }

    #[test]
    fn jpeg_orientation_is_applied() {
        // A 4×2 JPEG tagged "rotate 90° clockwise" (orientation 6) opens as 2×4.
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .write_image(&[128u8; 4 * 2 * 3], 4, 2, image::ExtendedColorType::Rgb8)
            .unwrap();
        // EXIF APP1 segment with one IFD entry: orientation (0x0112) = 6.
        let exif: [u8; 34] = [
            0xFF, 0xE1, 0x00, 0x20, b'E', b'x', b'i', b'f', 0, 0, b'M', b'M', 0, 42, 0, 0, 0, 8, 0, 1, 0x01, 0x12, 0, 3, 0, 0,
            0, 1, 0, 6, 0, 0, 0, 0,
        ];
        let mut tagged = jpeg[..2].to_vec();
        tagged.extend_from_slice(&exif);
        tagged.extend_from_slice(&jpeg[2..]);
        let path = temp("turned.jpg");
        std::fs::write(&path, tagged).unwrap();
        let opened = decode(&path).unwrap();
        assert_eq!(opened.decoded.size(), (2, 4));
        assert!(opened.turned);
    }

    #[test]
    fn an_animated_gif_keeps_its_frames_and_delays() {
        use image::codecs::gif::GifEncoder;
        let path = temp("blink.gif");
        let mut out = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut out);
            for shade in [0u8, 255] {
                let frame = image::Frame::from_parts(
                    RgbaImage::from_pixel(3, 2, Rgba([shade, shade, shade, 255])),
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(200, 1),
                );
                enc.encode_frame(frame).unwrap();
            }
        }
        std::fs::write(&path, out).unwrap();
        let Decoded::Animated(frames) = decode(&path).unwrap().decoded else { panic!("animated") };
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].delay, Duration::from_millis(200));
        assert_eq!((frames[1].picture.width, frames[1].picture.height), (3, 2));
    }

    #[test]
    fn an_svg_is_drawn() {
        let path = temp("dot.svg");
        std::fs::write(&path, r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="red"/></svg>"#).unwrap();
        let opened = decode(&path).unwrap();
        assert_eq!(opened.stated_size, Some((20, 10)));
        let Decoded::Still(p) = opened.decoded else { panic!("still") };
        assert_eq!(p.width, 2 * p.height);
        assert_eq!(&p.rgba[..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn colours_in_another_profile_are_converted_for_the_screen() {
        // An orange in Display P3, which is a more saturated orange in sRGB.
        let mut p3 = moxcms::ColorProfile::new_display_p3();
        p3.description = Some(moxcms::ProfileText::PlainString("Display P3".into()));
        let mut png = Vec::new();
        let mut encoder = image::codecs::png::PngEncoder::new(&mut png);
        encoder.set_icc_profile(p3.encode().unwrap()).unwrap();
        encoder.write_image(&[220, 120, 40, 255], 1, 1, image::ExtendedColorType::Rgba8).unwrap();
        let path = temp("p3.png");
        std::fs::write(&path, png).unwrap();
        let opened = decode(&path).unwrap();
        assert_eq!(opened.profile.as_deref(), Some("Display P3"));
        assert!(opened.note.is_none(), "{:?}", opened.note);
        let Decoded::Still(p) = opened.decoded else { panic!("still") };
        assert!(p.rgba[0] > 220 && p.rgba[2] < 40, "P3 orange should be more saturated in sRGB: {:?}", &p.rgba[..4]);
        assert_eq!(p.rgba[3], 255);
    }

    #[test]
    fn a_damaged_file_gives_a_message_not_a_panic() {
        let path = temp("broken.jpg");
        std::fs::write(&path, b"not a jpeg").unwrap();
        assert!(decode(&path).is_err());
        assert!(decode(Path::new("/nonexistent/x.png")).is_err());
    }
}
