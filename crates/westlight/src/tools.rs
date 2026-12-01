//! Crop and Straighten on the canvas (spec, "Local editing requirements"
//! and "Straighten"): the picture fitted to the window with the tool drawn
//! over it, and the dragging that moves the crop's corners and edges or
//! draws a line to level.

use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{Action, image};
use iced::{Color, Point, Radians, Rectangle, Renderer, Size, Theme};

use crate::Message;
use crate::look::look;

/// A rectangle in the picture's pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn whole((w, h): (u32, u32)) -> Rect {
        Rect { x: 0.0, y: 0.0, w: w as f32, h: h as f32 }
    }

    /// Whole pixels, inside the picture.
    pub fn pixels(self, (pw, ph): (u32, u32)) -> (u32, u32, u32, u32) {
        let x = (self.x.round().max(0.0) as u32).min(pw.saturating_sub(1));
        let y = (self.y.round().max(0.0) as u32).min(ph.saturating_sub(1));
        let w = (self.w.round().max(1.0) as u32).min(pw - x);
        let h = (self.h.round().max(1.0) as u32).min(ph - y);
        (x, y, w, h)
    }
}

/// The crop's shape (spec: freeform, original ratio, square, 4:3, 3:2,
/// 16:9). Ratios follow the picture: a portrait picture gets 3:4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ratio {
    Free,
    Original,
    Square,
    FourThree,
    ThreeTwo,
    SixteenNine,
}

impl Ratio {
    pub const ALL: [Ratio; 6] = [Ratio::Free, Ratio::Original, Ratio::Square, Ratio::FourThree, Ratio::ThreeTwo, Ratio::SixteenNine];

    pub fn label(self) -> &'static str {
        match self {
            Ratio::Free => "Freeform",
            Ratio::Original => "Original",
            Ratio::Square => "Square",
            Ratio::FourThree => "4:3",
            Ratio::ThreeTwo => "3:2",
            Ratio::SixteenNine => "16:9",
        }
    }

    /// Width over height for a picture of this size.
    pub fn value(self, (pw, ph): (u32, u32)) -> Option<f32> {
        let long = |a: f32, b: f32| if pw >= ph { a / b } else { b / a };
        Some(match self {
            Ratio::Free => return None,
            Ratio::Original => pw.max(1) as f32 / ph.max(1) as f32,
            Ratio::Square => 1.0,
            Ratio::FourThree => long(4.0, 3.0),
            Ratio::ThreeTwo => long(3.0, 2.0),
            Ratio::SixteenNine => long(16.0, 9.0),
        })
    }
}

/// The largest rectangle of `ratio` centred in the picture.
pub fn largest(picture: (u32, u32), ratio: Option<f32>) -> Rect {
    let (pw, ph) = (picture.0 as f32, picture.1 as f32);
    let Some(r) = ratio else { return Rect::whole(picture) };
    let (w, h) = if pw / ph > r { (ph * r, ph) } else { (pw, pw / r) };
    Rect { x: (pw - w) / 2.0, y: (ph - h) / 2.0, w, h }
}

/// What a drag holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    Move,
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
    /// A new rectangle from where the drag began.
    New,
}

/// A corner dragged from a fixed `anchor` to `to`, kept inside the picture
/// and to the ratio.
fn corner(anchor: Point, to: Point, ratio: Option<f32>, (pw, ph): (f32, f32)) -> Rect {
    let right = to.x >= anchor.x;
    let down = to.y >= anchor.y;
    let room_w = if right { pw - anchor.x } else { anchor.x };
    let room_h = if down { ph - anchor.y } else { anchor.y };
    let mut w = (to.x - anchor.x).abs().min(room_w);
    let mut h = (to.y - anchor.y).abs().min(room_h);
    if let Some(r) = ratio {
        if w / h.max(0.001) > r { w = h * r } else { h = w / r }
    }
    Rect { x: if right { anchor.x } else { anchor.x - w }, y: if down { anchor.y } else { anchor.y - h }, w, h }
}

