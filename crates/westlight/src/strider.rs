//! Strider's remembered sort for a folder (spec, "Navigation order", rule 1),
//! read from the settings file Strider keeps, so a picture opened from
//! anywhere comes in the order Strider would show its folder.
//!
//! Strider writes `$XDG_STATE_HOME/fellowship/files.json` (or the file named
//! by `FELLOWSHIP_FILES_STATE`): `folders` maps a folder's path to its view,
//! including `sort` ("Name", "Size", "Type", "Modified") and `reverse`, and
//! `show_hidden` is window-wide. Anything missing or unreadable means
//! Strider's defaults. Without the `fellowship` feature, only the defaults.

use std::path::Path;

use westlight_core::{Order, SortKey};

#[cfg(feature = "fellowship")]
fn file() -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    if let Some(f) = std::env::var_os("FELLOWSHIP_FILES_STATE") {
        return Some(f.into());
    }
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|d| !d.as_os_str().is_empty())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .map(|d| d.join("fellowship/files.json"))
}

#[cfg(feature = "fellowship")]
pub fn folder_order(dir: &Path) -> Order {
    let saved = file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok());
    order_from(saved.as_ref(), dir)
}

#[cfg(not(feature = "fellowship"))]
pub fn folder_order(_dir: &Path) -> Order {
    Order::default()
}

/// The order in Strider's saved settings for `dir`.
#[cfg_attr(not(feature = "fellowship"), allow(dead_code))]
pub fn order_from(saved: Option<&serde_json::Value>, dir: &Path) -> Order {
    let Some(saved) = saved else { return Order::default() };
    let folder = saved.get("folders").and_then(|f| f.get(dir.to_string_lossy().as_ref()));
    Order {
        key: folder.and_then(|f| f.get("sort")).and_then(|s| s.as_str()).and_then(SortKey::from_strider).unwrap_or_default(),
        reverse: folder.and_then(|f| f.get("reverse")).and_then(|r| r.as_bool()).unwrap_or(false),
        show_hidden: saved.get("show_hidden").and_then(|h| h.as_bool()).unwrap_or(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remembered_folder_sort_is_used_and_others_get_the_default() {
        let saved: serde_json::Value = serde_json::from_str(
            r#"{"folders":{"/home/c/Pictures":{"view":"List","zoom":3,"sort":"Modified","reverse":true}},"side_pane":true,"status_bar":true,"show_hidden":true}"#,
        )
        .unwrap();
        let order = order_from(Some(&saved), Path::new("/home/c/Pictures"));
        assert_eq!(order, Order { key: SortKey::Modified, reverse: true, show_hidden: true });
        let other = order_from(Some(&saved), Path::new("/tmp"));
        assert_eq!(other, Order { key: SortKey::Name, reverse: false, show_hidden: true });
        assert_eq!(order_from(None, Path::new("/tmp")), Order::default());
    }
}
