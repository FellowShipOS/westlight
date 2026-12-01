//! Straighten (spec, "Straighten"): turn the picture by a small angle and
//! crop to a rectangle inside the turned picture, so no empty corners
//! appear. The turn is resampled once, bicubic, from the pixels before it.

use crate::decode::Picture;

/// The largest angle either way, in tenths of a degree.
pub const MOST: i16 = 450;

fn radians(tenths: i16) -> f64 {
    (tenths.clamp(-MOST, MOST) as f64 / 10.0).to_radians()
}

/// The rectangle kept after turning a `width` × `height` picture by
/// `tenths` of a degree: with `keep_shape`, the largest one of the
/// picture's own proportions; otherwise the largest of any shape.
pub fn inscribed((width, height): (u32, u32), tenths: i16, keep_shape: bool) -> (f64, f64) {
    let (w, h) = (width.max(1) as f64, height.max(1) as f64);
    let a = radians(tenths);
    let (sin, cos) = (a.sin().abs(), a.cos().abs());
    if sin < 1e-12 {
        return (w, h);
    }
    if keep_shape {
        // A centred w·s × h·s rectangle fits while both its turned extents do.
        let s = (w / (w * cos + h * sin)).min(h / (w * sin + h * cos));
        return (w * s, h * s);
    }
    // The largest-area rectangle in a turned rectangle.
    let (long, short) = if w >= h { (w, h) } else { (h, w) };
    if short <= 2.0 * sin * cos * long || (sin - cos).abs() < 1e-10 {
        let x = 0.5 * short;
        if w >= h { (x / sin, x / cos) } else { (x / cos, x / sin) }
    } else {
        let cos2 = cos * cos - sin * sin;
        ((w * cos - h * sin) / cos2, (h * cos - w * sin) / cos2)
    }
}

/// The pixel size after straightening.
pub fn size_after(size: (u32, u32), tenths: i16, keep_shape: bool) -> (u32, u32) {
    if tenths == 0 {
        return size;
    }
    let (w, h) = inscribed(size, tenths, keep_shape);
    ((w.floor() as u32).max(1), (h.floor() as u32).max(1))
}

/// Catmull-Rom weights for the four pixels round a point `t` past the
/// second.
fn weights(t: f64) -> [f64; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        0.5 * (-t3 + 2.0 * t2 - t),
        0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
        0.5 * (-3.0 * t3 + 4.0 * t2 + t),
        0.5 * (t3 - t2),
    ]
}

/// Turn the picture clockwise by `tenths` of a degree (anticlockwise when
/// negative) and keep the rectangle `inscribed` gives, centred.
pub fn straighten(picture: &Picture, tenths: i16, keep_shape: bool) -> Picture {
    if tenths == 0 {
        return picture.clone();
    }
    let (sw, sh) = (picture.width as usize, picture.height as usize);
    let (ow, oh) = size_after((picture.width, picture.height), tenths, keep_shape);
    let (ow, oh) = (ow as usize, oh as usize);
    let a = radians(tenths);
    let (sin, cos) = (a.sin(), a.cos());
    let src = &picture.rgba;
    let mut out = vec![0u8; ow * oh * 4];
    let pixel = |x: isize, y: isize| -> [f64; 4] {
        let x = x.clamp(0, sw as isize - 1) as usize;
        let y = y.clamp(0, sh as isize - 1) as usize;
        let i = (y * sw + x) * 4;
        let alpha = src[i + 3] as f64;
        // Premultiplied, so see-through pixels don't bleed their colour.
        [src[i] as f64 * alpha, src[i + 1] as f64 * alpha, src[i + 2] as f64 * alpha, alpha]
    };
    let row = |y: usize, line: &mut [u8]| {
        let dy = y as f64 + 0.5 - oh as f64 / 2.0;
        for x in 0..ow {
            let dx = x as f64 + 0.5 - ow as f64 / 2.0;
            // Back from the turned picture to the source: the opposite turn.
            let sx = dx * cos + dy * sin + sw as f64 / 2.0 - 0.5;
            let sy = -dx * sin + dy * cos + sh as f64 / 2.0 - 0.5;
            let (fx, fy) = (sx.floor(), sy.floor());
            let (wx, wy) = (weights(sx - fx), weights(sy - fy));
            let mut sum = [0.0f64; 4];
            for (j, wyj) in wy.iter().enumerate() {
                for (i, wxi) in wx.iter().enumerate() {
                    let p = pixel(fx as isize + i as isize - 1, fy as isize + j as isize - 1);
                    let w = wxi * wyj;
                    for c in 0..4 {
                        sum[c] += p[c] * w;
                    }
                }
            }
            let alpha = sum[3].clamp(0.0, 255.0);
            let o = &mut line[x * 4..x * 4 + 4];
            for c in 0..3 {
                o[c] = if alpha > 0.0 { (sum[c] / alpha).round().clamp(0.0, 255.0) as u8 } else { 0 };
            }
            o[3] = alpha.round() as u8;
        }
    };
    // Bands of rows on each processor.
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(16);
    let band = oh.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (b, chunk) in out.chunks_mut(band * ow * 4).enumerate() {
            let row = &row;
            scope.spawn(move || {
                for (k, line) in chunk.chunks_mut(ow * 4).enumerate() {
                    row(b * band + k, line);
                }
            });
        }
    });
    Picture { width: ow as u32, height: oh as u32, rgba: out }
}

