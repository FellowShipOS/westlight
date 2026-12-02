# Westlight: image viewer and editor specification

**Draft specification, revision 3 · November 30, 2026**

Westlight is a lightweight desktop image viewer with the everyday editing tools needed to crop, straighten, mirror, resize, adjust, annotate and convert photos, plus optional smart erase and Ask AI. All viewing and editing, including smart erase with the local backend, must work offline without an account. Cloud AI is an explicit opt-in.

This revision records Chris's decisions of November 30, 2026. Those decisions **authorize planning, not implementation**. No code, packages, or image changes are authorized until Chris approves the Phase 0 outcome.

## Decisions recorded in this revision

| Topic | Decision |
| --- | --- |
| Home | Planned in the fellowship-desktop repository, built so it can later move into its own repository and keep its own version. Moved to its own repository, with its history, on 2026-12-02 (Chris): standalone is the default build, and FellowshipOS Desktop turns on the `fellowship` feature |
| AI | Both local and cloud backends; local is the default. Local inpainting makes smart erase work offline. Choose a model only after evaluating quality, licence, packaging, and performance on target hardware |
| Lossless edits | Lossless JPEG rotate and flip where possible. Any edit that needs recompression or trimming says so before saving |
| Saving | Save copy is the default; Replace original is included. A recoverable original is kept before every replacement, working with the planned Rewind service and also when Westlight runs standalone |
| Viewer actions | Move to trash, copy to clipboard, open with, set as wallpaper, and slideshow are in scope |
| Order | Match Strider's order. Use Strider's ordered list and selected image when launched from Strider; a defined fallback otherwise |
| AI output size | Every adapter's contract declares its sizing. Westlight defines crop, scaling, alignment, and compositing, and flags results that lost source detail |
| Metadata | Explicit per save path. EXIF and GPS are handled separately from orientation and colour profiles. Removing everything to simplify release one is not acceptable |
| Default viewer | Westlight replaces Ristretto only after a demonstrated feature coverage check (see "Replacing the current viewer") |
| Phase 2 choices (2026-11-30) | Photo details are written by Westlight's own Rust code (the original EXIF carried, orientation and size corrected, the stale thumbnail dropped, details or location removed on request), not exiv2, whose GPL licence would bind the binary. Save copy keeps the location by default, with a visible toggle. The standalone store keeps originals 30 days within 2 GB, both settings. Lossless JPEG rotate and flip use libturbojpeg, the engine jpegtran uses (Chris, after the trade-offs: proven on odd camera files, fast, one small Debian library). Lossy WebP uses Debian's libwebp (Chris, 2026-12-02), linked as the system library so Debian's security updates reach it |
| Panel additions | From Chris's mockup, **Light and color**, **Straighten**, **Annotate** and **Ask AI** join the plan (Chris, 2026-11-30). Annotate means marks and text on a picture, not a painting program; Ask AI goes through the system AI service |

# Progress

**Phase 1 (viewer foundation) was built on 2026-11-30**, at Chris's request,
before Phase 0's Ristretto check in the VM. On the `westlight/viewer` branch:

| Done | Where |
| --- | --- |
| `westlight-core`: picture types, folder listing in Strider's order (name, size, type, date; reversed; hidden files), decoding with orientation applied, size limits, animated GIF and WebP frames, SVG drawn with resvg | `crates/westlight-core` |
| Strider's natural name order moved into a shared crate, so the two can't drift | `crates/natural-order` |
| Strider's remembered sort for a folder read from its settings (rule 1), behind the `fellowship` feature; standalone builds use the default order | `crates/westlight/src/strider.rs` |
| The window: open a picture, a folder, or several pictures; previous, next, first, last; fit, 100%, zoom steps, Ctrl+wheel zoom, drag to pan; fullscreen; animation playback; status bar; damaged and unknown files give a message and navigation carries on; decoding off the window's thread with the neighbours decoded ahead | `crates/westlight` |
| Move to Trash (Delete), into the shared freedesktop Trash with Undo (Ctrl+Z); the Trash code moved out of Strider into a shared crate | `crates/freedesktop-trash` |
| Copy (Ctrl+C): the frame shown, as a PNG, through the compositor as Screenshot does | `crates/westlight/src/actions.rs` |
| Set as Wallpaper with Fill, Fit or Centre (arrows and Enter work): a copy kept with the person's own wallpapers, the desktop's choice saved, the desktop told to reload. A photo with an orientation tag, or a type the desktop can't draw, goes in as an upright PNG | `crates/westlight/src/actions.rs` |
| The look of Chris's mockup (2026-11-30): toolbar with Browse, previous and next, Fit as a gold pill, zoom percent, Edit, fullscreen and a ⋮ menu (Copy, Set as Wallpaper, Move to Trash, Open With, Slideshow, Properties); the Edit image panel (E); the picture in a margin with rounded corners; status bar with position, size, type and Save copy. Line icons drawn in the desktop's symbolic style. Browse opens the folder in the file manager | `crates/westlight/src/ui.rs` |
| Desktop file and app icon, a sun setting behind a ridge (neither installed in the image) | `crates/westlight/data` |
| Open With: the apps for the picture's type, default first, without Westlight itself or repeated names; Strider's app list moved into a shared crate | `crates/open-with`, `crates/westlight/src/panels.rs` |
| Slideshow (F5): fullscreen, Space pauses, + and − change the time (2 to 30 s), arrows go by hand, unreadable pictures are skipped with a notice, round again at the end, Esc stops | `crates/westlight/src/main.rs` |
| Filmstrip (T): thumbnails of the pictures near the one shown, from the shared freedesktop cache (Strider's thumbnailer moved into a shared crate, now turning photos upright), following the picture shown; only the tiles near it are drawn | `crates/freedesktop-thumbnails`, `crates/westlight/src/panels.rs` |
| Properties (⋮ or Alt+Enter): name, folder, type, pixel size, file size, modified, colour profile, and the photo's EXIF details (taken, camera, lens, exposure, location) | `crates/westlight-core/src/details.rs` |
| Colour profiles: an embedded profile is converted to sRGB for the screen; sRGB pictures are left alone | `crates/westlight-core/src/decode.rs` |
| The folder followed while open: looked at every two seconds; pictures added join in order, removed ones leave (the next takes the place of the one shown, with a notice), a changed one is read again | `crates/westlight/src/opening.rs` |
| Open dialog (Ctrl+O, the ⋮ menu, and a button in an empty window), through zenity as Settings does | `crates/westlight/src/main.rs` |
| The Strider handoff: before Strider opens a file it notes the files it shows, in its order and filter, in a private runtime file; Westlight started for one of them within 30 seconds goes through those pictures in that order | `crates/strider-view` |
| Notices go away by themselves (12 seconds when they offer Undo) | `crates/westlight/src/main.rs` |
| Unit tests (core, ordering, zoom, opening and following the folder, handoff note, colour conversion, keys) and a nested-session test of 31 steps (16 at the end of Phase 1) with screenshots, including Strider double-clicking a picture that opens in Westlight | `tests/westlight.sh` in fellowship-desktop, which needs the desktop's nested session |

Everything in the Edit panel, and Save copy and its menu, are on screen but
not built (Phase 2 onwards): they say so when chosen. Four of the panel's entries came from
the mockup rather than this spec (Light and color, Straighten, Annotate, Ask
AI); Chris added them to the plan the same day, and they are specified
below.

Phase 0's coverage check against Ristretto was done in the VM on
2026-11-30 (see "Coverage check"), and the viewer rows shown in Westlight
there. Left of Phase 1:

- Timing on the Dell (a 12 megapixel photo in under a second, a folder of
  10,000) and memory with a 48 megapixel photo.

Known limits of what is built: a Strider list with a search filter loses
pictures that are removed but doesn't gain new ones (Westlight can't know
the filter); the Open dialog needs zenity; built standalone (without the
`fellowship` feature), Copy and Set as Wallpaper are greyed out. Westlight
and its icon are not in the image, and Ristretto stays the default.

