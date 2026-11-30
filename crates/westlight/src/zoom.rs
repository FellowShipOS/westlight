//! Zoom and pan arithmetic, kept apart from drawing so it can be tested.
//! Zoom is display only: it never changes the picture (spec, "Keep image
//! transformations separate from display zoom and pan").

use iced::{Point, Rectangle, Size};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Zoom {
    /// The whole picture in the window, never enlarged past 100%.
    Fit,
    Scale(f32),
}

/// The steps zoom in and out go through.
pub const STEPS: [f32; 19] =
    [0.1, 0.15, 0.2, 0.25, 0.33, 0.5, 0.67, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0];

pub fn fit_scale(picture: Size, canvas: Size) -> f32 {
    if picture.width <= 0.0 || picture.height <= 0.0 {
        return 1.0;
    }
    (canvas.width / picture.width).min(canvas.height / picture.height).clamp(0.001, 1.0)
}

impl Zoom {
    pub fn scale(self, picture: Size, canvas: Size) -> f32 {
        match self {
            Zoom::Fit => fit_scale(picture, canvas),
            Zoom::Scale(s) => s,
        }
    }

    pub fn zoom_in(self, picture: Size, canvas: Size) -> Zoom {
        let now = self.scale(picture, canvas);
        Zoom::Scale(STEPS.iter().copied().find(|s| *s > now * 1.001).unwrap_or(STEPS[STEPS.len() - 1]))
    }

    /// One step out; reaching the fitted size or below goes back to Fit,
    /// unless the picture is smaller than the window, where it keeps going.
    pub fn zoom_out(self, picture: Size, canvas: Size) -> Zoom {
        let now = self.scale(picture, canvas);
        let fit = fit_scale(picture, canvas);
        let next = STEPS.iter().rev().copied().find(|s| *s < now * 0.999).unwrap_or(STEPS[0]);
        if fit < 1.0 && next <= fit { Zoom::Fit } else { Zoom::Scale(next) }
    }
}

/// What part of the picture is visible and how big it is drawn, for a
/// picture zoomed to `scale` and centred on `centre` (in picture pixels).
/// Returns the region in picture pixels, the drawn size, and the centre
/// after clamping it so no empty space is pulled into view.
pub fn visible(picture: Size, canvas: Size, scale: f32, centre: Point) -> (Rectangle<u32>, Size, Point) {
    let view_w = (canvas.width / scale).min(picture.width);
    let view_h = (canvas.height / scale).min(picture.height);
    let clamp = |c: f32, view: f32, full: f32| if view >= full { full / 2.0 } else { c.clamp(view / 2.0, full - view / 2.0) };
    let centre = Point::new(clamp(centre.x, view_w, picture.width), clamp(centre.y, view_h, picture.height));
    let x = (centre.x - view_w / 2.0).round().max(0.0) as u32;
    let y = (centre.y - view_h / 2.0).round().max(0.0) as u32;
    let w = (view_w.round() as u32).clamp(1, picture.width as u32 - x.min(picture.width as u32 - 1));
    let h = (view_h.round() as u32).clamp(1, picture.height as u32 - y.min(picture.height as u32 - 1));
    (Rectangle { x, y, width: w, height: h }, Size::new(w as f32 * scale, h as f32 * scale), centre)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHOTO: Size = Size::new(4000.0, 3000.0);
    const WINDOW: Size = Size::new(1000.0, 1000.0);

    #[test]
    fn fit_never_enlarges() {
        assert_eq!(fit_scale(PHOTO, WINDOW), 0.25);
        assert_eq!(fit_scale(Size::new(100.0, 50.0), WINDOW), 1.0);
    }

    #[test]
    fn zooming_steps_in_from_fit_and_back_out_to_fit() {
        let z = Zoom::Fit.zoom_in(PHOTO, WINDOW);
        assert_eq!(z, Zoom::Scale(0.33));
        assert_eq!(z.zoom_out(PHOTO, WINDOW), Zoom::Fit);
        let small = Size::new(100.0, 50.0);
        assert_eq!(Zoom::Fit.zoom_out(small, WINDOW), Zoom::Scale(0.75));
        assert_eq!(Zoom::Scale(32.0).zoom_in(PHOTO, WINDOW), Zoom::Scale(32.0));
    }

    #[test]
    fn the_visible_region_stays_inside_the_picture() {
        // 100% on a 1000×1000 window, centred near the top left corner.
        let (region, drawn, centre) = visible(PHOTO, WINDOW, 1.0, Point::new(10.0, 10.0));
        assert_eq!(region, Rectangle { x: 0, y: 0, width: 1000, height: 1000 });
        assert_eq!(drawn, Size::new(1000.0, 1000.0));
        assert_eq!(centre, Point::new(500.0, 500.0));
        // Far past the bottom right.
        let (region, _, _) = visible(PHOTO, WINDOW, 2.0, Point::new(9999.0, 9999.0));
        assert_eq!(region, Rectangle { x: 3500, y: 2500, width: 500, height: 500 });
        // Zoomed out past the window: the whole picture, centred.
        let (region, drawn, _) = visible(PHOTO, WINDOW, 0.1, Point::ORIGIN);
        assert_eq!(region, Rectangle { x: 0, y: 0, width: 4000, height: 3000 });
        assert_eq!(drawn, Size::new(400.0, 300.0));
    }
}
