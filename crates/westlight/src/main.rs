//! Westlight, the FellowshipOS image viewer (docs/westlight-spec.md).
//!
//! This is the viewer foundation (spec phase 1): open a picture, a folder,
//! or several pictures; go through them in Strider's order; zoom, pan and go
//! fullscreen; play animated GIF and WebP. Decoding happens off the window's
//! thread, tagged with the file it was for, so a slow picture can never
//! replace the one now shown. The neighbours are decoded ahead. Delete
//! moves a picture to the Trash (with Undo), Ctrl+C copies it, and it can be
//! set as the desktop's wallpaper.

mod actions;
mod look;
mod strider;
mod ui;
mod zoom;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use iced::widget::{button, column, container, image, mouse_area, row, scrollable, space, stack, text};
use iced::{Alignment, Color, Element, Font, Length, Point, Size, Subscription, Task, Theme, keyboard, mouse, window};
use freedesktop_trash::Trashed;
use westlight_core::{Decoded, Entry};

use actions::WallpaperFit;

use zoom::Zoom;

const APP_ID: &str = "org.fellowship.Westlight";
const TOOLBAR: f32 = 64.0;
const STATUS: f32 = 60.0;
/// The edit panel's width.
const PANEL: f32 = 286.0;
/// The space round the picture.
const MARGIN: f32 = 18.0;
/// How far one wheel notch pans a zoomed picture, in screen pixels.
const WHEEL_PAN: f32 = 60.0;

/// A decoded picture, ready to draw.
struct Loaded {
    width: u32,
    height: u32,
    /// One frame for a still picture.
    frames: Vec<(image::Handle, Duration)>,
    note: Option<String>,
    /// A drawing's own size, when it is drawn at another (SVG).
    stated_size: Option<(u32, u32)>,
    /// Shown turned by its orientation tag.
    turned: bool,
}

impl std::fmt::Debug for Loaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Loaded({}×{}, {} frames)", self.width, self.height, self.frames.len())
    }
}

impl Loaded {
    fn size(&self) -> Size {
        Size::new(self.width as f32, self.height as f32)
    }
}

#[derive(Debug, Clone)]
enum Shown {
    /// Started with nothing to show.
    Nothing,
    Loading,
    Ready(Arc<Loaded>),
    Failed(String),
}

struct App {
    window: Option<window::Id>,
    window_size: Size,
    list: Vec<Entry>,
    index: usize,
    shown: Shown,
    /// Decoded pictures by path: the one shown and its neighbours.
    cache: HashMap<PathBuf, Result<Arc<Loaded>, String>>,
    pending: HashSet<PathBuf>,
    zoom: Zoom,
    /// The point of the picture at the middle of the view, in its pixels.
    centre: Point,
    dragging: bool,
    last_pointer: Option<Point>,
    ctrl: bool,
    fullscreen: bool,
    frame: usize,
    /// Bumped whenever the shown picture changes, so an old animation's
    /// timer stops.
    animation: u64,
    /// A message for the whole app, such as a folder that couldn't be read.
    problem: Option<String>,
    /// What the last action did, shown over the bottom of the picture.
    notice: Option<Notice>,
    /// The last picture moved to the Trash, its entry and where it was in
    /// the list, for Undo.
    trashed: Option<(Trashed, Entry, usize)>,
    /// The edit panel is open.
    editing: bool,
    /// The ⋮ menu is open.
    menu: bool,
    /// The wallpaper choice is open, with this fit picked (arrows move it,
    /// Enter takes it).
    choosing_fit: Option<usize>,
}

#[derive(Debug, Clone)]
struct Notice {
    words: String,
    bad: bool,
    /// Offer Undo (after moving to the Trash).
    undo: bool,
}

impl Notice {
    fn good(words: String) -> Self {
        Notice { words, bad: false, undo: false }
    }

    fn bad(words: String) -> Self {
        Notice { words, bad: true, undo: false }
    }
}

