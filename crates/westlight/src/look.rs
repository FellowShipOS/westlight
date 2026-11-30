//! Colours and font: the Fellowship theme when built for the desktop, a
//! neutral dark look when Westlight stands alone.

use iced::Color;

pub struct Look {
    pub bg: Color,
    pub surface: Color,
    pub sunk: Color,
    pub raised: Color,
    pub accent_text: Color,
    pub border: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub bad: Color,
    pub good: Color,
    pub warning: Color,
    pub theme_name: String,
}

#[cfg(feature = "fellowship")]
pub fn look() -> Look {
    let c = |rgb: fellowship_theme::Rgb| Color::from_rgb8(rgb.0, rgb.1, rgb.2);
    let p = fellowship_theme::colours();
    Look {
        bg: c(p.bg),
        surface: c(p.surface),
        sunk: c(p.surface_sunk),
        raised: c(p.raised),
        accent_text: c(p.accent_text),
        border: c(p.border),
        text: c(p.text),
        muted: c(p.muted),
        accent: c(p.accent),
        bad: c(p.bad),
        good: c(p.good),
        warning: c(p.warning),
        theme_name: fellowship_theme::current().0.name.clone(),
    }
}

#[cfg(not(feature = "fellowship"))]
pub fn look() -> Look {
    let c = |r, g, b| Color::from_rgb8(r, g, b);
    Look {
        bg: c(0x24, 0x26, 0x2b),
        surface: c(0x2e, 0x31, 0x37),
        sunk: c(0x1b, 0x1c, 0x20),
        raised: c(0x38, 0x3b, 0x42),
        accent_text: c(0x1b, 0x1c, 0x20),
        border: c(0x44, 0x48, 0x50),
        text: c(0xe8, 0xe8, 0xe8),
        muted: c(0xa0, 0xa4, 0xaa),
        accent: c(0x5b, 0x9b, 0xd5),
        bad: c(0xe0, 0x6c, 0x6c),
        good: c(0x7c, 0xc0, 0x7c),
        warning: c(0xe0, 0xb0, 0x5c),
        theme_name: "Westlight".into(),
    }
}

pub fn font() -> iced::Font {
    #[cfg(feature = "fellowship")]
    {
        iced::Font::with_name(fellowship_theme::fonts::DESKTOP)
    }
    #[cfg(not(feature = "fellowship"))]
    {
        iced::Font::DEFAULT
    }
}
