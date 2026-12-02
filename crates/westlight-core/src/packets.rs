//! Where XMP and IPTC live in each file type, read and written by our own
//! code (the image encoders take EXIF and colour profiles, not these):
//!
//! - JPEG: XMP in an APP1 segment, IPTC in Photoshop's APP13; both put
//!   after the encoder's own segments. Extended XMP (spread over more
//!   segments, used for depth maps and the like) is never carried.
//! - PNG: XMP in an `iTXt` chunk, "XML:com.adobe.xmp", before the pixels.
//! - WebP: XMP in an `XMP ` chunk at the end, flagged in `VP8X` (which is
//!   added when the encoder wrote a simple file).

use std::io::Read;

use crate::save::Output;

const XMP_SIGNATURE: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const XMP_EXTENSION: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const PNG_XMP_KEYWORD: &[u8] = b"XML:com.adobe.xmp";
/// The largest payload one JPEG segment holds.
const SEGMENT_MOST: usize = 65533;

/// A picture's XMP packet and IPTC block (APP13 payload), as found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Extra {
    pub xmp: Option<Vec<u8>>,
    pub iptc: Option<Vec<u8>>,
}

pub fn read(bytes: &[u8]) -> Extra {
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut extra = Extra::default();
        for (marker, start, end) in jpeg_segments(bytes) {
            let payload = &bytes[start + 4..end];
            if marker == 0xE1 && extra.xmp.is_none() {
                extra.xmp = payload.strip_prefix(XMP_SIGNATURE).map(<[u8]>::to_vec);
            } else if marker == 0xED && extra.iptc.is_none() && payload.starts_with(crate::iptc::SIGNATURE) {
                extra.iptc = Some(payload.to_vec());
            }
        }
        extra
    } else if bytes.starts_with(PNG_SIGNATURE) {
        Extra { xmp: png_chunks(bytes).into_iter().filter(|(kind, _, _)| kind == b"iTXt").find_map(|(_, data, _)| png_xmp(data)), iptc: None }
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Extra { xmp: webp_chunks(bytes).into_iter().find(|(kind, _, _)| kind == b"XMP ").map(|(_, data, _)| data.to_vec()), iptc: None }
    } else {
        Extra::default()
    }
}

/// The JPEG's segments before the image data: (marker, start, end) of each.
pub(crate) fn jpeg_segments(jpeg: &[u8]) -> Vec<(u8, usize, usize)> {
    let mut found = Vec::new();
    if jpeg.len() < 4 || jpeg[0] != 0xFF || jpeg[1] != 0xD8 {
        return found;
    }
    let mut at = 2;
    while at + 4 <= jpeg.len() && jpeg[at] == 0xFF {
        let marker = jpeg[at + 1];
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        let len = u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]) as usize;
        let end = at + 2 + len;
        if end > jpeg.len() {
            break;
        }
        found.push((marker, at, end));
        at = end;
    }
    found
}

pub(crate) fn is_jpeg_exif(jpeg: &[u8], (marker, start, end): (u8, usize, usize)) -> bool {
    marker == 0xE1 && jpeg[start + 4..end].starts_with(b"Exif\0\0")
}

fn is_jpeg_extra(jpeg: &[u8], (marker, start, end): (u8, usize, usize)) -> bool {
    let payload = &jpeg[start + 4..end];
    (marker == 0xE1 && (payload.starts_with(XMP_SIGNATURE) || payload.starts_with(XMP_EXTENSION))) || (marker == 0xED && payload.starts_with(crate::iptc::SIGNATURE))
}

/// The JPEG without its XMP and IPTC (and EXIF, if `exif`).
pub(crate) fn strip_jpeg(jpeg: &[u8], exif: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(jpeg.len());
    let mut at = 0;
    for s in jpeg_segments(jpeg) {
        if is_jpeg_extra(jpeg, s) || (exif && is_jpeg_exif(jpeg, s)) {
            out.extend_from_slice(&jpeg[at..s.1]);
            at = s.2;
        }
    }
    out.extend_from_slice(&jpeg[at..]);
    out
}

fn segment(marker: u8, parts: &[&[u8]]) -> Option<Vec<u8>> {
    let len: usize = parts.iter().map(|p| p.len()).sum();
    if len > SEGMENT_MOST {
        return None;
    }
    let mut out = vec![0xFF, marker];
    out.extend_from_slice(&((len + 2) as u16).to_be_bytes());
    for p in parts {
        out.extend_from_slice(p);
    }
    Some(out)
}

