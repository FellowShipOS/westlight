//! Westlight's look, after Chris's mockup (2026-11-30): line icons in the
//! desktop's symbolic style, a gold pill for what is on (Fit, Edit), quiet
//! buttons for the rest, and the panels' colours from the theme.

use iced::widget::{button, container, svg};
use iced::{Background, Border, Color, Element, Theme};

use crate::look::look;

/// Line icons on a 24-pixel grid, drawn like the Fellowship symbolic set
/// (`assets/icon-theme/Fellowship/symbolic`): 1.8 strokes, round ends.
fn body(name: &str) -> &'static str {
    match name {
        "folder" => r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/>"#,
        "previous" => r#"<path d="M15 5l-7 7 7 7"/>"#,
        "next" => r#"<path d="M9 5l7 7-7 7"/>"#,
        "down" => r#"<path d="M6 9l6 6 6-6"/>"#,
        "minus" => r#"<path d="M5 12h14"/>"#,
        "plus" => r#"<path d="M12 5v14M5 12h14"/>"#,
        "edit" => r#"<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/>"#,
        "fullscreen" => r#"<path d="M3 9V3h6M15 3h6v6M21 15v6h-6M9 21H3v-6"/>"#,
        "more" => r#"<circle cx="12" cy="5" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="12" cy="19" r="1"/>"#,
        "rotate-left" => r#"<path d="M4 4v5h5"/><path d="M5 15a8 8 0 1 0 1.8-7.8L4 9"/>"#,
        "rotate-right" => r#"<path d="M20 4v5h-5"/><path d="M19 15a8 8 0 1 1-1.8-7.8L20 9"/>"#,
        "flip" => r#"<path d="M12 3v18"/><path d="M9 7L3 17h6Z"/><path d="M15 7l6 10h-6Z"/>"#,
        "crop" => r#"<path d="M6 2v14a2 2 0 0 0 2 2h14"/><path d="M2 6h14a2 2 0 0 1 2 2v14"/>"#,
        "resize" => r#"<path d="M14 4h6v6M20 4l-7 7M10 20H4v-6M4 20l7-7"/>"#,
        "light" => r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>"#,
        "straighten" => r#"<path d="M3 19h18"/><path d="M5 15l7-9 7 9Z"/>"#,
        "erase" => r#"<path d="M8 20h12"/><path d="M5 14.5l8.5-8.5a2 2 0 0 1 2.8 0l2.7 2.7a2 2 0 0 1 0 2.8L11 20H8.5Z"/><path d="M9.5 10l5 5"/>"#,
        "annotate" => r#"<path d="M4 20l1-4L16 5a2.1 2.1 0 0 1 3 3L8 19Z"/><path d="M14 7l3 3"/>"#,
        "ask" => r#"<path d="M11 3l1.8 5.2L18 10l-5.2 1.8L11 17l-1.8-5.2L4 10l5.2-1.8Z"/><path d="M19 15v4M17 17h4"/>"#,
        "undo" => r#"<path d="M3 10h11a5 5 0 0 1 0 10h-3M3 10l6-6M3 10l6 6"/>"#,
        "redo" => r#"<path d="M21 10H10a5 5 0 0 0 0 10h3M21 10l-6-6M21 10l-6 6"/>"#,
        "copy" => r#"<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V5a2 2 0 0 1 2-2h8"/>"#,
        "wallpaper" => r#"<rect x="3" y="4" width="18" height="16" rx="2"/><circle cx="9" cy="10" r="2"/><path d="M21 16l-5-5-9 9"/>"#,
        "trash" => r#"<path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"/>"#,
        "open-with" => r#"<path d="M14 4h6v6M20 4l-9 9"/><path d="M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"/>"#,
        "slideshow" => r#"<path d="M7 4l13 8-13 8Z"/>"#,
        "properties" => r#"<circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7.5v.01"/>"#,
        "close" => r#"<path d="M6 6l12 12M18 6L6 18"/>"#,
        "recent" => r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>"#,
        "preferences" => r#"<circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M2 12h3M19 12h3M4.9 19.1L7 17M17 7l2.1-2.1"/>"#,
        "flip-vertical" => r#"<path d="M3 12h18"/><path d="M7 9L17 3v6Z"/><path d="M7 15l10 6v-6Z"/>"#,
        "filmstrip" => r#"<rect x="3" y="5" width="18" height="14" rx="2"/><path d="M3 15h18M7 15v4M12 15v4M17 15v4"/>"#,
        _ => r#"<circle cx="12" cy="12" r="8"/>"#,
    }
}

fn hex(c: Color) -> String {
    let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", to(c.r), to(c.g), to(c.b))
}

/// An icon at `size` pixels in `colour`.
pub fn icon<'a, M: 'a>(name: &str, size: f32, colour: Color) -> Element<'a, M> {
    let source = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="{}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">{}</svg>"#,
        hex(colour),
        body(name)
    );
    svg(svg::Handle::from_memory(source.into_bytes())).width(size).height(size).into()
}

/// The toolbar and status bar.
pub fn bar(_: &Theme) -> container::Style {
    let l = look();
    container::Style {
        background: Some(Background::Color(l.surface)),
        border: Border { color: l.border, width: 0.0, radius: 0.0.into() },
        text_color: Some(l.text),
        ..Default::default()
    }
}

