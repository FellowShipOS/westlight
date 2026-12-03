# Repository guidance

> **CURRENT ARCHITECTURE: FEDERATED (Desktop 0.15.0+).** Read the [repository ownership map](https://github.com/slackerchris/fellowship-libs/blob/main/ARCHITECTURE.md) before changing code, checking versions, or following a dated handoff. This checkout owns the standalone image viewer/editor. Desktop owns cross-app/system tests and package pins; shared crates belong to fellowship-libs.
>
> **Mandatory preflight:** check `git status --short --branch`, fetch `origin`, compare `HEAD` with `origin/main`, inspect actual repository paths, and verify dependency tags/lockfiles/PINs. If a checkout is behind or diverged, preserve local work and reconcile with current upstream **before** implementation. No destructive resets or force-pushes. Older monolithic paths and migration-phase instructions are historical, not current ownership.

**Westlight** is the FellowshipOS image viewer and editor. It moved here from
fellowship-desktop on 2026-12-02 with its history; the plan is
fellowship-desktop's `docs/repo-split-plan.md`. The specification, decisions
and progress are [docs/westlight-spec.md](docs/westlight-spec.md); keep its
Progress section current as work lands.

- This repository builds and tests on its own. Never make a build, test or CI
  step here need a fellowship-desktop checkout.
- Standalone is the default build. The `fellowship` feature adds the desktop's
  theme, fonts and compositor messages; FellowshipOS Desktop always builds with
  it. Both configurations must pass clippy and tests (CI runs both).
- `westlight-core` has no UI and no Fellowship dependencies.
- The cross-app test (Strider opening a picture here, Set as Wallpaper through
  the compositor, in a nested session) is `tests/westlight.sh` in
  fellowship-desktop, because it needs the desktop. Run it before tagging a
  release the desktop will ship.
- `main` is the one long-lived branch. One commit, one area, with the area as
  the subject's prefix (`core:`, `viewer:`, `edit:`, `docs:`).

## Releases

- Westlight's version is in both crates' `Cargo.toml`, recorded in
  CHANGELOG.md, tagged `vX.Y.Z` on `main`. Tags are never moved or deleted.
- `Cargo.lock` is committed, and builds use `--locked`.
- Git dependencies are pinned by tag, all from fellowship-libs (including
  `fellowship-ipc` and `fellowship-theme`, which moved there so this public
  repository never needs the private fellowship-desktop); the lockfile records
  each tag's commit. Move a pin on purpose, in a commit of its own.
- FellowshipOS Desktop's image builds Westlight from a tag and checks that
  the tag is still the commit it was, and ships it as its own `westlight`
  package.

## Working with fellowship-libs or the desktop

To build against local checkouts, add an untracked `.cargo/config.toml`:

```toml
[patch."https://github.com/slackerchris/fellowship-libs"]
natural-order = { path = "../fellowship-libs/crates/natural-order" }
```

Remove it before committing `Cargo.lock`.

Bring new features and policy changes to Chris before starting them.