/// The turn that makes a line level or upright, whichever is nearer: the
/// line runs at `line` degrees on screen (clockwise from level) over the
/// picture already turned by `now` tenths.
pub fn levelling(line: f64, now: i16) -> i16 {
    let in_picture = line - now as f64 / 10.0;
    let mut turn = -in_picture;
    turn -= 90.0 * (turn / 90.0).round();
    ((turn * 10.0).round() as i16).clamp(-MOST, MOST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_turn_keeps_everything() {
        assert_eq!(size_after((4000, 3000), 0, true), (4000, 3000));
        let p = Picture { width: 2, height: 1, rgba: vec![1, 2, 3, 255, 4, 5, 6, 255] };
        assert_eq!(straighten(&p, 0, true), p);
    }

    #[test]
    fn the_kept_rectangle_fits_inside_the_turned_picture() {
        for tenths in [5, 30, -30, 100, -250, 450] {
            for keep in [true, false] {
                let (w, h) = inscribed((4000, 3000), tenths, keep);
                let a = radians(tenths);
                let (s, c) = (a.sin().abs(), a.cos().abs());
                assert!(w * c + h * s <= 4000.0 + 1e-6 && w * s + h * c <= 3000.0 + 1e-6, "{tenths} {keep}: {w}×{h}");
                if keep {
                    assert!((w / h - 4.0 / 3.0).abs() < 1e-9, "the shape is kept");
                }
            }
            // Any shape keeps at least as much as the picture's own shape.
            let (kw, kh) = inscribed((4000, 3000), tenths, true);
            let (aw, ah) = inscribed((4000, 3000), tenths, false);
            assert!(aw * ah >= kw * kh - 1e-6);
        }
        // 3° on a 4000×3000 photo keeps about 94% of each side.
        assert_eq!(size_after((4000, 3000), 30, true), (3743, 2807));
    }

    #[test]
    fn a_turned_line_comes_out_level() {
        // A 200×200 picture with a dark line through the middle, turned 3°.
        let mut level = Picture { width: 200, height: 200, rgba: vec![255; 200 * 200 * 4] };
        for x in 0..200 {
            for y in 99..101 {
                let i = (y * 200 + x) * 4;
                level.rgba[i..i + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
        let tilted = straighten(&level, 30, false);
        // Straightening back by −3° puts the line level again: the darkest
        // row is the same at both ends.
        let back = straighten(&tilted, -30, false);
        let darkest = |p: &Picture, x: usize| (0..p.height as usize).min_by_key(|y| p.rgba[(y * p.width as usize + x) * 4]).unwrap();
        let (l, r) = (darkest(&back, 20), darkest(&back, back.width as usize - 20));
        assert!(l.abs_diff(r) <= 1, "level within a pixel: {l} and {r}");
        // And the tilted one slopes down to the right (clockwise).
        let (l, r) = (darkest(&tilted, 10), darkest(&tilted, tilted.width as usize - 10));
        assert!(r > l + 5, "turned clockwise: {l} then {r}");
    }

    #[test]
    fn see_through_pixels_keep_their_edges_clean() {
        // Opaque red beside fully clear green: no green fringe on the red.
        let mut rgba = Vec::new();
        for y in 0..40 {
            for x in 0..40 {
                let _ = y;
                rgba.extend_from_slice(if x < 20 { &[255, 0, 0, 255] } else { &[0, 255, 0, 0] });
            }
        }
        let p = straighten(&Picture { width: 40, height: 40, rgba }, 50, false);
        for px in p.rgba.chunks(4).filter(|c| c[3] > 0) {
            assert!(px[1] < 8, "no green in a visible pixel: {px:?}");
        }
    }

    #[test]
    fn drawing_along_a_line_sets_the_turn() {
        // A horizon at 3° clockwise on screen, nothing turned yet: −3°.
        assert_eq!(levelling(3.0, 0), -30);
        // The same horizon while already turned −1°: it now shows at 2°,
        // and the turn becomes −3° all the same.
        assert_eq!(levelling(2.0, -10), -30);
        // A nearly upright line makes it upright.
        assert_eq!(levelling(88.0, 0), 20);
        assert_eq!(levelling(-91.5, 0), 15);
    }
}
