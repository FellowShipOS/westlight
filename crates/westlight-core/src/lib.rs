//! Westlight's core, kept apart from the window so Westlight can later move
//! to its own repository (docs/westlight-spec.md, "Architecture"): what
//! counts as an image, the order a folder's images come in, and decoding one
//! into pixels the right way up.

pub mod decode;
pub mod details;
pub mod edit;
pub mod lossless;
pub mod metadata;
pub mod save;
pub mod straighten;
pub mod format;
pub mod order;
pub mod recovery;
pub mod xmp;
pub mod iptc;
pub mod packets;
pub mod webp;
#[cfg(test)]
mod smalldisk;

pub use decode::{Decoded, Frame, Opened, Picture, decode};
pub use format::Format;
pub use order::{Entry, Order, SortKey, list_folder};