#[derive(Debug, Clone)]
enum Message {
    Opened,
    Decoded(PathBuf, Result<Arc<Loaded>, String>),
    Next,
    Previous,
    First,
    Last,
    ZoomIn,
    ZoomOut,
    Fit,
    Actual,
    ToggleFullscreen,
    Escape,
    Quit,
    Resized(Size),
    Closed,
    Press,
    Release,
    Moved(Point),
    Scrolled(mouse::ScrollDelta),
    Modifiers(keyboard::Modifiers),
    Tick(u64),
    Trash,
    Undo,
    Copy,
    ChooseFit,
    Enter,
    SetWallpaper(WallpaperFit),
    Done(Result<String, String>),
    Dismiss,
    ToggleEdit,
    ToggleMenu,
    Browse,
    /// Something on screen that isn't built yet: say so, and when it comes.
    NotYet(&'static str),
}

/// What the command line asked for: the pictures to go through and which
/// one to show first.
fn from_arguments(args: &[PathBuf]) -> (Vec<Entry>, usize, Option<String>) {
    match args {
        [] => (Vec::new(), 0, None),
        [one] if one.is_dir() => {
            let order = strider::folder_order(one);
            match westlight_core::list_folder(one, order, None) {
                Ok(list) if list.is_empty() => (list, 0, Some(format!("There are no pictures in {}.", one.display()))),
                Ok(list) => (list, 0, None),
                Err(e) => (Vec::new(), 0, Some(format!("{} couldn't be read: {e}", one.display()))),
            }
        }
        [one] => {
            let path = std::path::absolute(one).unwrap_or_else(|_| one.clone());
            let Some(opened) = Entry::read(&path) else {
                let why = if path.exists() {
                    format!("Westlight can't open {}: it isn't a type of picture Westlight knows.", name_of(&path))
                } else {
                    format!("{} doesn't exist.", path.display())
                };
                return (Vec::new(), 0, Some(why));
            };
            let Some(dir) = path.parent() else { return (vec![opened], 0, None) };
            let order = strider::folder_order(dir);
            let mut list = westlight_core::list_folder(dir, order, Some(&path)).unwrap_or_default();
            let index = match list.iter().position(|e| e.path == path) {
                Some(i) => i,
                None => {
                    // The folder couldn't be listed (no permission to read
                    // it, say): show the one picture.
                    list = vec![opened];
                    0
                }
            };
            (list, index, None)
        }
        // Several pictures: just those, in the order given (spec, rule 5).
        many => {
            let list: Vec<Entry> =
                many.iter().filter_map(|p| Entry::read(&std::path::absolute(p).unwrap_or_else(|_| p.clone()))).collect();
            let problem = list.is_empty().then(|| "None of those files are pictures Westlight can open.".to_string());
            (list, 0, problem)
        }
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

/// Decode on a blocking thread and turn the pixels into image handles.
async fn decode(path: PathBuf) -> Result<Arc<Loaded>, String> {
    tokio::task::spawn_blocking(move || {
        let opened = westlight_core::decode(&path)?;
        let (width, height) = opened.decoded.size();
        let frames = match opened.decoded {
            Decoded::Still(p) => vec![(image::Handle::from_rgba(p.width, p.height, p.rgba), Duration::ZERO)],
            Decoded::Animated(frames) => frames
                .into_iter()
                .map(|f| (image::Handle::from_rgba(f.picture.width, f.picture.height, f.picture.rgba), f.delay))
                .collect(),
        };
        Ok(Arc::new(Loaded { width, height, frames, note: opened.note, stated_size: opened.stated_size, turned: opened.turned }))
    })
    .await
    .unwrap_or_else(|e| Err(format!("Westlight stopped while reading this picture: {e}")))
}

impl App {
    fn boot() -> (Self, Task<Message>) {
        let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        let (list, index, problem) = from_arguments(&args);
        let size = Size::new(1200.0, 780.0);
        let mut settings = window::Settings { size, min_size: Some(Size::new(420.0, 300.0)), ..Default::default() };
        settings.platform_specific.application_id = APP_ID.into();
        let (id, open) = window::open(settings);
        let mut app = App {
            window: Some(id),
            window_size: size,
            shown: if list.is_empty() { Shown::Nothing } else { Shown::Loading },
            list,
            index,
            cache: HashMap::new(),
            pending: HashSet::new(),
            zoom: Zoom::Fit,
            centre: Point::ORIGIN,
            dragging: false,
            last_pointer: None,
            ctrl: false,
            fullscreen: false,
            frame: 0,
            animation: 0,
            problem,
            notice: None,
            trashed: None,
            choosing_fit: None,
            editing: false,
            menu: false,
        };
        let load = app.show(index);
        (app, Task::batch([open.map(|_| Message::Opened), load]))
    }

    fn current(&self) -> Option<&Entry> {
        self.list.get(self.index)
    }

    /// The room the picture has, inside its margin.
    fn canvas(&self) -> Size {
        if self.fullscreen {
            return self.window_size;
        }
        let panel = if self.editing { PANEL } else { 0.0 };
        Size::new(
            (self.window_size.width - panel - 2.0 * MARGIN).max(1.0),
            (self.window_size.height - TOOLBAR - STATUS - 2.0 * MARGIN).max(1.0),
        )
    }

    /// Show the picture at `index`, from the cache or by decoding it, and
    /// decode its neighbours ahead.
    fn show(&mut self, index: usize) -> Task<Message> {
        let Some(entry) = self.list.get(index) else { return Task::none() };
        self.index = index;
        self.zoom = Zoom::Fit;
        self.frame = 0;
        self.animation += 1;
        let path = entry.path.clone();
        let mut tasks = Vec::new();
        match self.cache.get(&path) {
            Some(Ok(loaded)) => {
                self.shown = Shown::Ready(loaded.clone());
                tasks.push(self.start_animation());
            }
            Some(Err(why)) => self.shown = Shown::Failed(why.clone()),
            None => {
                self.shown = Shown::Loading;
                tasks.push(self.request(path));
            }
        }
        // Keep only the shown picture and its neighbours.
        let keep: Vec<PathBuf> = [index.checked_sub(1), Some(index), Some(index + 1)]
            .into_iter()
            .flatten()
            .filter_map(|i| self.list.get(i).map(|e| e.path.clone()))
            .collect();
        self.cache.retain(|p, _| keep.contains(p));
        for path in keep {
            if !self.cache.contains_key(&path) {
                tasks.push(self.request(path));
            }
        }
        Task::batch(tasks)
    }

    fn request(&mut self, path: PathBuf) -> Task<Message> {
        if !self.pending.insert(path.clone()) {
            return Task::none();
        }
        Task::perform(decode(path.clone()), move |result| Message::Decoded(path.clone(), result))
    }

    fn start_animation(&self) -> Task<Message> {
        let Shown::Ready(loaded) = &self.shown else { return Task::none() };
        if loaded.frames.len() < 2 {
            return Task::none();
        }
        let delay = loaded.frames[self.frame].1;
        let generation = self.animation;
        Task::perform(tokio::time::sleep(delay), move |_| Message::Tick(generation))
    }

    fn picture_size(&self) -> Option<Size> {
        match &self.shown {
            Shown::Ready(loaded) => Some(loaded.size()),
            _ => None,
        }
    }

    fn set_zoom(&mut self, zoom: Zoom) {
        let Some(picture) = self.picture_size() else { return };
        if self.zoom == Zoom::Fit && zoom != Zoom::Fit {
            self.centre = Point::new(picture.width / 2.0, picture.height / 2.0);
        }
        self.zoom = zoom;
    }

    fn pan(&mut self, dx: f32, dy: f32) {
        let (Some(picture), Zoom::Scale(scale)) = (self.picture_size(), self.zoom) else { return };
        let moved = Point::new(self.centre.x - dx / scale, self.centre.y - dy / scale);
        self.centre = zoom::visible(picture, self.canvas(), scale, moved).2;
    }

    fn set_fullscreen(&mut self, on: bool) -> Task<Message> {
        let Some(id) = self.window else { return Task::none() };
        self.fullscreen = on;
        window::set_mode(id, if on { window::Mode::Fullscreen } else { window::Mode::Windowed })
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        // While the wallpaper choice is open, the arrows and Enter are its.
        if let Some(picked) = self.choosing_fit {
            let last = WallpaperFit::ALL.len() - 1;
            match message {
                Message::Next => self.choosing_fit = Some((picked + 1).min(last)),
                Message::Previous => self.choosing_fit = Some(picked.saturating_sub(1)),
                Message::Enter => return self.update(Message::SetWallpaper(WallpaperFit::ALL[picked])),
                Message::Escape | Message::SetWallpaper(_) | Message::Quit | Message::Closed | Message::Resized(_) => {}
                Message::Decoded(..) | Message::Tick(_) | Message::Done(_) | Message::Modifiers(_) => {}
                _ => return Task::none(),
            }
            if matches!(message, Message::Next | Message::Previous) {
                return Task::none();
            }
        }
        match message {
            Message::Opened => Task::none(),
            Message::Decoded(path, result) => {
                self.pending.remove(&path);
                let wanted = self.current().is_some_and(|e| e.path == path);
                let near = self.list.iter().position(|e| e.path == path).is_some_and(|i| i.abs_diff(self.index) <= 1);
                if !near {
                    // Decoded for a picture we've since moved away from.
                    return Task::none();
                }
                self.cache.insert(path, result.clone());
                if !wanted {
                    return Task::none();
                }
                match result {
                    Ok(loaded) => {
                        self.shown = Shown::Ready(loaded);
                        self.start_animation()
                    }
                    Err(why) => {
                        self.shown = Shown::Failed(why);
                        Task::none()
                    }
                }
            }
            Message::Next if self.index + 1 < self.list.len() => self.show(self.index + 1),
            Message::Previous if self.index > 0 => self.show(self.index - 1),
            Message::First if !self.list.is_empty() => self.show(0),
            Message::Last if !self.list.is_empty() => self.show(self.list.len() - 1),
            Message::Next | Message::Previous | Message::First | Message::Last => Task::none(),
            Message::ZoomIn | Message::ZoomOut => {
                if let Some(picture) = self.picture_size() {
                    let canvas = self.canvas();
                    let zoom = match message {
                        Message::ZoomIn => self.zoom.zoom_in(picture, canvas),
                        _ => self.zoom.zoom_out(picture, canvas),
                    };
                    self.set_zoom(zoom);
                }
                Task::none()
            }
            Message::Fit => {
                self.set_zoom(Zoom::Fit);
                Task::none()
            }
            Message::Actual => {
                self.set_zoom(Zoom::Scale(1.0));
                Task::none()
            }
            Message::ToggleFullscreen => self.set_fullscreen(!self.fullscreen),
            Message::Escape if self.menu => {
                self.menu = false;
                Task::none()
            }
            Message::Escape if self.choosing_fit.is_some() => {
                self.choosing_fit = None;
                Task::none()
            }
            Message::Escape if self.fullscreen => self.set_fullscreen(false),
            Message::Escape => Task::none(),
            Message::Quit => iced::exit(),
            Message::Resized(size) => {
                self.window_size = size;
                Task::none()
            }
            Message::Closed => iced::exit(),
            Message::Press => {
                self.dragging = true;
                Task::none()
            }
            Message::Release => {
                self.dragging = false;
                Task::none()
            }
            Message::Moved(at) => {
                if self.dragging
                    && let Some(last) = self.last_pointer
                {
                    self.pan(at.x - last.x, at.y - last.y);
                }
                self.last_pointer = Some(at);
                Task::none()
            }
            Message::Scrolled(delta) => {
                let (x, y) = match delta {
                    mouse::ScrollDelta::Lines { x, y } => (x * WHEEL_PAN, y * WHEEL_PAN),
                    mouse::ScrollDelta::Pixels { x, y } => (x, y),
                };
                if self.ctrl {
                    return self.update(if y > 0.0 { Message::ZoomIn } else { Message::ZoomOut });
                }
                match self.zoom {
                    // As in Ristretto: the wheel goes through the pictures.
                    Zoom::Fit if y < 0.0 => self.update(Message::Next),
                    Zoom::Fit if y > 0.0 => self.update(Message::Previous),
                    Zoom::Fit => Task::none(),
                    Zoom::Scale(_) => {
                        self.pan(x, y);
                        Task::none()
                    }
                }
            }
            Message::Modifiers(modifiers) => {
                self.ctrl = modifiers.control();
                Task::none()
            }
            Message::Trash => {
                self.menu = false;
                self.trash()
            }
            Message::Undo => self.undo_trash(),
            Message::Copy => {
                self.menu = false;
                let Some(entry) = self.current().filter(|_| matches!(self.shown, Shown::Ready(_))) else { return Task::none() };
                Task::perform(actions::copy(entry.path.clone(), self.frame), Message::Done)
            }
            Message::ChooseFit => {
                self.menu = false;
                if actions::CAN_SET_WALLPAPER && matches!(self.shown, Shown::Ready(_)) {
                    self.choosing_fit = Some(0);
                }
                Task::none()
            }
            Message::Enter => Task::none(),
            Message::SetWallpaper(fit) => {
                self.choosing_fit = None;
                let (Some(entry), Shown::Ready(loaded)) = (self.current(), &self.shown) else { return Task::none() };
                let job = actions::set_wallpaper(entry.path.clone(), entry.format, loaded.turned, self.frame, fit);
                Task::perform(job, Message::Done)
            }
            Message::Done(outcome) => {
                self.notice = Some(match outcome {
                    Ok(words) => Notice::good(words),
                    Err(why) => Notice::bad(why),
                });
                Task::none()
            }
            Message::Dismiss => {
                self.notice = None;
                Task::none()
            }
            Message::ToggleEdit => {
                self.editing = !self.editing;
                Task::none()
            }
            Message::ToggleMenu => {
                self.menu = !self.menu;
                Task::none()
            }
            Message::Browse => {
                let Some(dir) = self.current().and_then(|e| e.path.parent()).map(Path::to_path_buf) else { return Task::none() };
                // The folder in the file manager (Strider, in FellowshipOS).
                match std::process::Command::new("gio").arg("open").arg(&dir).spawn() {
                    Ok(mut child) => {
                        std::thread::spawn(move || child.wait());
                    }
                    Err(e) => self.notice = Some(Notice::bad(format!("The folder couldn't be opened: {e}"))),
                }
                Task::none()
            }
            Message::NotYet(what) => {
                self.notice = Some(Notice::good(format!("{what} isn't built yet.")));
                Task::none()
            }
            Message::Tick(generation) => {
                if generation != self.animation {
                    return Task::none();
                }
                if let Shown::Ready(loaded) = &self.shown {
                    self.frame = (self.frame + 1) % loaded.frames.len().max(1);
                    tracing::debug!(frame = self.frame, "animation frame");
                }
                self.start_animation()
            }
        }
    }

    /// Move the picture shown to the Trash and show the next one (or the
    /// one before, at the end). Recoverable, so no question first; the
    /// notice offers Undo.
    fn trash(&mut self) -> Task<Message> {
        let Some(entry) = self.current().cloned() else { return Task::none() };
        match freedesktop_trash::trash(&entry.path) {
            Ok(item) => {
                let index = self.index;
                self.list.remove(index);
                self.cache.remove(&entry.path);
                self.notice = Some(Notice {
                    words: format!("\u{201c}{}\u{201d} is in the Trash.", entry.name),
                    bad: false,
                    undo: true,
                });
                self.trashed = Some((item, entry, index));
                if self.list.is_empty() {
                    self.shown = Shown::Nothing;
                    self.problem = Some("There are no more pictures here.".into());
                    self.animation += 1;
                    Task::none()
                } else {
                    self.show(index.min(self.list.len() - 1))
                }
            }
            Err(why) => {
                self.notice = Some(Notice::bad(why));
                Task::none()
            }
        }
    }

    /// Put the last trashed picture back where it was, and show it.
    fn undo_trash(&mut self) -> Task<Message> {
        let Some((item, entry, index)) = self.trashed.take() else { return Task::none() };
        match freedesktop_trash::restore(&item) {
            Ok(_) => {
                let index = index.min(self.list.len());
                self.notice = Some(Notice::good(format!("\u{201c}{}\u{201d} is back.", entry.name)));
                self.list.insert(index, entry);
                self.problem = None;
                self.show(index)
            }
            Err(why) => {
                self.notice = Some(Notice::bad(why));
                Task::none()
            }
        }
    }

    fn title(&self, _: window::Id) -> String {
        match self.current() {
            Some(entry) => format!("{} — Westlight", entry.name),
            None => "Westlight".into(),
        }
    }

    fn view(&self, _: window::Id) -> Element<'_, Message> {
        let mut layers = stack![self.view_canvas()].width(Length::Fill).height(Length::Fill);
        if let Some(notice) = &self.notice {
            layers = layers.push(view_notice(notice));
        }
        if self.menu && !self.fullscreen {
            // A click anywhere else closes the menu.
            layers = layers.push(mouse_area(space::horizontal().width(Length::Fill).height(Length::Fill)).on_press(Message::ToggleMenu));
            layers = layers.push(self.view_menu());
        }
        if let Some(picked) = self.choosing_fit {
            layers = layers.push(view_fit_choice(picked));
        }
        if self.fullscreen {
            return layers.into();
        }
        let middle: Element<'_, Message> =
            if self.editing { row![self.view_panel(), layers].into() } else { layers.into() };
        column![self.view_toolbar(), middle, self.view_status()].into()
    }

    fn view_toolbar(&self) -> Element<'_, Message> {
        let has_picture = self.picture_size().is_some();
        let fitted = self.zoom == Zoom::Fit;
        let percent = match (&self.shown, self.picture_size()) {
            (Shown::Ready(_), Some(picture)) => format!("{:.0}%", self.zoom.scale(picture, self.canvas()) * 100.0),
            _ => "\u{2013}".into(),
        };
        let left = row![
            labelled("folder", "Browse", self.current().is_some(), Message::Browse, ui::quiet),
            icon_button("previous", self.index > 0, Message::Previous),
            icon_button("next", self.index + 1 < self.list.len(), Message::Next),
            rule(),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let fit = button(text("Fit").size(16).width(48).align_x(Alignment::Center))
            .padding([8, 10])
            .style(if fitted { ui::gold } else { ui::quiet })
            .on_press_maybe(has_picture.then_some(Message::Fit));
        let zoom = row![
            fit,
            icon_button("minus", has_picture, Message::ZoomOut),
            text(percent).size(16).width(64).align_x(Alignment::Center),
            icon_button("plus", has_picture, Message::ZoomIn),
            rule(),
        ]
        .spacing(14)
        .align_y(Alignment::Center);
        let edit = labelled("edit", "Edit", true, Message::ToggleEdit, if self.editing { ui::gold } else { ui::outlined });
        let right = row![edit, icon_button("fullscreen", true, Message::ToggleFullscreen), icon_button("more", true, Message::ToggleMenu)]
            .spacing(14)
            .align_y(Alignment::Center);
        let bar = row![left, space::horizontal(), zoom, space::horizontal(), right].align_y(Alignment::Center);
        container(bar).padding([0, 20]).height(TOOLBAR).width(Length::Fill).align_y(Alignment::Center).style(ui::bar).into()
    }

    /// The edit panel, as in Chris's mockup. Only what is built works; the
    /// rest says so when chosen (editing is spec phase 2).
    fn view_panel(&self) -> Element<'_, Message> {
        let l = look::look();
        let heading = |words: &'static str| text(words).size(16).color(l.muted);
        let item = |icon: &'static str, words: &'static str| -> Element<'_, Message> {
            let line = row![ui::icon(icon, 20.0, l.muted), text(words).size(17).color(l.muted)].spacing(16).align_y(Alignment::Center);
            button(line).padding([8, 18]).width(Length::Fill).style(ui::quiet).on_press(Message::NotYet(words)).into()
        };
        let ask = {
            let badge = container(text("Local").size(13)).padding([3, 8]).style(ui::badge);
            let line = row![ui::icon("ask", 20.0, l.muted), text("Ask AI").size(17).color(l.muted), space::horizontal(), badge]
                .spacing(16)
                .align_y(Alignment::Center);
            button(line).padding([8, 18]).width(Length::Fill).style(ui::quiet).on_press(Message::NotYet("Ask AI"))
        };
        let tile = |icon: &'static str, words: &'static str, message: Message| {
            let line = row![ui::icon(icon, 20.0, ui::ink(false)), text(words).size(17)].spacing(10).align_y(Alignment::Center);
            button(container(line).center_x(Length::Fill)).padding([10, 8]).width(Length::Fill).style(ui::tile).on_press(message)
        };
        let semibold = Font { weight: iced::font::Weight::Semibold, ..look::font() };
        let tools = column![
            heading("Transform"),
            column![
                item("rotate-left", "Rotate left"),
                item("rotate-right", "Rotate right"),
                item("flip", "Flip"),
                item("crop", "Crop"),
                item("resize", "Resize"),
            ],
            hrule(),
            heading("Adjust"),
            column![item("light", "Light and color"), item("straighten", "Straighten")],
            hrule(),
            heading("Tools"),
            column![item("erase", "Smart erase"), item("annotate", "Annotate"), ask],
        ]
        .spacing(10);
        // The tools scroll in a short window; the heading and Undo stay put.
        let body = column![
            text("Edit image").size(24).font(semibold),
            scrollable(tools).height(Length::Fill),
            text("Editing comes in the next phase; these say so for now.").size(13).color(l.muted),
            row![tile("undo", "Undo", Message::NotYet("Undo for edits")), tile("redo", "Redo", Message::NotYet("Redo"))].spacing(12),
        ]
        .spacing(12)
        .padding([22, 18]);
        container(body).width(PANEL).height(Length::Fill).style(ui::panel).into()
    }

