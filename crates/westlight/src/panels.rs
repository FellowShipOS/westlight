//! The filmstrip, and the cards that float over the picture: Open With and
//! Properties.

use std::collections::HashMap;
use std::path::PathBuf;

use fellowship_focus::{button, text_input};
use iced::widget::{button as iced_button, column, container, image, row, scrollable, slider, space, text, toggler};
use iced::{Alignment, Background, Border, Element, Length, Theme};
use westlight_core::Entry;
use westlight_core::details::{self, Details};

use crate::look::look;
use crate::{Message, ui};

pub const FILMSTRIP_ID: &str = "filmstrip";
pub const TILE: f32 = 76.0;
pub const GAP: f32 = 6.0;
/// The filmstrip's height, with its padding.
pub const STRIP: f32 = TILE + 24.0;
/// How many tiles either side of the one shown are drawn; the rest of the
/// strip is empty space of the right width, so ten thousand pictures cost
/// what eighty do.
pub const REACH: usize = 40;

/// A thumbnail asked for, made, or not makeable.
#[derive(Debug, Clone)]
pub enum Thumb {
    Asked,
    Ready(image::Handle),
    None,
}

/// The tiles worth asking thumbnails for: those near the one shown.
pub fn wanted(list: &[Entry], index: usize, thumbs: &HashMap<PathBuf, Thumb>) -> Vec<freedesktop_thumbnails::Job> {
    let from = index.saturating_sub(REACH / 2);
    let to = (index + REACH / 2 + 1).min(list.len());
    let mut near: Vec<usize> = (from..to).collect();
    // Nearest first.
    near.sort_by_key(|i| i.abs_diff(index));
    near.into_iter()
        .map(|i| &list[i])
        .filter(|e| !thumbs.contains_key(&e.path) && e.format != westlight_core::Format::Svg)
        .map(|e| freedesktop_thumbnails::Job { path: e.path.clone(), mtime: seconds(e), size: freedesktop_thumbnails::Size::Normal })
        .collect()
}

pub fn seconds(e: &Entry) -> u64 {
    e.modified.and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)
}

/// Where to scroll so the tile shown is in the middle.
pub fn centre_offset(index: usize, width: f32) -> f32 {
    (index as f32 * (TILE + GAP) + TILE / 2.0 - width / 2.0).max(0.0)
}

pub fn filmstrip<'a>(list: &'a [Entry], index: usize, thumbs: &'a HashMap<PathBuf, Thumb>) -> Element<'a, Message> {
    let l = look();
    let from = index.saturating_sub(REACH);
    let to = (index + REACH + 1).min(list.len());
    let mut tiles = row![].spacing(GAP).align_y(Alignment::Center);
    if from > 0 {
        tiles = tiles.push(space::horizontal().width(from as f32 * (TILE + GAP) - GAP));
    }
    for (i, entry) in list.iter().enumerate().take(to).skip(from) {
        let inside: Element<'a, Message> = match thumbs.get(&entry.path) {
            Some(Thumb::Ready(handle)) => image(handle.clone()).content_fit(iced::ContentFit::Cover).width(TILE - 6.0).height(TILE - 6.0).border_radius(4.0).into(),
            _ => container(text(entry.format.label()).size(12).color(l.muted)).center(TILE - 6.0).into(),
        };
        let current = i == index;
        let tile = button(inside).padding(2).width(TILE).height(TILE).on_press(Message::Jump(i)).style(move |_: &Theme, status| {
            let l = look();
            let edge = if current { l.accent } else if matches!(status, iced_button::Status::Hovered) { l.border } else { l.sunk };
            iced_button::Style {
                background: Some(Background::Color(l.sunk)),
                border: Border { color: edge, width: if current { 2.0 } else { 1.0 }, radius: 6.0.into() },
                ..Default::default()
            }
        });
        tiles = tiles.push(tile);
    }
    if to < list.len() {
        tiles = tiles.push(space::horizontal().width((list.len() - to) as f32 * (TILE + GAP)));
    }
    let strip = scrollable(container(tiles).padding([10, 12]))
        .id(FILMSTRIP_ID)
        .direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(4).scroller_width(4)));
    container(strip).height(STRIP).width(Length::Fill).style(ui::bar).into()
}

