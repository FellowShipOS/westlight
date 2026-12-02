# Changelog

Westlight keeps its own version, apart from FellowshipOS Desktop's.

## 0.1.0 (unreleased)

- Moved from fellowship-desktop into its own repository, with its history.
  The shared crates come from fellowship-libs v0.1.0, and the desktop's theme
  and messages from fellowship-desktop v0.10.1.
- Standalone is now the default build; the Fellowship desktop integration is
  the `fellowship` feature, which FellowshipOS Desktop turns on.
- Phase 1, the viewer, and Phase 2 so far (rotate, crop, straighten, resize,
  Save copy, Replace original with originals kept, photo details, XMP and
  IPTC, lossy WebP): see docs/westlight-spec.md, "Progress".