    /// The ⋮ menu, under its button.
    fn view_menu(&self) -> Element<'_, Message> {
        let has_picture = matches!(self.shown, Shown::Ready(_));
        let entry = |icon: &'static str, words: &'static str, keys: &'static str, message: Option<Message>, built: bool| {
            let l = look::look();
            let colour = if !built { l.muted } else { ui::ink(message.is_some()) };
            let line = row![
                ui::icon(icon, 18.0, colour),
                text(words).size(15).color(colour),
                space::horizontal(),
                text(keys).size(13).color(l.muted),
            ]
            .spacing(12)
            .align_y(Alignment::Center);
            button(line).padding([8, 12]).width(Length::Fill).style(ui::quiet).on_press_maybe(message)
        };
        let items = column![
            entry("copy", "Copy", "Ctrl+C", has_picture.then_some(Message::Copy), true),
            entry(
                "wallpaper",
                "Set as Wallpaper\u{2026}",
                "",
                (has_picture && actions::CAN_SET_WALLPAPER).then_some(Message::ChooseFit),
                true
            ),
            entry("trash", "Move to Trash", "Delete", self.current().is_some().then_some(Message::Trash), true),
            entry("open-with", "Open With\u{2026}", "", Some(Message::NotYet("Open With")), false),
            entry("slideshow", "Slideshow", "", Some(Message::NotYet("Slideshow")), false),
            entry("properties", "Properties", "", Some(Message::NotYet("Properties")), false),
        ]
        .spacing(2)
        .width(250);
        let card = container(items).padding(6).style(ui::card);
        container(card).padding([6, 14]).width(Length::Fill).height(Length::Fill).align_x(Alignment::End).into()
    }

    fn view_canvas(&self) -> Element<'_, Message> {
        let l = look::look();
        let body: Element<'_, Message> = match &self.shown {
            Shown::Nothing => {
                let why = self.problem.clone().unwrap_or_else(|| "Open a picture from Strider to see it here.".into());
                message(why, l.muted)
            }
            Shown::Loading => message("Opening\u{2026}".into(), l.muted),
            Shown::Failed(why) => message(why.clone(), l.bad),
            Shown::Ready(loaded) => {
                let handle = loaded.frames[self.frame.min(loaded.frames.len() - 1)].0.clone();
                let picture = loaded.size();
                let radius = if self.fullscreen { 0.0 } else { 6.0 };
                match self.zoom {
                    Zoom::Fit => image(handle)
                        .content_fit(iced::ContentFit::ScaleDown)
                        .border_radius(radius)
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .into(),
                    Zoom::Scale(scale) => {
                        let (region, drawn, _) = zoom::visible(picture, self.canvas(), scale, self.centre);
                        let filter = if scale >= 4.0 { image::FilterMethod::Nearest } else { image::FilterMethod::Linear };
                        container(
                            image(handle)
                                .crop(region)
                                .width(drawn.width)
                                .height(drawn.height)
                                .content_fit(iced::ContentFit::Fill)
                                .filter_method(filter)
                                .border_radius(radius),
                        )
                        .center(Length::Fill)
                        .into()
                    }
                }
            }
        };
        let margin = if self.fullscreen { 0.0 } else { MARGIN };
        let area = container(body).padding(margin).width(Length::Fill).height(Length::Fill).style(ui::canvas(self.fullscreen));
        mouse_area(area)
            .on_press(Message::Press)
            .on_release(Message::Release)
            .on_move(Message::Moved)
            .on_scroll(Message::Scrolled)
            .on_double_click(Message::ToggleFullscreen)
            .interaction(if matches!(self.zoom, Zoom::Scale(_)) {
                if self.dragging { mouse::Interaction::Grabbing } else { mouse::Interaction::Grab }
            } else {
                mouse::Interaction::default()
            })
            .into()
    }

    fn view_status(&self) -> Element<'_, Message> {
        let l = look::look();
        let mut facts: Vec<Element<'_, Message>> = Vec::new();
        if let Some(entry) = self.current() {
            facts.push(fact(format!("{} of {}", self.index + 1, self.list.len())));
            if let Shown::Ready(loaded) = &self.shown {
                let (w, h) = loaded.stated_size.unwrap_or((loaded.width, loaded.height));
                facts.push(fact(format!("{w} \u{00d7} {h}")));
                let kind = if loaded.frames.len() > 1 {
                    format!("{}, animated", entry.format.label())
                } else {
                    entry.format.label().to_string()
                };
                facts.push(fact(kind));
                facts.push(fact(size_text(entry.size)));
                if let Some(note) = &loaded.note {
                    facts.push(text(note.clone()).size(15).color(l.warning).into());
                }
            }
        }
        let facts = iced::widget::Row::from_vec(facts).spacing(28).align_y(Alignment::Center);
        let has_picture = matches!(self.shown, Shown::Ready(_));
        let changes = text(if has_picture { "No changes" } else { "" }).size(16);
        let save = button(text("Save copy").size(16)).padding([8, 16]).style(ui::outlined).on_press_maybe(
            has_picture.then_some(Message::NotYet("Saving a copy")),
        );
        let more = button(ui::icon("down", 18.0, if has_picture { l.accent } else { ui::disabled(l.accent) }))
            .padding([9, 10])
            .style(ui::outlined)
            .on_press_maybe(has_picture.then_some(Message::NotYet("Replace original")));
        let bar = row![
            container(facts).width(Length::FillPortion(2)),
            container(changes).center_x(Length::FillPortion(1)),
            container(row![save, more].spacing(10)).align_right(Length::FillPortion(2)),
        ]
        .align_y(Alignment::Center);
        container(bar).padding([0, 18]).height(STATUS).width(Length::Fill).align_y(Alignment::Center).style(ui::bar).into()
    }

    fn subscription(&self) -> Subscription<Message> {
        let keys = keyboard::listen().filter_map(|event| match event {
            keyboard::Event::ModifiersChanged(modifiers) => Some(Message::Modifiers(modifiers)),
            keyboard::Event::KeyPressed { key, modifiers, .. } => key_message(&key, modifiers),
            _ => None,
        });
        Subscription::batch([
            keys,
            window::resize_events().map(|(_, size)| Message::Resized(size)),
            window::close_events().map(|_| Message::Closed),
        ])
    }
}

