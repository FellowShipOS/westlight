//! The everyday viewer actions that reach outside the window (spec,
//! "Everyday viewer actions"): copying a picture, and setting it as the
//! wallpaper. Moving to the Trash is the shared `freedesktop-trash` crate,
//! called from the window directly. Each runs on a blocking thread.

use std::path::{Path, PathBuf};

use westlight_core::{Decoded, Format, Picture};

/// One frame of a file, decoded again: the pixels the window shows, upright.
fn pixels(path: &Path, frame: usize) -> Result<Picture, String> {
    match westlight_core::decode(path)?.decoded {
        Decoded::Still(picture) => Ok(picture),
        Decoded::Animated(mut frames) => {
            let i = frame.min(frames.len() - 1);
            Ok(frames.swap_remove(i).picture)
        }
    }
}

/// A file only this session can see, for handing pictures over.
#[cfg_attr(not(feature = "fellowship"), allow(dead_code))]
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    dir.join(format!("westlight-{}-{name}", std::process::id()))
}

/// Copy the frame shown to the clipboard, as a PNG, through the
/// compositor (as Screenshot does).
pub async fn copy(path: PathBuf, frame: usize) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let picture = pixels(&path, frame)?;
        copy_picture(&picture)?;
        Ok(format!("Copied \u{201c}{}\u{201d}.", name_of(&path)))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(feature = "fellowship")]
fn copy_picture(picture: &Picture) -> Result<(), String> {
    let socket = compositor()?;
    let file = scratch("copy.png");
    std::fs::write(&file, picture.png()?).map_err(|e| format!("{}: {e}", file.display()))?;
    let answer = ask(&socket, &fellowship_ipc::Request::CopyImage { path: file.display().to_string() });
    let _ = std::fs::remove_file(&file);
    answer
}

#[cfg(not(feature = "fellowship"))]
fn copy_picture(_: &Picture) -> Result<(), String> {
    Err("Copying a picture needs the FellowshipOS desktop.".into())
}

#[cfg(feature = "fellowship")]
fn compositor() -> Result<PathBuf, String> {
    std::env::var_os(fellowship_ipc::SOCKET_ENV)
        .map(PathBuf::from)
        .ok_or_else(|| "This only works inside a FellowshipOS session.".to_string())
}

#[cfg(feature = "fellowship")]
fn ask(socket: &Path, request: &fellowship_ipc::Request) -> Result<(), String> {
    match fellowship_ipc::send(socket, request).map_err(|e| e.to_string())? {
        fellowship_ipc::Response::Ok => Ok(()),
        fellowship_ipc::Response::Error { message } if message.contains("unknown variant") => {
            Err("Log out and back in to finish updating the desktop, then try again.".into())
        }
        fellowship_ipc::Response::Error { message } => Err(message),
        other => Err(format!("The desktop gave an unexpected answer: {other:?}")),
    }
}

/// How a wallpaper meets the screen: the desktop's own three choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallpaperFit {
    Fill,
    Fit,
    Center,
}

impl WallpaperFit {
    pub const ALL: [WallpaperFit; 3] = [WallpaperFit::Fill, WallpaperFit::Fit, WallpaperFit::Center];

    /// Settings' words for each, so the two read the same.
    pub fn words(self) -> &'static str {
        match self {
            WallpaperFit::Fill => "Fill the screen",
            WallpaperFit::Fit => "Show all of it",
            WallpaperFit::Center => "Actual size, centred",
        }
    }
}

/// Whether this build can set the desktop's wallpaper at all; standalone,
/// the action isn't offered (spec, "Everyday viewer actions").
pub const CAN_SET_WALLPAPER: bool = cfg!(feature = "fellowship");

/// Whether the desktop can take the file as it is: a type it draws, with no
/// orientation tag it would ignore. Otherwise Westlight hands it an upright
/// PNG of what is on screen.
#[cfg_attr(not(feature = "fellowship"), allow(dead_code))]
fn usable_as_is(format: Format, turned: bool) -> bool {
    matches!(format, Format::Jpeg | Format::Png | Format::Webp) && !turned
}

/// Make the picture the wallpaper: a copy kept with the person's own
/// wallpapers (so moving or deleting the original doesn't take it away),
/// chosen in the desktop's wallpaper setting, then the desktop told.
#[cfg(feature = "fellowship")]
pub async fn set_wallpaper(path: PathBuf, format: Format, turned: bool, frame: usize, fit: WallpaperFit) -> Result<String, String> {
    use fellowship_theme::wallpaper as wall;
    tokio::task::spawn_blocking(move || {
        let kept = if usable_as_is(format, turned) {
            wall::bring_in(&path).map_err(|e| format!("Couldn't keep a copy of the picture: {e}"))?
        } else {
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "picture".into());
            let dir = scratch("wallpaper");
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let png = dir.join(format!("{stem}.png"));
            std::fs::write(&png, pixels(&path, frame)?.png()?).map_err(|e| format!("{}: {e}", png.display()))?;
            let kept = wall::bring_in(&png).map_err(|e| format!("Couldn't keep a copy of the picture: {e}"));
            let _ = std::fs::remove_dir_all(&dir);
            kept?
        };
        let file = wall::file().ok_or("There's no home folder to save the choice in.")?;
        let fit = match fit {
            WallpaperFit::Fill => wall::Fit::Fill,
            WallpaperFit::Fit => wall::Fit::Fit,
            WallpaperFit::Center => wall::Fit::Center,
        };
        let choice = wall::Choice { picture: Some(kept), fit };
        write_whole(&file, &choice.to_text()).map_err(|e| format!("Couldn't save the choice in {}: {e}", file.display()))?;
        // Saved: if the desktop can't be told now, it is used next login.
        let told = compositor().and_then(|socket| ask(&socket, &fellowship_ipc::Request::ReloadTheme));
        let name = name_of(&path);
        match told {
            Ok(()) => Ok(format!("\u{201c}{name}\u{201d} is the wallpaper now.")),
            Err(why) => Err(format!("\u{201c}{name}\u{201d} is saved as the wallpaper, but the desktop couldn't show it yet: {why}")),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(not(feature = "fellowship"))]
pub async fn set_wallpaper(_: PathBuf, _: Format, _: bool, _: usize, _: WallpaperFit) -> Result<String, String> {
    Err("Setting the wallpaper needs the FellowshipOS desktop.".into())
}

#[cfg(feature = "fellowship")]
fn write_whole(path: &Path, body: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("new");
    std::fs::write(&tmp, body)?;
    std::fs::rename(&tmp, path)
}

pub fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_untagged_jpeg_png_and_webp_go_to_the_desktop_as_they_are() {
        assert!(usable_as_is(Format::Jpeg, false));
        assert!(!usable_as_is(Format::Jpeg, true));
        assert!(usable_as_is(Format::Webp, false));
        for other in [Format::Gif, Format::Bmp, Format::Tiff, Format::Svg] {
            assert!(!usable_as_is(other, false));
        }
    }
}