/// The edit panel at the side.
pub fn panel(_: &Theme) -> container::Style {
    let l = look();
    container::Style {
        background: Some(Background::Color(l.surface)),
        border: Border { color: l.border, width: 0.0, radius: 0.0.into() },
        text_color: Some(l.text),
        ..Default::default()
    }
}

/// The picture's surroundings: the theme's (black in fullscreen) unless
/// Preferences chose a colour.
pub fn canvas(fullscreen: bool, chosen: crate::settings::Background) -> impl Fn(&Theme) -> container::Style {
    use crate::settings::Background as B;
    move |_| {
        let colour = match chosen {
            B::Theme if fullscreen => Color::BLACK,
            B::Theme => look().sunk,
            B::Black => Color::BLACK,
            B::Grey => Color::from_rgb8(0x5a, 0x5a, 0x5a),
            B::White => Color::WHITE,
        };
        container::Style { background: Some(Background::Color(colour)), ..Default::default() }
    }
}

/// A floating card: notices, the wallpaper choice, the ⋮ menu.
pub fn card(_: &Theme) -> container::Style {
    let l = look();
    container::Style {
        background: Some(Background::Color(l.surface)),
        border: Border { color: l.border, width: 1.0, radius: 12.0.into() },
        text_color: Some(l.text),
        shadow: iced::Shadow { color: Color { a: 0.35, ..Color::BLACK }, offset: iced::Vector::new(0.0, 6.0), blur_radius: 18.0 },
        ..Default::default()
    }
}

/// A thin upright line between groups on the toolbar.
pub fn divider(_: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(look().border)), ..Default::default() }
}

/// A quiet button: no fill until the pointer is on it.
pub fn quiet(_: &Theme, status: button::Status) -> button::Style {
    let l = look();
    let (background, colour) = match status {
        button::Status::Hovered => (Some(Background::Color(l.raised)), l.text),
        button::Status::Pressed => (Some(Background::Color(l.sunk)), l.text),
        button::Status::Disabled => (None, disabled(l.muted)),
        button::Status::Active => (None, l.text),
    };
    button::Style { background, text_color: colour, border: Border { radius: 8.0.into(), ..Border::default() }, ..Default::default() }
}

/// A gold pill: what is on (Fit while fitted, Edit while the panel is open),
/// and the choice the arrows are on.
pub fn gold(_: &Theme, status: button::Status) -> button::Style {
    let l = look();
    let fill = match status {
        button::Status::Hovered => mix(l.accent, Color::WHITE, 0.12),
        button::Status::Pressed => mix(l.accent, Color::BLACK, 0.12),
        _ => l.accent,
    };
    button::Style {
        background: Some(Background::Color(fill)),
        text_color: l.accent_text,
        border: Border { color: fill, width: 1.0, radius: 8.0.into() },
        ..Default::default()
    }
}

/// A gold outline: Save copy and its menu.
pub fn outlined(_: &Theme, status: button::Status) -> button::Style {
    let l = look();
    let (background, colour, edge) = match status {
        button::Status::Hovered => (Some(Background::Color(Color { a: 0.14, ..l.accent })), l.accent, l.accent),
        button::Status::Pressed => (Some(Background::Color(Color { a: 0.24, ..l.accent })), l.accent, l.accent),
        button::Status::Disabled => (None, disabled(l.accent), disabled(l.accent)),
        button::Status::Active => (None, l.accent, l.accent),
    };
    button::Style { background, text_color: colour, border: Border { color: edge, width: 1.0, radius: 8.0.into() }, ..Default::default() }
}

/// Undo and Redo at the foot of the panel: a sunk tile.
pub fn tile(_: &Theme, status: button::Status) -> button::Style {
    let l = look();
    let (background, colour) = match status {
        button::Status::Hovered => (l.raised, l.text),
        button::Status::Pressed => (l.sunk, l.text),
        button::Status::Disabled => (l.sunk, disabled(l.muted)),
        button::Status::Active => (l.sunk, l.text),
    };
    button::Style {
        background: Some(Background::Color(background)),
        text_color: colour,
        border: Border { color: l.border, width: 0.0, radius: 10.0.into() },
        ..Default::default()
    }
}

/// The "Local" badge beside Ask AI.
pub fn badge(_: &Theme) -> container::Style {
    let l = look();
    container::Style {
        text_color: Some(l.accent),
        border: Border { color: l.accent, width: 1.0, radius: 8.0.into() },
        ..Default::default()
    }
}

pub fn disabled(c: Color) -> Color {
    Color { a: 0.45, ..c }
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    Color { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a }
}

/// The colour a button's icon takes for its state.
pub fn ink(enabled: bool) -> Color {
    let l = look();
    if enabled { l.text } else { disabled(l.muted) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_used_is_drawn_and_colours_are_written_as_hex() {
        for name in [
            "folder", "previous", "next", "down", "minus", "plus", "edit", "fullscreen", "more", "rotate-left",
            "rotate-right", "flip", "crop", "resize", "light", "straighten", "erase", "annotate", "ask", "undo",
            "redo", "copy", "wallpaper", "trash", "open-with", "slideshow", "properties", "close", "filmstrip", "recent", "preferences", "flip-vertical",
        ] {
            assert_ne!(body(name), body("no such icon"), "{name} has no drawing");
        }
        assert_eq!(hex(Color::from_rgb8(0xC5, 0xA4, 0x65)), "#C5A465");
    }
}