/// What the last action did, over the bottom of the picture, with Undo
/// after a move to the Trash.
fn view_notice(notice: &Notice) -> Element<'_, Message> {
    let l = look::look();
    let mut line = row![text(notice.words.clone()).size(14).color(if notice.bad { l.bad } else { l.text })]
        .spacing(12)
        .align_y(Alignment::Center);
    if notice.undo {
        line = line.push(button(text("Undo").size(14)).padding([4, 12]).style(ui::outlined).on_press(Message::Undo));
    }
    line = line.push(button(ui::icon("close", 16.0, l.muted)).padding(6).style(ui::quiet).on_press(Message::Dismiss));
    let card = container(line).padding([8, 14]).style(ui::card);
    container(card).padding(16).width(Length::Fill).height(Length::Fill).align_x(Alignment::Center).align_y(Alignment::End).into()
}

/// The wallpaper's fit, asked before setting it.
fn view_fit_choice<'a>(picked: usize) -> Element<'a, Message> {
    let mut choices = column![text("Set as wallpaper").size(16)].spacing(10).width(260);
    for (i, fit) in WallpaperFit::ALL.into_iter().enumerate() {
        let style = if i == picked { ui::gold } else { ui::quiet };
        choices = choices.push(
            button(text(fit.words()).size(14)).padding([8, 12]).width(Length::Fill).style(style).on_press(Message::SetWallpaper(fit)),
        );
    }
    choices = choices.push(button(text("Cancel").size(14)).padding([8, 12]).style(ui::quiet).on_press(Message::Escape));
    let card = container(choices).padding(18).style(ui::card);
    container(card).center(Length::Fill).into()
}