/// XMP and IPTC put into a JPEG after its leading APP segments. An XMP
/// packet too large for one segment is left out (it would need extended
/// XMP, which isn't written).
pub fn insert_jpeg(jpeg: &[u8], xmp: Option<&[u8]>, iptc: Option<&[u8]>) -> Vec<u8> {
    let after = jpeg_segments(jpeg).iter().take_while(|s| (0xE0..=0xEF).contains(&s.0)).last().map(|s| s.2).unwrap_or(2);
    let mut out = Vec::with_capacity(jpeg.len() + xmp.map_or(0, <[u8]>::len) + iptc.map_or(0, <[u8]>::len) + 64);
    out.extend_from_slice(&jpeg[..after]);
    if let Some(seg) = xmp.and_then(|x| segment(0xE1, &[XMP_SIGNATURE, x])) {
        out.extend_from_slice(&seg);
    }
    if let Some(seg) = iptc.and_then(|i| segment(0xED, &[i])) {
        out.extend_from_slice(&seg);
    }
    out.extend_from_slice(&jpeg[after..]);
    out
}

/// PNG chunks: (type, data, start of the chunk).
fn png_chunks(png: &[u8]) -> Vec<([u8; 4], &[u8], usize)> {
    let mut found = Vec::new();
    let mut at = PNG_SIGNATURE.len();
    while at + 12 <= png.len() {
        let len = u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]) as usize;
        let kind = [png[at + 4], png[at + 5], png[at + 6], png[at + 7]];
        let Some(data) = png.get(at + 8..at + 8 + len) else { break };
        found.push((kind, data, at));
        at += 12 + len;
    }
    found
}

/// An `iTXt` chunk's XMP, if it is one.
fn png_xmp(data: &[u8]) -> Option<Vec<u8>> {
    let rest = data.strip_prefix(PNG_XMP_KEYWORD)?.strip_prefix(b"\0")?;
    let (&compressed, rest) = rest.split_first()?;
    let rest = rest.get(1..)?;
    // Language tag and translated keyword, each ended by a zero.
    let lang = rest.iter().position(|&b| b == 0)?;
    let rest = &rest[lang + 1..];
    let word = rest.iter().position(|&b| b == 0)?;
    let text = &rest[word + 1..];
    if compressed == 1 {
        let mut out = Vec::new();
        flate2::read::ZlibDecoder::new(text).read_to_end(&mut out).ok()?;
        Some(out)
    } else {
        Some(text.to_vec())
    }
}

/// XMP put into a PNG before its first image data.
pub fn insert_png(png: &[u8], xmp: &[u8]) -> Vec<u8> {
    let Some(&(_, _, at)) = png_chunks(png).iter().find(|(kind, _, _)| kind == b"IDAT") else { return png.to_vec() };
    let mut data = PNG_XMP_KEYWORD.to_vec();
    data.extend_from_slice(&[0, 0, 0, 0, 0]);
    data.extend_from_slice(xmp);
    let mut chunk = (data.len() as u32).to_be_bytes().to_vec();
    chunk.extend_from_slice(b"iTXt");
    chunk.extend_from_slice(&data);
    let mut crc = crc32fast::Hasher::new();
    crc.update(b"iTXt");
    crc.update(&data);
    chunk.extend_from_slice(&crc.finalize().to_be_bytes());
    let mut out = Vec::with_capacity(png.len() + chunk.len());
    out.extend_from_slice(&png[..at]);
    out.extend_from_slice(&chunk);
    out.extend_from_slice(&png[at..]);
    out
}

/// WebP chunks: (fourcc, data, start of the chunk).
fn webp_chunks(webp: &[u8]) -> Vec<([u8; 4], &[u8], usize)> {
    let mut found = Vec::new();
    let mut at = 12;
    while at + 8 <= webp.len() {
        let kind = [webp[at], webp[at + 1], webp[at + 2], webp[at + 3]];
        let len = u32::from_le_bytes([webp[at + 4], webp[at + 5], webp[at + 6], webp[at + 7]]) as usize;
        let Some(data) = webp.get(at + 8..at + 8 + len) else { break };
        found.push((kind, data, at));
        at += 8 + len + len % 2;
    }
    found
}

fn webp_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = kind.to_vec();
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    out
}

const VP8X_XMP: u8 = 0x04;
const VP8X_EXIF: u8 = 0x08;
const VP8X_ALPHA: u8 = 0x10;
const VP8X_ICC: u8 = 0x20;