## Phase 2 (local editor), started 2026-11-30

| Done | Where |
| --- | --- |
| The edit model: operations on the upright full-size pixels (quarter turns, flips, crop, resize), Undo and Redo, the size after the edits, and whether only lossless edits are pending | `crates/westlight-core/src/edit.rs` |
| Rotate left and right (Shift+R, R), Flip left to right (H) and upside down (V), Resize (S: width and height, the shape kept by default, 25 to 200%, a word when enlarging) from the Edit panel; edits worked out off the window's thread and queued in order | `crates/westlight/src/main.rs`, `panels.rs` |
| Undo and Redo (Ctrl+Z, Ctrl+Shift+Z or Ctrl+Y, and the panel's buttons); the change count in the status bar ("lossless" waits for the libturbojpeg path, since saving encodes JPEGs again until then); a star in the title while there are changes | `crates/westlight/src/main.rs` |
| Leaving a picture with changes (next, previous, the filmstrip, Trash, Open, recent, Open With, slideshow, quitting, closing the window) asks first: Keep editing (Esc) or Discard changes (D). A file changed on disk under the edits keeps the edits and says so | `crates/westlight/src/main.rs` |
| SVG, TIFF and animated pictures can't be edited, and say why | `crates/westlight/src/main.rs` |
| Edits work on the picture's own colours (no conversion), keeping its colour profile; only the screen copy is converted | `crates/westlight-core/src/decode.rs` |
| Photo details on save, by our own code over kamadak-exif: orientation set to 1, sizes written, the thumbnail and maker notes dropped, details and location kept or removed separately | `crates/westlight-core/src/metadata.rs` |
| Save copy (Ctrl+S, the status bar, or "Save a copy…" on the Leave card): name (default "name (edited).ext"), folder, JPEG (quality), PNG or WebP (lossless, or lossy with a quality), Keep the photo details, Keep the location (shown with the place), a background for see-through parts when saving JPEG, a second press to replace an existing file; written whole (a hidden file synced, then moved into place), never over the original | `crates/westlight-core/src/save.rs`, `crates/westlight/src/panels.rs` |
| Lossless JPEG rotate and flip through libturbojpeg (built from the source bundled with the turbojpeg crate: the crate needs libturbojpeg 3.0, Debian trixie has 2.1.5): the orientation tag and the edits folded into one of the eight turns; exact, or trimmed by the partial blocks with the card saying how many columns or rows, or encoded again by choice; EXIF patched in place (orientation 1, sizes, the stale thumbnail let go) so maker notes and the colour profile stay; XMP and IPTC kept whole but for what goes stale (the XMP's orientation and sizes, the IPTC thumbnail); removing details or location swaps the EXIF and sorts XMP and IPTC as below. The status bar says "lossless" again | `crates/westlight-core/src/lossless.rs` |
| After a save the changes count as saved ("1 change · saved"), the title loses its star and leaving doesn't ask. The saved copy's edits are remembered, not their number, so Undo and a different edit, or a straighten replaced, count as unsaved again | `crates/westlight/src/main.rs` |
| Crop (C): the picture fitted with the kept rectangle clear and the rest shaded, a rule-of-thirds grid, eight handles; corners and edges drag, inside moves it, outside starts a new one, all kept inside the picture; Freeform, Original, Square, 4:3, 3:2 and 16:9 (turned to suit a portrait picture), held through every drag; the pixel size in the panel; Apply (Enter) or Cancel (Esc) | `crates/westlight/src/tools.rs` |
| Straighten (L): −45° to +45° by slider, typing, the panel's ±0.1° and ±1° buttons, or the arrows (Shift for 1°); drawing along a line makes it level or upright, whichever is nearer; the picture turned on screen with a grid, and what will be kept clear; the largest rectangle of the picture's shape by default, or of any shape; the size after shown before Apply; one bicubic resample from the pixels before the turn, on every processor; opened again right after a straighten, it starts from that angle and replaces it, so the pixels are turned once | `crates/westlight-core/src/straighten.rs`, `crates/westlight/src/tools.rs` |

| Replace original (the menu beside Save copy, or the Leave card) for JPEG, PNG and WebP with edits: checks the file is still the one opened (SHA-256 taken when editing began), that Westlight may write it and its folder, and that the store has room; keeps the original first (`capturing`), writes the new file whole with the original's permissions, reads it back (a replacement that can't be read puts the original back), then notes it `kept`. Same type, every detail, the location and the colour profile kept; JPEG turns and flips without loss as in Save copy. Enter confirms | `crates/westlight-core/src/recovery.rs`, `crates/westlight/src/main.rs` |
| The standalone store of originals: `$XDG_DATA_HOME/westlight/originals` (0700), each original and its version 1 record private (0600); put right on start after a crash (still the original: the record goes; replaced: kept); older originals let go after the days kept and to stay within the size, never the last of a picture unasked | `crates/westlight-core/src/recovery.rs` |
| Restore: from the notice after replacing (Restore, or Ctrl+Z straight after) and from Properties, which lists the originals kept; over the file when it is still what Westlight wrote (or gone), otherwise beside it as "name (original).ext" | `crates/westlight-core/src/recovery.rs`, `crates/westlight/src/panels.rs` |
| Preferences: keep originals 7 to 365 days (30) and up to 1 to 20 GB (2); what the store holds; the last originals of pictures past the days, removed only by a button pressed twice | `crates/westlight/src/settings.rs`, `panels.rs` |
| XMP and IPTC carried by our own code (quick-xml reads the packet): XMP from and into JPEG (APP1), PNG (`iTXt`, compressed too) and WebP (`XMP ` chunk, `VP8X` added when needed); IPTC from and into JPEG (Photoshop's APP13). Each field sorted as photo details, location (GPS and the named place), derived (orientation, sizes, thumbnails, face boxes, Google's motion photo and depth) or unrecognised (edit history, raw settings, other makers' fields), and kept by the save's two choices; derived always goes, unrecognised only on a lossless turn keeping everything; a kept field stays byte for byte. The save card names the place ("Keep the location (Oxford)") from the XMP or IPTC when there are no GPS coordinates, says camera- and app-specific fields go on a re-encode, and that IPTC only goes into a JPEG when there's no XMP beside it. A picture with no details at all now says so instead of "Reading the photo details…" | `crates/westlight-core/src/xmp.rs`, `iptc.rs`, `packets.rs`, `metadata.rs` |
| A full disk, tested on a real one: each test runs again in a private namespace with a small tmpfs (`unshare --user --mount`, no root), filled until writes fail. Save copy over a file and as a new one, Replace original, and Restore each fail saying there isn't room, leave the file as it was and nothing half-written beside it; a replacement that fails keeps nothing in the store; a full store disk refuses before the picture is touched; with room again the same action goes through. Where namespaces are refused the tests say "skipped" (`WESTLIGHT_NEED_SMALL_DISK=1` makes that a failure). Fixed on the way: the store's part-written files are removed when a write fails, and a replacement whose note can't be brought up to date is reported as done (it is; the next start notes it, as after a crash) | `crates/westlight-core/src/smalldisk.rs`, `save.rs`, `recovery.rs` |
| Lossy WebP through the system's libwebp (Debian `libwebp7`; three functions of its simple API declared in Westlight, linked by the run-time name so building needs no `libwebp-dev`). Choosing WebP on the save card shows "Stored: Lossless (every pixel kept) / Lossy (smaller)" and, for lossy, the quality slider. The choice follows the original: lossy for a JPEG or a lossy WebP, lossless otherwise; Replace original keeps a WebP stored the way it was. See-through parts, the colour profile, EXIF and XMP are kept, in the order the WebP container sets (`VP8X`, `ICCP`, `ALPH`, `VP8 `, `EXIF`, `XMP `). A picture over 16383 pixels on a side is refused with the reason | `crates/westlight-core/src/webp.rs`, `packets.rs`, `save.rs`, `crates/westlight/src/panels.rs` |

Next in Phase 2: the Rewind provider when the service's client is ready.

How XMP and IPTC were read into the metadata rules (Chris confirmed,
2026-12-01): "Location" is the named place as well as the coordinates
(Photoshop's and IPTC's City, State and Country, IPTC's Location fields),
so removing the location leaves no town behind. XMP fields Westlight
doesn't recognise go with the maker notes: kept only on a lossless turn
that keeps everything, since they can hold anything (DJI drones write
their position there). Face and region boxes always go: their places are
the original picture's. IPTC goes only into JPEG; PNG and WebP keep the
same details through the XMP that tools write beside it.

How "never deleting the most recent original of a file without warning"
was read (Chris confirmed, 2026-12-01): an original that is the newest of its
picture is never removed by age or size; once past the days kept it is
counted in Preferences ("kept past 30 days until you remove them") and goes
only by a button pressed twice. When only such originals fill the store,
Replace original says the store is full and points to Preferences.

Known limits of Crop and Straighten: a straighten is replaced only when it is
the last edit; one made before a crop or resize is followed by a second turn
rather than reworked, since the later edits were measured on it. While a
tool is open the picture stays fitted (no zoom). The straighten preview is
the picture turned on screen at up to 2000 pixels a side; the saved result
comes from the full-size pixels.

# Product goals

A user should be able to open a photo, make a small edit, and save it (as a copy or over the original, with a way back) without learning a painting application or importing a photo library.

Westlight should:

- Open files and browse neighbouring images in the same order Strider shows them.
- Make crop, rotate, straighten, mirror, resize, light and colour, and format conversion easy to find.
- Let a person mark up a picture (arrows, shapes, text) without a drawing program.
- Never lose an original: copies by default; replacement keeps a recoverable original.
- Offer smart erase in the same editing workflow, working offline by default.
- Answer questions about a picture (Ask AI) through the system AI service, local by default, without changing anything.
- Keep cloud AI configuration out of ordinary viewing and editing.

Success means common edits take only a few clear actions and the app stays fully useful with networking disabled.

# Scope and release boundaries

| Release | Included |
| --- | --- |
| First usable release (viewer + local editor) | Folder browsing in Strider order, viewing, zoom, fullscreen, slideshow, filmstrip; trash, copy, open with, wallpaper; crop, rotate, straighten, flip, resize; lossless JPEG rotate and flip; export; Save copy and Replace original with recovery; undo and redo; defined metadata handling |
| Adjust and annotate release | Light and color; Annotate |
| Smart erase release | Brush selection, local inpainting backend (default), optional cloud backend, progress and cancellation, before and after comparison, accept or discard |
| Ask AI | Describe the picture, read its text, answer questions, through the system AI service; released when that service's phase 1 is |
| Later candidates | Batch conversion, more input and output formats, automatic straighten and automatic light, background removal, redaction (blurring or pixelating an area), keeping annotations editable after saving |

Westlight does not include a photo catalogue, facial recognition, cloud synchronization, RAW development, free painting (brushes, fills, clone tools), layers beyond annotation marks, video editing, or unrestricted AI image generation.

# Primary workflows

## View and browse

Open an image from Strider, an Open dialog, another app, or drag and drop. Fit the photo to the window. Previous and next follow the order defined in "Navigation order". Provide zoom, pan, actual size, fullscreen, slideshow, and an optional filmstrip.

## Everyday viewer actions

| Action | Behaviour |
| --- | --- |
| Move to trash | Uses the freedesktop Trash, the same one Strider uses, so Strider's Trash can restore it. Moves to the next image. Never deletes permanently from Westlight. With unsaved edits, ask first |
| Copy to clipboard | Copies the current image as displayed after applied edits (PNG data) and also offers the file. Wayland clipboard through the Fellowship session |
| Open with | Lists installed apps that accept the image type, as Strider's Open With does. Unsaved edits prompt first, since the other app sees only the file on disk |
| Set as wallpaper | Writes through the desktop's wallpaper setting (`fellowship-theme` wallpaper choice), which copies the picture into the person's wallpaper folder, with Fill, Fit, and Centre. Standalone on another desktop: hide the action, or use a documented desktop-specific method |
| Slideshow | Fullscreen, adjustable interval, pause, previous and next; follows the same order; skips files that cannot be opened and says so |

## Make a basic edit

Choose a tool, adjust its controls on the photo, and apply or cancel. Applying adds one undo step. Leaving an image with unsaved changes offers Save copy, Replace original, Discard, or Cancel.

## Save

- **Save copy** (default): choose destination, format, and options; show final dimensions and what metadata the copy will keep. Never changes the source.
- **Replace original**: shows what will happen to the file (lossless or recompressed, metadata kept or changed), stores a recoverable original first, then replaces. Offered only when the source is writable and still matches what was opened.

## Remove an object

Brush over an unwanted object, choose Erase, and review the candidate. Accept adds the edit to history; Discard leaves the working image unchanged. AI failure never interrupts local editing.

# Interface

A single main window with a central canvas, a compact toolbar, and controls shown only for the active tool.

| Area | Contents |
| --- | --- |
| Toolbar | Browse, previous and next; Fit (a gold pill while fitted), zoom out, zoom percent, zoom in; Edit (gold while the panel is open), fullscreen, and a ⋮ menu with Copy, Set as Wallpaper, Move to Trash, Open With, Slideshow, Properties (Chris's mockup, 2026-11-30) |
| Edit image panel | Transform: Rotate left, Rotate right, Flip, Crop, Resize. Adjust: Light and color, Straighten. Tools: Smart erase, Annotate, Ask AI (with a badge saying Local or Cloud). Undo and Redo at its foot. A chosen tool shows its settings in the panel with Apply and Cancel |
| Image canvas | Photo, crop handles, straighten grid and line, annotation marks, or erase selection overlay |
| Status area | Position in list (for example 12 of 340), pixel dimensions, type, the change count ("No changes"), a lossless indicator when only lossless edits are pending, and Save copy with a menu holding Replace original |
| Optional filmstrip | Neighbouring images, loaded incrementally |

Smart erase is always visible. With no backend usable, it says why (for example, the local model is not installed) and how to fix it, following the desktop's "show everything, hide nothing" rule. No setup is required on first launch.

Keyboard access, visible focus, labelled controls, adjustable brush size, and readable high contrast overlays are required. Arrow keys navigate when the canvas has focus and no active tool uses them. Escape cancels the active tool, then leaves slideshow or fullscreen. Familiar shortcuts for Open, Undo, Redo, Save copy, Copy, and Delete (to trash).

Westlight follows the Fellowship app look (theme colours, fonts, title bar conventions) when running in FellowshipOS, and falls back to a neutral built-in theme standalone.

# Navigation order

## Launched from Strider

Strider passes the ordered list of images it is showing and the selected image, through a small versioned handoff (for example, a list file in the runtime directory referenced on the command line, or a D-Bus call; Phase 0 chooses). The list reflects Strider's view at launch: its sort key, direction, hidden-file setting, and any search filter. Westlight keeps that order for the session. Files added to the folder later are appended at the position the same sort rules would give them; removed files are dropped from the list.

## Opened independently

When opened from another app, the command line, or a dialog:

1. If Strider has a remembered sort for that folder, use it (sort key and direction from Strider's saved folder preferences, read through a shared, versioned reader).
2. Otherwise use Strider's default: name order, natural number order ("file2" before "file10"), case ignored, a leading dot ignored, ascending.
3. Hidden files are excluded unless the opened file is itself hidden.
4. Only supported image types are in the list; unsupported files are skipped silently in navigation.
5. When several files are passed on the command line, only those files are listed, in the order given.

The natural-order comparison is shared code, not a copy, so the two apps cannot drift. Standalone, Westlight carries the same algorithm and uses rule 2.

# Local editing requirements

| Tool | Required behaviour |
| --- | --- |
| Crop | Draggable corners and edges; freeform, original ratio, square, 4:3, 3:2, and 16:9 presets; pixel dimension feedback |
| Rotate | Left or right in 90 degree steps |
| Flip | Horizontal mirror and vertical flip |
| Resize | Width and height in pixels, linked aspect ratio by default, percentage scaling, a clear sign when enlarging |
| Export | Format, destination, and JPEG or WebP quality where applicable |
| Undo and redo | Reverse applied edits, including accepted erase edits, without reloading the source |

Orientation metadata is applied before display or crop coordinates are calculated. Edits use full resolution data or a reproducible operation sequence. Image transforms are separate from display zoom and pan. Export encodes once from the working representation.

If the output format cannot store transparency, offer a background colour before export. Never silently flatten transparency or stretch an image while aspect ratio is locked.

## Lossless JPEG rotate and flip

When the only pending edits on a JPEG are 90 degree rotations and flips, saving uses a lossless DCT-domain transform (the libjpeg-turbo transform approach) instead of decoding and re-encoding. This applies to both Save copy (same format) and Replace original.

- **Perfect:** dimensions are multiples of the JPEG block size (8 or 16 pixels, depending on chroma subsampling), so the transform is exact.
- **Needs trimming:** otherwise, a lossless transform must drop the partial edge blocks, losing up to 15 pixels on one or two edges. Before saving, Westlight says exactly how many pixels will be trimmed from which edges and offers: Trim (lossless), Recompress (keeps every pixel, slight quality loss), or Cancel.
- **Needs recompression:** any other edit (crop to an arbitrary rectangle, straighten, resize, light and color, annotate, erase), format conversion, or a progressive or unusual JPEG the transform cannot handle. The save dialog states "This will re-encode the image" and shows the quality setting.
- Lossless crop to block boundaries is a later candidate, not release one.

The status area shows a lossless indicator while only lossless edits are pending, so the user knows before opening the save dialog. Orientation after a lossless transform is normalized (tag set to 1) and the embedded thumbnail regenerated or removed.

## Straighten

Turns the picture by a small angle so a horizon or an upright is level.

- Angle from −45° to +45°, set with a slider in 0.1° steps, by typing it, or with the arrow keys (0.1°; with Shift, 1°).
- **Draw along a line:** drag along something that should be level or upright; Westlight sets the angle that makes it so (whichever of level or upright is nearer).
- A grid is drawn over the picture while the tool is open.
- **Crop:** by default the result is cropped to the largest rectangle inside the turned picture that keeps the original aspect ratio, so no empty corners appear; a choice keeps the largest rectangle of any shape. The resulting pixel size is shown before Apply.
- Resampling is high quality (Lanczos or bicubic, chosen in Phase 0) from the full-resolution operation sequence, once, not compounded on repeated adjustment: changing the angle again replaces the earlier straighten step rather than stacking a second one.
- In the operation order, straighten comes before crop, so a later crop is drawn on the straightened picture.
- Always re-encodes when saved; the lossless indicator goes off.

## Light and color

One adjustment step with six controls, each a slider centred on zero with a reset on double-click, and Reset all:

| Control | Effect |
| --- | --- |
| Exposure | Overall brightness, in stops, applied in linear light |
| Contrast | Spread of tones about the middle |
| Highlights | Brings bright areas down or up without moving the rest much |
| Shadows | Lifts or deepens dark areas without moving the rest much |
| Saturation | Colour strength, protecting skin tones and already strong colours from clipping |
| Warmth | Cooler (blue) to warmer (amber) white balance |

- A small brightness histogram is shown above the sliders.
- **Before and after:** holding a compare button (or the backslash key) shows the picture without this adjustment, at the same zoom and position.
- The preview updates live on the reduced display copy; Apply computes at full resolution off the window's thread and adds one undo step. Reopening Light and color while it is the last step edits the same values instead of stacking another adjustment.
- Arithmetic is floating point (at least 16 bits a channel) and rounded once at export, so gradients don't band.
- Colour profiles: adjustments run in the working colour space Phase 0 chooses for colour handling; a picture whose profile Westlight can't work in says, before Apply, that it will be converted.
- All sliders at zero leaves every pixel unchanged.
- Automatic light and colour is a later candidate.

## Annotate

Marks and words on a picture: what a person needs to point something out, not a painting program.

- **Marks:** arrow, line, rectangle, ellipse, freehand pen, highlighter (wide and see-through), and text.
- **Style:** eight colours chosen to read on light and dark photos plus a custom colour; three stroke widths; text in three sizes in the desktop's interface font, with an optional backing box for legibility.
- Each mark stays an object while Annotate is open: select it to move, resize, recolour or delete it (Delete key); arrows move it, Shift moves further. Undo and Redo inside the tool step through marks.
- **Done** draws the marks into the picture as one undo step; Cancel discards them. Sizes are kept in picture pixels, chosen to look the size they were drawn at the zoom used, so they come out the same at full resolution.
- Marks are drawn antialiased from the full-resolution sequence at export.
- Annotations are not kept editable after saving in this version (no sidecar or project file); keeping them editable is a later candidate.
- The highlighter is not redaction: it is see-through. Hiding something properly (blur or pixelate) is a later candidate, and the tool doesn't suggest otherwise.

# Formats

Required input: JPEG, PNG, WebP, BMP, and GIF (static; animated GIF and WebP play in the viewer but cannot be edited in release one, and Westlight never silently exports one frame). Required output: JPEG, PNG, WebP (lossy and lossless).

Viewing TIFF and SVG is required before Westlight can replace Ristretto, because the desktop currently opens both in Ristretto. Editing them may stay deferred: Westlight shows them, offers Save copy to a supported format, and explains that editing in the original format is not available.

HEIC, AVIF, and camera RAW stay deferred pending codec, licence, and behaviour review. Unsupported files show a useful message and navigation continues.

# Metadata

Metadata falls into four separately handled categories:

| Category | Contents | Rule |
| --- | --- | --- |
| Orientation | EXIF orientation tag | Always applied on open. Every save writes upright pixels with orientation 1, so no viewer rotates it twice |
| Colour profile | Embedded ICC profile | Interpreted on open. Kept on every save to a format that can hold it (JPEG, PNG, WebP). Never removed by privacy options, so removing location never changes appearance |
| Descriptive EXIF/XMP/IPTC | Camera, lens, exposure, date taken, author, copyright, description, keywords | Kept or removed as one choice ("Keep photo details") |
| Location | GPS fields in EXIF, location fields in XMP | Its own choice ("Keep location"), independent of photo details |
| Derived data | Embedded thumbnail, stale dimensions | Always regenerated or removed so they match the saved image |

Maker notes and unrecognized fields are kept only on lossless transforms, where the original bytes are carried; on re-encode they are dropped and the save dialog says "some camera-specific fields will not be kept".

## What each save path does

| Save path | Pixels | Photo details | Location | Colour profile |
| --- | --- | --- | --- | --- |
| Save copy, same format | Lossless if eligible, else re-encoded | Kept by default; toggle | Kept by default; toggle | Kept |
| Save copy, converting format | Re-encoded | Kept where the format supports the fields; toggle | Kept by default; toggle | Kept |
| Replace original, lossless | Lossless transform | Kept | Kept | Kept |
| Replace original, re-encoded | Re-encoded | Kept | Kept | Kept |
| Remove metadata (explicit action) | As above | Removed | Removed | Kept |
| Cloud AI request copy | Region only (see AI contract) | Removed | Removed | Converted to sRGB, profile not sent |
| Local AI request | Region only, in memory | Not used | Not used | Converted to the model's working space |
| Copy to clipboard | Pixels only | Not included | Not included | Converted to sRGB |

Replace original never removes metadata implicitly; removing details from the original is a separate, explicit Remove metadata action with its own confirmation.

The toggles in the save dialog show the default state, and the dialog lists the fields found (for example "Location: 51.75, −1.26"). Location defaults to kept on Save copy (Chris, 2026-11-30).

The set of supported fields is defined and tested before release. Westlight does not promise byte-for-byte metadata preservation except on lossless transforms.

# Smart erase

## Behaviour

The user paints a selection with add and subtract brushes, revises or clears it, then explicitly submits. No photo is processed or sent merely because it was opened.

The request uses the current edited image, its mask, and the image revision. If the user keeps editing or changes images while it runs, the result stays tied to its revision and never overwrites newer work.

States: Ready, Preparing, Uploading (cloud only), Processing, Candidate ready, Failed, Cancelled. Cancel stops local work and discards late results; remote cancellation and charges depend on the provider.

Before acceptance: before and after at the same zoom and position; Accept, Discard, and explicit Try again; source untouched; returned image validated; a detail-loss notice where applicable (see below).

## Backends

| Backend | Role | Requirements |
| --- | --- | --- |
| Local inpainting | Default; works offline | Installed as a separate optional package so the base viewer stays small; runs on CPU, uses GPU when available |
| Local generative (optional) | Higher quality for hard scenes, if hardware allows | Only offered when the machine meets its documented requirements |
| Cloud | Opt-in | Explicit disclosure before upload; credentials in the OS credential store or the system AI service |

No automatic fallback from local to cloud, ever. If the local backend fails, Westlight says so and offers Try again; switching to cloud is a separate deliberate choice.

## Local model evaluation (before choosing)

Candidates to evaluate, with nothing chosen yet:

- LaMa family (Fourier convolution inpainting; Big-LaMa weights)
- MI-GAN (small, built for mobile-class hardware)
- Other inpainting models found during evaluation; any with non-commercial licences are recorded and excluded
- Qwen-Image-Edit or similar as the optional local generative backend

Each candidate is scored on:

| Criterion | Measured as |
| --- | --- |
| Quality | Human review on a fixed photo set: textured backgrounds, faces near the selection, shadows, thin objects, text, large photos; plus unintended change outside the mask |
| Licence | Code licence and weights licence, separately; redistribution allowed in a Debian package; attribution needs |
| Packaging | Runtime (ONNX Runtime or similar from Rust), weights size, whether it fits the apt feed, Debian availability of the runtime |
| Performance | Time and peak memory for 1, 12, and 48 megapixel photos with small and large masks, on the reference Dell (CPU only) and one machine with a GPU |

The evaluation report is a Phase 4 deliverable and Chris chooses from it.

## Relationship to the system AI service

The FellowshipOS system AI plan says AI configuration and credentials are not duplicated across apps. So:

- In FellowshipOS with the system AI service installed, Westlight's cloud backend uses the service's connection, provider choice, disclosure settings, and Component switch. Westlight does not store its own cloud key.
- Standalone, Westlight has its own minimal cloud settings, with the key in the OS credential store.
- The local inpainting backend runs in-process or in a Westlight worker in both cases; it needs no service and no permission grants because it touches only in-memory pixels Westlight already has.
- Ask AI (below) goes through the system AI service only; Westlight has no model, key or provider setting of its own for it.

# Ask AI

Questions about the picture shown: describe it, read the text in it, or ask anything about it. This is the system AI plan's first Westlight feature (its "Westlight: start with describing a selected image, extracting visible text, and answering questions about it").

## Behaviour

- Ask AI opens in the Edit image panel: suggested questions ("Describe this picture", "Read the text in it") and a box for a question of one's own. Answers are text, selectable and copyable; text read from the picture has its own Copy.
- **Read-only:** Ask AI never changes the picture, the file, or anything else. Nothing it answers can start an edit in this version.
- The badge beside Ask AI says where answers come from: **Local**, or **Cloud** with the provider's name, from the system AI service's connection.
- The conversation belongs to the picture shown. Moving to another picture or closing Westlight clears it; nothing is saved.
- Cancel stops a question; a late answer to a cancelled or earlier picture is dropped.

## What is sent

- The picture as shown, with applied edits, scaled down to the provider's limit, as sRGB pixels with no metadata at all (no location, camera, or dates), and the question.
- **Local provider:** nothing leaves the machine.
- **Cloud provider:** the system AI service's disclosure rule applies. Before the first question about a picture, Westlight says the picture will be uploaded and to whom, and waits for a yes. The state shows Uploading while it goes.
- Local failure never falls back to cloud.

## When it can't

Following "show everything", the Ask AI entry is always shown and explains itself when it can't work: the system AI service isn't installed (standalone, or not set up), it is switched off for Westlight in System Manager, the chosen model can't take pictures, or the service is busy or unreachable. Each message says what would fix it.

## Trust

Text in a picture is untrusted input; since Ask AI is read-only, it can at worst produce a wrong answer, never an action. Answers are shown as the model's words, not as facts Westlight checked.

# AI backend contract

One adapter interface; the editor does not depend on any one provider.

## What every adapter declares

- Supported operations (erase now; others later)
- Accepted input formats and maximum input dimensions and bytes
- Mask convention (which value means "replace", soft or binary, same size as image or not)
- **Output sizing:** whether output matches input size exactly, or is one of a fixed set of sizes, or follows another rule; maximum output dimensions
- Whether it may alter pixels outside the mask
- Remote cancellation support, usage or cost reporting, and whether requests are billable
- Local or remote, and the destination host for remote adapters

## How Westlight builds a request

1. **Region:** take the mask's bounding box, expand it by a context margin (starting proposal: 50% of the box size, at least 64 pixels each side; tuned in evaluation), and clamp it to the image.
2. **Shape:** if the adapter only accepts certain aspect ratios or sizes, grow the region (never shrink it) to the nearest accepted aspect ratio, still within the image. If the image is smaller than the shape needed, pad with edge pixels and record the padding.
3. **Scale:** if the region is larger than the adapter's maximum, scale it down to fit, preserving aspect ratio. Record the scale factor. Scale the mask with it, using nearest-neighbour for binary masks.
4. **Send:** region pixels (sRGB, metadata removed for cloud), the mask, the instruction, a request ID, and the source revision.

## How Westlight handles the result

1. **Validate:** decodes, expected dimensions per the adapter's declared sizing, no unexpected rotation. Otherwise reject with an actionable message.
2. **Scale back:** resize the result to the region's original size with a high-quality filter; remove padding.
3. **Align:** compare result and original pixels outside the mask. If they differ beyond a tolerance, estimate a small shift; if a shift cannot be found within a few pixels, reject the result as misaligned rather than composite it.
4. **Composite:** blend the result into the working image using the mask, feathered by a few pixels inside the mask edge. Pixels outside the feathered mask are the original working pixels exactly, whatever the provider did to them.
5. **Colour match:** if the result's tone is shifted relative to the surroundings, apply a correction derived from the unmasked context ring, limited to the masked area. Whether this is needed is decided in evaluation.

## Detail loss

A result **cannot retain source detail** when the region was scaled down in step 3. In that case the candidate review shows a notice such as "The replaced area is at 40% of the photo's resolution and may look softer", with the scale factor. The same notice appears when an adapter's declared output is smaller than its input. Westlight never presents a downscaled result as full detail.

Local inpainting adapters should run at full region resolution where memory allows, so the notice is mainly a cloud concern; the evaluation records each local model's practical resolution limit.

## Errors and retries

Authentication, rate limit, network, validation, and provider failures become actionable messages. A potentially billable request is never retried automatically after an ambiguous timeout; Westlight offers a deliberate retry and says the earlier one may still have completed.

# Saving and recovery

## General rules

Writes go to a temporary file in the destination folder, are finished and synced, then atomically renamed over the destination where the filesystem supports it. Permission errors, a full disk, interrupted writes, and encoder failures leave the source and any existing destination intact. A cancelled save does not mark the document saved. If the source changes or disappears while open, Westlight says so before any action that could replace it.

## Replace original

1. Check the source is unchanged since it was opened (size, modification time, and a content hash for files under a size limit; for larger files, size and time plus a partial hash).
2. **Preserve a recoverable original first**, using the recovery provider below. If that fails, nothing is written.
3. Write the replacement as above, keeping the original's permissions and, where possible, ownership and timestamps policy (modification time becomes now).
4. Verify the new file decodes, then record the outcome.
5. Westlight shows "Original kept — Restore" for this file, and Properties lists available originals.

## Recovery providers

Westlight talks to recovery through one internal interface with two implementations:

- **Rewind (FellowshipOS, when the service exists):** Westlight asks the Rewind service to capture the file before writing, following its write protocol (capture, durable journal, then mutate). The replacement appears in System Manager's Activity and Rewind as a Westlight task. Rewind's conflict rules apply on restore.
- **Westlight's own store (standalone, or Rewind absent):** the original file is copied, not moved, into `$XDG_DATA_HOME/westlight/originals/`, with a small record (original path, time, hashes of before and after, file permissions). Restore puts it back, checking first that the current file is still the one Westlight wrote; if not, it restores beside it instead of overwriting.

The standalone record format is documented and versioned so Rewind can import it later (version 1 is described at the top of `crates/westlight-core/src/recovery.rs`: format, version, id, app, path, file, captured, state `capturing` or `kept`, before and after as size and SHA-256, mode, modified), and the two never both capture the same replacement. Retention for the standalone store (Chris, 2026-11-30): keep originals for 30 days and within 2 GB, never deleting the most recent original of a file without warning; both are settings. The most recent original of a picture is never removed by age or size; past the days kept it is listed in Preferences and removed only by a button pressed twice (Chris, 2026-12-01). If the store is full or the disk lacks space for the copy, Replace original is unavailable and says why.

Recovery copies are private (mode 0600, directory 0700). They are not backups: losing the disk loses them, and the dialog does not claim otherwise.

## Crash recovery

Recovering unsaved working edits after a crash is a later candidate. Release one must say that unsaved edits may not survive a crash. Replacements in progress at a crash are reconciled on next start: either the original is intact, or the replacement completed and the recovery copy exists.

# Architecture

## In fellowship-desktop now, standalone later

Westlight is planned as crates in the fellowship-desktop workspace, structured so it can move to its own repository without rewriting:

| Crate | Contents | May depend on |
| --- | --- | --- |
| `westlight-core` | Document and history model, operations, decode and encode, lossless JPEG, metadata, navigation ordering, recovery interface and standalone store, AI adapter interface and request/composite logic | No UI toolkit, no Fellowship crates |
| `westlight-ai-*` | One crate per backend (local inpainting, cloud providers); each optional | `westlight-core` |
| `westlight` | The iced application | `westlight-core`; Fellowship integration behind a `fellowship` feature |

Fellowship integration points behind the feature flag: theme and app look (`fellowship-theme`), wallpaper choice (`fellowship-theme::wallpaper`), Strider handoff and folder sort preferences, the shared freedesktop Trash code, the Rewind client, and the system AI client. Built without the feature, Westlight uses a neutral theme, the standalone recovery store, its own Trash implementation of the same spec, and its own AI settings.

Code Strider and Westlight must share (Trash, natural order, the folder sort preference reader, the Open With app list) moves from `fellowship-files` into a small shared crate, rather than being copied. That move is part of Phase 1.

Westlight has its own version number from the start (independent of the desktop's `VERSION`), its own changelog section, and its own Debian package, so a later repository split changes where it is built, not how it is released.

## Runtime structure

The document model owns the source reference, normalized dimensions and colour information, edit history, current revision, unsaved state, recovery state, and AI candidates. Rendering uses a reduced preview where needed; export uses full resolution.

Decoding, thumbnails, export, lossless transforms, and AI work run off the UI thread and are tagged with image and revision so stale jobs cannot replace the current view. Thumbnail cache and undo memory are bounded, using operation history or temporary backing files rather than unlimited full-resolution buffers.

API keys are never in source, logs, exported metadata, or plain config. Cloud requests disclose the upload first, strip metadata, and keep only temporary data, removed after completion or failure.

# Performance and reliability targets

Proposed targets, measured on the reference machine (the small Dell, CPU only) and a fixed fixture set:

- A typical 12 megapixel JPEG reaches an interactive fitted view within one second of opening, app already running.
- Zoom, pan, and selection stay responsive during decoding, saving, and AI work.
- A folder of 10,000 entries does not decode every photo before the first one opens.
- A 48 megapixel photo can be cropped, resized, and exported without exhausting memory.
- Lossless rotate of a 12 megapixel JPEG completes within one second.
- Local smart erase on a 12 megapixel photo with a typical selection: target set after model evaluation.
- Oversized or damaged images fail gracefully, with pixel and allocation limits checked before large allocations.

Record the Dell's exact model, CPU, memory, and storage, cold and warm conditions, and measured results before accepting these.

# Replacing the current viewer

## The current viewer

FellowshipOS Desktop currently ships **Ristretto** (Xfce, GTK 3) as the image viewer. The checked image, FellowshipOS Desktop 0.4.3, has Ristretto 0.13.3 (Debian trixie); `image/desktop/fellowship-mimeapps.list` opens PNG, JPEG, GIF, WebP, BMP, TIFF, and SVG in it.

## Coverage check (done 2026-11-30)

Checked in a VM booted from `fellowshipos-desktop-amd64-0.4.3.hybrid.iso` (the newest Desktop ISO built; live session, virtio GPU), with nine test pictures: JPEG (with camera, exposure and GPS EXIF), PNG, WebP, BMP, TIFF, an animated GIF, SVG, a JPEG stored sideways with an orientation tag, and a plain JPEG. Ristretto was driven by keyboard and screenshots, its menus and Preferences photographed, and files checked from a shell; then Westlight (built for trixie, same session) was put through the same rows. The 0.4.3 image is older than current desktop work, which matters for two rows (marked).

| Feature | Ristretto 0.13.3 (seen in the VM) | Westlight (seen in the VM) |
| --- | --- | --- |
| JPEG, PNG, BMP, TIFF | Open | Open |
| **WebP** | **Not opened**: left out of the folder (counted 8 of 9 files), though the default-apps list sends WebP to it | Opens |
| SVG | Opens | Opens, reporting the drawing's own size |
| Animated GIF | Plays | Plays |
| Orientation tag | Shown upright (status bar gives the stored size) | Shown upright, upright size |
| Previous and next | Name order; **wraps** from last to first (a preference, on) | Strider's order (or Strider's list); stops at the ends |
| Sort by | File name, type, date (its own setting) | Follows Strider |
| Thumbnail bar | Yes (no thumbnails in 0.4.3: no thumbnailer in that image) | Filmstrip (T) with thumbnails |
| Zoom fit, 100%, in, out | Toolbar | Toolbar and keys |
| Fullscreen | F11 | F11, F, double-click |
| Slideshow | F5, **in the window**; time set in Preferences (5 s) | F5, fullscreen; time changed with + and − while playing |
| Rotate and flip | **View only**: the file is unchanged and nothing offers to save; remembered while open | Not yet (Phase 2: saved, lossless where possible) |
| Save copy | Yes | Not yet (Phase 2) |
| Delete | Asks, then the freedesktop Trash | The same Trash, no question, with Undo |
| Open with | Yes ("Open With Other Application…" only in this image) | The apps for the type, default marked |
| Set as wallpaper | Asks None, Xfce or GNOME, then Xfce's dialog; **the Fellowship desktop doesn't change** and no Fellowship setting is written | Saves the desktop's wallpaper choice (seen on current code in the nested test; the 0.4.3 desktop predates that setting) |
| Copy to clipboard | Menu entry; contents not checked (no clipboard tool in the image) | Works on current code (nested test: PNG on the clipboard); on 0.4.3 the desktop is too old and Westlight says to log out and back in |
| Properties | Hands over to the file manager's Properties (Nemo in 0.4.3): name with **rename**, type, size, dates, **permissions**, Open With | Its own card: file, size, colour profile, and EXIF (taken, camera, exposure, location) |
| **Print** | **Yes** (GTK print dialog) | No (Chris: not needed for the replacement) |
| Recently used, Clear private data | Yes | Since built: Recently Opened, with Clear the list |
| Preferences | Background colour, smoothing, quality limit; fullscreen clock; **pointer hidden after 1 s in fullscreen**; slideshow time; invert wheel zoom; open maximized; wrap around; wallpaper method | Since built: wrap around, pointer hiding, fullscreen clock, reversed wheel zoom, background, slideshow time |
| Escape | **Closes the app** when not fullscreen | Closes menus, cards and fullscreen; never the app (Ctrl+W, Ctrl+Q) |
| Keyboard for every action | Menu bar with F10 | F10 opens the ⋮ menu, arrows and Enter (added during this check) |

### Found and fixed during the check

- **Trash on a live system:** the shared Trash code (Strider's, now also Westlight's) compared a file's device with the home Trash's. On an overlay filesystem a file can report its layer's device while folders report the overlay's, so items were trashed into a `.Trash-1000` folder beside them instead of the home Trash. It now asks the folder holding the item; checked in the VM. Strider had the same fault.
- **Keyboard access:** Westlight's ⋮ menu had no keyboard route, so Set as Wallpaper and Open With needed a mouse. F10 (or the Menu key) now opens it.

### Chris's picks (2026-11-30), now built

Of the gaps the check found, Chris chose these for Westlight before it
replaces Ristretto, and they are built and in the nested-session test:

- **Wrap around:** Next on the last picture goes to the first, and back; on
  by default, as in Ristretto, and a preference.
- **The pointer hides** in fullscreen (and the slideshow) after two seconds
  of keeping still; a preference, on by default.
- **Rename and permissions** in Properties: the name can be changed in place
  (never over another file, and keeping a picture's ending), and Owner, Group
  and Others can each be set to None, Read, or Read and change; only the
  file's owner can change them.
- **Recently opened** pictures (the last 12, newest first, private to the
  person) in the ⋮ menu, with Clear the list.
- **Preferences** in the ⋮ menu: wrap around, hiding the pointer, a clock in
  fullscreen, reversed Ctrl+wheel zoom, the background (theme, black, grey,
  white) and the slideshow time, kept in `~/.config/westlight/settings`.

Left out by Chris's choice: **Print**, and **Escape closing the window**
(Escape keeps backing out of menus, cards and fullscreen).

Neither viewer was timed on the Dell; that is still owed. Westlight needs a desktop at least as new as the wallpaper setting and the compositor's copy request, which a package dependency should state when Westlight is packaged.

Replacement also requires: no regression in startup time against Ristretto on the Dell; the Fellowship app look; keyboard access parity. When all rows are covered, the replacement is a separate change in fellowship-desktop (package list, mimeapps list, app ID matching) brought to Chris for approval.

# Acceptance criteria

| Scenario | Required result |
| --- | --- |
| Offline first launch | Open, browse, crop, straighten, flip, resize, light and color, annotate, export, and local smart erase (with the local package installed) work without login or networking |
| Strider order | Launched from Strider in each sort mode and direction, next and previous match Strider's view exactly; with a search filter, only the filtered images |
| Independent order | Opened from the command line, order matches Strider's remembered sort or its default natural order |
| Orientation | Rotated EXIF fixtures display correctly and save upright with orientation 1 |
| Lossless rotate | Block-aligned JPEG rotated and flipped is lossless (decoded pixels identical to a reference rotation); non-aligned fixtures show the trim notice with correct pixel counts |
| Combined edits | Crop, mirror, resize, undo, redo, and save produce expected dimensions and content |
| Format conversion | JPEG, PNG, and WebP outputs reopen and match the chosen options |
| Transparency | Transparent content to JPEG requires a visible background choice |
| Replace original | A recoverable original exists before the write; Restore returns the original bytes; a failure at each step leaves either the original or a complete replacement plus its recovery copy |
| Recovery providers | Same scenario passes with the standalone store and with a Rewind test double |
| Restore conflict | If the file changed after replacement, Restore does not overwrite it |
| Viewer actions | Trash (restorable from Strider's Trash), copy, open with, wallpaper (visible on the Fellowship desktop), and slideshow work |
| Unsaved changes | Handled before switching files, trashing, opening with, or closing |
| Write failure | Simulated full disk, permission failure, and encoder failure preserve existing files |
| Metadata | Each row of the save path table behaves as written, including GPS removal without colour change |
| AI selection | Mask coordinates stay correct after zoom, crop, rotate, and resize |
| AI sizing | Adapters with fixed output sizes and scaled regions composite correctly; pixels outside the feathered mask are unchanged; downscaled results show the detail notice |
| AI alignment | A shifted or rotated mock result is corrected or rejected, never composited misaligned |
| AI review | A candidate changes the document only after Accept and is reversible by Undo |
| Stale AI result | A delayed response cannot overwrite a different image or newer revision |
| AI error | Missing local model, missing credentials, rate limits, network loss, and invalid output leave local work intact; local failure never falls back to cloud |
| Standalone build | Built without the `fellowship` feature, the app runs, saves, restores, and trashes on a stock Debian desktop |
| Straighten | A fixture turned 3.0° is level within 0.1° after drawing along its horizon; the default crop keeps the aspect ratio and has no empty corners; changing the angle again doesn't resample twice |
| Light and color | All sliders at zero leave pixels unchanged; each control moves a test chart the expected way; a gradient fixture shows no banding; Apply is one undo step and reopening edits the same values |
| Annotate | Each mark lands where it was drawn at any zoom; marks stay editable until Done; Done is one undo step; export draws them at full resolution in the expected places |
| Ask AI | With the service missing, switched off, or unable to take pictures, the entry says why; a local provider sends nothing off the machine; a cloud provider asks first and receives no metadata; the picture and file are unchanged; moving to another picture clears the conversation |
| Accessibility | Core workflows can be completed by keyboard with visible focus |

Deterministic fixtures for local operations; mock adapters for AI sizing, failures, and revisions; a small human-reviewed photo set for erase quality. Routine tests never make paid AI calls.

# Delivery phases and estimates

Estimates are for one developer working with an AI assistant at the pace of recent fellowship-desktop work, in working weeks. They are planning figures only and are revised at the end of Phase 0. Nothing beyond Phase 0 starts without Chris's approval.

| Phase | Work | Estimate | Gate |
| --- | --- | --- | --- |
| 0. Planning and verification | Ristretto coverage check in the VM; Strider handoff design; shared crate plan; crate layout; Rewind interface draft aligned with the system AI and Rewind plan; library choices for decode, lossless JPEG, metadata, colour and resampling; working colour space; reference hardware recorded | 1–1.5 weeks | Chris approves the plan, coverage table, and library choices |
| 1. Viewer foundation | Shared crates extracted from Strider; open, decode, orientation, zoom, fullscreen, filmstrip, Strider order and handoff, slideshow, trash, copy, open with, wallpaper, properties; TIFF and SVG viewing | 3–4 weeks (code done 2026-11-30; VM and Dell checks left) | Viewer half of the coverage table demonstrated in the VM |
| 2. Local editor and saving | (Under way: rotate, flip, resize, crop, straighten, undo and redo, the Leave warning, Save copy, lossless JPEG, Replace original with the standalone store.) Crop, rotate, straighten, flip, resize, undo and redo; lossless JPEG path with trim notice; export; metadata categories and save path table; Replace original with the standalone store; write failure tests | 4.5–7 weeks | Editing and saving acceptance rows pass; metadata table verified |
| 3. Adjust and annotate | Light and color (six controls, histogram, compare, full-resolution apply); Annotate (seven marks, objects until Done, text) | 5–7 weeks | Light and color and Annotate rows pass |
| 4. Local AI evaluation | Run candidate inpainting models on the photo set and the Dell; licence and packaging review; written report | 2–3 weeks (can overlap Phases 2–3) | Chris chooses the local model and whether a local generative backend is pursued |
| 5. Smart erase | Selection tools, adapter interface, region/scale/align/composite pipeline, local backend package, candidate review, detail notice | 3–4 weeks | AI acceptance rows pass with the local backend |
| 6. Cloud backend | One cloud adapter, disclosure, credentials (system AI service or standalone), billing-safe retry | 1.5–2 weeks | Cloud rows pass with mocks; one supervised live test |
| 7. Ask AI | The client for the system AI service, conversation in the panel, suggested questions, disclosure, the explanations when it can't work | 1.5–2.5 weeks, after the service's phase 1 | Ask AI row passes with a local provider and a mocked cloud one |
| 8. Release and replacement | Packaging (Westlight and the optional local model package on the apt feed), accessibility, performance on the Dell, full coverage demonstration | 1.5–2 weeks | Chris approves replacing Ristretto |

Total: roughly 23–33 working weeks, or 21–30 with Phase 4 overlapping Phases 2–3. The first usable viewer-and-editor (Phases 0–2) is about 8.5–12.5 weeks; with Light and color and Annotate (to Phase 3), about 13.5–19.5.

Dependencies outside Westlight:

- **Rewind integration** depends on the Rewind service's Phase 2 (recovery engine). Until then Westlight ships with its own store, and the Rewind provider is added when the service's client interface is stable, estimated at about 1 week then.
- **System AI service** integration for cloud credentials depends on that service's Phase 1. Until then the standalone cloud settings are used, or the cloud backend waits; Chris decides at Phase 6.
- **Ask AI** depends entirely on the system AI service's Phase 1, including its choice of a local model that can see pictures. Phase 7 waits for it; the rest of Westlight does not.

# Open decisions

Chris should settle these before the relevant phase:

- Local model choice and whether to pursue a local generative backend (end of Phase 4).
- Initial cloud provider and acceptable per-edit cost; whether cloud waits for the system AI service (Phase 6).
- Whether the six Light and color controls are the right set, and whether automatic light comes sooner (Phase 3).
- Annotate's colours, and whether editable annotations (a sidecar file) are wanted before redaction (Phase 3).
- Whether Ask AI should be offered in standalone Westlight at all, since it needs the system AI service (Phase 7).
- HEIC and AVIF timing.
- When Westlight moves to its own repository.
