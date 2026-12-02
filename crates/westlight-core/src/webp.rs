//! Lossy WebP through the system's libwebp (Chris, 2026-12-02): the image
//! crate writes lossless WebP only. Three functions of libwebp's simple
//! encoding API are all Westlight needs, so they are declared here rather
//! than pulled in through a binding crate.
//!
//! The library is linked by its run-time name, `libwebp.so.7` (Debian's
//! `libwebp7`), so building needs no `libwebp-dev`; the installed program
//! depends on `libwebp7` as it would either way.

use std::ffi::{c_int, c_void};

use crate::decode::Picture;

#[link(name = "libwebp.so.7", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn WebPEncodeRGB(rgb: *const u8, width: c_int, height: c_int, stride: c_int, quality: f32, output: *mut *mut u8) -> usize;
    fn WebPEncodeRGBA(rgba: *const u8, width: c_int, height: c_int, stride: c_int, quality: f32, output: *mut *mut u8) -> usize;
    fn WebPFree(ptr: *mut c_void);
}

/// The longest side a WebP can have.
pub const MAX_SIDE: u32 = 16383;

/// A lossy WebP of the picture at `quality` (1 to 100), with see-through
/// parts kept when it has any. The file is a plain one: the caller adds the
/// colour profile and details (`packets::webp_with`).
pub fn encode_lossy(p: &Picture, quality: u8) -> Result<Vec<u8>, String> {
    if p.width == 0 || p.height == 0 {
        return Err("The picture has no pixels to save.".into());
    }
    if p.width > MAX_SIDE || p.height > MAX_SIDE {
        return Err(format!("WebP can't hold a picture over {MAX_SIDE} pixels on a side ({} \u{00d7} {}): save it as JPEG or PNG.", p.width, p.height));
    }
    let q = quality.clamp(1, 100) as f32;
    let (w, h) = (p.width as c_int, p.height as c_int);
    let mut out: *mut u8 = std::ptr::null_mut();
    let size = if crate::save::has_transparency(p) {
        // SAFETY: `rgba` holds width × height × 4 bytes, rows `4 * width` apart.
        unsafe { WebPEncodeRGBA(p.rgba.as_ptr(), w, h, w * 4, q, &mut out) }
    } else {
        let rgb: Vec<u8> = p.rgba.as_chunks::<4>().0.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
        // SAFETY: `rgb` holds width × height × 3 bytes, rows `3 * width` apart.
        unsafe { WebPEncodeRGB(rgb.as_ptr(), w, h, w * 3, q, &mut out) }
    };
    if out.is_null() {
        return Err("The picture couldn't be made into a WebP.".into());
    }
    // SAFETY: libwebp returned `size` bytes at `out`, ours to free once copied.
    let bytes = unsafe { std::slice::from_raw_parts(out, size) }.to_vec();
    unsafe { WebPFree(out.cast()) };
    if size == 0 {
        return Err("The picture couldn't be made into a WebP.".into());
    }
    Ok(bytes)
}

/// Whether a WebP file's picture is stored lossy (a `VP8 ` chunk) rather
/// than lossless (`VP8L`).
pub fn is_lossy(bytes: &[u8]) -> bool {
    bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" && bytes.windows(4).any(|w| w == b"VP8 ")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A smooth picture with some fine detail, as a photo has.
    pub(crate) fn photo(w: u32, h: u32, alpha: bool) -> Picture {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let n = ((x * 7919 + y * 104729) % 23) as u8;
                rgba.extend_from_slice(&[(x * 255 / w) as u8 ^ n, (y * 255 / h) as u8, 128u8.wrapping_add(n), if alpha && x < w / 2 { 100 } else { 255 }]);
            }
        }
        Picture { width: w, height: h, rgba }
    }

    #[test]
    fn a_lossy_webp_opens_near_the_picture_and_smaller_than_lossless() {
        for alpha in [false, true] {
            let p = photo(320, 200, alpha);
            let bytes = encode_lossy(&p, 80).unwrap();
            assert!(is_lossy(&bytes));
            let img = image::load_from_memory(&bytes).unwrap().to_rgba8();
            assert_eq!(img.dimensions(), (320, 200));
            let worst = img.as_raw().iter().zip(&p.rgba).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(worst < 80, "alpha {alpha}: off by {worst}");
            assert_eq!(img.get_pixel(10, 10).0[3], if alpha { 100 } else { 255 }, "see-through parts kept");
            let mut lossless = Vec::new();
            image::codecs::webp::WebPEncoder::new_lossless(&mut lossless)
                .encode(&p.rgba, 320, 200, image::ExtendedColorType::Rgba8)
                .unwrap();
            assert!(!is_lossy(&lossless));
            assert!(bytes.len() < lossless.len(), "alpha {alpha}: lossy {} vs lossless {}", bytes.len(), lossless.len());
        }
    }

    #[test]
    fn quality_changes_the_size() {
        let p = photo(320, 200, false);
        assert!(encode_lossy(&p, 40).unwrap().len() < encode_lossy(&p, 95).unwrap().len());
    }

    #[test]
    fn a_picture_too_big_for_webp_is_refused_with_a_reason() {
        let p = Picture { width: MAX_SIDE + 1, height: 1, rgba: vec![0; (MAX_SIDE as usize + 1) * 4] };
        assert!(encode_lossy(&p, 80).unwrap_err().contains("JPEG or PNG"));
    }
}
