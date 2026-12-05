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
mod fileops;
mod look;
mod opening;
mod panels;
mod settings;
mod strider;
mod tools;
mod ui;
mod zoom;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use fellowship_focus::{button, text_input};
use iced::widget::{button as iced_button, canvas, column, container, image, mouse_area, row, scrollable, slider, space, stack, text, toggler};
use iced::{Alignment, Color, Element, Font, Length, Point, Size, Subscription, Task, Theme, keyboard, mouse, window};
use freedesktop_trash::Trashed;
use westlight_core::Picture;
use westlight_core::details::Details;
use westlight_core::edit::{History, Op};
use westlight_core::recovery::{Recovery, Stamp};
use westlight_core::{Decoded, Entry};

use opening::{Opening, Source};
use panels::Thumb;

use actions::WallpaperFit;

use zoom::Zoom;

const APP_ID: &str = "org.fellowship.Westlight";
/// Saving JPEGs without re-encoding (libturbojpeg).
const LOSSLESS_JPEG: bool = true;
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
    /// The embedded colour profile's name.
    profile: Option<String>,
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
    /// Bumped with each new notice, so an old one's timer leaves it be.
    notice_generation: u64,
    /// The last picture moved to the Trash, its entry and where it was in
    /// the list, for Undo.
    trashed: Option<(Trashed, Entry, usize)>,
    /// The edit panel is open.
    panel_open: bool,
    /// The ⋮ menu is open.
    menu: bool,
    /// The entry the keyboard is on, when the menu was opened with F10.
    menu_pick: Option<usize>,
    /// The wallpaper choice is open, with this fit picked (arrows move it,
    /// Enter takes it).
    choosing_fit: Option<usize>,
    /// Where the list came from, which decides how it follows the folder.
    source: Source,
    /// A look at the folder is under way.
    listing: bool,
    /// A card over the picture: Open With or Properties.
    card: Option<Card>,
    /// The apps for the picture's type, for Open With.
    apps: Option<Result<open_with::ForType, String>>,
    /// The picture's EXIF details, for Properties.
    details: Option<(PathBuf, Details)>,
    slideshow: Option<Slideshow>,
    filmstrip: bool,
    thumbs: HashMap<PathBuf, Thumb>,
    thumbnailer: freedesktop_thumbnails::Thumbnailer,
    settings: settings::Settings,
    /// The pointer is hidden in fullscreen after keeping still.
    pointer_hidden: bool,
    /// Bumped whenever the pointer moves, so an old hiding timer stops.
    pointer_moved: u64,
    /// The name being typed in Properties.
    rename: String,
    /// The shown file's permission bits and whether they're ours.
    perms: Option<(u32, bool)>,
    recent: Vec<PathBuf>,
    editing: Option<Editing>,
    /// An edit is being worked out; others wait for it, in order.
    working: bool,
    queued: std::collections::VecDeque<Message>,
    /// What was asked for while changes were open, done once they are
    /// dealt with.
    waiting: Option<Box<Message>>,
    resize: ResizeForm,
    save: Option<SaveForm>,
    /// Crop or Straighten, open on the canvas.
    tool: Option<Tool>,
    /// The originals kept of the picture shown, for Properties.
    originals: Vec<westlight_core::recovery::Record>,
    /// What the store of originals holds, for Preferences.
    usage: Option<westlight_core::recovery::Usage>,
    /// Remove overdue originals was pressed once: the next press removes.
    confirm_overdue: bool,
    shift: bool,
}

/// A tool open on the canvas, its settings in the panel with Apply and
/// Cancel (spec, "Edit image panel").
#[derive(Debug, Clone)]
enum Tool {
    Crop { rect: tools::Rect, ratio: tools::Ratio },
    Straighten {
        tenths: i16,
        keep_shape: bool,
        /// The angle as typed.
        typed: String,
        /// The picture before the turn, for the screen, and its size; while
        /// it is worked out, `None`.
        base: Option<(image::Handle, (u32, u32))>,
        /// The last edit is a straighten and this one takes its place.
        replaces: bool,
    },
}