/// The rectangle after dragging `grip` from `from` to `to` (both in
/// picture pixels), starting from `start`.
pub fn drag(start: Rect, grip: Grip, from: Point, to: Point, ratio: Option<f32>, picture: (u32, u32)) -> Rect {
    let (pw, ph) = (picture.0 as f32, picture.1 as f32);
    let to = Point::new(to.x.clamp(0.0, pw), to.y.clamp(0.0, ph));
    let (x0, y0, x1, y1) = (start.x, start.y, start.x + start.w, start.y + start.h);
    match grip {
        Grip::Move => {
            let x = (start.x + to.x - from.x).clamp(0.0, pw - start.w);
            let y = (start.y + to.y - from.y).clamp(0.0, ph - start.h);
            Rect { x, y, ..start }
        }
        Grip::New => corner(Point::new(from.x.clamp(0.0, pw), from.y.clamp(0.0, ph)), to, ratio, (pw, ph)),
        Grip::SE => corner(Point::new(x0, y0), to, ratio, (pw, ph)),
        Grip::NW => corner(Point::new(x1, y1), to, ratio, (pw, ph)),
        Grip::NE => corner(Point::new(x0, y1), to, ratio, (pw, ph)),
        Grip::SW => corner(Point::new(x1, y0), to, ratio, (pw, ph)),
        Grip::E | Grip::W => {
            let (x, w) = if grip == Grip::E { (x0, (to.x - x0).max(1.0)) } else { (to.x.min(x1 - 1.0), (x1 - to.x).max(1.0)) };
            match ratio {
                None => Rect { x, w, ..start },
                Some(r) => {
                    // The height follows, about the middle.
                    let middle = y0 + start.h / 2.0;
                    let most_h = 2.0 * middle.min(ph - middle);
                    let h = (w / r).min(most_h);
                    let w2 = h * r;
                    let x = if grip == Grip::E { x0 } else { x1 - w2 };
                    Rect { x, y: middle - h / 2.0, w: w2, h }
                }
            }
        }
        Grip::N | Grip::S => {
            let (y, h) = if grip == Grip::S { (y0, (to.y - y0).max(1.0)) } else { (to.y.min(y1 - 1.0), (y1 - to.y).max(1.0)) };
            match ratio {
                None => Rect { y, h, ..start },
                Some(r) => {
                    let middle = x0 + start.w / 2.0;
                    let most_w = 2.0 * middle.min(pw - middle);
                    let w = (h * r).min(most_w);
                    let h2 = w / r;
                    let y = if grip == Grip::S { y0 } else { y1 - h2 };
                    Rect { x: middle - w / 2.0, y, w, h: h2 }
                }
            }
        }
    }
}

/// The room left round the picture inside the canvas, so handles at its
/// edges can be taken hold of.
pub const INSET: f32 = 18.0;

/// What one canvas draws: the picture, or the marks over it. They are two
/// canvases in a stack, as a canvas draws its images over its shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Picture,
    Marks,
}

/// How the picture sits in the canvas: its top left corner and scale.
#[derive(Debug, Clone, Copy)]
struct Placed {
    origin: Point,
    scale: f32,
}

impl Placed {
    /// Fitted and centred inside the inset, never enlarged.
    fn fit(content: Size, bounds: Size) -> Placed {
        let room = Size::new((bounds.width - 2.0 * INSET).max(1.0), (bounds.height - 2.0 * INSET).max(1.0));
        let scale = crate::zoom::fit_scale(content, room);
        let origin = Point::new(INSET + (room.width - content.width * scale) / 2.0, INSET + (room.height - content.height * scale) / 2.0);
        Placed { origin, scale }
    }

    fn to_screen(self, p: Point) -> Point {
        Point::new(self.origin.x + p.x * self.scale, self.origin.y + p.y * self.scale)
    }

    fn to_picture(self, p: Point) -> Point {
        Point::new((p.x - self.origin.x) / self.scale, (p.y - self.origin.y) / self.scale)
    }

    fn rect(self, r: Rect) -> Rectangle {
        let at = self.to_screen(Point::new(r.x, r.y));
        Rectangle { x: at.x, y: at.y, width: r.w * self.scale, height: r.h * self.scale }
    }
}

/// Darken all of `area` but `hole`.
fn shade(frame: &mut Frame, area: Rectangle, hole: Rectangle) {
    let dark = Color { a: 0.55, ..Color::BLACK };
    let (l, t, r, b) = (hole.x, hole.y, hole.x + hole.width, hole.y + hole.height);
    let (al, at, ar, ab) = (area.x, area.y, area.x + area.width, area.y + area.height);
    frame.fill_rectangle(Point::new(al, at), Size::new(area.width, (t - at).max(0.0)), dark);
    frame.fill_rectangle(Point::new(al, b), Size::new(area.width, (ab - b).max(0.0)), dark);
    frame.fill_rectangle(Point::new(al, t), Size::new((l - al).max(0.0), hole.height), dark);
    frame.fill_rectangle(Point::new(r, t), Size::new((ar - r).max(0.0), hole.height), dark);
}