fn key_message(key: &keyboard::Key, modifiers: keyboard::Modifiers) -> Option<Message> {
    use keyboard::key::Named;
    Some(match key.as_ref() {
        keyboard::Key::Named(Named::ArrowRight | Named::ArrowDown | Named::PageDown | Named::Space) => Message::Next,
        keyboard::Key::Named(Named::ArrowLeft | Named::ArrowUp | Named::PageUp | Named::Backspace) => Message::Previous,
        keyboard::Key::Named(Named::Home) => Message::First,
        keyboard::Key::Named(Named::End) => Message::Last,
        keyboard::Key::Named(Named::F11) => Message::ToggleFullscreen,
        keyboard::Key::Named(Named::Escape) => Message::Escape,
        keyboard::Key::Named(Named::Delete) => Message::Trash,
        keyboard::Key::Named(Named::Enter) => Message::Enter,
        keyboard::Key::Character(c) if modifiers.command() => match c {
            "q" | "w" => Message::Quit,
            "c" => Message::Copy,
            "z" => Message::Undo,
            "0" => Message::Fit,
            "=" | "+" => Message::ZoomIn,
            "-" => Message::ZoomOut,
            _ => return None,
        },
        keyboard::Key::Character(c) => match c {
            "+" | "=" => Message::ZoomIn,
            "-" => Message::ZoomOut,
            "0" => Message::Fit,
            "1" => Message::Actual,
            "f" => Message::ToggleFullscreen,
            "e" => Message::ToggleEdit,
            _ => return None,
        },
        _ => return None,
    })
}

