# Changelog

Westlight keeps its own version, apart from FellowshipOS Desktop's.

## 0.2.1 (2026-12-09)

- Hardened non-replacing saves in `westlight-core` (`save::write_with`) to use
  Linux `renameat2(..., RENAME_NOREPLACE)` (falling back only to atomic
  `hard_link` when unsupported, never replacing `rename`, SR-05).
- Bumped `freedesktop-trash` to `fellowship-libs v0.9.1` (SR-04, SR-05).

## 0.2.0 (2026-12-04)

- Updated `fellowship-libs` pin to `v0.6.0` and adopted `fellowship-focus` for
  editable text inputs (right-click & `Menu`/`Shift+F10` edit menu, per-field
  Undo/Redo, middle-click primary paste) and keyboard-focusable buttons.

## 0.1.0 (2026-12-02)

- Moved from fellowship-desktop into its own repository, with its history.
  The shared crates, and with the `fellowship` feature the desktop's theme
  and messages, come from fellowship-libs v0.2.0.
- Standalone is now the default build; the Fellowship desktop integration is
  the `fellowship` feature, which FellowshipOS Desktop turns on.
- First packaged release: FellowshipOS Desktop 0.13.0 ships it as the
  `westlight` package beside Ristretto, which stays the default viewer.
- Phase 1, the viewer, and Phase 2 so far (rotate, crop, straighten, resize,
  Save copy, Replace original with originals kept, photo details, XMP and
  IPTC, lossy WebP): see docs/westlight-spec.md, "Progress".