/// A card in the middle of the picture, with a title and Close.
fn card<'a>(title: String, body: Element<'a, Message>, width: f32) -> Element<'a, Message> {
    let l = look();
    let head = row![
        text(title).size(17),
        space::horizontal(),
        button(ui::icon("close", 16.0, l.muted)).padding(6).style(ui::quiet).on_press(Message::Escape),
    ]
    .align_y(Alignment::Center);
    let card = container(column![head, body].spacing(12).width(width)).padding(18).style(ui::card);
    container(card).center(Length::Fill).into()
}

/// Open With: the default app first, then the others for the type.
pub fn open_with<'a>(name: &str, apps: Option<&'a Result<open_with::ForType, String>>) -> Element<'a, Message> {
    let l = look();
    let body: Element<'a, Message> = match apps {
        None => text("Finding the apps\u{2026}").size(15).color(l.muted).into(),
        Some(Err(why)) => text(why.clone()).size(15).color(l.bad).into(),
        Some(Ok(for_type)) if for_type.default.is_none() && for_type.others.is_empty() => {
            text("No app on this computer says it opens this type of picture.").size(15).color(l.muted).into()
        }
        Some(Ok(for_type)) => {
            let mut list = column![].spacing(2);
            let entry = |app: &'a open_with::App, default: bool| {
                let mut line = row![text(app.name.clone()).size(15)].align_y(Alignment::Center);
                if default {
                    line = line.push(space::horizontal()).push(container(text("Default").size(12)).padding([2, 8]).style(ui::badge));
                }
                button(line).padding([8, 12]).width(Length::Fill).style(ui::quiet).on_press(Message::Launch(app.id.clone(), app.name.clone()))
            };
            if let Some(app) = &for_type.default {
                list = list.push(entry(app, true));
            }
            for app in &for_type.others {
                list = list.push(entry(app, false));
            }
            scrollable(list).height(Length::Shrink).into()
        }
    };
    card(format!("Open \u{201c}{name}\u{201d} with"), body, 340.0)
}

/// What is known about the picture shown.
pub struct Facts<'a> {
    pub entry: &'a Entry,
    pub pixels: Option<(u32, u32)>,
    pub animated: Option<usize>,
    pub profile: Option<&'a str>,
}

/// What Properties can change: the name being typed, and the file's
/// permission bits with whether they are the person's own to change.
pub struct Editable<'a> {
    pub name: &'a str,
    pub perms: Option<(u32, bool)>,
}

pub const RENAME_ID: &str = "rename";

