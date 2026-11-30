//! What to go through: from the command line, the Open dialog, or Strider's
//! note (spec, "Navigation order"); and keeping that list in step with the
//! folder while Westlight is open.

use std::path::{Path, PathBuf};

use westlight_core::{Entry, Order};

use crate::strider;

/// Where the list came from, which decides how it follows the folder.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Nothing,
    /// A folder in Strider's remembered order (or its default): new
    /// pictures join in order, removed ones leave.
    Folder { dir: PathBuf, order: Order },
    /// Strider's own list, with its search filter: removed pictures leave,
    /// but new ones aren't added, since Westlight can't know the filter.
    Strider,
    /// Pictures named on the command line: removed ones leave.
    Given,
}

pub struct Opening {
    pub list: Vec<Entry>,
    pub index: usize,
    pub problem: Option<String>,
    pub source: Source,
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

pub fn open(args: &[PathBuf]) -> Opening {
    let none = |problem| Opening { list: Vec::new(), index: 0, problem, source: Source::Nothing };
    match args {
        [] => none(None),
        [one] if one.is_dir() => {
            let dir = absolute(one);
            let order = strider::folder_order(&dir);
            match westlight_core::list_folder(&dir, order, None) {
                Ok(list) => {
                    let problem = list.is_empty().then(|| format!("There are no pictures in {}.", dir.display()));
                    Opening { list, index: 0, problem, source: Source::Folder { dir, order } }
                }
                Err(e) => none(Some(format!("{} couldn't be read: {e}", dir.display()))),
            }
        }
        [one] => {
            let path = absolute(one);
            let Some(opened) = Entry::read(&path) else {
                let why = if path.exists() {
                    format!("Westlight can't open {}: it isn't a type of picture Westlight knows.", name_of(&path))
                } else {
                    format!("{} doesn't exist.", path.display())
                };
                return none(Some(why));
            };
            // Opened from Strider a moment ago: its list, order and filter.
            if let Some(shown) = strider_view::read(&path) {
                let list: Vec<Entry> = shown.iter().filter_map(|p| Entry::read(p)).collect();
                if let Some(index) = list.iter().position(|e| e.path == path) {
                    return Opening { list, index, problem: None, source: Source::Strider };
                }
            }
            let Some(dir) = path.parent().map(Path::to_path_buf) else {
                return Opening { list: vec![opened], index: 0, problem: None, source: Source::Given };
            };
            let order = strider::folder_order(&dir);
            let list = westlight_core::list_folder(&dir, order, Some(&path)).unwrap_or_default();
            match list.iter().position(|e| e.path == path) {
                Some(index) => Opening { list, index, problem: None, source: Source::Folder { dir, order } },
                // The folder couldn't be listed (no permission to read it,
                // say): show the one picture.
                None => Opening { list: vec![opened], index: 0, problem: None, source: Source::Given },
            }
        }
        // Several pictures: just those, in the order given (spec, rule 5).
        many => {
            let list: Vec<Entry> = many.iter().filter_map(|p| Entry::read(&absolute(p))).collect();
            let problem = list.is_empty().then(|| "None of those files are pictures Westlight can open.".to_string());
            Opening { list, index: 0, problem, source: Source::Given }
        }
    }
}

/// What changed on disk, for the window to act on.
#[derive(Debug, PartialEq)]
pub struct Followed {
    pub list: Vec<Entry>,
    /// Where the picture shown now is; `None` when it has gone, and then
    /// `index` is the neighbour to show instead.
    pub still_there: bool,
    pub index: usize,
    /// The picture shown changed on disk and should be read again.
    pub changed: bool,
}

/// A fresh listing for the source, taken off the window's thread.
pub fn relist(source: &Source, list: &[Entry]) -> Option<Vec<Entry>> {
    match source {
        Source::Nothing => None,
        Source::Folder { dir, order } => westlight_core::list_folder(dir, *order, None).ok(),
        Source::Strider | Source::Given => Some(list.iter().filter_map(|e| Entry::read(&e.path)).collect()),
    }
}

/// Fit a fresh listing to what is on screen; `None` when nothing changed.
pub fn follow(old: &[Entry], index: usize, fresh: Vec<Entry>) -> Option<Followed> {
    if fresh == old {
        return None;
    }
    let current = old.get(index);
    let found = current.and_then(|c| fresh.iter().position(|e| e.path == c.path));
    let changed = match (current, found) {
        (Some(c), Some(i)) => fresh[i].modified != c.modified || fresh[i].size != c.size,
        _ => false,
    };
    let new_index = match found {
        Some(i) => i,
        None => index.min(fresh.len().saturating_sub(1)),
    };
    Some(Followed { list: fresh, still_there: found.is_some() || current.is_none(), index: new_index, changed })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn folder(names: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("westlight-open-{}-{}", std::process::id(), names.join("-").len()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in names {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        dir
    }

    fn names(list: &[Entry]) -> Vec<&str> {
        list.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn opening_one_picture_lists_its_folder_and_starts_at_it() {
        let dir = folder(&["b.png", "a.jpg", "c10.gif", "c9.gif", "readme.txt"]);
        let o = open(&[dir.join("c9.gif")]);
        assert_eq!(names(&o.list), ["a.jpg", "b.png", "c9.gif", "c10.gif"]);
        assert_eq!(o.index, 2);
        assert!(o.problem.is_none());
        assert!(matches!(o.source, Source::Folder { .. }));
    }

    #[test]
    fn several_pictures_are_kept_in_the_order_given() {
        let dir = folder(&["one.png", "two.png", "x.txt"]);
        let o = open(&[dir.join("two.png"), dir.join("x.txt"), dir.join("one.png")]);
        assert_eq!(names(&o.list), ["two.png", "one.png"]);
        assert_eq!((o.index, o.source), (0, Source::Given));
    }

    #[test]
    fn a_file_that_isnt_a_picture_says_so() {
        let dir = folder(&["notes.txt"]);
        let o = open(&[dir.join("notes.txt")]);
        assert!(o.list.is_empty());
        assert!(o.problem.unwrap().contains("notes.txt"));
    }

    fn entry(name: &str, secs: u64) -> Entry {
        Entry {
            path: PathBuf::from("/p").join(name),
            name: name.into(),
            format: westlight_core::Format::Png,
            size: 1,
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs)),
        }
    }

    #[test]
    fn a_new_picture_joins_and_the_one_shown_stays_shown() {
        let old = vec![entry("a.png", 1), entry("c.png", 1)];
        let fresh = vec![entry("a.png", 1), entry("b.png", 1), entry("c.png", 1)];
        let f = follow(&old, 1, fresh).unwrap();
        assert_eq!((f.index, f.still_there, f.changed), (2, true, false));
        assert!(follow(&old, 1, old.clone()).is_none(), "nothing changed");
    }

    #[test]
    fn the_picture_shown_going_or_changing_is_noticed() {
        let old = vec![entry("a.png", 1), entry("b.png", 1), entry("c.png", 1)];
        let gone = follow(&old, 2, vec![entry("a.png", 1), entry("b.png", 1)]).unwrap();
        assert_eq!((gone.index, gone.still_there), (1, false));
        let edited = follow(&old, 1, vec![entry("a.png", 1), entry("b.png", 2), entry("c.png", 1)]).unwrap();
        assert_eq!((edited.index, edited.still_there, edited.changed), (1, true, true));
    }
}