/// "2.3 MB": decimal units, as Strider shows them.
fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return if bytes == 1 { "1 byte".into() } else { format!("{bytes} bytes") };
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

fn message<'a>(words: String, colour: Color) -> Element<'a, Message> {
    container(text(words).size(15).color(colour).align_x(Alignment::Center)).padding(24).center(Length::Fill).into()
}

fn theme(_: &App, _: window::Id) -> Theme {
    let l = look::look();
    Theme::custom(
        l.theme_name.clone(),
        iced::theme::Palette { background: l.bg, text: l.text, primary: l.accent, success: l.good, warning: l.warning, danger: l.bad },
    )
}

/// An icon-only toolbar button.
fn icon_button<'a>(name: &'static str, enabled: bool, message: Message) -> Element<'a, Message> {
    button(ui::icon(name, 22.0, ui::ink(enabled))).padding(9).style(ui::quiet).on_press_maybe(enabled.then_some(message)).into()
}

/// A toolbar button with an icon and words.
fn labelled<'a>(
    name: &'static str,
    words: &'static str,
    enabled: bool,
    message: Message,
    style: fn(&Theme, button::Status) -> button::Style,
) -> Element<'a, Message> {
    let l = look::look();
    let gold = std::ptr::fn_addr_eq(style, ui::gold as fn(&Theme, button::Status) -> button::Style);
    let ink = if gold { l.accent_text } else if std::ptr::fn_addr_eq(style, ui::outlined as fn(&Theme, button::Status) -> button::Style) { l.accent } else { ui::ink(enabled) };
    let line = row![ui::icon(name, 20.0, ink), text(words).size(17)].spacing(10).align_y(Alignment::Center);
    button(line).padding([8, 14]).style(style).on_press_maybe(enabled.then_some(message)).into()
}

