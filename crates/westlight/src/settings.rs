//! Westlight's preferences and its recently opened pictures (Chris's picks
//! from the coverage check against Ristretto, 2026-11-30).
//!
//! Preferences are `key = value` lines in `$XDG_CONFIG_HOME/westlight/settings`;
//! the recent list is one path a line, newest first, in
//! `$XDG_STATE_HOME/westlight/recent`, private to the person. Anything
//! missing or unreadable means the defaults.

use std::path::{Path, PathBuf};

/// The picture's surroundings in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Background {
    /// The theme's own dark surround.
    #[default]
    Theme,
    Black,
    Grey,
    White,
}

impl Background {
    pub const ALL: [Background; 4] = [Background::Theme, Background::Black, Background::Grey, Background::White];

    pub fn words(self) -> &'static str {
        match self {
            Background::Theme => "Theme",
            Background::Black => "Black",
            Background::Grey => "Grey",
            Background::White => "White",
        }
    }

    fn value(self) -> &'static str {
        match self {
            Background::Theme => "theme",
            Background::Black => "black",
            Background::Grey => "grey",
            Background::White => "white",
        }
    }

    fn parse(v: &str) -> Background {
        match v {
            "black" => Background::Black,
            "grey" | "gray" => Background::Grey,
            "white" => Background::White,
            _ => Background::Theme,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Next on the last picture goes to the first, and back (Ristretto's
    /// default too).
    pub wrap: bool,
    /// The pointer hides after a moment's stillness in fullscreen.
    pub hide_pointer: bool,
    /// A clock in the corner in fullscreen.
    pub clock: bool,
    /// Ctrl and the wheel zoom the other way.
    pub reverse_wheel: bool,
    pub background: Background,
    /// Seconds each picture shows in a slideshow.
    pub slideshow: u64,
    /// How long Replace original keeps originals, in days, and how much in
    /// all, in GB (Chris, 2026-11-30: 30 days, 2 GB).
    pub originals_days: u64,
    pub originals_gb: u64,
}

/// The choices Preferences offers for keeping originals.
pub const ORIGINALS_DAYS: [u64; 6] = [7, 14, 30, 60, 90, 365];
pub const ORIGINALS_GB: [u64; 5] = [1, 2, 5, 10, 20];

impl Default for Settings {
    fn default() -> Self {
        Settings { wrap: true, hide_pointer: true, clock: false, reverse_wheel: false, background: Background::Theme, slideshow: 5, originals_days: 30, originals_gb: 2 }
    }
}

fn base(var: &str, fallback: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|d| !d.as_os_str().is_empty())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(fallback)))
}

fn settings_file() -> Option<PathBuf> {
    base("XDG_CONFIG_HOME", ".config").map(|d| d.join("westlight/settings"))
}

fn recent_file() -> Option<PathBuf> {
    base("XDG_STATE_HOME", ".local/state").map(|d| d.join("westlight/recent"))
}

impl Settings {
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let Some((k, v)) = line.split('#').next().unwrap_or("").split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            let yes = v == "true" || v == "yes" || v == "1";
            match k {
                "wrap" => s.wrap = yes,
                "hide_pointer" => s.hide_pointer = yes,
                "clock" => s.clock = yes,
                "reverse_wheel" => s.reverse_wheel = yes,
                "background" => s.background = Background::parse(v),
                "slideshow" => s.slideshow = v.parse().ok().filter(|n| (1..=600).contains(n)).unwrap_or(5),
                "originals_days" => s.originals_days = v.parse().ok().filter(|n| (1..=3650).contains(n)).unwrap_or(30),
                "originals_gb" => s.originals_gb = v.parse().ok().filter(|n| (1..=1000).contains(n)).unwrap_or(2),
                _ => {}
            }
        }
        s
    }

    pub fn to_text(self) -> String {
        format!(
            "# Westlight's preferences, set in its Preferences.\nwrap = {}\nhide_pointer = {}\nclock = {}\nreverse_wheel = {}\nbackground = {}\nslideshow = {}\noriginals_days = {}\noriginals_gb = {}\n",
            self.wrap,
            self.hide_pointer,
            self.clock,
            self.reverse_wheel,
            self.background.value(),
            self.slideshow,
            self.originals_days,
            self.originals_gb
        )
    }

    /// The store Replace original keeps originals in.
    pub fn store(&self) -> Option<westlight_core::recovery::Store> {
        let limits = westlight_core::recovery::Limits { days: self.originals_days, bytes: self.originals_gb * 1024 * 1024 * 1024 };
        westlight_core::recovery::default_dir().map(|dir| westlight_core::recovery::Store::new(dir, limits))
    }

    pub fn load() -> Settings {
        settings_file().and_then(|f| std::fs::read_to_string(f).ok()).map(|t| Settings::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let file = settings_file().ok_or("There's no home folder to keep preferences in.")?;
        write_private(&file, &self.to_text()).map_err(|e| format!("Preferences couldn't be saved in {}: {e}", file.display()))
    }
}

fn write_private(file: &Path, body: &str) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let dir = file.parent().unwrap_or(Path::new("."));
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let tmp = file.with_extension("new");
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.write_all(body.as_bytes())?;
    }
    std::fs::rename(&tmp, file)
}

/// How many recently opened pictures are kept.
pub const RECENT: usize = 12;

/// The recently opened pictures that are still there, newest first.
pub fn recent() -> Vec<PathBuf> {
    let text = recent_file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    text.lines().filter(|l| !l.is_empty()).map(PathBuf::from).filter(|p| p.is_file()).take(RECENT).collect()
}

/// Put a picture at the top of the recent list.
pub fn remember(opened: &Path) {
    let Some(file) = recent_file() else { return };
    let mut list = vec![opened.to_path_buf()];
    list.extend(recent().into_iter().filter(|p| p != opened));
    list.truncate(RECENT);
    // Paths that aren't UTF-8 can't be written a line each; they're skipped.
    let body: String = list.iter().filter_map(|p| p.to_str()).map(|p| format!("{p}\n")).collect();
    if let Err(e) = write_private(&file, &body) {
        tracing::debug!("couldn't keep the recent list: {e}");
    }
}

pub fn forget_recent() {
    if let Some(file) = recent_file() {
        let _ = std::fs::remove_file(file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_read_back_and_nonsense_is_the_default() {
        let s = Settings { wrap: false, hide_pointer: false, clock: true, reverse_wheel: true, background: Background::Grey, slideshow: 8, originals_days: 90, originals_gb: 5 };
        assert_eq!(Settings::parse(&s.to_text()), s);
        assert_eq!(Settings::parse(""), Settings::default());
        assert_eq!(Settings::parse("slideshow = 0\nbackground = purple\nwrap = maybe"), Settings { wrap: false, ..Settings::default() });
    }
}