/// A plain WebP (libwebp's output) given a colour profile and EXIF: the
/// `VP8X` header that says so, `ICCP` before the picture, `EXIF` after it,
/// in the order the WebP container sets.
pub fn webp_with(webp: &[u8], icc: Option<&[u8]>, exif: Option<&[u8]>, (w, h): (u32, u32)) -> Vec<u8> {
    if icc.is_none() && exif.is_none() {
        return webp.to_vec();
    }
    let chunks = webp_chunks(webp);
    let picture: Vec<_> = chunks.iter().filter(|(k, _, _)| matches!(k, b"ALPH" | b"VP8 " | b"VP8L")).collect();
    if picture.is_empty() {
        return webp.to_vec();
    }
    let alpha = picture.iter().any(|(k, _, _)| k == b"ALPH")
        || chunks.iter().any(|(k, d, _)| k == b"VP8X" && d.first().is_some_and(|f| f & VP8X_ALPHA != 0));
    let mut flags = if alpha { VP8X_ALPHA } else { 0 };
    if icc.is_some() {
        flags |= VP8X_ICC;
    }
    if exif.is_some() {
        flags |= VP8X_EXIF;
    }
    let mut vp8x = vec![flags, 0, 0, 0];
    vp8x.extend_from_slice(&(w.saturating_sub(1)).to_le_bytes()[..3]);
    vp8x.extend_from_slice(&(h.saturating_sub(1)).to_le_bytes()[..3]);
    let mut out = b"RIFF\0\0\0\0WEBP".to_vec();
    out.extend_from_slice(&webp_chunk(b"VP8X", &vp8x));
    if let Some(icc) = icc {
        out.extend_from_slice(&webp_chunk(b"ICCP", icc));
    }
    for (kind, data, _) in picture {
        out.extend_from_slice(&webp_chunk(kind, data));
    }
    if let Some(exif) = exif {
        out.extend_from_slice(&webp_chunk(b"EXIF", exif));
    }
    let riff = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&riff.to_le_bytes());
    out
}

/// XMP put at the end of a WebP and flagged; a simple file gets the
/// `VP8X` header that says so, with the picture's size and whether it has
/// see-through parts.
pub fn insert_webp(webp: &[u8], xmp: &[u8], (w, h): (u32, u32), alpha: bool) -> Vec<u8> {
    let chunks = webp_chunks(webp);
    let Some(first) = chunks.first() else { return webp.to_vec() };
    let mut out = webp[..12].to_vec();
    if &first.0 == b"VP8X" {
        let mut body = webp[12..].to_vec();
        body[8] |= VP8X_XMP;
        out.extend_from_slice(&body);
    } else {
        let mut vp8x = vec![VP8X_XMP | if alpha { VP8X_ALPHA } else { 0 }, 0, 0, 0];
        vp8x.extend_from_slice(&(w.saturating_sub(1)).to_le_bytes()[..3]);
        vp8x.extend_from_slice(&(h.saturating_sub(1)).to_le_bytes()[..3]);
        out.extend_from_slice(&webp_chunk(b"VP8X", &vp8x));
        out.extend_from_slice(&webp[12..]);
    }
    out.extend_from_slice(&webp_chunk(b"XMP ", xmp));
    let riff = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&riff.to_le_bytes());
    out
}

