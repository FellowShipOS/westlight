//! Editing (spec phase 2): a picture's edits are a list of operations on the
//! full-size, upright pixels, never on the reduced copy on screen, so the
//! result is the same whatever the zoom and can be rebuilt from the source
//! at any time. Undo and Redo move operations between two lists.

use image::{RgbaImage, imageops};

use crate::decode::Picture;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// A quarter turn clockwise.
    RotateRight,
    /// A quarter turn anticlockwise.
    RotateLeft,
    /// Mirror left to right.
    FlipHorizontal,
    /// Mirror top to bottom.
    FlipVertical,
    /// Keep this rectangle, in the pixels as they are at this point.
    Crop { x: u32, y: u32, width: u32, height: u32 },
    /// Scale to this size.
    Resize { width: u32, height: u32 },
    /// Turn by a small angle, in tenths of a degree clockwise, and crop to
    /// the rectangle inside (spec, "Straighten").
    Straighten { tenths: i16, keep_shape: bool },
}

impl Op {
    /// Whether a JPEG can take this without being decoded and encoded again
    /// (spec, "Lossless JPEG rotate and flip").
    pub fn is_lossless(self) -> bool {
        matches!(self, Op::RotateRight | Op::RotateLeft | Op::FlipHorizontal | Op::FlipVertical)
    }

    /// The size after this operation, from the size before it.
    pub fn size_after(self, (w, h): (u32, u32)) -> (u32, u32) {
        match self {
            Op::RotateRight | Op::RotateLeft => (h, w),
            Op::FlipHorizontal | Op::FlipVertical => (w, h),
            Op::Crop { width, height, .. } | Op::Resize { width, height } => (width, height),
            Op::Straighten { tenths, keep_shape } => crate::straighten::size_after((w, h), tenths, keep_shape),
        }
    }

    /// In words, for Undo's tooltip and the history.
    pub fn words(self) -> &'static str {
        match self {
            Op::RotateRight => "Rotate right",
            Op::RotateLeft => "Rotate left",
            Op::FlipHorizontal => "Flip left to right",
            Op::FlipVertical => "Flip upside down",
            Op::Crop { .. } => "Crop",
            Op::Resize { .. } => "Resize",
            Op::Straighten { .. } => "Straighten",
        }
    }
}

/// The edits made to one picture.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct History {
    done: Vec<Op>,
    undone: Vec<Op>,
}

impl History {
    /// A new edit; anything undone before it can no longer be redone.
    pub fn push(&mut self, op: Op) {
        self.done.push(op);
        self.undone.clear();
    }

    pub fn undo(&mut self) -> Option<Op> {
        let op = self.done.pop()?;
        self.undone.push(op);
        Some(op)
    }

    pub fn redo(&mut self) -> Option<Op> {
        let op = self.undone.pop()?;
        self.done.push(op);
        Some(op)
    }