/// The upright line between toolbar groups.
fn rule<'a>() -> Element<'a, Message> {
    container(space::horizontal().width(1).height(32)).style(ui::divider).into()
}

/// The line between the panel's sections.
fn hrule<'a>() -> Element<'a, Message> {
    container(space::horizontal().width(Length::Fill).height(1)).style(ui::divider).into()
}

fn fact<'a>(words: String) -> Element<'a, Message> {
    text(words).size(16).into()
}

fn main() -> iced::Result {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).init();
    iced::daemon(App::boot, App::update, App::view)
        .title(App::title)
        .theme(theme)
        .default_font(look::font())
        .subscription(App::subscription)
        .run()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(names: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("westlight-args-{}-{}", std::process::id(), names.len()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in names {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        dir
    }

    #[test]
    fn opening_one_picture_lists_its_folder_and_starts_at_it() {
        let dir = folder(&["b.png", "a.jpg", "c10.gif", "c9.gif", "readme.txt"]);
        let (list, index, problem) = from_arguments(&[dir.join("c9.gif")]);
        let names: Vec<&str> = list.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["a.jpg", "b.png", "c9.gif", "c10.gif"]);
        assert_eq!(index, 2);
        assert!(problem.is_none());
    }

    #[test]
    fn several_pictures_are_kept_in_the_order_given() {
        let dir = folder(&["one.png", "two.png", "x.txt"]);
        let (list, index, _) = from_arguments(&[dir.join("two.png"), dir.join("x.txt"), dir.join("one.png")]);
        let names: Vec<&str> = list.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["two.png", "one.png"]);
        assert_eq!(index, 0);
    }

    #[test]
    fn a_file_that_isnt_a_picture_says_so() {
        let dir = folder(&["notes.txt"]);
        let (list, _, problem) = from_arguments(&[dir.join("notes.txt")]);
        assert!(list.is_empty());
        assert!(problem.unwrap().contains("notes.txt"));
    }

    #[test]
    fn keys_follow_the_spec() {
        let none = keyboard::Modifiers::default();
        let named = |n| keyboard::Key::Named(n);
        use keyboard::key::Named;
        assert!(matches!(key_message(&named(Named::ArrowRight), none), Some(Message::Next)));
        assert!(matches!(key_message(&named(Named::Escape), none), Some(Message::Escape)));
        assert!(matches!(key_message(&keyboard::Key::Character("1".into()), none), Some(Message::Actual)));
        assert!(matches!(key_message(&keyboard::Key::Character("q".into()), keyboard::Modifiers::CTRL), Some(Message::Quit)));
        assert!(key_message(&keyboard::Key::Character("q".into()), none).is_none());
        assert!(matches!(key_message(&named(Named::Delete), none), Some(Message::Trash)));
        assert!(matches!(key_message(&keyboard::Key::Character("c".into()), keyboard::Modifiers::CTRL), Some(Message::Copy)));
    }
}
