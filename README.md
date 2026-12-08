# Westlight

**Federated architecture (Desktop 0.13.0+):** Westlight has its own source, releases and tests. Desktop packages it and tests desktop integration; fellowship-libs owns shared crates. See the [repository ownership map](https://github.com/FellowShipOS/fellowship-libs/blob/main/ARCHITECTURE.md) and [agent guidance](AGENTS.md).

An image viewer with everyday edits: crop, rotate, straighten, resize, light
and colour, saving a copy or replacing the original with the original kept.
It's the picture viewer of FellowshipOS Desktop and runs on any Linux desktop.

The full specification and progress are in
[docs/westlight-spec.md](docs/westlight-spec.md).

## Building

```sh
cargo build --release
```

That builds standalone Westlight, with a neutral look. On FellowshipOS Desktop
it is built with the desktop's theme, fonts and compositor integration:

```sh
cargo build --release --features westlight/fellowship
```

Needed to build: Rust (stable), `cmake` and `nasm` (for the bundled
libjpeg-turbo) and GLib's development files. Lossy WebP uses the system's
libwebp at run time (`libwebp7` on Debian).

## Layout

| Crate | What it holds |
| --- | --- |
| `crates/westlight-core` | Which files are opened and in what order, decoding, saving, photo details, the store of originals. No UI and no Fellowship dependencies |
| `crates/westlight` | The app (iced) |

Shared crates (`natural-order`, the Trash, thumbnails, Open With,
Strider's handoff note, and the desktop's theme and messages) come from
[fellowship-libs](https://github.com/FellowShipOS/fellowship-libs).