/// The encoded picture with the XMP and IPTC its type can hold.
pub fn insert(bytes: Vec<u8>, output: Output, xmp: Option<&[u8]>, iptc: Option<&[u8]>, size: (u32, u32), alpha: bool) -> Vec<u8> {
    match (output, xmp) {
        (Output::Jpeg, _) if xmp.is_some() || iptc.is_some() => insert_jpeg(&bytes, xmp, iptc),
        (Output::Png, Some(x)) => insert_png(&bytes, x),
        (Output::Webp, Some(x)) => insert_webp(&bytes, x, size, alpha),
        _ => bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::Picture;
    use crate::save::{Request, encode};

    const XMP: &[u8] = b"<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"/>";
    const IPTC: &[u8] = b"Photoshop 3.0\08BIM\x04\x04\0\0\0\0\0\x08\x1c\x02\x78\0\x03abc";

    fn picture(alpha: u8) -> Picture {
        Picture { width: 3, height: 2, rgba: [10, 200, 30, alpha].repeat(6) }
    }

    fn saved(output: Output, p: &Picture, exif: bool) -> Vec<u8> {
        saved_as(output, false, p, exif)
    }

    fn saved_as(output: Output, lossy: bool, p: &Picture, exif: bool) -> Vec<u8> {
        let tiff = exif.then(crate::metadata::tests::small_tiff);
        let req = Request { picture: p, output, quality: 90, lossy, exif: tiff, icc: None, background: [255; 3], xmp: Some(XMP.to_vec()), iptc: Some(IPTC.to_vec()) };
        encode(&req).unwrap()
    }

    #[test]
    fn each_type_carries_xmp_and_jpeg_iptc_and_still_opens() {
        for output in Output::ALL {
            for exif in [false, true] {
                for alpha in [255, 128] {
                    let p = picture(alpha);
                    let bytes = saved(output, &p, exif);
                    let back = read(&bytes);
                    assert_eq!(back.xmp.as_deref(), Some(XMP), "{output:?} exif {exif} alpha {alpha}");
                    assert_eq!(back.iptc.is_some(), output == Output::Jpeg, "{output:?}");
                    let img = image::load_from_memory(&bytes).unwrap_or_else(|e| panic!("{output:?} exif {exif} alpha {alpha}: {e}"));
                    assert_eq!((img.width(), img.height()), (3, 2));
                    if output == Output::Webp {
                        let px = img.to_rgba8().get_pixel(0, 0).0;
                        assert_eq!(px, [10, 200, 30, alpha]);
                    }
                    if exif {
                        assert!(crate::metadata::read_bytes(&bytes).is_some(), "{output:?} keeps its EXIF beside the XMP");
                    }
                }
            }
        }
    }

    #[test]
    fn a_lossy_webp_carries_profile_exif_and_xmp_and_still_opens() {
        let icc = b"a colour profile".to_vec();
        for alpha in [255, 128] {
            for exif in [false, true] {
                let p = crate::webp::tests::photo(64, 48, alpha != 255);
                let tiff = exif.then(crate::metadata::tests::small_tiff);
                let req = Request { picture: &p, output: Output::Webp, quality: 80, lossy: true, exif: tiff, icc: Some(icc.clone()), background: [255; 3], xmp: Some(XMP.to_vec()), iptc: Some(IPTC.to_vec()) };
                let bytes = encode(&req).unwrap();
                let what = format!("alpha {alpha} exif {exif}");
                assert!(crate::webp::is_lossy(&bytes), "{what}");
                let kinds: Vec<[u8; 4]> = webp_chunks(&bytes).iter().map(|c| c.0).collect();
                let mut want = vec![*b"VP8X", *b"ICCP"];
                if alpha != 255 {
                    want.push(*b"ALPH");
                }
                want.push(*b"VP8 ");
                if exif {
                    want.push(*b"EXIF");
                }
                want.push(*b"XMP ");
                assert_eq!(kinds, want, "{what}: chunks in the container's order");
                assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize, bytes.len() - 8, "{what}");
                assert_eq!(read(&bytes).xmp.as_deref(), Some(XMP), "{what}");
                assert_eq!(crate::metadata::read_bytes(&bytes).is_some(), exif, "{what}");
                use image::ImageDecoder;
                let mut dec = image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(&bytes)).unwrap();
                assert_eq!(dec.icc_profile().unwrap(), Some(icc.clone()), "{what}");
                let img = image::load_from_memory(&bytes).unwrap_or_else(|e| panic!("{what}: {e}")).to_rgba8();
                assert_eq!(img.dimensions(), (64, 48));
                assert_eq!(img.get_pixel(1, 1).0[3], if alpha == 255 { 255 } else { 100 }, "{what}");
            }
        }
    }

    #[test]
    fn png_xmp_is_read_compressed_too() {
        use std::io::Write;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(XMP).unwrap();
        let mut data = PNG_XMP_KEYWORD.to_vec();
        data.extend_from_slice(&[0, 1, 0, b'e', b'n', 0, 0]);
        data.extend_from_slice(&z.finish().unwrap());
        assert_eq!(png_xmp(&data).as_deref(), Some(XMP));
    }

    #[test]
    fn stripping_a_jpeg_takes_only_its_xmp_and_iptc() {
        let bytes = saved(Output::Jpeg, &picture(255), true);
        let bare = strip_jpeg(&bytes, false);
        assert_eq!(read(&bare), Extra::default());
        assert!(crate::metadata::read_bytes(&bare).is_some());
        assert!(crate::metadata::read_bytes(&strip_jpeg(&bytes, true)).is_none());
        image::load_from_memory(&bare).unwrap();
    }
}