/// Lines across `area`, `parts` each way.
fn grid(frame: &mut Frame, area: Rectangle, parts: usize, colour: Color) {
    let stroke = Stroke::default().with_width(1.0).with_color(colour);
    for i in 1..parts {
        let f = i as f32 / parts as f32;
        let x = area.x + area.width * f;
        let y = area.y + area.height * f;
        frame.stroke(&Path::line(Point::new(x, area.y), Point::new(x, area.y + area.height)), stroke);
        frame.stroke(&Path::line(Point::new(area.x, y), Point::new(area.x + area.width, y)), stroke);
    }
}

/// The Crop tool: the picture, the rectangle kept, its handles.
pub struct Crop {
    pub handle: image::Handle,
    pub picture: (u32, u32),
    pub rect: Rect,
    pub ratio: Option<f32>,
    pub layer: Layer,
}

#[derive(Default)]
pub struct CropState {
    held: Option<(Grip, Point, Rect)>,
}

/// How near a handle counts as on it, in screen pixels.
const REACH: f32 = 14.0;

impl Crop {
    fn placed(&self, bounds: Rectangle) -> Placed {
        Placed::fit(Size::new(self.picture.0 as f32, self.picture.1 as f32), bounds.size())
    }

    /// The handle or edge under a screen point.
    fn grip_at(&self, placed: Placed, at: Point) -> Grip {
        let r = placed.rect(self.rect);
        let near = |a: f32, b: f32| (a - b).abs() <= REACH;
        let inside_x = at.x >= r.x - REACH && at.x <= r.x + r.width + REACH;
        let inside_y = at.y >= r.y - REACH && at.y <= r.y + r.height + REACH;
        let (left, right) = (near(at.x, r.x), near(at.x, r.x + r.width));
        let (top, bottom) = (near(at.y, r.y), near(at.y, r.y + r.height));
        match (left, right, top, bottom) {
            (true, _, true, _) => Grip::NW,
            (_, true, true, _) => Grip::NE,
            (true, _, _, true) => Grip::SW,
            (_, true, _, true) => Grip::SE,
            (true, _, _, _) if inside_y => Grip::W,
            (_, true, _, _) if inside_y => Grip::E,
            (_, _, true, _) if inside_x => Grip::N,
            (_, _, _, true) if inside_x => Grip::S,
            _ if r.contains(at) => Grip::Move,
            _ => Grip::New,
        }
    }
}

impl canvas::Program<Message> for Crop {
    type State = CropState;

    fn update(&self, state: &mut CropState, event: &canvas::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<Message>> {
        if self.layer == Layer::Picture {
            return None;
        }
        let placed = self.placed(bounds);
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_in(bounds)?;
                let grip = self.grip_at(placed, at);
                state.held = Some((grip, placed.to_picture(at), self.rect));
                Some(Action::capture())
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let (grip, from, start) = state.held?;
                let at = cursor.position_from(bounds.position())?;
                let rect = drag(start, grip, from, placed.to_picture(at), self.ratio, self.picture);
                if rect.w * placed.scale < 2.0 || rect.h * placed.scale < 2.0 {
                    return Some(Action::capture());
                }
                Some(Action::publish(Message::CropRect(rect)).and_capture())
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.held.take().map(|_| Action::capture())
            }
            _ => None,
        }
    }

    fn draw(&self, _state: &CropState, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let l = look();
        let mut frame = Frame::new(renderer, bounds.size());
        let placed = self.placed(bounds);
        let whole = placed.rect(Rect::whole(self.picture));
        if self.layer == Layer::Picture {
            frame.draw_image(whole, canvas::Image::new(self.handle.clone()));
            return vec![frame.into_geometry()];
        }
        let kept = placed.rect(self.rect);
        shade(&mut frame, whole, kept);
        grid(&mut frame, kept, 3, Color { a: 0.45, ..Color::WHITE });
        frame.stroke_rectangle(kept.position(), kept.size(), Stroke::default().with_width(2.0).with_color(l.accent));
        // Handles at the corners and the middle of each edge.
        let (x0, y0, x1, y1) = (kept.x, kept.y, kept.x + kept.width, kept.y + kept.height);
        let (xm, ym) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        for (x, y) in [(x0, y0), (xm, y0), (x1, y0), (x0, ym), (x1, ym), (x0, y1), (xm, y1), (x1, y1)] {
            frame.fill_rectangle(Point::new(x - 5.0, y - 5.0), Size::new(10.0, 10.0), l.accent);
            frame.stroke_rectangle(Point::new(x - 5.0, y - 5.0), Size::new(10.0, 10.0), Stroke::default().with_width(1.0).with_color(Color::BLACK));
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, state: &CropState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if self.layer == Layer::Picture {
            return mouse::Interaction::default();
        }
        let grip = match state.held {
            Some((grip, ..)) => grip,
            None => match cursor.position_in(bounds) {
                Some(at) => self.grip_at(self.placed(bounds), at),
                None => return mouse::Interaction::default(),
            },
        };
        match grip {
            Grip::Move => mouse::Interaction::Grab,
            Grip::N | Grip::S => mouse::Interaction::ResizingVertically,
            Grip::E | Grip::W => mouse::Interaction::ResizingHorizontally,
            Grip::NE | Grip::SW => mouse::Interaction::ResizingDiagonallyUp,
            Grip::NW | Grip::SE => mouse::Interaction::ResizingDiagonallyDown,
            Grip::New => mouse::Interaction::Crosshair,
        }
    }
}