pub fn properties<'a>(
    facts: Facts<'a>,
    details: Option<&'a Details>,
    edit: Editable<'a>,
    originals: &'a [westlight_core::recovery::Record],
) -> Element<'a, Message> {
    let l = look();
    let e = facts.entry;
    let changed = edit.name.trim() != e.name && !edit.name.trim().is_empty();
    let name = row![
        text("Name").size(14).color(l.muted).width(110),
        text_input("Name", edit.name).id(RENAME_ID).size(14).padding([4, 8]).on_input(Message::RenameText).on_submit(Message::Rename),
        button(text("Rename").size(13)).padding([5, 10]).style(ui::outlined).on_press_maybe(changed.then_some(Message::Rename)),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    let mut rows: Vec<(&'static str, String)> = vec![
        ("Folder", e.path.parent().map(|p| p.display().to_string()).unwrap_or_default()),
        (
            "Type",
            match facts.animated {
                Some(n) => format!("{}, animated ({n} frames)", e.format.description()),
                None => e.format.description().to_string(),
            },
        ),
    ];
    if let Some((w, h)) = facts.pixels {
        rows.push(("Size", format!("{w} \u{00d7} {h} pixels ({:.1} megapixels)", w as f64 * h as f64 / 1e6)));
    }
    rows.push(("File size", format!("{} ({} bytes)", crate::size_text(e.size), group(e.size))));
    if let Some(m) = e.modified {
        rows.push(("Modified", when(m)));
    }
    rows.push((
        "Colours",
        match facts.profile {
            Some(name) if name.to_ascii_lowercase().contains("srgb") => format!("{name} profile"),
            Some(name) => format!("{name} profile, shown converted for the screen"),
            None => "No colour profile (sRGB assumed)".into(),
        },
    ));
    match details {
        None => rows.push(("Photo details", "Reading\u{2026}".into())),
        Some(d) if d.is_empty() => rows.push(("Photo details", "None recorded".into())),
        Some(d) => {
            for (label, value) in [("Taken", &d.taken), ("Camera", &d.camera), ("Lens", &d.lens), ("Exposure", &d.exposure)] {
                if let Some(v) = value {
                    rows.push((label, v.clone()));
                }
            }
            if let Some(at) = d.location {
                rows.push(("Location", details::location_text(at)));
            }
        }
    }
    let mut body = column![name].spacing(8);
    for (label, value) in rows {
        body = body.push(row![text(label).size(14).color(l.muted).width(110), text(value).size(14).width(Length::Fill)].spacing(12));
    }
    if let Some((mode, mine)) = edit.perms {
        body = body.push(text("Who may open or change it").size(14).color(l.muted));
        for who in crate::fileops::Who::ALL {
            let now = crate::fileops::access(mode, who);
            let mut choices = row![text(who.words()).size(14).width(110)].spacing(6).align_y(Alignment::Center);
            for to in crate::fileops::Access::ALL {
                let style = if to == now { ui::gold } else { ui::quiet };
                choices = choices.push(
                    button(text(to.words()).size(13))
                        .padding([4, 10])
                        .style(style)
                        .on_press_maybe((mine && to != now).then_some(Message::SetAccess(who, to))),
                );
            }
            body = body.push(choices);
        }
        if !mine {
            body = body.push(text("Only the file's owner can change these.").size(13).color(l.muted));
        }
    }
    if !originals.is_empty() {
        body = body.push(text("Originals kept by Replace original").size(14).color(l.muted));
        for r in originals {
            let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(r.captured);
            body = body.push(
                row![
                    text(format!("{} \u{b7} {}", when(at), crate::size_text(r.before.size))).size(14).width(Length::Fill),
                    button(text("Restore").size(13)).padding([4, 10]).style(ui::outlined).on_press(Message::Restore(r.id.clone())),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
        }
    }
    card("Properties".into(), body.into(), 500.0)
}

/// Recently opened pictures, newest first.
pub fn recent<'a>(list: &'a [PathBuf]) -> Element<'a, Message> {
    let l = look();
    let body: Element<'a, Message> = if list.is_empty() {
        text("Pictures you open appear here.").size(15).color(l.muted).into()
    } else {
        let mut items = column![].spacing(2);
        for path in list {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let folder = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
            let line = column![text(name).size(15), text(folder).size(12).color(l.muted)].spacing(2);
            items = items.push(button(line).padding([6, 12]).width(Length::Fill).style(ui::quiet).on_press(Message::OpenRecent(path.clone())));
        }
        let clear = button(text("Clear the list").size(13)).padding([5, 10]).style(ui::quiet).on_press(Message::ClearRecent);
        column![scrollable(items).height(Length::Shrink), clear].spacing(8).into()
    };
    card("Recently opened".into(), body, 420.0)
}