/// "+2.5" for 25 tenths.
fn angle_text(tenths: i16) -> String {
    if tenths == 0 { "0.0".into() } else { format!("{:+.1}", tenths as f32 / 10.0) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Card {
    OpenWith,
    Properties,
    Recent,
    Preferences,
    /// Leaving a picture with changes: what to do with them.
    Leave,
    Resize,
    Save,
}

/// The picture being edited: its upright full-size pixels as opened, the
/// edits, and the pixels after them (spec, "Local editing requirements").
struct Editing {
    path: PathBuf,
    /// The pixels as stored, in the picture's own colours.
    source: Arc<Picture>,
    /// The picture's colour profile, kept for saving.
    icc: Option<Arc<Vec<u8>>>,
    history: History,
    result: Arc<Picture>,
    /// The file as it was when editing began, for Replace original's check
    /// that it is still the same.
    opened: Option<Arc<Stamp>>,
    /// The edits in the last saved copy: while they are the edits made,
    /// nothing is unsaved (a count would be fooled by Undo and a new edit,
    /// or by a straighten replaced).
    saved: Option<Vec<Op>>,
}

/// An edit worked out off the window's thread: the editing state, and the
/// result converted for the screen.
#[derive(Debug, Clone)]
pub(crate) struct Worked {
    source: Arc<Picture>,
    icc: Option<Arc<Vec<u8>>>,
    history: History,
    result: Arc<Picture>,
    screen: image::Handle,
    opened: Option<Arc<Stamp>>,
}

impl Worked {
    fn new(source: Arc<Picture>, icc: Option<Arc<Vec<u8>>>, history: History, result: Arc<Picture>, opened: Option<Arc<Stamp>>) -> Self {
        let shown = westlight_core::decode::to_screen(&result, icc.as_deref().map(|v| v.as_slice()));
        let screen = image::Handle::from_rgba(shown.width, shown.height, shown.rgba);
        Worked { source, icc, history, result, screen, opened }
    }
}

/// The Save copy card's fields (spec, "Save").
#[derive(Debug, Clone)]
pub(crate) struct SaveForm {
    pub(crate) name: String,
    pub(crate) folder: PathBuf,
    pub(crate) output: westlight_core::save::Output,
    pub(crate) quality: u8,
    /// A WebP is stored lossy (smaller, with a quality) rather than
    /// lossless. Follows the original: lossy for a JPEG or a lossy WebP.
    pub(crate) lossy: bool,
    pub(crate) keep: westlight_core::metadata::Keep,
    pub(crate) background: [u8; 3],
    /// What the picture carries, once read.
    pub(crate) carried: Option<westlight_core::metadata::Carried>,
    pub(crate) transparent: bool,
    /// The name is taken and Save was pressed once: the next press replaces.
    pub(crate) confirm_replace: bool,
    pub(crate) size: (u32, u32),
    /// For a JPEG with only turns and flips: the turn, and whether it fits
    /// the blocks (spec, "Lossless JPEG rotate and flip").
    pub(crate) lossless: Option<(turbojpeg::TransformOp, westlight_core::lossless::Fit)>,
    /// Encode again instead of turning the blocks (the choice when a turn
    /// would trim the edges, or by preference).
    pub(crate) encode_again: bool,
    /// Replace original rather than save a copy: the same name, folder and
    /// type, every detail kept (spec, "What each save path does").
    pub(crate) replace: bool,
    /// For Replace original: `None` while checking, then why it can't be
    /// done, or nothing in the way.
    pub(crate) replace_check: Option<Result<(), String>>,
    /// How long originals are kept, for the card's words.
    pub(crate) days: u64,
}

impl SaveForm {
    /// The save turns the JPEG's blocks rather than encoding it again.
    pub(crate) fn lossless_now(&self) -> bool {
        use westlight_core::lossless::Fit;
        self.output == westlight_core::save::Output::Jpeg
            && !self.encode_again
            && matches!(self.lossless, Some((_, Fit::Perfect | Fit::Trim { .. })))
    }

    /// The save takes a quality: JPEG encoded again, or lossy WebP.
    pub(crate) fn quality_applies(&self) -> bool {
        use westlight_core::save::Output;
        match self.output {
            Output::Jpeg => !self.lossless_now(),
            Output::Webp => self.lossy,
            Output::Png => false,
        }
    }
}

/// The Resize card's fields.
#[derive(Debug, Clone)]
pub(crate) struct ResizeForm {
    pub(crate) width: String,
    pub(crate) height: String,
    pub(crate) linked: bool,
}

pub(crate) type ResizeFormView = ResizeForm;

/// A slideshow under way (spec, "Everyday viewer actions").
#[derive(Debug, Clone, Copy)]
struct Slideshow {
    seconds: u64,
    paused: bool,
    /// Bumped on every restart of the timer, so an old timer stops.
    generation: u64,
    /// The hint at the bottom is showing.
    hint: bool,
}

const SLIDE_SECONDS: [u64; 7] = [2, 3, 5, 8, 10, 20, 30];

#[derive(Debug, Clone)]
struct Notice {
    words: String,
    bad: bool,
    /// Offer Restore for this kept original (after Replace original).
    restore: Option<String>,
    /// Offer Undo (after moving to the Trash).
    undo: bool,
}

impl Notice {
    fn good(words: String) -> Self {
        Notice { words, bad: false, undo: false, restore: None }
    }

    fn bad(words: String) -> Self {
        Notice { words, bad: true, undo: false, restore: None }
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
    OpenDialog,
    Chosen(Result<Option<PathBuf>, String>),
    CheckFolder,
    Relisted(Option<Vec<Entry>>),
    OpenWith,
    AppsFor(Result<open_with::ForType, String>),
    Launch(String, String),
    Properties,
    DetailsRead(PathBuf, Details),
    ToggleFilmstrip,
    Thumb(freedesktop_thumbnails::Done),
    Jump(usize),
    Slideshow,
    /// F10: open or close the ⋮ menu from the keyboard.
    MenuKey,
    HidePointer(u64),
    ClockTick,
    Recent,
    OpenRecent(PathBuf),
    ClearRecent,
    Preferences,
    SetWrap(bool),
    SetHidePointer(bool),
    SetClock(bool),
    SetReverseWheel(bool),
    SetBackground(settings::Background),
    SlideTime(i32),
    RenameText(String),
    Rename,
    SetAccess(fileops::Who, fileops::Access),
    /// Make an edit to the picture shown.
    Edit(Op),
    /// An edit worked out: the picture, the source pixels, the edits, the result.
    Edited(PathBuf, Result<Arc<Worked>, String>),
    SaveOpen,
    SaveRead(PathBuf, Option<westlight_core::metadata::Carried>, bool, Option<(turbojpeg::TransformOp, westlight_core::lossless::Fit)>, Option<bool>),
    SaveLossy(bool),
    SaveEncodeAgain(bool),
    SaveName(String),
    SaveFolder,
    SaveFolderChosen(Result<Option<PathBuf>, String>),
    SaveOutput(westlight_core::save::Output),
    SaveQuality(u8),
    SaveKeepDetails(bool),
    SaveKeepLocation(bool),
    SaveBackground([u8; 3]),
    SaveApply,
    SaveFromLeave,
    ReplaceOpen,
    ReplaceFromLeave,
    ReplaceChecked(PathBuf, Result<(), String>),
    Replaced(PathBuf, Result<westlight_core::recovery::Record, String>),
    Restore(String),
    Restored(Result<westlight_core::recovery::Restored, String>),
    Tidied(westlight_core::recovery::Usage),
    SetOriginalsDays(u64),
    SetOriginalsGb(u64),
    RemoveOverdue,
    Saved(PathBuf, Result<PathBuf, String>),
    Redo,
    /// Leave the picture and lose its changes (from the Leave card).
    Discard,
    CloseRequested,
    ResizeOpen,
    ResizeWidth(String),
    ResizeHeight(String),
    ResizeLinked(bool),
    ResizePercent(u32),
    ResizeApply,
    CropOpen,
    CropRect(tools::Rect),
    CropRatio(tools::Ratio),
    StraightenOpen,
    StraightenBase(PathBuf, Result<(image::Handle, (u32, u32)), String>),
    StraightenTo(i16),
    StraightenBy(i16),
    StraightenSlide(f32),
    StraightenText(String),
    StraightenKeep(bool),
    ToolApply,
    ToolCancel,
    NoticeTimeout(u64),
    SlideTick(u64),
    SlideHint(u64),
    Space,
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
        Ok(Arc::new(Loaded { width, height, frames, note: opened.note, stated_size: opened.stated_size, turned: opened.turned, profile: opened.profile }))
    })
    .await
    .unwrap_or_else(|e| Err(format!("Westlight stopped while reading this picture: {e}")))
}

impl App {
    fn boot() -> (Self, Task<Message>) {
        let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        let Opening { list, index, problem, source } = opening::open(&args);
        let (thumbnailer, thumbs_made) = freedesktop_thumbnails::Thumbnailer::start();
        let size = Size::new(1200.0, 780.0);
        let mut settings = window::Settings {
            size,
            min_size: Some(Size::new(420.0, 300.0)),
            // Closing with changes asks first.
            exit_on_close_request: false,
            ..Default::default()
        };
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
            notice_generation: 0,
            trashed: None,
            choosing_fit: None,
            panel_open: false,
            menu: false,
            menu_pick: None,
            source,
            listing: false,
            card: None,
            apps: None,
            details: None,
            slideshow: None,
            filmstrip: false,
            thumbs: HashMap::new(),
            thumbnailer,
            settings: settings::Settings::load(),
            pointer_hidden: false,
            pointer_moved: 0,
            rename: String::new(),
            perms: None,
            recent: Vec::new(),
            editing: None,
            working: false,
            queued: std::collections::VecDeque::new(),
            waiting: None,
            resize: ResizeForm { width: String::new(), height: String::new(), linked: true },
            save: None,
            tool: None,
            shift: false,
            originals: Vec::new(),
            usage: None,
            confirm_overdue: false,
        };
        if let Some(entry) = app.list.get(index).filter(|_| !args.is_empty()) {
            settings::remember(&entry.path);
        }
        let load = app.show(index);
        let tidy = app.tidy();
        (app, Task::batch([open.map(|_| Message::Opened), load, tidy, Task::run(thumbs_made, Message::Thumb)]))
    }

    /// Start again on what the Open dialog or the recent list chose.
    fn load(&mut self, opening: Opening) -> Task<Message> {
        let Opening { list, index, problem, source } = opening;
        if let Some(entry) = list.get(index) {
            settings::remember(&entry.path);
        }
        self.list = list;
        self.source = source;
        self.problem = problem;
        self.cache.clear();
        self.trashed = None;
        self.card = None;
        if self.list.is_empty() {
            self.shown = Shown::Nothing;
            self.animation += 1;
            return Task::none();
        }
        self.show(index)
    }

    fn current(&self) -> Option<&Entry> {
        self.list.get(self.index)
    }

    /// The room the picture has, inside its margin.
    fn canvas(&self) -> Size {
        if self.fullscreen {
            return self.window_size;
        }
        let panel = if self.panel_open { PANEL } else { 0.0 };
        let strip = if self.filmstrip { panels::STRIP } else { 0.0 };
        Size::new(
            (self.window_size.width - panel - 2.0 * MARGIN).max(1.0),
            (self.window_size.height - TOOLBAR - STATUS - strip - 2.0 * MARGIN).max(1.0),
        )
    }

    /// Show the picture at `index`, from the cache or by decoding it, and
    /// decode its neighbours ahead.
    fn show(&mut self, index: usize) -> Task<Message> {
        let Some(entry) = self.list.get(index) else { return Task::none() };
        if self.editing.as_ref().is_some_and(|e| e.path != entry.path) {
            self.editing = None;
            self.queued.clear();
        }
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
        tasks.push(self.follow_filmstrip());
        if self.card == Some(Card::Properties) {
            tasks.push(self.read_details());
        } else if self.card == Some(Card::OpenWith) {
            tasks.push(self.find_apps());
        }
        Task::batch(tasks)
    }

    fn navigate(&mut self, message: Message) -> Task<Message> {
        let last = self.list.len().saturating_sub(1);
        let wrap = self.settings.wrap && self.list.len() > 1;
        let to = match message {
            Message::Next if self.index < last => self.index + 1,
            Message::Previous if self.index > 0 => self.index - 1,
            Message::Next if wrap => 0,
            Message::Previous if wrap => last,
            Message::First if !self.list.is_empty() => 0,
            Message::Last if !self.list.is_empty() => last,
            _ => return Task::none(),
        };
        self.show(to)
    }

    /// Ask for the thumbnails near the picture shown and bring its tile to
    /// the middle of the strip.
    fn follow_filmstrip(&mut self) -> Task<Message> {
        if !self.filmstrip {
            return Task::none();
        }
        let jobs = panels::wanted(&self.list, self.index, &self.thumbs);
        for job in &jobs {
            self.thumbs.insert(job.path.clone(), Thumb::Asked);
        }
        self.thumbnailer.want(jobs);
        let x = panels::centre_offset(self.index, self.window_size.width);
        iced::widget::operation::scroll_to(panels::FILMSTRIP_ID, iced::widget::scrollable::AbsoluteOffset { x, y: 0.0 })
    }

    fn read_details(&mut self) -> Task<Message> {
        let Some(path) = self.current().map(|e| e.path.clone()) else { return Task::none() };
        if self.details.as_ref().is_some_and(|(p, _)| *p == path) {
            return Task::none();
        }
        self.details = None;
        Task::perform(
            async move {
                let read = path.clone();
                let details = tokio::task::spawn_blocking(move || westlight_core::details::read(&read)).await.unwrap_or_default();
                (path, details)
            },
            |(path, details)| Message::DetailsRead(path, details),
        )
    }

    fn find_apps(&mut self) -> Task<Message> {
        let Some(path) = self.current().map(|e| e.path.clone()) else { return Task::none() };
        self.apps = None;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let mime = open_with::type_of(&path);
                    open_with::Cache::default().for_type(&mime)
                })
                .await
                .map_err(|e| e.to_string())
            },
            Message::AppsFor,
        )
    }

    /// (Re)start the slideshow's timer for one picture's time.
    fn slide_timer(&mut self, after: Duration) -> Task<Message> {
        let Some(show) = self.slideshow.as_mut() else { return Task::none() };
        show.generation += 1;
        if show.paused {
            return Task::none();
        }
        let generation = show.generation;
        Task::perform(tokio::time::sleep(after), move |_| Message::SlideTick(generation))
    }

    /// Show the slideshow's hint for a few seconds.
    fn slide_hint(&mut self) -> Task<Message> {
        let Some(show) = self.slideshow.as_mut() else { return Task::none() };
        show.hint = true;
        let generation = show.generation;
        Task::perform(tokio::time::sleep(Duration::from_secs(3)), move |_| Message::SlideHint(generation))
    }

    fn slide_seconds(&self) -> Duration {
        Duration::from_secs(self.slideshow.map_or(5, |s| s.seconds))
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

    /// How many edits the picture shown has.
    fn changes(&self) -> usize {
        match (&self.editing, self.current()) {
            (Some(e), Some(entry)) if e.path == entry.path && e.saved.as_deref() != Some(e.history.ops()) => e.history.changes(),
            _ => 0,
        }
    }

    /// Edits made, saved or not.
    fn edits(&self) -> usize {
        match (&self.editing, self.current()) {
            (Some(e), Some(entry)) if e.path == entry.path => e.history.changes(),
            _ => 0,
        }
    }

    /// The pixel size of the picture shown, after its edits.
    fn picture_pixels(&self) -> Option<(u32, u32)> {
        match &self.shown {
            Shown::Ready(l) => Some((l.width, l.height)),
            _ => None,
        }
    }

    /// Why the picture shown can't be edited, if it can't.
    fn not_editable(&self) -> Option<String> {
        let entry = self.current()?;
        let Shown::Ready(loaded) = &self.shown else { return Some("Wait for the picture to open.".into()) };
        use westlight_core::Format;
        match entry.format {
            Format::Svg => Some("SVG drawings can be viewed but not edited.".into()),
            Format::Tiff => Some("TIFF pictures can be viewed, but editing them comes later.".into()),
            _ if loaded.frames.len() > 1 => Some("Animated pictures can be viewed but not edited.".into()),
            _ => None,
        }
    }

    /// Make an edit: worked out off the window's thread from the pixels as
    /// they are now, or from the picture as opened for the first edit.
    fn edit(&mut self, op: Op) -> Task<Message> {
        if self.working {
            return Task::none();
        }
        let Some(path) = self.current().map(|e| e.path.clone()) else { return Task::none() };
        if let Some(why) = self.not_editable() {
            self.notice = Some(Notice::bad(why));
            return Task::none();
        }
        self.working = true;
        let started = self
            .editing
            .as_ref()
            .filter(|e| e.path == path)
            .map(|e| (e.source.clone(), e.icc.clone(), e.history.clone(), e.result.clone(), e.opened.clone()));
        let job_path = path.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let (source, icc, mut history, now, opened) = match started {
                        Some(found) => found,
                        None => {
                            let opened = Stamp::of_file(&job_path).ok().map(Arc::new);
                            let (source, icc) = first_frame(&job_path)?;
                            let source = Arc::new(source);
                            (source.clone(), icc.map(Arc::new), History::default(), source, opened)
                        }
                    };
                    history.push(op);
                    let result = Arc::new(westlight_core::edit::apply_one(&now, op));
                    Ok(Arc::new(Worked::new(source, icc, history, result, opened)))
                })
                .await
                .map_err(|e| e.to_string())?
            },
            move |outcome| Message::Edited(path.clone(), outcome),
        )
    }

    fn undo_edit(&mut self) -> Task<Message> {
        let Some(e) = self.editing.as_ref() else { return Task::none() };
        if self.working {
            return Task::none();
        }
        let mut history = e.history.clone();
        history.undo();
        self.rebuild(history)
    }

    fn redo_edit(&mut self) -> Task<Message> {
        let Some(e) = self.editing.as_ref() else { return Task::none() };
        if self.working || !e.history.can_redo() {
            return Task::none();
        }
        let mut history = e.history.clone();
        history.redo();
        self.rebuild(history)
    }

    /// Work the edits out again from the source: Undo, and Redo.
    fn rebuild(&mut self, history: History) -> Task<Message> {
        let Some(e) = self.editing.as_ref() else { return Task::none() };
        self.working = true;
        let (path, source, icc, opened) = (e.path.clone(), e.source.clone(), e.icc.clone(), e.opened.clone());
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let result = Arc::new(westlight_core::edit::apply(&source, history.ops()));
                    Ok(Arc::new(Worked::new(source, icc, history, result, opened)))
                })
                .await
                .map_err(|e| e.to_string())?
            },
            move |outcome| Message::Edited(path.clone(), outcome),
        )
    }

    /// Show edited pixels in place of the picture as opened.
    fn show_result(&mut self, worked: &Worked) {
        let result = &worked.result;
        let (note, turned, profile) = match &self.shown {
            Shown::Ready(l) => (l.note.clone(), l.turned, l.profile.clone()),
            _ => (None, false, None),
        };
        let handle = worked.screen.clone();
        self.shown = Shown::Ready(Arc::new(Loaded {
            width: result.width,
            height: result.height,
            frames: vec![(handle, Duration::ZERO)],
            note,
            stated_size: None,
            turned,
            profile,
        }));
        self.zoom = Zoom::Fit;
    }

    /// Why Replace original can't be offered for the picture shown, before
    /// anything is read (spec: only for a source that can be written and
    /// still matches; the rest is checked when the card opens).
    fn can_replace(&self) -> Result<(), String> {
        use westlight_core::Format;
        let entry = self.current().ok_or_else(String::new)?;
        if !matches!(entry.format, Format::Jpeg | Format::Png | Format::Webp) {
            return Err("Replace original works on JPEG, PNG and WebP pictures; save a copy instead.".into());
        }
        if self.edits() == 0 {
            return Err("Make an edit first: there is nothing to replace the original with.".into());
        }
        if self.working {
            return Err("Wait for the edit to finish.".into());
        }
        Ok(())
    }

    /// Put the store of originals right and let go of what is past its
    /// limits, off the window's thread.
    fn tidy(&self) -> Task<Message> {
        let Some(store) = self.settings.store() else { return Task::none() };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                    store.tidy(now)
                })
                .await
                .unwrap_or_default()
            },
            Message::Tidied,
        )
    }

    /// Read a file's size and time again after Westlight wrote it, so the
    /// folder watch doesn't take it for someone else's change.
    fn refresh_entry(&mut self, path: &Path) {
        if let (Some(entry), Ok(meta)) = (self.list.iter_mut().find(|e| e.path == path), std::fs::metadata(path)) {
            entry.size = meta.len();
            entry.modified = meta.modified().ok();
        }
    }

    /// Change a preference and keep it.
    fn change(&mut self, edit: impl FnOnce(&mut settings::Settings)) -> Task<Message> {
        edit(&mut self.settings);
        if let Err(why) = self.settings.save() {
            self.notice = Some(Notice::bad(why));
        }
        Task::none()
    }

    /// Hide the pointer in fullscreen after two seconds of keeping still.
    fn pointer_timer(&self) -> Task<Message> {
        if !self.fullscreen || !self.settings.hide_pointer {
            return Task::none();
        }
        let moved = self.pointer_moved;
        Task::perform(tokio::time::sleep(Duration::from_secs(2)), move |_| Message::HidePointer(moved))
    }

    fn set_fullscreen(&mut self, on: bool) -> Task<Message> {
        let Some(id) = self.window else { return Task::none() };
        self.fullscreen = on;
        self.pointer_hidden = false;
        self.pointer_moved += 1;
        let hide = self.pointer_timer();
        Task::batch([hide, Self::window_mode(id, on)])
    }

    fn window_mode(id: window::Id, on: bool) -> Task<Message> {
        window::set_mode(id, if on { window::Mode::Fullscreen } else { window::Mode::Windowed })
    }

    /// Every message goes through here: a new notice gets a timer, so it
    /// goes away by itself (a little later when it offers Undo).
    fn update(&mut self, message: Message) -> Task<Message> {
        if let Message::NoticeTimeout(generation) = message {
            if generation == self.notice_generation {
                self.notice = None;
            }
            return Task::none();
        }
        let before = self.notice.as_ref().map(|n| n.words.clone());
        let task = self.step(message);
        let after = self.notice.as_ref().map(|n| (n.words.clone(), n.undo || n.restore.is_some()));
        match after {
            Some((words, undo)) if Some(&words) != before.as_ref() => {
                self.notice_generation += 1;
                let generation = self.notice_generation;
                let wait = Duration::from_secs(if undo { 12 } else { 6 });
                Task::batch([task, Task::perform(tokio::time::sleep(wait), move |_| Message::NoticeTimeout(generation))])
            }
            _ => task,
        }
    }

    fn step(&mut self, message: Message) -> Task<Message> {
        // While Crop or Straighten is open, the arrows turn (Straighten),
        // Enter applies, Escape cancels, and the view stays fitted; leaving
        // the picture or making another edit closes the tool first.
        if let Some(tool) = &self.tool {
            let straighten = matches!(tool, Tool::Straighten { .. });
            match &message {
                Message::Next | Message::Previous if self.card.is_none() && !self.menu => {
                    if straighten {
                        let step = if self.shift { 10 } else { 1 };
                        return self.step(Message::StraightenBy(if matches!(message, Message::Next) { step } else { -step }));
                    }
                    return Task::none();
                }
                Message::First | Message::Last | Message::Space if self.card.is_none() && !self.menu => return Task::none(),
                Message::Enter if self.card.is_none() && !self.menu => return self.step(Message::ToolApply),
                Message::Escape if self.card.is_none() && !self.menu => {
                    self.tool = None;
                    return Task::none();
                }
                Message::ToggleFullscreen | Message::ZoomIn | Message::ZoomOut | Message::Fit | Message::Actual => return Task::none(),
                m if leaves_picture(m)
                    || matches!(
                        m,
                        Message::Edit(_)
                            | Message::Undo
                            | Message::Redo
                            | Message::ResizeOpen
                            | Message::SaveOpen
                            | Message::ReplaceOpen
                            | Message::ToggleEdit
                            | Message::OpenDialog
                    ) =>
                {
                    self.tool = None;
                }
                _ => {}
            }
        }
        // Leaving the picture with changes asks first (spec, "Make a basic
        // edit"); what was asked for waits until the changes are dealt with.
        if self.changes() > 0 && leaves_picture(&message) && self.card != Some(Card::Leave) {
            self.waiting = Some(Box::new(message));
            self.card = Some(Card::Leave);
            self.menu = false;
            return Task::none();
        }
        // During a slideshow: Space pauses, + and - change the time, and
        // going by hand restarts the clock.
        if let Some(show) = self.slideshow {
            match message {
                Message::Space => {
                    if let Some(show) = self.slideshow.as_mut() {
                        show.paused = !show.paused;
                    }
                    let timer = self.slide_timer(self.slide_seconds());
                    return Task::batch([timer, self.slide_hint()]);
                }
                Message::ZoomIn | Message::ZoomOut => {
                    let at = SLIDE_SECONDS.iter().position(|s| *s == show.seconds).unwrap_or(2);
                    let at = match message {
                        // + is faster: less time each.
                        Message::ZoomIn => at.saturating_sub(1),
                        _ => (at + 1).min(SLIDE_SECONDS.len() - 1),
                    };
                    if let Some(show) = self.slideshow.as_mut() {
                        show.seconds = SLIDE_SECONDS[at];
                    }
                    self.settings.slideshow = SLIDE_SECONDS[at];
                    let _ = self.settings.save();
                    let timer = self.slide_timer(self.slide_seconds());
                    return Task::batch([timer, self.slide_hint()]);
                }
                Message::Next | Message::Previous | Message::First | Message::Last => {
                    let moved = self.navigate(message);
                    let timer = self.slide_timer(self.slide_seconds());
                    return Task::batch([moved, timer]);
                }
                _ => {}
            }
        }
        if matches!(message, Message::Space) {
            return self.update(Message::Next);
        }
        // While the menu is open from the keyboard, the arrows and Enter
        // are its; anything chosen closes it.
        if self.menu {
            let entries = self.menu_entries();
            let usable: Vec<usize> = (0..entries.len()).filter(|i| entries[*i].3.is_some()).collect();
            match message {
                Message::MenuKey => {
                    self.menu = false;
                    self.menu_pick = None;
                    return Task::none();
                }
                Message::Next | Message::Previous if !usable.is_empty() => {
                    let at = self.menu_pick.and_then(|p| usable.iter().position(|u| *u == p));
                    let next = match (message, at) {
                        (Message::Next, Some(a)) => usable[(a + 1) % usable.len()],
                        (Message::Previous, Some(a)) => usable[(a + usable.len() - 1) % usable.len()],
                        (Message::Previous, None) => usable[usable.len() - 1],
                        _ => usable[0],
                    };
                    self.menu_pick = Some(next);
                    return Task::none();
                }
                Message::Enter | Message::Space => {
                    let chosen = self.menu_pick.and_then(|p| entries.into_iter().nth(p)).and_then(|e| e.3);
                    self.menu = false;
                    self.menu_pick = None;
                    return match chosen {
                        Some(m) => self.step(m),
                        None => Task::none(),
                    };
                }
                _ => {}
            }
        } else if matches!(message, Message::MenuKey) {
            self.menu = true;
            let entries = self.menu_entries();
            self.menu_pick = (0..entries.len()).find(|i| entries[*i].3.is_some());
            return Task::none();
        }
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
                        if self.slideshow.is_some_and(|s| !s.paused) {
                            let name = self.current().map(|e| e.name.clone()).unwrap_or_default();
                            self.notice = Some(Notice::bad(format!("Skipped \u{201c}{name}\u{201d}: it couldn't be opened.")));
                            return self.slide_timer(Duration::from_secs(1));
                        }
                        Task::none()
                    }
                }
            }
            Message::Next | Message::Previous | Message::First | Message::Last => self.navigate(message),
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
            Message::Escape if self.card.is_some() => {
                if self.card == Some(Card::Leave) {
                    self.waiting = None;
                }
                self.card = None;
                Task::none()
            }
            Message::Escape if self.slideshow.is_some() && self.choosing_fit.is_none() && !self.menu => {
                self.slideshow = None;
                self.notice = None;
                self.set_fullscreen(false)
            }
            Message::Escape if self.menu => {
                self.menu_pick = None;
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
            // A slideshow can't go on past changes; the Leave card asked.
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
                let moved = self.last_pointer != Some(at);
                self.last_pointer = Some(at);
                if !moved {
                    return Task::none();
                }
                self.pointer_hidden = false;
                self.pointer_moved += 1;
                self.pointer_timer()
            }
            Message::HidePointer(moved) => {
                if moved == self.pointer_moved && self.fullscreen && self.settings.hide_pointer {
                    self.pointer_hidden = true;
                }
                Task::none()
            }
            Message::Scrolled(delta) => {
                let (x, y) = match delta {
                    mouse::ScrollDelta::Lines { x, y } => (x * WHEEL_PAN, y * WHEEL_PAN),
                    mouse::ScrollDelta::Pixels { x, y } => (x, y),
                };
                if self.ctrl {
                    let up = (y > 0.0) != self.settings.reverse_wheel;
                    return self.update(if up { Message::ZoomIn } else { Message::ZoomOut });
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
                self.shift = modifiers.shift();
                Task::none()
            }
            Message::Trash => {
                self.menu = false;
                self.trash()
            }
            Message::Edit(_) | Message::Redo | Message::SaveApply if self.working => {
                self.queued.push_back(message);
                Task::none()
            }
            Message::Undo if self.working && self.editing.is_some() => {
                self.queued.push_back(message);
                Task::none()
            }
            Message::Undo if self.editing.as_ref().is_some_and(|e| e.history.can_undo()) => self.undo_edit(),
            // Straight after Replace original, Undo puts the original back.
            Message::Undo if self.notice.as_ref().is_some_and(|n| n.restore.is_some()) => {
                let id = self.notice.as_ref().and_then(|n| n.restore.clone()).unwrap_or_default();
                self.step(Message::Restore(id))
            }
            Message::Undo => self.undo_trash(),
            Message::Redo => self.redo_edit(),
            Message::Edit(op) => self.edit(op),
            Message::Edited(path, outcome) => {
                self.working = false;
                match outcome {
                    Ok(worked) if self.current().is_some_and(|e| e.path == path) => {
                        self.show_result(&worked);
                        let saved = self.editing.as_ref().filter(|e| e.path == path).and_then(|e| e.saved.clone());
                        let w = Arc::unwrap_or_clone(worked);
                        self.editing =
                            Some(Editing { path, source: w.source, icc: w.icc, history: w.history, result: w.result, opened: w.opened, saved });
                    }
                    Ok(_) => self.queued.clear(),
                    Err(why) => {
                        self.queued.clear();
                        self.notice = Some(Notice::bad(why));
                    }
                }
                // The next edit asked for while this one was worked out.
                match self.queued.pop_front() {
                    Some(next) => self.step(next),
                    None => Task::none(),
                }
            }
            Message::Discard if self.card != Some(Card::Leave) => Task::none(),
            Message::SaveFromLeave => {
                self.waiting = None;
                self.card = None;
                self.step(Message::SaveOpen)
            }
            Message::Discard => {
                self.card = None;
                self.editing = None;
                // Show the picture as it is on disk again, then go on.
                if let Some(entry) = self.current().cloned()
                    && let Some(Ok(loaded)) = self.cache.get(&entry.path)
                {
                    self.shown = Shown::Ready(loaded.clone());
                }
                match self.waiting.take() {
                    Some(next) => self.step(*next),
                    None => Task::none(),
                }
            }
            Message::CloseRequested => iced::exit(),
            Message::ReplaceFromLeave => {
                self.waiting = None;
                self.card = None;
                self.step(Message::ReplaceOpen)
            }
            Message::SaveOpen | Message::ReplaceOpen => {
                let replace = matches!(message, Message::ReplaceOpen);
                self.menu = false;
                let Some(entry) = self.current().cloned() else { return Task::none() };
                let Some(size) = self.picture_pixels() else { return Task::none() };
                if replace && let Err(why) = self.can_replace() {
                    self.notice = Some(Notice::bad(why));
                    return Task::none();
                }
                let output = westlight_core::save::Output::for_format(entry.format);
                let folder = entry.path.parent().map(Path::to_path_buf).unwrap_or_default();
                let name = westlight_core::save::copy_name(&entry.path, output).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.save = Some(SaveForm {
                    name,
                    folder,
                    output,
                    quality: 90,
                    lossy: entry.format == westlight_core::Format::Jpeg,
                    keep: westlight_core::metadata::Keep::default(),
                    background: [255, 255, 255],
                    carried: None,
                    transparent: false,
                    confirm_replace: false,
                    size,
                    lossless: None,
                    encode_again: false,
                    replace,
                    replace_check: None,
                    days: self.settings.originals_days,
                });
                if replace && let Some(f) = self.save.as_mut() {
                    // The same file: keep everything (spec: Replace original
                    // never removes details by itself).
                    f.name = entry.name.clone();
                    f.keep = westlight_core::metadata::Keep { details: true, location: true };
                }
                self.card = Some(Card::Save);
                let pixels = self.editing.as_ref().filter(|e| e.path == entry.path).map(|e| e.result.clone());
                // Turns and flips only (or nothing) on a JPEG: try the lossless way.
                let ops: Option<Vec<Op>> = match self.editing.as_ref().filter(|e| e.path == entry.path) {
                    Some(e) if e.history.ops().iter().all(|o| o.is_lossless()) => Some(e.history.ops().to_vec()),
                    Some(_) => None,
                    None => Some(Vec::new()),
                };
                let ops = ops.filter(|_| entry.format == westlight_core::Format::Jpeg);
                let webp = entry.format == westlight_core::Format::Webp;
                let path = entry.path.clone();
                let focus = iced::widget::operation::focus(panels::SAVE_NAME_ID);
                let read = Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let bytes = std::fs::read(&path).ok();
                            let carried = bytes.as_deref().map(westlight_core::metadata::look);
                            // A WebP is saved the way it was stored.
                            let lossy = bytes.as_deref().filter(|_| webp).map(westlight_core::webp::is_lossy);
                            let transparent = match pixels {
                                Some(p) => westlight_core::save::has_transparency(&p),
                                None => westlight_core::decode::source(&path).map(|(p, _)| westlight_core::save::has_transparency(&p)).unwrap_or(false),
                            };
                            let lossless = ops.and_then(|ops| {
                                use westlight_core::lossless;
                                let bytes = std::fs::read(&path).ok()?;
                                let op = lossless::plan(lossless::orientation_of(&bytes), &ops)?;
                                Some((op, lossless::fit(&bytes, op)))
                            });
                            (path, carried, transparent, lossless, lossy)
                        })
                        .await
                        .unwrap_or_else(|_| (PathBuf::new(), None, false, None, None))
                    },
                    |(path, carried, transparent, lossless, lossy)| Message::SaveRead(path, carried, transparent, lossless, lossy),
                );
                if !replace {
                    return Task::batch([focus, read]);
                }
                let opened = self.editing.as_ref().filter(|e| e.path == entry.path).and_then(|e| e.opened.clone());
                let store = self.settings.store();
                let path = entry.path.clone();
                let check = Task::perform(
                    async move {
                        let job = path.clone();
                        let out = tokio::task::spawn_blocking(move || match (store, opened) {
                            (Some(store), Some(opened)) => westlight_core::recovery::check(&store, &job, &opened),
                            _ => Err("Westlight has no folder to keep the original in, so it can't replace it.".into()),
                        })
                        .await
                        .map_err(|e| e.to_string());
                        (path, out.and_then(|r| r))
                    },
                    |(path, out)| Message::ReplaceChecked(path, out),
                );
                Task::batch([read, check])
            }
            Message::SaveRead(path, carried, transparent, lossless, lossy) => {
                if self.current().is_some_and(|e| e.path == path)
                    && let Some(form) = self.save.as_mut()
                {
                    form.carried = carried;
                    form.transparent = transparent;
                    form.lossless = lossless;
                    if let Some(lossy) = lossy {
                        form.lossy = lossy;
                    }
                }
                Task::none()
            }
            Message::SaveLossy(on) => {
                if let Some(form) = self.save.as_mut() {
                    form.lossy = on;
                }
                Task::none()
            }
            Message::ReplaceChecked(path, outcome) => {
                if self.current().is_some_and(|e| e.path == path)
                    && let Some(form) = self.save.as_mut().filter(|f| f.replace)
                {
                    form.replace_check = Some(outcome);
                }
                Task::none()
            }
            Message::SaveEncodeAgain(on) => {
                if let Some(form) = self.save.as_mut() {
                    form.encode_again = on;
                }
                Task::none()
            }
            Message::SaveName(name) => {
                if let Some(form) = self.save.as_mut() {
                    form.name = name;
                    form.confirm_replace = false;
                }
                Task::none()
            }
            Message::SaveFolder => {
                let start = self.save.as_ref().map(|f| f.folder.clone());
                Task::perform(choose_folder(start), Message::SaveFolderChosen)
            }
            Message::SaveFolderChosen(Ok(Some(dir))) => {
                if let Some(form) = self.save.as_mut() {
                    form.folder = dir;
                    form.confirm_replace = false;
                }
                Task::none()
            }
            Message::SaveFolderChosen(Ok(None)) => Task::none(),
            Message::SaveFolderChosen(Err(why)) => {
                self.notice = Some(Notice::bad(why));
                Task::none()
            }
            Message::SaveOutput(output) => {
                if let Some(form) = self.save.as_mut() {
                    // The name's ending follows the type.
                    let stem = Path::new(&form.name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    form.name = format!("{stem}.{}", output.extension());
                    form.output = output;
                    form.confirm_replace = false;
                }
                Task::none()
            }
            Message::SaveQuality(q) => {
                if let Some(form) = self.save.as_mut() {
                    form.quality = q;
                }
                Task::none()
            }
            Message::SaveKeepDetails(on) => {
                if let Some(form) = self.save.as_mut() {
                    form.keep.details = on;
                }
                Task::none()
            }
            Message::SaveKeepLocation(on) => {
                if let Some(form) = self.save.as_mut() {
                    form.keep.location = on;
                }
                Task::none()
            }
            Message::SaveBackground(bg) => {
                if let Some(form) = self.save.as_mut() {
                    form.background = bg;
                }
                Task::none()
            }
            Message::SaveApply if self.save.as_ref().is_some_and(|f| f.replace) => {
                let (Some(entry), Some(form)) = (self.current().cloned(), self.save.clone()) else { return Task::none() };
                if !matches!(form.replace_check, Some(Ok(()))) {
                    return Task::none();
                }
                let Some(e) = self.editing.as_ref().filter(|e| e.path == entry.path) else { return Task::none() };
                let (Some(opened), Some(store)) = (e.opened.clone(), self.settings.store()) else { return Task::none() };
                let edited = Some((e.result.clone(), e.icc.clone()));
                let path = entry.path.clone();
                self.working = true;
                Task::perform(
                    async move {
                        let job = path.clone();
                        let out = tokio::task::spawn_blocking(move || {
                            let bytes = replacement(&job, edited, &form)?;
                            westlight_core::recovery::replace(&store, &job, &opened, &bytes)
                        })
                        .await
                        .map_err(|e| e.to_string());
                        (path, out.and_then(|r| r))
                    },
                    |(path, out)| Message::Replaced(path, out),
                )
            }
            Message::Replaced(path, outcome) => {
                self.working = false;
                match outcome {
                    Ok(record) => {
                        self.card = None;
                        self.save = None;
                        // The file is now the edited picture: show it as it
                        // is on disk, with nothing unsaved.
                        if self.editing.as_ref().is_some_and(|e| e.path == path) {
                            self.editing = None;
                        }
                        self.cache.remove(&path);
                        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        self.notice = Some(Notice {
                            words: format!(
                                "Replaced \u{201c}{name}\u{201d}. Its original is kept for at least {} days.",
                                self.settings.originals_days
                            ),
                            bad: false,
                            undo: false,
                            restore: Some(record.id),
                        });
                        if self.current().is_some_and(|e| e.path == path) {
                            self.refresh_entry(&path);
                            return self.show(self.index);
                        }
                        Task::none()
                    }
                    Err(why) => {
                        self.notice = Some(Notice::bad(why));
                        Task::none()
                    }
                }
            }
            Message::Restore(id) => {
                self.notice = None;
                let Some(store) = self.settings.store() else { return Task::none() };
                Task::perform(
                    async move { tokio::task::spawn_blocking(move || store.restore(&id)).await.map_err(|e| e.to_string()).and_then(|r| r) },
                    Message::Restored,
                )
            }
            Message::Restored(outcome) => {
                use westlight_core::recovery::Restored;
                match outcome {
                    Ok(Restored::InPlace(path)) => {
                        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        self.notice = Some(Notice::good(format!("\u{201c}{name}\u{201d} is its original again.")));
                        self.cache.remove(&path);
                        if let Some(store) = self.settings.store() {
                            self.originals = store.originals(&path);
                        }
                        if self.current().is_some_and(|e| e.path == path) && self.changes() == 0 {
                            self.editing = None;
                            self.refresh_entry(&path);
                            return self.show(self.index);
                        }
                        Task::none()
                    }
                    Ok(Restored::Beside(to)) => {
                        let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        self.notice = Some(Notice::good(format!(
                            "The picture had changed since Westlight replaced it, so the original was put beside it as \u{201c}{name}\u{201d}."
                        )));
                        if let (Some(store), Some(entry)) = (self.settings.store(), self.current()) {
                            self.originals = store.originals(&entry.path);
                        }
                        Task::none()
                    }
                    Err(why) => {
                        self.notice = Some(Notice::bad(why));
                        Task::none()
                    }
                }
            }
            Message::Tidied(usage) => {
                self.usage = Some(usage);
                Task::none()
            }
            Message::SetOriginalsDays(days) => {
                self.confirm_overdue = false;
                let task = self.change(|s| s.originals_days = days);
                Task::batch([task, self.tidy()])
            }
            Message::SetOriginalsGb(gb) => {
                self.confirm_overdue = false;
                let task = self.change(|s| s.originals_gb = gb);
                Task::batch([task, self.tidy()])
            }
            Message::RemoveOverdue => {
                if !self.confirm_overdue {
                    self.confirm_overdue = true;
                    return Task::none();
                }
                self.confirm_overdue = false;
                let Some(store) = self.settings.store() else { return Task::none() };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                            store.remove_overdue(now);
                            store.tidy(now)
                        })
                        .await
                        .unwrap_or_default()
                    },
                    Message::Tidied,
                )
            }
            Message::SaveApply => {
                let (Some(entry), Some(form)) = (self.current().cloned(), self.save.clone()) else { return Task::none() };
                let dest = form.folder.join(form.name.trim());
                if !form.confirm_replace && dest.symlink_metadata().is_ok() && dest != entry.path {
                    // Replacing a file needs a second, deliberate press.
                    if let Some(f) = self.save.as_mut() {
                        f.confirm_replace = true;
                    }
                    return Task::none();
                }
                let edited = self.editing.as_ref().filter(|e| e.path == entry.path).map(|e| (e.result.clone(), e.icc.clone()));
                let path = entry.path.clone();
                self.working = true;
                Task::perform(
                    async move {
                        let job = path.clone();
                        let out = tokio::task::spawn_blocking(move || save_copy(&job, edited, &form)).await.map_err(|e| e.to_string());
                        (path, out.and_then(|r| r))
                    },
                    |(path, out)| Message::Saved(path, out),
                )
            }
            Message::Saved(path, outcome) => {
                self.working = false;
                match outcome {
                    Ok(dest) => {
                        self.card = None;
                        if let Some(e) = self.editing.as_mut().filter(|e| e.path == path) {
                            e.saved = Some(e.history.ops().to_vec());
                        }
                        let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        self.notice = Some(Notice::good(format!("Saved \u{201c}{name}\u{201d}; the original is as it was.")));
                    }
                    Err(why) => self.notice = Some(Notice::bad(why)),
                }
                match self.queued.pop_front() {
                    Some(next) => self.step(next),
                    None => Task::none(),
                }
            }
            Message::ResizeOpen => {
                let Some((w, h)) = self.picture_pixels() else { return Task::none() };
                if let Some(why) = self.not_editable() {
                    self.notice = Some(Notice::bad(why));
                    return Task::none();
                }
                self.resize = ResizeForm { width: w.to_string(), height: h.to_string(), linked: true };
                self.card = Some(Card::Resize);
                iced::widget::operation::focus(panels::RESIZE_WIDTH_ID)
            }
            Message::ResizeWidth(text) => {
                let text: String = text.chars().filter(char::is_ascii_digit).take(6).collect();
                if self.resize.linked
                    && let (Some(size), Ok(w)) = (self.picture_pixels(), text.parse::<u32>())
                {
                    self.resize.height = westlight_core::edit::keep_ratio(size, w).to_string();
                }
                self.resize.width = text;
                Task::none()
            }
            Message::ResizeHeight(text) => {
                let text: String = text.chars().filter(char::is_ascii_digit).take(6).collect();
                if self.resize.linked
                    && let (Some((w, h)), Ok(new_h)) = (self.picture_pixels(), text.parse::<u32>())
                {
                    self.resize.width = westlight_core::edit::keep_ratio((h, w), new_h).to_string();
                }
                self.resize.height = text;
                Task::none()
            }
            Message::ResizeLinked(on) => {
                self.resize.linked = on;
                if on
                    && let (Some(size), Ok(w)) = (self.picture_pixels(), self.resize.width.parse::<u32>())
                {
                    self.resize.height = westlight_core::edit::keep_ratio(size, w).to_string();
                }
                Task::none()
            }
            Message::ResizePercent(percent) => {
                let Some((w, h)) = self.picture_pixels() else { return Task::none() };
                let scale = |v: u32| ((v as u64 * percent as u64 + 50) / 100).max(1).to_string();
                self.resize.width = scale(w);
                self.resize.height = scale(h);
                Task::none()
            }
            Message::ResizeApply => {
                let (Ok(width), Ok(height)) = (self.resize.width.parse::<u32>(), self.resize.height.parse::<u32>()) else {
                    self.notice = Some(Notice::bad("Type a width and a height in pixels.".into()));
                    return Task::none();
                };
                if width == 0 || height == 0 || width as u64 * height as u64 > westlight_core::decode::MAX_PIXELS {
                    self.notice = Some(Notice::bad("That size is out of reach: at least 1 pixel, at most 268 megapixels.".into()));
                    return Task::none();
                }
                self.card = None;
                if self.picture_pixels() == Some((width, height)) {
                    return Task::none();
                }
                self.edit(Op::Resize { width, height })
            }
            Message::CropOpen | Message::StraightenOpen => {
                if let Some(why) = self.not_editable() {
                    self.notice = Some(Notice::bad(why));
                    return Task::none();
                }
                let (Some(size), Some(entry), Shown::Ready(loaded)) = (self.picture_pixels(), self.current().cloned(), &self.shown) else {
                    return Task::none();
                };
                if self.working {
                    return Task::none();
                }
                let handle = loaded.frames[0].0.clone();
                self.panel_open = true;
                self.zoom = Zoom::Fit;
                self.card = None;
                self.menu = false;
                if matches!(message, Message::CropOpen) {
                    self.tool = Some(Tool::Crop { rect: tools::Rect::whole(size), ratio: tools::Ratio::Free });
                    return Task::none();
                }
                // The picture before the turn, at screen size: iced cuts
                // pictures over 2048 pixels into tiles, which don't turn
                // together.
                let editing = self.editing.as_ref().filter(|e| e.path == entry.path);
                let last = editing.and_then(|e| e.history.last_straighten());
                let (tenths, keep_shape) = last.unwrap_or((0, true));
                self.tool = Some(Tool::Straighten { tenths, keep_shape, typed: angle_text(tenths), base: None, replaces: last.is_some() });
                let before: Box<dyn FnOnce() -> Result<Picture, String> + Send> = match (editing, last) {
                    // Changing the angle again: from the pixels before the
                    // last straighten, so they are turned only once.
                    (Some(e), Some(_)) => {
                        let (source, icc) = (e.source.clone(), e.icc.clone());
                        let ops = e.history.ops()[..e.history.ops().len() - 1].to_vec();
                        Box::new(move || {
                            let before = westlight_core::edit::apply(&source, &ops);
                            Ok(westlight_core::decode::to_screen(&before, icc.as_deref().map(|v| v.as_slice())))
                        })
                    }
                    _ => match handle {
                        image::Handle::Rgba { width, height, pixels, .. } => {
                            Box::new(move || Ok(Picture { width, height, rgba: pixels.to_vec() }))
                        }
                        _ => {
                            let path = entry.path.clone();
                            Box::new(move || first_frame(&path).map(|(p, icc)| westlight_core::decode::to_screen(&p, icc.as_deref())))
                        }
                    },
                };
                let path = entry.path.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let before = before()?;
                            let full = (before.width, before.height);
                            let small = westlight_core::edit::shrink(before, 2000);
                            Ok((image::Handle::from_rgba(small.width, small.height, small.rgba), full))
                        })
                        .await
                        .map_err(|e| e.to_string())?
                    },
                    move |outcome| Message::StraightenBase(path.clone(), outcome),
                )
            }
            Message::StraightenBase(path, outcome) => {
                if self.current().is_none_or(|e| e.path != path) {
                    return Task::none();
                }
                match (outcome, self.tool.as_mut()) {
                    (Ok(found), Some(Tool::Straighten { base, .. })) => *base = Some(found),
                    (Err(why), Some(Tool::Straighten { .. })) => {
                        self.tool = None;
                        self.notice = Some(Notice::bad(why));
                    }
                    _ => {}
                }
                Task::none()
            }
            Message::CropRect(new) => {
                if let Some(Tool::Crop { rect, .. }) = self.tool.as_mut() {
                    *rect = new;
                }
                Task::none()
            }
            Message::CropRatio(chosen) => {
                let size = self.picture_pixels();
                if let (Some(Tool::Crop { rect, ratio }), Some(size)) = (self.tool.as_mut(), size) {
                    *ratio = chosen;
                    *rect = tools::largest(size, chosen.value(size));
                }
                Task::none()
            }
            Message::StraightenTo(_) | Message::StraightenBy(_) | Message::StraightenSlide(_) => {
                if let Some(Tool::Straighten { tenths, typed, .. }) = self.tool.as_mut() {
                    let most = westlight_core::straighten::MOST;
                    *tenths = match message {
                        Message::StraightenTo(t) => t,
                        Message::StraightenBy(d) => tenths.saturating_add(d),
                        Message::StraightenSlide(f) => (f * 10.0).round() as i16,
                        _ => *tenths,
                    }
                    .clamp(-most, most);
                    *typed = angle_text(*tenths);
                }
                Task::none()
            }
            Message::StraightenText(words) => {
                if let Some(Tool::Straighten { tenths, typed, .. }) = self.tool.as_mut() {
                    let clean: String = words.trim().trim_end_matches('\u{b0}').replace(',', ".").chars().filter(|c| !c.is_whitespace()).collect();
                    if let Ok(degrees) = clean.parse::<f32>()
                        && degrees.abs() <= 45.0
                    {
                        *tenths = (degrees * 10.0).round() as i16;
                    }
                    *typed = words.chars().take(8).collect();
                }
                Task::none()
            }
            Message::StraightenKeep(on) => {
                if let Some(Tool::Straighten { keep_shape, .. }) = self.tool.as_mut() {
                    *keep_shape = on;
                }
                Task::none()
            }
            Message::ToolCancel => {
                self.tool = None;
                Task::none()
            }
            Message::ToolApply => {
                let Some(size) = self.picture_pixels() else { return Task::none() };
                match self.tool.take() {
                    Some(Tool::Crop { rect, .. }) => {
                        let (x, y, width, height) = rect.pixels(size);
                        if (x, y, width, height) == (0, 0, size.0, size.1) {
                            return Task::none();
                        }
                        self.edit(Op::Crop { x, y, width, height })
                    }
                    Some(tool @ Tool::Straighten { base: None, .. }) => {
                        // Still getting the picture ready.
                        self.tool = Some(tool);
                        Task::none()
                    }
                    Some(Tool::Straighten { tenths, keep_shape, replaces: true, .. }) => {
                        let Some(e) = self.editing.as_ref() else { return Task::none() };
                        if e.history.last_straighten() == Some((tenths, keep_shape)) {
                            return Task::none();
                        }
                        let mut history = e.history.clone();
                        history.undo();
                        if tenths != 0 {
                            history.push(Op::Straighten { tenths, keep_shape });
                        }
                        self.rebuild(history)
                    }
                    Some(Tool::Straighten { tenths: 0, .. }) | None => Task::none(),
                    Some(Tool::Straighten { tenths, keep_shape, .. }) => self.edit(Op::Straighten { tenths, keep_shape }),
                }
            }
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
            Message::Enter if self.card == Some(Card::Save) && self.save.as_ref().is_some_and(|f| f.replace) => self.step(Message::SaveApply),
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
                self.panel_open = !self.panel_open;
                Task::none()
            }
            Message::ToggleMenu => {
                self.menu = !self.menu;
                self.menu_pick = None;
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
            Message::OpenDialog => {
                self.menu = false;
                let start = self.current().and_then(|e| e.path.parent()).map(Path::to_path_buf);
                Task::perform(choose_picture(start), Message::Chosen)
            }
            Message::Chosen(Ok(Some(path))) => self.load(opening::open(&[path])),
            Message::Chosen(Ok(None)) => Task::none(),
            Message::Chosen(Err(why)) => {
                self.notice = Some(Notice::bad(why));
                Task::none()
            }
            Message::CheckFolder => {
                if self.listing || self.source == Source::Nothing {
                    return Task::none();
                }
                self.listing = true;
                let source = self.source.clone();
                let list = self.list.clone();
                Task::perform(
                    async move { tokio::task::spawn_blocking(move || opening::relist(&source, &list)).await.ok().flatten() },
                    Message::Relisted,
                )
            }
            Message::Relisted(fresh) => {
                self.listing = false;
                let Some(fresh) = fresh else { return Task::none() };
                let Some(followed) = opening::follow(&self.list, self.index, fresh) else { return Task::none() };
                let gone = (!followed.still_there).then(|| self.current().map(|e| e.name.clone())).flatten();
                let changed = followed.changed.then(|| self.current().map(|e| e.path.clone())).flatten();
                self.list = followed.list;
                if let Some(path) = changed {
                    self.cache.remove(&path);
                }
                if self.list.is_empty() {
                    self.shown = Shown::Nothing;
                    self.problem = Some("There are no pictures here any more.".into());
                    self.animation += 1;
                    return Task::none();
                }
                if let Some(name) = gone {
                    self.notice = Some(Notice::bad(format!("\u{201c}{name}\u{201d} was moved or deleted.")));
                    return self.show(followed.index);
                }
                if followed.changed && self.changes() > 0 {
                    // Edits stay; the file changed under them (spec, "Saving
                    // and recovery": say so before anything could replace it).
                    self.index = followed.index;
                    let name = self.current().map(|e| e.name.clone()).unwrap_or_default();
                    self.notice = Some(Notice::bad(format!("\u{201c}{name}\u{201d} changed on disk while you were editing it; your edits are kept.")));
                    return Task::none();
                }
                if followed.changed {
                    return self.show(followed.index);
                }
                // Still showing the same picture: only its place moved.
                self.index = followed.index;
                self.follow_filmstrip()
            }
            Message::OpenWith => {
                self.menu = false;
                if self.current().is_none() {
                    return Task::none();
                }
                self.card = Some(Card::OpenWith);
                self.find_apps()
            }
            Message::AppsFor(found) => {
                self.apps = Some(found.map(tidy_apps));
                Task::none()
            }
            Message::Launch(id, name) => {
                self.card = None;
                let Some(path) = self.current().map(|e| e.path.clone()) else { return Task::none() };
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || open_with::launch(&id, &[path]).map(|()| format!("Opened in {name}.")))
                            .await
                            .map_err(|e| e.to_string())?
                    },
                    Message::Done,
                )
            }
            Message::Properties => {
                self.menu = false;
                let Some(path) = self.current().map(|e| e.path.clone()) else { return Task::none() };
                self.card = Some(Card::Properties);
                self.rename = self.current().map(|e| e.name.clone()).unwrap_or_default();
                self.perms = fileops::read(&path);
                self.originals = self.settings.store().map(|s| s.originals(&path)).unwrap_or_default();
                Task::batch([self.read_details(), iced::widget::operation::focus(panels::RENAME_ID)])
            }
            Message::RenameText(text) => {
                self.rename = text;
                Task::none()
            }
            Message::Rename => {
                let Some(entry) = self.current().cloned() else { return Task::none() };
                match fileops::rename(&entry.path, &self.rename) {
                    Ok(to) if to == entry.path => {}
                    Ok(to) => {
                        let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        if let Some(cached) = self.cache.remove(&entry.path) {
                            self.cache.insert(to.clone(), cached);
                        }
                        if let Some(e) = self.list.get_mut(self.index) {
                            e.path = to.clone();
                            e.name = name.clone();
                        }
                        if let Some((p, _)) = self.details.as_mut() {
                            *p = to;
                        }
                        self.rename = name.clone();
                        self.notice = Some(Notice::good(format!("Renamed to \u{201c}{name}\u{201d}.")));
                    }
                    Err(why) => self.notice = Some(Notice::bad(why)),
                }
                Task::none()
            }
            Message::SetAccess(who, to) => {
                let Some(path) = self.current().map(|e| e.path.clone()) else { return Task::none() };
                match fileops::set_access(&path, who, to) {
                    Ok(mode) => self.perms = Some((mode, true)),
                    Err(why) => self.notice = Some(Notice::bad(why)),
                }
                Task::none()
            }
            Message::Recent => {
                self.menu = false;
                self.recent = settings::recent();
                self.card = Some(Card::Recent);
                Task::none()
            }
            Message::OpenRecent(path) => {
                self.card = None;
                self.load(opening::open(&[path]))
            }
            Message::ClearRecent => {
                settings::forget_recent();
                self.recent.clear();
                Task::none()
            }
            Message::Preferences => {
                self.menu = false;
                self.card = Some(Card::Preferences);
                self.confirm_overdue = false;
                self.tidy()
            }
            Message::SetWrap(on) => self.change(|s| s.wrap = on),
            Message::SetHidePointer(on) => self.change(|s| s.hide_pointer = on),
            Message::SetClock(on) => self.change(|s| s.clock = on),
            Message::SetReverseWheel(on) => self.change(|s| s.reverse_wheel = on),
            Message::SetBackground(b) => self.change(|s| s.background = b),
            Message::SlideTime(step) => {
                let at = SLIDE_SECONDS.iter().position(|s| *s >= self.settings.slideshow).unwrap_or(2) as i32;
                let at = (at + step).clamp(0, SLIDE_SECONDS.len() as i32 - 1) as usize;
                self.change(|s| s.slideshow = SLIDE_SECONDS[at])
            }
            Message::ClockTick => Task::none(),
            Message::DetailsRead(path, details) => {
                if self.current().is_some_and(|e| e.path == path) {
                    self.details = Some((path, details));
                }
                Task::none()
            }
            Message::ToggleFilmstrip => {
                self.menu = false;
                self.filmstrip = !self.filmstrip;
                self.follow_filmstrip()
            }
            Message::Thumb(done) => {
                let thumb = match done.pixels {
                    Some((w, h, rgba)) => Thumb::Ready(image::Handle::from_rgba(w, h, rgba)),
                    None => Thumb::None,
                };
                self.thumbs.insert(done.path, thumb);
                // Keep the thumbnails of pictures far away from piling up.
                if self.thumbs.len() > 400 {
                    let near: HashSet<&PathBuf> = self
                        .list
                        .iter()
                        .skip(self.index.saturating_sub(panels::REACH))
                        .take(2 * panels::REACH + 1)
                        .map(|e| &e.path)
                        .collect();
                    let near: HashSet<PathBuf> = near.into_iter().cloned().collect();
                    self.thumbs.retain(|p, _| near.contains(p));
                }
                Task::none()
            }
            Message::Jump(i) => {
                let moved = self.show(i);
                if self.slideshow.is_some() {
                    return Task::batch([moved, self.slide_timer(self.slide_seconds())]);
                }
                moved
            }
            Message::Slideshow => {
                self.menu = false;
                if self.list.is_empty() {
                    return Task::none();
                }
                self.slideshow = Some(Slideshow { seconds: self.settings.slideshow, paused: false, generation: 0, hint: true });
                self.card = None;
                self.notice = None;
                let full = self.set_fullscreen(true);
                let timer = self.slide_timer(self.slide_seconds());
                Task::batch([full, timer, self.slide_hint()])
            }
            Message::SlideTick(generation) => {
                let Some(show) = self.slideshow else { return Task::none() };
                if show.generation != generation || show.paused {
                    return Task::none();
                }
                // Round again from the start at the end.
                let next = if self.index + 1 < self.list.len() { self.index + 1 } else { 0 };
                let moved = self.show(next);
                let timer = self.slide_timer(self.slide_seconds());
                Task::batch([moved, timer])
            }
            Message::SlideHint(generation) => {
                if let Some(show) = self.slideshow.as_mut()
                    && show.generation == generation
                    && !show.paused
                {
                    show.hint = false;
                }
                Task::none()
            }
            Message::Space | Message::NoticeTimeout(_) | Message::MenuKey => Task::none(),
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
                    restore: None,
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
            // A star while there are changes that aren't saved.
            Some(entry) if self.changes() > 0 => format!("*{} — Westlight", entry.name),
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
        if let Some(card @ (Card::Recent | Card::Preferences)) = self.card {
            layers = layers.push(match card {
                Card::Recent => panels::recent(&self.recent),
                _ => panels::preferences(&self.settings, self.usage, self.confirm_overdue),
            });
        } else if let (Some(card), Some(entry)) = (self.card, self.current()) {
            layers = layers.push(match card {
                Card::OpenWith => panels::open_with(&entry.name, self.apps.as_ref()),
                Card::Properties => {
                    let ready = match &self.shown {
                        Shown::Ready(l) => Some(l),
                        _ => None,
                    };
                    let facts = panels::Facts {
                        entry,
                        pixels: ready.map(|l| l.stated_size.unwrap_or((l.width, l.height))),
                        animated: ready.filter(|l| l.frames.len() > 1).map(|l| l.frames.len()),
                        profile: ready.and_then(|l| l.profile.as_deref()),
                    };
                    let details = self.details.as_ref().filter(|(p, _)| *p == entry.path).map(|(_, d)| d);
                    panels::properties(facts, details, panels::Editable { name: &self.rename, perms: self.perms }, &self.originals)
                }
                Card::Recent => panels::recent(&self.recent),
                Card::Preferences => panels::preferences(&self.settings, self.usage, self.confirm_overdue),
                Card::Leave => panels::leave(&entry.name, self.changes(), self.can_replace().is_ok()),
                Card::Save => match &self.save {
                    Some(form) => panels::save(form),
                    None => panels::leave(&entry.name, self.changes(), self.can_replace().is_ok()),
                },
                Card::Resize => panels::resize(&self.resize, self.picture_pixels().unwrap_or((1, 1))),
            });
        }
        if self.fullscreen && self.settings.clock {
            let now = chrono::Local::now().format("%H:%M").to_string();
            let clock = container(text(now).size(28).color(Color::WHITE)).padding([6, 14]).style(ui::card);
            layers = layers.push(container(clock).padding(24).width(Length::Fill).align_x(Alignment::End));
        }
        if let Some(show) = self.slideshow.filter(|s| s.hint || s.paused) {
            layers = layers.push(view_slide_hint(show, self.index, self.list.len()));
        }
        if self.fullscreen {
            return layers.into();
        }
        let middle: Element<'_, Message> =
            if self.panel_open { row![self.view_panel(), layers].into() } else { layers.into() };
        let mut page = column![self.view_toolbar(), middle];
        if self.filmstrip {
            page = page.push(panels::filmstrip(&self.list, self.index, &self.thumbs));
        }
        page.push(self.view_status()).into()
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
        let edit = labelled("edit", "Edit", true, Message::ToggleEdit, if self.panel_open { ui::gold } else { ui::outlined });
        let right = row![edit, icon_button("fullscreen", true, Message::ToggleFullscreen), icon_button("more", true, Message::ToggleMenu)]
            .spacing(14)
            .align_y(Alignment::Center);
        let bar = row![left, space::horizontal(), zoom, space::horizontal(), right].align_y(Alignment::Center);
        container(bar).padding([0, 20]).height(TOOLBAR).width(Length::Fill).align_y(Alignment::Center).style(ui::bar).into()
    }

    /// The edit panel, as in Chris's mockup. Only what is built works; the
    /// rest says so when chosen (editing is spec phase 2).
    fn view_panel(&self) -> Element<'_, Message> {
        if let Some(tool) = &self.tool {
            return self.view_tool(tool);
        }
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
        let tile = |icon: &'static str, words: &'static str, message: Option<Message>| {
            let ink = ui::ink(message.is_some());
            let line = row![ui::icon(icon, 20.0, ink), text(words).size(17).color(ink)].spacing(10).align_y(Alignment::Center);
            button(container(line).center_x(Length::Fill)).padding([10, 8]).width(Length::Fill).style(ui::tile).on_press_maybe(message)
        };
        let semibold = Font { weight: iced::font::Weight::Semibold, ..look::font() };
        let can_edit = self.not_editable().is_none() && !self.working;
        let tool = |icon: &'static str, words: &'static str, keys: &'static str, message: Message| -> Element<'_, Message> {
            let ink = ui::ink(can_edit);
            let line = row![ui::icon(icon, 20.0, ink), text(words).size(17).color(ink), space::horizontal(), text(keys).size(13).color(l.muted)]
                .spacing(16)
                .align_y(Alignment::Center);
            button(line).padding([8, 18]).width(Length::Fill).style(ui::quiet).on_press_maybe(can_edit.then_some(message)).into()
        };
        let tools = column![
            heading("Transform"),
            column![
                tool("rotate-left", "Rotate left", "Shift+R", Message::Edit(Op::RotateLeft)),
                tool("rotate-right", "Rotate right", "R", Message::Edit(Op::RotateRight)),
                tool("flip", "Flip", "H", Message::Edit(Op::FlipHorizontal)),
                tool("flip-vertical", "Flip upside down", "V", Message::Edit(Op::FlipVertical)),
                tool("crop", "Crop", "C", Message::CropOpen),
                tool("resize", "Resize", "", Message::ResizeOpen),
            ],
            hrule(),
            heading("Adjust"),
            column![item("light", "Light and color"), tool("straighten", "Straighten", "L", Message::StraightenOpen)],
            hrule(),
            heading("Tools"),
            column![item("erase", "Smart erase"), item("annotate", "Annotate"), ask],
        ]
        .spacing(10);
        // The tools scroll in a short window; the heading and Undo stay put.
        let body = column![
            text("Edit image").size(24).font(semibold),
            scrollable(tools).height(Length::Fill),
            row![
                tile("undo", "Undo", self.editing.as_ref().is_some_and(|e| e.history.can_undo()).then_some(Message::Undo)),
                tile("redo", "Redo", self.editing.as_ref().is_some_and(|e| e.history.can_redo()).then_some(Message::Redo)),
            ]
            .spacing(12),
        ]
        .spacing(12)
        .padding([22, 18]);
        container(body).width(PANEL).height(Length::Fill).style(ui::panel).into()
    }

    /// The panel while Crop or Straighten is open: its settings, then Apply
    /// and Cancel.
    fn view_tool<'a>(&'a self, tool: &'a Tool) -> Element<'a, Message> {
        let l = look::look();
        let semibold = Font { weight: iced::font::Weight::Semibold, ..look::font() };
        let hint = |words: &'static str| text(words).size(13).color(l.muted);
        let small = |words: String, message: Message| button(text(words).size(13)).padding([4, 10]).style(ui::quiet).on_press(message);
        let (title, body, ready): (&str, Element<'_, Message>, bool) = match tool {
            Tool::Crop { rect, ratio } => {
                let size = self.picture_pixels().unwrap_or((1, 1));
                let (_, _, w, h) = rect.pixels(size);
                let mut shapes = column![].spacing(6);
                for pair in tools::Ratio::ALL.chunks(2) {
                    let mut line = row![].spacing(6);
                    for r in pair {
                        let style = if r == ratio { ui::gold } else { ui::quiet };
                        line = line.push(
                            button(text(r.label()).size(14).width(Length::Fill).align_x(Alignment::Center))
                                .padding([6, 8])
                                .width(Length::Fill)
                                .style(style)
                                .on_press(Message::CropRatio(*r)),
                        );
                    }
                    shapes = shapes.push(line);
                }
                let body = column![
                    text("Shape").size(16).color(l.muted),
                    shapes,
                    text(format!("{w} \u{00d7} {h} pixels")).size(17),
                    hint("Drag a corner or an edge, drag inside to move it, or drag outside to start again."),
                ]
                .spacing(12);
                ("Crop", body.into(), true)
            }
            Tool::Straighten { tenths, keep_shape, typed, base, .. } => {
                let Some((_, size)) = base else {
                    return container(column![text("Straighten").size(24).font(semibold), hint("Getting the picture ready\u{2026}")].spacing(12).padding([22, 18]))
                        .width(PANEL)
                        .height(Length::Fill)
                        .style(ui::panel)
                        .into();
                };
                let (w, h) = westlight_core::straighten::size_after(*size, *tenths, *keep_shape);
                let angle = row![
                    text("Angle").size(16).color(l.muted),
                    text_input("0.0", typed).size(16).padding([5, 8]).width(80).on_input(Message::StraightenText),
                    text("\u{b0}").size(16),
                    space::horizontal(),
                    small("Level".into(), Message::StraightenTo(0)),
                ]
                .spacing(8)
                .align_y(Alignment::Center);
                let steps = row![
                    small("\u{2212}1\u{b0}".into(), Message::StraightenBy(-10)),
                    small("\u{2212}0.1\u{b0}".into(), Message::StraightenBy(-1)),
                    small("+0.1\u{b0}".into(), Message::StraightenBy(1)),
                    small("+1\u{b0}".into(), Message::StraightenBy(10)),
                ]
                .spacing(4);
                let body = column![
                    angle,
                    slider(-45.0f32..=45.0, *tenths as f32 / 10.0, Message::StraightenSlide).step(0.1f32),
                    steps,
                    toggler(*keep_shape).label("Keep the picture's shape").text_size(14).on_toggle(Message::StraightenKeep),
                    text(format!("{w} \u{00d7} {h} pixels after")).size(17),
                    hint("Drag along something that should be level or upright. The arrow keys turn by 0.1\u{b0}, with Shift by 1\u{b0}."),
                ]
                .spacing(12);
                ("Straighten", body.into(), true)
            }
        };
        let foot = row![
            button(container(text("Cancel").size(16)).center_x(Length::Fill)).padding([10, 8]).width(Length::Fill).style(ui::tile).on_press(Message::ToolCancel),
            button(container(text("Apply").size(16)).center_x(Length::Fill))
                .padding([10, 8])
                .width(Length::Fill)
                .style(ui::gold)
                .on_press_maybe(ready.then_some(Message::ToolApply)),
        ]
        .spacing(12);
        let column = column![text(title).size(24).font(semibold), scrollable(body).height(Length::Fill), foot].spacing(16).padding([22, 18]);
        container(column).width(PANEL).height(Length::Fill).style(ui::panel).into()
    }

    /// The ⋮ menu, under its button.
    /// The ⋮ menu's entries: icon, words, keys, and what choosing it does
    /// (`None` when it can't be chosen now).
    fn menu_entries(&self) -> Vec<(&'static str, &'static str, &'static str, Option<Message>)> {
        let has_picture = matches!(self.shown, Shown::Ready(_));
        let has_entry = self.current().is_some();
        vec![
            ("folder", "Open\u{2026}", "Ctrl+O", Some(Message::OpenDialog)),
            ("recent", "Recently Opened\u{2026}", "", Some(Message::Recent)),
            ("copy", "Copy", "Ctrl+C", has_picture.then_some(Message::Copy)),
            ("wallpaper", "Set as Wallpaper\u{2026}", "", (has_picture && actions::CAN_SET_WALLPAPER).then_some(Message::ChooseFit)),
            ("trash", "Move to Trash", "Delete", has_entry.then_some(Message::Trash)),
            ("open-with", "Open With\u{2026}", "", has_entry.then_some(Message::OpenWith)),
            ("slideshow", "Slideshow", "F5", has_entry.then_some(Message::Slideshow)),
            (
                "filmstrip",
                if self.filmstrip { "Hide Filmstrip" } else { "Show Filmstrip" },
                "T",
                has_entry.then_some(Message::ToggleFilmstrip),
            ),
            ("properties", "Properties", "Alt+Enter", has_entry.then_some(Message::Properties)),
            ("preferences", "Preferences", "", Some(Message::Preferences)),
        ]
    }

    /// The ⋮ menu, under its button. Opened with F10, the arrows move the
    /// highlight and Enter chooses.
    fn view_menu(&self) -> Element<'_, Message> {
        let l = look::look();
        let mut items = column![].spacing(2).width(250);
        for (i, (icon, words, keys, message)) in self.menu_entries().into_iter().enumerate() {
            let colour = ui::ink(message.is_some());
            let line = row![
                ui::icon(icon, 18.0, if self.menu_pick == Some(i) { l.accent_text } else { colour }),
                text(words).size(15).color(if self.menu_pick == Some(i) { l.accent_text } else { colour }),
                space::horizontal(),
                text(keys).size(13).color(if self.menu_pick == Some(i) { l.accent_text } else { l.muted }),
            ]
            .spacing(12)
            .align_y(Alignment::Center);
            let style = if self.menu_pick == Some(i) { ui::gold } else { ui::quiet };
            items = items.push(button(line).padding([8, 12]).width(Length::Fill).style(style).on_press_maybe(message));
        }
        let card = container(items).padding(6).style(ui::card);
        container(card).padding([6, 14]).width(Length::Fill).height(Length::Fill).align_x(Alignment::End).into()
    }

    fn view_canvas(&self) -> Element<'_, Message> {
        let l = look::look();
        if let (Some(tool), Shown::Ready(loaded)) = (&self.tool, &self.shown) {
            let picture = (loaded.width, loaded.height);
            let fill = |layer: tools::Layer| -> Element<'_, Message> {
                match tool {
                    Tool::Crop { rect, ratio } => {
                        canvas(tools::Crop { handle: loaded.frames[0].0.clone(), picture, rect: *rect, ratio: ratio.value(picture), layer })
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .into()
                    }
                    Tool::Straighten { tenths, keep_shape, base: Some((handle, size)), .. } => {
                        canvas(tools::Straighten { handle: handle.clone(), picture: *size, tenths: *tenths, keep_shape: *keep_shape, layer })
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .into()
                    }
                    Tool::Straighten { .. } => message("Getting the picture ready\u{2026}".into(), l.muted),
                }
            };
            let drawn: Element<'_, Message> = if matches!(tool, Tool::Straighten { base: None, .. }) {
                fill(tools::Layer::Marks)
            } else {
                stack![fill(tools::Layer::Picture), fill(tools::Layer::Marks)].width(Length::Fill).height(Length::Fill).into()
            };
            return container(drawn).width(Length::Fill).height(Length::Fill).style(ui::canvas(false, self.settings.background)).into();
        }
        let body: Element<'_, Message> = match &self.shown {
            Shown::Nothing => {
                let why = self.problem.clone().unwrap_or_else(|| "Open a picture to see it here, or open one from Strider.".into());
                let open = button(text("Open a Picture\u{2026}").size(16)).padding([10, 18]).style(ui::outlined).on_press(Message::OpenDialog);
                container(column![text(why).size(15).color(l.muted).align_x(Alignment::Center), open].spacing(18).align_x(Alignment::Center))
                    .padding(24)
                    .center(Length::Fill)
                    .into()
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
        let area = container(body).padding(margin).width(Length::Fill).height(Length::Fill).style(ui::canvas(self.fullscreen, self.settings.background));
        mouse_area(area)
            .on_press(Message::Press)
            .on_release(Message::Release)
            .on_move(Message::Moved)
            .on_scroll(Message::Scrolled)
            .on_double_click(Message::ToggleFullscreen)
            .interaction(if self.pointer_hidden {
                mouse::Interaction::Hidden
            } else if matches!(self.zoom, Zoom::Scale(_)) {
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
        let n = self.edits();
        let unsaved = self.changes();
        // "Lossless" waits for the libturbojpeg path: until then saving
        // encodes a JPEG again, and saying otherwise would mislead.
        let lossless = LOSSLESS_JPEG
            && n > 0
            && self.current().is_some_and(|e| e.format == westlight_core::Format::Jpeg)
            && self.editing.as_ref().is_some_and(|e| e.history.lossless_only());
        let changes = match n {
            _ if !has_picture => String::new(),
            0 => "No changes".into(),
            1 => "1 change".into(),
            n => format!("{n} changes"),
        };
        let changes = if lossless { format!("{changes} \u{b7} lossless") } else { changes };
        let changes = if n > 0 && unsaved == 0 { format!("{} \u{b7} saved", changes.split(" \u{b7} ").next().unwrap_or_default()) } else { changes };
        let changes = text(changes).size(16);
        let save = button(text("Save copy").size(16)).padding([8, 16]).style(ui::outlined).on_press_maybe(
            (has_picture && !self.working).then_some(Message::SaveOpen),
        );
        let more = button(ui::icon("down", 18.0, if has_picture { l.accent } else { ui::disabled(l.accent) }))
            .padding([9, 10])
            .style(ui::outlined)
            .on_press_maybe((has_picture && !self.working).then_some(Message::ReplaceOpen));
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
        // The folder is looked at every two seconds while there is one, so
        // pictures added, removed or changed elsewhere show up.
        let watch = if self.source == Source::Nothing {
            Subscription::none()
        } else {
            iced::time::every(Duration::from_secs(2)).map(|_| Message::CheckFolder)
        };
        let clock = if self.fullscreen && self.settings.clock {
            iced::time::every(Duration::from_secs(15)).map(|_| Message::ClockTick)
        } else {
            Subscription::none()
        };
        Subscription::batch([
            keys,
            watch,
            clock,
            window::resize_events().map(|(_, size)| Message::Resized(size)),
            window::close_events().map(|_| Message::Closed),
            window::close_requests().map(|_| Message::CloseRequested),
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
    if let Some(id) = &notice.restore {
        line = line.push(button(text("Restore").size(14)).padding([4, 12]).style(ui::outlined).on_press(Message::Restore(id.clone())));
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

/// The upright full-size pixels of a still picture, for editing.
fn first_frame(path: &Path) -> Result<(Picture, Option<Vec<u8>>), String> {
    westlight_core::decode::source(path)
}

/// Save a copy (or a converted one): the picture after its edits, or as
/// opened, with the details and profile asked for, written whole.
/// Edited pixels and their colour profile.
type Edited = (Arc<Picture>, Option<Arc<Vec<u8>>>);

fn save_copy(path: &Path, edited: Option<Edited>, form: &SaveForm) -> Result<PathBuf, String> {
    use westlight_core::{metadata, save};
    let (picture, icc) = match edited {
        Some((p, icc)) => (p, icc.map(|v| (*v).clone())),
        None => {
            let (p, icc) = westlight_core::decode::source(path)?;
            (Arc::new(p), icc)
        }
    };
    let name = form.name.trim();
    if form.lossless_now()
        && let Some((op, fit)) = &form.lossless
    {
        let dest = form.folder.join(name);
        if name.is_empty() || name.contains('/') || dest == path {
            return Err("Type another name for the copy, so the original stays as it is.".into());
        }
        let original = std::fs::read(path).map_err(|e| format!("The original couldn't be read: {e}"))?;
        let trim = matches!(fit, westlight_core::lossless::Fit::Trim { .. });
        let bytes = westlight_core::lossless::save(&original, *op, trim, form.keep)?;
        save::write_whole(&dest, &bytes, form.confirm_replace)?;
        return Ok(dest);
    }
    if name.is_empty() || name.contains('/') {
        return Err("Type a name for the copy (without \u{201c}/\u{201d}).".into());
    }
    let dest = form.folder.join(name);
    if dest == path {
        return Err("That is the original's name: choose another, so the original stays as it is.".into());
    }
    let original = std::fs::read(path).map_err(|e| format!("The original couldn't be read: {e}"))?;
    let exif = metadata::read_bytes(&original);
    let (xmp, iptc) = metadata::extra(&original, form.keep, false);
    let req = save::Request {
        picture: &picture,
        output: form.output,
        quality: form.quality,
        lossy: form.lossy,
        exif: metadata::rewrite(exif.as_ref(), form.keep, (picture.width, picture.height)),
        icc,
        background: form.background,
        xmp,
        iptc,
    };
    let bytes = save::encode(&req)?;
    save::write_whole(&dest, &bytes, form.confirm_replace)?;
    Ok(dest)
}

/// The new bytes for Replace original: the same type, every detail kept,
/// the JPEG's blocks turned when that is all the edits are.
fn replacement(path: &Path, edited: Option<Edited>, form: &SaveForm) -> Result<Vec<u8>, String> {
    use westlight_core::{metadata, save};
    let keep = metadata::Keep { details: true, location: true };
    if form.lossless_now()
        && let Some((op, fit)) = &form.lossless
    {
        let original = std::fs::read(path).map_err(|e| format!("The original couldn't be read: {e}"))?;
        let trim = matches!(fit, westlight_core::lossless::Fit::Trim { .. });
        return westlight_core::lossless::save(&original, *op, trim, keep);
    }
    let (picture, icc) = match edited {
        Some((p, icc)) => (p, icc.map(|v| (*v).clone())),
        None => {
            let (p, icc) = westlight_core::decode::source(path)?;
            (Arc::new(p), icc)
        }
    };
    let original = std::fs::read(path).map_err(|e| format!("The original couldn't be read: {e}"))?;
    let exif = metadata::read_bytes(&original);
    let (xmp, iptc) = metadata::extra(&original, keep, false);
    let req = save::Request {
        picture: &picture,
        output: form.output,
        quality: form.quality,
        lossy: form.lossy,
        exif: metadata::rewrite(exif.as_ref(), keep, (picture.width, picture.height)),
        icc,
        background: form.background,
        xmp,
        iptc,
    };
    save::encode(&req)
}

/// Whether a message would move off the picture shown, or close the app.
fn leaves_picture(message: &Message) -> bool {
    matches!(
        message,
        Message::Next
            | Message::Previous
            | Message::First
            | Message::Last
            | Message::Jump(_)
            | Message::Trash
            | Message::Chosen(Ok(Some(_)))
            | Message::OpenRecent(_)
            | Message::OpenWith
            | Message::SlideTick(_)
            | Message::Slideshow
            | Message::Quit
            | Message::CloseRequested
    )
}

/// Open With's list without Westlight itself (it is already open) and
/// without the same name twice (a browser installed both from the archive
/// and as a Flatpak, say): the first of each name is kept.
fn tidy_apps(mut found: open_with::ForType) -> open_with::ForType {
    let ours = |a: &open_with::App| a.id == format!("{APP_ID}.desktop");
    if found.default.as_ref().is_some_and(ours) {
        found.default = None;
    }
    let mut seen: HashSet<String> = found.default.iter().map(|a| a.name.clone()).collect();
    found.others.retain(|a| !ours(a) && seen.insert(a.name.clone()));
    found
}

/// The slideshow's state and keys, over the bottom of the picture.
fn view_slide_hint<'a>(show: Slideshow, index: usize, count: usize) -> Element<'a, Message> {
    let state = if show.paused { "Paused" } else { "Slideshow" };
    let words = format!(
        "{state} \u{b7} {} of {count} \u{b7} {} s each \u{b7} Space {} \u{b7} + and \u{2212} change the time \u{b7} Esc stops",
        index + 1,
        show.seconds,
        if show.paused { "plays" } else { "pauses" }
    );
    let chip = container(text(words).size(14)).padding([8, 14]).style(ui::card);
    container(chip).padding(24).width(Length::Fill).height(Length::Fill).align_x(Alignment::Center).align_y(Alignment::End).into()
}

/// Choose the folder a copy is saved in (zenity, as the Open dialog).
async fn choose_folder(start: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    let mut cmd = tokio::process::Command::new("zenity");
    cmd.args(["--file-selection", "--directory", "--title=Save the Copy In"]);
    if let Some(dir) = start {
        cmd.arg(format!("--filename={}/", dir.display()));
    }
    let out = match cmd.output().await {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err("The file chooser (zenity) isn't installed, so another folder can't be chosen here.".into());
        }
        Err(e) => return Err(format!("The file chooser couldn't be opened: {e}")),
    };
    if !out.status.success() {
        return Ok(None);
    }
    let chosen = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((!chosen.is_empty()).then(|| PathBuf::from(chosen)))
}

/// The Open dialog: the desktop's file chooser (zenity), as Settings uses.
async fn choose_picture(start: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    let mut cmd = tokio::process::Command::new("zenity");
    cmd.args([
        "--file-selection",
        "--title=Open a Picture",
        "--file-filter=Pictures | *.jpg *.jpeg *.jpe *.jfif *.png *.webp *.gif *.bmp *.tif *.tiff *.svg *.svgz *.JPG *.JPEG *.PNG *.WEBP *.GIF *.BMP *.TIF *.TIFF *.SVG",
        "--file-filter=All files | *",
    ]);
    let start = start.or_else(|| {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        Some(if home.join("Pictures").is_dir() { home.join("Pictures") } else { home })
    });
    if let Some(dir) = start {
        cmd.arg(format!("--filename={}/", dir.display()));
    }
    let out = match cmd.output().await {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err("The file chooser (zenity) isn't installed, so a picture can't be chosen here.".into());
        }
        Err(e) => return Err(format!("The file chooser couldn't be opened: {e}")),
    };
    if !out.status.success() {
        return Ok(None);
    }
    let chosen = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((!chosen.is_empty()).then(|| PathBuf::from(chosen)))
}

fn key_message(key: &keyboard::Key, modifiers: keyboard::Modifiers) -> Option<Message> {
    use keyboard::key::Named;
    Some(match key.as_ref() {
        keyboard::Key::Named(Named::Enter) if modifiers.alt() => Message::Properties,
        keyboard::Key::Named(Named::Space) => Message::Space,
        keyboard::Key::Named(Named::F5) => Message::Slideshow,
        keyboard::Key::Named(Named::F10 | Named::ContextMenu) => Message::MenuKey,
        keyboard::Key::Named(Named::ArrowRight | Named::ArrowDown | Named::PageDown) => Message::Next,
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
            "o" => Message::OpenDialog,
            "s" => Message::SaveOpen,
            "z" if modifiers.shift() => Message::Redo,
            "Z" => Message::Redo,
            "y" => Message::Redo,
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
            "r" => Message::Edit(Op::RotateRight),
            "R" => Message::Edit(Op::RotateLeft),
            "h" => Message::Edit(Op::FlipHorizontal),
            "v" => Message::Edit(Op::FlipVertical),
            "s" => Message::ResizeOpen,
            "c" => Message::CropOpen,
            "l" => Message::StraightenOpen,
            "d" => Message::Discard,
            "t" => Message::ToggleFilmstrip,
            _ => return None,
        },
        _ => return None,
    })
}

/// "2.3 MB": decimal units, as Strider shows them.
pub(crate) fn size_text(bytes: u64) -> String {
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
    style: fn(&Theme, iced_button::Status) -> iced_button::Style,
) -> Element<'a, Message> {
    let l = look::look();
    let gold = std::ptr::fn_addr_eq(style, ui::gold as fn(&Theme, iced_button::Status) -> iced_button::Style);
    let ink = if gold { l.accent_text } else if std::ptr::fn_addr_eq(style, ui::outlined as fn(&Theme, iced_button::Status) -> iced_button::Style) { l.accent } else { ui::ink(enabled) };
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

    #[test]
    fn open_with_leaves_out_westlight_and_repeated_names() {
        let app = |id: &str, name: &str| open_with::App { id: id.into(), name: name.into(), icon: Vec::new() };
        let found = open_with::ForType {
            default: Some(app("org.fellowship.Westlight.desktop", "Westlight")),
            others: vec![app("gimp.desktop", "GIMP"), app("chrome.desktop", "Chrome"), app("com.google.Chrome.desktop", "Chrome")],
        };
        let tidy = tidy_apps(found);
        assert!(tidy.default.is_none());
        let names: Vec<&str> = tidy.others.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["GIMP", "Chrome"]);
    }

    #[test]
    fn moving_off_the_picture_is_guarded_but_looking_around_is_not() {
        assert!(leaves_picture(&Message::Next));
        assert!(leaves_picture(&Message::Trash));
        assert!(leaves_picture(&Message::CloseRequested));
        assert!(!leaves_picture(&Message::ZoomIn));
        assert!(!leaves_picture(&Message::Edit(Op::RotateRight)));
        assert!(!leaves_picture(&Message::Properties));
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
        assert!(matches!(key_message(&keyboard::Key::Character("c".into()), none), Some(Message::CropOpen)));
        assert!(matches!(key_message(&keyboard::Key::Character("l".into()), none), Some(Message::StraightenOpen)));
    }
}