/// The Straighten tool: the picture before the turn, turned on screen,
/// with what will be kept clear and the rest shaded, a grid, and the line
/// being drawn.
pub struct Straighten {
    pub handle: image::Handle,
    pub picture: (u32, u32),
    pub tenths: i16,
    pub keep_shape: bool,
    pub layer: Layer,
}

#[derive(Default)]
pub struct StraightenState {
    line: Option<(Point, Point)>,
}

impl Straighten {
    /// The turned picture's bounding box, fitted.
    fn placed(&self, bounds: Rectangle) -> (Placed, Size) {
        let (w, h) = (self.picture.0 as f32, self.picture.1 as f32);
        let a = (self.tenths as f32 / 10.0).to_radians();
        let (s, c) = (a.sin().abs(), a.cos().abs());
        let turned = Size::new(w * c + h * s, w * s + h * c);
        (Placed::fit(turned, bounds.size()), turned)
    }
}

impl canvas::Program<Message> for Straighten {
    type State = StraightenState;

    fn update(&self, state: &mut StraightenState, event: &canvas::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<Message>> {
        if self.layer == Layer::Picture {
            return None;
        }
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_in(bounds)?;
                state.line = Some((at, at));
                Some(Action::request_redraw().and_capture())
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let (from, _) = state.line?;
                let at = cursor.position_from(bounds.position())?;
                state.line = Some((from, at));
                Some(Action::request_redraw().and_capture())
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let (from, to) = state.line.take()?;
                let d = to - from;
                if (d.x * d.x + d.y * d.y).sqrt() < 12.0 {
                    return Some(Action::request_redraw().and_capture());
                }
                let degrees = d.y.atan2(d.x).to_degrees() as f64;
                let tenths = westlight_core::straighten::levelling(degrees, self.tenths);
                Some(Action::publish(Message::StraightenTo(tenths)).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &StraightenState, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let l = look();
        let mut frame = Frame::new(renderer, bounds.size());
        let (placed, turned) = self.placed(bounds);
        let middle = placed.to_screen(Point::new(turned.width / 2.0, turned.height / 2.0));
        let (w, h) = (self.picture.0 as f32 * placed.scale, self.picture.1 as f32 * placed.scale);
        let body = Rectangle { x: middle.x - w / 2.0, y: middle.y - h / 2.0, width: w, height: h };
        let turn = Radians((self.tenths as f32 / 10.0).to_radians());
        if self.layer == Layer::Picture {
            frame.draw_image(body, canvas::Image::new(self.handle.clone()).rotation(turn));
            return vec![frame.into_geometry()];
        }
        let (kw, kh) = westlight_core::straighten::inscribed(self.picture, self.tenths, self.keep_shape);
        let (kw, kh) = (kw as f32 * placed.scale, kh as f32 * placed.scale);
        let kept = Rectangle { x: middle.x - kw / 2.0, y: middle.y - kh / 2.0, width: kw, height: kh };
        let area = Rectangle { x: placed.origin.x, y: placed.origin.y, width: turned.width * placed.scale, height: turned.height * placed.scale };
        shade(&mut frame, area, kept);
        grid(&mut frame, kept, 8, Color { a: 0.35, ..Color::WHITE });
        frame.stroke_rectangle(kept.position(), kept.size(), Stroke::default().with_width(1.5).with_color(l.accent));
        if let Some((from, to)) = state.line {
            let shadow = Stroke::default().with_width(4.0).with_color(Color { a: 0.6, ..Color::BLACK });
            frame.stroke(&Path::line(from, to), shadow);
            frame.stroke(&Path::line(from, to), Stroke::default().with_width(2.0).with_color(l.accent));
            for p in [from, to] {
                frame.fill(&Path::circle(p, 4.0), l.accent);
            }
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, _state: &StraightenState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if self.layer == Layer::Marks && cursor.is_over(bounds) { mouse::Interaction::Crosshair } else { mouse::Interaction::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHOTO: (u32, u32) = (4000, 3000);

    #[test]
    fn ratios_follow_the_picture() {
        assert_eq!(Ratio::FourThree.value((4000, 3000)), Some(4.0 / 3.0));
        assert_eq!(Ratio::FourThree.value((3000, 4000)), Some(3.0 / 4.0));
        assert_eq!(Ratio::Free.value(PHOTO), None);
        let r = largest(PHOTO, Ratio::SixteenNine.value(PHOTO));
        assert_eq!((r.w, r.h), (4000.0, 2250.0));
        assert_eq!(r.y, 375.0);
        let r = largest(PHOTO, Some(1.0));
        assert_eq!((r.x, r.w, r.h), (500.0, 3000.0, 3000.0));
    }

    #[test]
    fn corners_and_edges_move_and_stay_inside() {
        let start = Rect { x: 1000.0, y: 1000.0, w: 1000.0, h: 1000.0 };
        // The bottom right corner out past the picture stops at its edge.
        let r = drag(start, Grip::SE, Point::new(2000.0, 2000.0), Point::new(9000.0, 2500.0), None, PHOTO);
        assert_eq!(r, Rect { x: 1000.0, y: 1000.0, w: 3000.0, h: 1500.0 });
        // The left edge, freeform: only the width changes.
        let r = drag(start, Grip::W, Point::new(1000.0, 1500.0), Point::new(500.0, 1700.0), None, PHOTO);
        assert_eq!(r, Rect { x: 500.0, y: 1000.0, w: 1500.0, h: 1000.0 });
        // Moving stops at the edge.
        let r = drag(start, Grip::Move, Point::new(1500.0, 1500.0), Point::new(-5000.0, 1600.0), None, PHOTO);
        assert_eq!(r, Rect { x: 0.0, y: 1100.0, w: 1000.0, h: 1000.0 });
        // Past the anchor, a corner turns over rather than going negative.
        let r = drag(start, Grip::SE, Point::new(2000.0, 2000.0), Point::new(600.0, 1500.0), None, PHOTO);
        assert_eq!(r, Rect { x: 600.0, y: 1000.0, w: 400.0, h: 500.0 });
    }

    #[test]
    fn a_ratio_holds_through_every_drag() {
        let ratio = Some(4.0 / 3.0);
        let start = largest(PHOTO, Some(1.0));
        for grip in [Grip::SE, Grip::NW, Grip::NE, Grip::SW, Grip::E, Grip::W, Grip::N, Grip::S, Grip::New] {
            for to in [Point::new(3900.0, 2900.0), Point::new(100.0, 50.0), Point::new(2000.0, 1500.0), Point::new(-50.0, 4000.0)] {
                let r = drag(start, grip, Point::new(1200.0, 900.0), to, ratio, PHOTO);
                if r.h > 1.0 {
                    assert!((r.w / r.h - 4.0 / 3.0).abs() < 1e-3, "{grip:?} to {to:?}: {r:?}");
                }
                assert!(r.x >= -0.01 && r.y >= -0.01 && r.x + r.w <= 4000.01 && r.y + r.h <= 3000.01, "{grip:?} to {to:?}: {r:?}");
            }
        }
    }

    #[test]
    fn whole_pixels_stay_inside() {
        let r = Rect { x: -0.4, y: 10.6, w: 4000.4, h: 20.2 };
        assert_eq!(r.pixels(PHOTO), (0, 11, 4000, 20));
    }
}