/// Preferences: Chris's picks from Ristretto's.
pub fn preferences<'a>(s: &crate::settings::Settings, usage: Option<westlight_core::recovery::Usage>, confirm: bool) -> Element<'a, Message> {
    let l = look();
    let switch = |on: bool, words: &'static str, message: fn(bool) -> Message| {
        toggler(on).label(words).text_size(14).on_toggle(message)
    };
    let mut colours = row![text("Background").size(14).width(150)].spacing(6).align_y(Alignment::Center);
    for b in crate::settings::Background::ALL {
        let style = if b == s.background { ui::gold } else { ui::quiet };
        colours = colours.push(button(text(b.words()).size(13)).padding([4, 10]).style(style).on_press(Message::SetBackground(b)));
    }
    let slides = row![
        text("Slideshow").size(14).width(150),
        button(ui::icon("minus", 16.0, l.text)).padding(5).style(ui::quiet).on_press(Message::SlideTime(-1)),
        text(format!("{} s each", s.slideshow)).size(14).width(90).align_x(Alignment::Center),
        button(ui::icon("plus", 16.0, l.text)).padding(5).style(ui::quiet).on_press(Message::SlideTime(1)),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let body = column![
        switch(s.wrap, "Go round from the last picture to the first", Message::SetWrap),
        switch(s.hide_pointer, "Hide the pointer in fullscreen when it stays still", Message::SetHidePointer),
        switch(s.clock, "Show a clock in fullscreen", Message::SetClock),
        switch(s.reverse_wheel, "Zoom the other way with Ctrl and the wheel", Message::SetReverseWheel),
        colours,
        slides,
    ]
    .spacing(12);
    // Replace original's store (spec, "Recovery providers").
    let mut days = row![text("Keep originals").size(14).width(150)].spacing(4).align_y(Alignment::Center);
    for d in crate::settings::ORIGINALS_DAYS {
        let style = if d == s.originals_days { ui::gold } else { ui::quiet };
        days = days.push(button(text(format!("{d}")).size(13)).padding([4, 8]).style(style).on_press(Message::SetOriginalsDays(d)));
    }
    days = days.push(text("days").size(13).color(l.muted));
    let mut room = row![text("Up to").size(14).width(150)].spacing(4).align_y(Alignment::Center);
    for g in crate::settings::ORIGINALS_GB {
        let style = if g == s.originals_gb { ui::gold } else { ui::quiet };
        room = room.push(button(text(format!("{g}")).size(13)).padding([4, 8]).style(style).on_press(Message::SetOriginalsGb(g)));
    }
    room = room.push(text("GB").size(13).color(l.muted));
    let mut body = body.push(days).push(room);
    match usage {
        None => body = body.push(text("Looking at the originals kept\u{2026}").size(13).color(l.muted)),
        Some(u) => {
            let held = match u.count {
                0 => "No originals kept.".to_string(),
                1 => format!("1 original kept, {}.", westlight_core::recovery::size_words(u.bytes)),
                n => format!("{n} originals kept, {}.", westlight_core::recovery::size_words(u.bytes)),
            };
            body = body.push(text(held).size(13).color(l.muted));
            if u.overdue > 0 {
                let what = if u.overdue == 1 { "1 is the last original of its picture".to_string() } else { format!("{} are the last originals of their pictures", u.overdue) };
                body = body.push(
                    text(format!("{what}, kept past {} days until you remove them.", s.originals_days)).size(13).color(l.muted),
                );
                let words = if confirm { "Remove them for good" } else { "Remove\u{2026}" };
                body = body.push(button(text(words).size(13)).padding([5, 10]).style(if confirm { ui::gold } else { ui::outlined }).on_press(Message::RemoveOverdue));
                if confirm {
                    body = body.push(text("Those pictures can't be put back as they were after this.").size(13).color(l.warning));
                }
            }
        }
    }
    card("Preferences".into(), body.into(), 520.0)
}