    pub fn ops(&self) -> &[Op] {
        &self.done
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    pub fn changes(&self) -> usize {
        self.done.len()
    }

    /// Only quarter turns and flips so far: a JPEG can be saved without
    /// losing quality (the status bar says so).
    pub fn lossless_only(&self) -> bool {
        !self.done.is_empty() && self.done.iter().all(|op| op.is_lossless())
    }

    /// The last edit, when it is a straighten: changing the angle again
    /// replaces it rather than turning the pixels twice.
    pub fn last_straighten(&self) -> Option<(i16, bool)> {
        match self.done.last() {
            Some(Op::Straighten { tenths, keep_shape }) => Some((*tenths, *keep_shape)),
            _ => None,
        }
    }

    pub fn size_after(&self, size: (u32, u32)) -> (u32, u32) {
        self.done.iter().fold(size, |s, op| op.size_after(s))
    }
}

/// One operation on the pixels.
pub fn apply_one(picture: &Picture, op: Op) -> Picture {
    if let Op::Straighten { tenths, keep_shape } = op {
        return crate::straighten::straighten(picture, tenths, keep_shape);
    }
    let image = RgbaImage::from_raw(picture.width, picture.height, picture.rgba.clone()).expect("pixels match the size");
    let out = match op {
        Op::RotateRight => imageops::rotate90(&image),
        Op::RotateLeft => imageops::rotate270(&image),
        Op::FlipHorizontal => imageops::flip_horizontal(&image),
        Op::FlipVertical => imageops::flip_vertical(&image),
        Op::Crop { x, y, width, height } => {
            let x = x.min(image.width().saturating_sub(1));
            let y = y.min(image.height().saturating_sub(1));
            let width = width.clamp(1, image.width() - x);
            let height = height.clamp(1, image.height() - y);
            imageops::crop_imm(&image, x, y, width, height).to_image()
        }
        Op::Resize { width, height } => {
            imageops::resize(&image, width.max(1), height.max(1), imageops::FilterType::Lanczos3)
        }
        Op::Straighten { .. } => unreachable!("straightened above"),
    };
    let (width, height) = out.dimensions();
    Picture { width, height, rgba: out.into_raw() }
}

/// All the operations, in order, from the source pixels.
pub fn apply(source: &Picture, ops: &[Op]) -> Picture {
    ops.iter().fold(source.clone(), |p, op| apply_one(&p, *op))
}

/// The picture no larger than `most` pixels a side, for the screen.
pub fn shrink(picture: Picture, most: u32) -> Picture {
    if picture.width <= most && picture.height <= most {
        return picture;
    }
    let scale = most as f64 / picture.width.max(picture.height) as f64;
    let w = ((picture.width as f64 * scale).round() as u32).max(1);
    let h = ((picture.height as f64 * scale).round() as u32).max(1);
    let full = RgbaImage::from_raw(picture.width, picture.height, picture.rgba).expect("pixels match the size");
    let small = imageops::resize(&full, w, h, imageops::FilterType::Triangle);
    Picture { width: w, height: h, rgba: small.into_raw() }
}

/// The other side of a size with the ratio kept: the height for a width,
/// or the width for a height.
pub fn keep_ratio(from: (u32, u32), side: u32) -> u32 {
    let (w, h) = (from.0.max(1) as f64, from.1.max(1) as f64);
    ((side as f64) * h / w).round().max(1.0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3×2 picture whose red channel numbers the pixels:
    /// 0 1 2
    /// 3 4 5
    fn numbered() -> Picture {
        let mut rgba = Vec::new();
        for n in 0..6u8 {
            rgba.extend_from_slice(&[n, 0, 0, 255]);
        }
        Picture { width: 3, height: 2, rgba }
    }

    fn reds(p: &Picture) -> Vec<u8> {
        p.rgba.chunks(4).map(|c| c[0]).collect()
    }

    #[test]
    fn turns_and_flips_move_the_pixels_where_they_should() {
        let p = numbered();
        let right = apply_one(&p, Op::RotateRight);
        assert_eq!((right.width, right.height), (2, 3));
        assert_eq!(reds(&right), [3, 0, 4, 1, 5, 2]);
        let left = apply_one(&p, Op::RotateLeft);
        assert_eq!(reds(&left), [2, 5, 1, 4, 0, 3]);
        assert_eq!(reds(&apply_one(&p, Op::FlipHorizontal)), [2, 1, 0, 5, 4, 3]);
        assert_eq!(reds(&apply_one(&p, Op::FlipVertical)), [3, 4, 5, 0, 1, 2]);
        // Four quarter turns, or a turn there and back, come home.
        assert_eq!(apply(&p, &[Op::RotateRight; 4]), p);
        assert_eq!(apply(&p, &[Op::RotateRight, Op::RotateLeft]), p);
    }

    #[test]
    fn crop_and_resize_give_the_size_asked_for() {
        let p = numbered();
        let c = apply_one(&p, Op::Crop { x: 1, y: 0, width: 2, height: 2 });
        assert_eq!(reds(&c), [1, 2, 4, 5]);
        let r = apply_one(&p, Op::Resize { width: 30, height: 20 });
        assert_eq!((r.width, r.height), (30, 20));
        // A crop past the edge stops at it.
        let c = apply_one(&p, Op::Crop { x: 2, y: 1, width: 10, height: 10 });
        assert_eq!((c.width, c.height), (1, 1));
    }

    #[test]
    fn history_undoes_redoes_and_counts() {
        let mut h = History::default();
        assert!(!h.can_undo() && !h.lossless_only());
        h.push(Op::RotateRight);
        h.push(Op::FlipHorizontal);
        assert!(h.lossless_only());
        assert_eq!(h.size_after((3, 2)), (2, 3));
        h.push(Op::Resize { width: 10, height: 15 });
        assert!(!h.lossless_only());
        assert_eq!(h.undo(), Some(Op::Resize { width: 10, height: 15 }));
        assert_eq!(h.changes(), 2);
        assert_eq!(h.redo(), Some(Op::Resize { width: 10, height: 15 }));
        h.undo();
        h.push(Op::RotateLeft);
        assert!(!h.can_redo(), "a new edit clears what was undone");
        assert_eq!(h.ops(), [Op::RotateRight, Op::FlipHorizontal, Op::RotateLeft]);
    }

    #[test]
    fn straighten_counts_as_an_edit_that_encodes_again() {
        let op = Op::Straighten { tenths: 30, keep_shape: true };
        assert!(!op.is_lossless());
        assert_eq!(op.size_after((4000, 3000)), (3743, 2807));
        let mut h = History::default();
        h.push(Op::RotateRight);
        assert_eq!(h.last_straighten(), None);
        h.push(op);
        assert_eq!(h.last_straighten(), Some((30, true)));
        assert!(!h.lossless_only());
    }

    #[test]
    fn the_ratio_is_kept() {
        assert_eq!(keep_ratio((4000, 3000), 1000), 750);
        assert_eq!(keep_ratio((3000, 4000), 1), 1);
    }

    #[test]
    fn shrinking_keeps_the_shape_and_leaves_small_pictures_be() {
        let big = Picture { width: 4000, height: 3000, rgba: vec![0; 4000 * 3000 * 4] };
        let small = shrink(big, 2000);
        assert_eq!((small.width, small.height), (2000, 1500));
        assert_eq!(shrink(numbered(), 2000), numbered());
    }
}