/// "2,345,678"
fn group(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "30 November 2026, 17:05", in local time.
fn when(t: std::time::SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(t).format("%-d %B %Y, %H:%M").to_string()
}

/// Leaving a picture with changes that aren't saved.
pub fn leave<'a>(name: &str, changes: usize, can_replace: bool) -> Element<'a, Message> {
    let l = look();
    let what = if changes == 1 { "1 change".to_string() } else { format!("{changes} changes") };
    let body = column![
        text(format!("\u{201c}{name}\u{201d} has {what} that aren't saved. Leaving without saving a copy loses them; the original is as it was.")).size(14),
        row![
            button(text("Save a copy\u{2026}").size(14)).padding([8, 14]).style(ui::gold).on_press(Message::SaveFromLeave),
            button(text("Replace original\u{2026}").size(14))
                .padding([8, 14])
                .style(ui::outlined)
                .on_press_maybe(can_replace.then_some(Message::ReplaceFromLeave)),
        ]
        .spacing(10),
        row![
            space::horizontal(),
            button(text("Keep editing (Esc)").size(14)).padding([8, 14]).style(ui::quiet).on_press(Message::Escape),
            button(text("Discard changes (D)").size(14)).padding([8, 14]).style(ui::outlined).on_press(Message::Discard),
        ]
        .spacing(10),
    ]
    .spacing(16);
    let _ = l;
    card("Leave your changes?".into(), body.into(), 480.0)
}

pub const RESIZE_WIDTH_ID: &str = "resize-width";

/// Resize: width and height in pixels, linked by default, with quick
/// percentages and a word when it would enlarge.
pub fn resize<'a>(form: &crate::ResizeFormView, now: (u32, u32)) -> Element<'a, Message> {
    let l = look();
    let field = |value: &str, on: fn(String) -> Message| {
        text_input("", value).size(15).padding([6, 10]).width(110).on_input(on).on_submit(Message::ResizeApply)
    };
    let width_field = field(&form.width, Message::ResizeWidth).id(RESIZE_WIDTH_ID);
    let mut percents = row![].spacing(6);
    for p in [25, 50, 75, 100, 200] {
        percents = percents.push(button(text(format!("{p}%")).size(13)).padding([4, 10]).style(ui::quiet).on_press(Message::ResizePercent(p)));
    }
    let asked = (form.width.parse::<u32>().unwrap_or(0), form.height.parse::<u32>().unwrap_or(0));
    let note = if asked.0 > now.0 || asked.1 > now.1 {
        text("Larger than the picture: it will look softer, as no detail can be added.").size(13).color(l.warning)
    } else {
        text(format!("Now {} \u{00d7} {} pixels.", now.0, now.1)).size(13).color(l.muted)
    };
    let body = column![
        row![text("Width").size(14).width(60), width_field, text("pixels").size(13).color(l.muted)]
            .spacing(10)
            .align_y(Alignment::Center),
        row![text("Height").size(14).width(60), field(&form.height, Message::ResizeHeight), text("pixels").size(13).color(l.muted)]
            .spacing(10)
            .align_y(Alignment::Center),
        toggler(form.linked).label("Keep the shape").text_size(14).on_toggle(Message::ResizeLinked),
        percents,
        note,
        row![
            space::horizontal(),
            button(text("Cancel").size(14)).padding([8, 14]).style(ui::quiet).on_press(Message::Escape),
            button(text("Resize").size(14)).padding([8, 14]).style(ui::gold).on_press(Message::ResizeApply),
        ]
        .spacing(10),
    ]
    .spacing(12);
    card("Resize".into(), body.into(), 420.0)
}

pub const SAVE_NAME_ID: &str = "save-name";

/// Save copy (spec, "Save"): name, folder, type, quality, what details
/// the copy keeps, and what becomes of transparency.
pub fn save<'a>(form: &'a crate::SaveForm) -> Element<'a, Message> {
    use westlight_core::save::Output;
    let l = look();
    let label = |words: &'static str| text(words).size(14).color(l.muted).width(110);
    let mut types = row![label("Type")].spacing(6).align_y(Alignment::Center);
    for o in Output::ALL {
        let style = if o == form.output { ui::gold } else { ui::quiet };
        types = types.push(button(text(o.label()).size(13)).padding([4, 12]).style(style).on_press(Message::SaveOutput(o)));
    }
    let mut body = if form.replace {
        column![text(format!("\u{201c}{}\u{201d} is replaced by the edited picture. Photo details, location and colour profile are kept.", form.name)).size(14)]
            .spacing(10)
    } else {
        column![
        row![label("Name"), text_input("Name", &form.name).id(SAVE_NAME_ID).size(14).padding([5, 8]).on_input(Message::SaveName).on_submit(Message::SaveApply)]
            .spacing(12)
            .align_y(Alignment::Center),
        row![
            label("Folder"),
            text(form.folder.display().to_string()).size(14).width(Length::Fill),
            button(text("Change\u{2026}").size(13)).padding([4, 10]).style(ui::quiet).on_press(Message::SaveFolder),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
        types,
    ]
    .spacing(10)
    };
    use westlight_core::lossless::Fit;
    let jpeg = form.output == Output::Jpeg;
    match (&form.lossless, jpeg) {
        (Some((_, Fit::Perfect)), true) => {
            let mut choices = row![label("Quality")].spacing(6).align_y(Alignment::Center);
            for (words, again) in [("Keep every bit (lossless)", false), ("Encode again", true)] {
                let style = if form.encode_again == again { ui::gold } else { ui::quiet };
                choices = choices.push(button(text(words).size(13)).padding([4, 10]).style(style).on_press(Message::SaveEncodeAgain(again)));
            }
            body = body.push(choices);
        }
        (Some((_, Fit::Trim { columns, rows })), true) => {
            let lost = match (*columns, *rows) {
                (0, r) => format!("{r} rows of pixels at an edge"),
                (c, 0) => format!("{c} columns of pixels at an edge"),
                (c, r) => format!("{c} columns and {r} rows of pixels at the edges"),
            };
            body = body.push(text(format!("Turning this JPEG without losing quality trims {lost}, because its size isn't a whole number of JPEG blocks.")).size(13).color(l.warning));
            let mut choices = row![label("Choose")].spacing(6).align_y(Alignment::Center);
            for (words, again) in [("Trim (no quality lost)", false), ("Encode again (every pixel kept)", true)] {
                let style = if form.encode_again == again { ui::gold } else { ui::quiet };
                choices = choices.push(button(text(words).size(13)).padding([4, 10]).style(style).on_press(Message::SaveEncodeAgain(again)));
            }
            body = body.push(choices);
        }
        (Some((_, Fit::No(why))), true) => {
            body = body.push(text(format!("This JPEG can't be turned without loss ({why}), so it is encoded again.")).size(13).color(l.muted));
        }
        _ => {}
    }
    if form.output == Output::Webp {
        let mut kinds = row![label("Stored")].spacing(6).align_y(Alignment::Center);
        for (words, lossy) in [("Lossless (every pixel kept)", false), ("Lossy (smaller)", true)] {
            let style = if form.lossy == lossy { ui::gold } else { ui::quiet };
            kinds = kinds.push(button(text(words).size(13)).padding([4, 10]).style(style).on_press(Message::SaveLossy(lossy)));
        }
        body = body.push(kinds);
    }
    if form.quality_applies() {
        body = body.push(
            row![
                label("Quality"),
                slider(40..=100u8, form.quality, Message::SaveQuality).width(Length::Fill),
                text(format!("{}", form.quality)).size(14).width(34),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        );
    }
    if form.transparent && !form.output.keeps_transparency() {
        let mut under = row![label("See-through")].spacing(6).align_y(Alignment::Center);
        for (words, bg) in [("White behind", [255, 255, 255]), ("Black behind", [0, 0, 0])] {
            let style = if form.background == bg { ui::gold } else { ui::quiet };
            under = under.push(button(text(words).size(13)).padding([4, 10]).style(style).on_press(Message::SaveBackground(bg)));
        }
        body = body.push(under);
        body = body.push(text("JPEG can't keep see-through parts: they are filled with the colour chosen.").size(13).color(l.warning));
    }
    match &form.carried {
        _ if form.replace => {
            if form.carried.as_ref().is_some_and(|c| c.maker_notes || c.unrecognised) && !form.lossless_now() {
                body = body.push(text("Some camera- and app-specific fields (maker notes, edit history) aren't kept when the picture is encoded again.").size(13).color(l.muted));
            }
        }
        None => body = body.push(text("Reading the photo details\u{2026}").size(13).color(l.muted)),
        Some(c) => {
            if c.details > 0 {
                body = body.push(toggler(form.keep.details).label("Keep the photo details (camera, date, exposure)").text_size(14).on_toggle(Message::SaveKeepDetails));
            }
            if c.located {
                let at = c.location.map(westlight_core::details::location_text);
                let words = match (at, &c.place) {
                    (Some(at), Some(place)) => format!("Keep the location ({place}, {at})"),
                    (Some(at), None) => format!("Keep the location ({at})"),
                    (None, Some(place)) => format!("Keep the location ({place})"),
                    (None, None) => "Keep the location".to_string(),
                };
                body = body.push(toggler(form.keep.location).label(words).text_size(14).on_toggle(Message::SaveKeepLocation));
            }
            if (c.maker_notes || c.unrecognised) && form.keep.details && !form.lossless_now() {
                body = body.push(text("Some camera- and app-specific fields (maker notes, edit history) aren't kept.").size(13).color(l.muted));
            }
            if c.iptc && !c.xmp && form.output != Output::Jpeg && form.keep.details {
                body = body.push(text("This picture's IPTC details (caption, keywords, credit) can only be kept in a JPEG.").size(13).color(l.muted));
            }
            if c.details == 0 && !c.located {
                body = body.push(text("This picture has no photo details to keep.").size(13).color(l.muted));
            }
        }
    }
    let (w, h) = match &form.lossless {
        Some((_, Fit::Trim { columns, rows })) if form.lossless_now() => (form.size.0.saturating_sub(*columns), form.size.1.saturating_sub(*rows)),
        _ => form.size,
    };
    let mut facts = format!("{w} \u{00d7} {h} pixels");
    if form.lossless_now() {
        facts.push_str(" \u{b7} no quality lost: the JPEG's blocks are moved, not encoded again");
    } else if form.quality_applies() {
        facts.push_str(" \u{b7} the picture is encoded again");
    } else if form.output == Output::Webp {
        facts.push_str(" \u{b7} lossless: every pixel kept");
    }
    body = body.push(text(facts).size(13).color(l.muted));
    if form.confirm_replace {
        body = body.push(text(format!("\u{201c}{}\u{201d} is already there. Save again to replace it.", form.name.trim())).size(13).color(l.warning));
    }
    if form.replace {
        let ready = matches!(form.replace_check, Some(Ok(())));
        body = body.push(match &form.replace_check {
            None => text("Checking the file\u{2026}").size(13).color(l.muted),
            Some(Ok(())) => text(format!(
                "The original is kept first, for at least {} days: Restore from the notice afterwards or from Properties. It is kept on this disk, so it isn't a backup.",
                form.days
            ))
            .size(13)
            .color(l.muted),
            Some(Err(why)) => text(why.clone()).size(13).color(l.warning),
        });
        body = body.push(
            row![
                space::horizontal(),
                button(text("Cancel").size(14)).padding([8, 14]).style(ui::quiet).on_press(Message::Escape),
                button(text("Replace original").size(14)).padding([8, 14]).style(ui::gold).on_press_maybe(ready.then_some(Message::SaveApply)),
            ]
            .spacing(10),
        );
        return card("Replace the original".into(), body.into(), 520.0);
    }
    body = body.push(
        row![
            space::horizontal(),
            button(text("Cancel").size(14)).padding([8, 14]).style(ui::quiet).on_press(Message::Escape),
            button(text(if form.confirm_replace { "Replace" } else { "Save" }).size(14)).padding([8, 14]).style(ui::gold).on_press(Message::SaveApply),
        ]
        .spacing(10),
    );
    card("Save a copy".into(), body.into(), 520.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_numbers_are_grouped() {
        assert_eq!(group(7), "7");
        assert_eq!(group(1234), "1,234");
        assert_eq!(group(2345678), "2,345,678");
    }

    #[test]
    fn the_strip_scrolls_the_tile_shown_to_the_middle() {
        assert_eq!(centre_offset(0, 800.0), 0.0);
        assert_eq!(centre_offset(100, 800.0), 100.0 * (TILE + GAP) + TILE / 2.0 - 400.0);
    }
}
