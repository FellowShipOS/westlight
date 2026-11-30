//! The image types Westlight opens, recognized by file name as Strider
//! lists them. The decoder still checks the content, so a misnamed file
//! fails with a message rather than being shown wrong.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Jpeg,
    Png,
    Webp,
    Gif,
    Bmp,
    Tiff,
    Svg,
}

impl Format {
    pub fn of(path: &Path) -> Option<Format> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match ext.as_str() {
            "jpg" | "jpeg" | "jpe" | "jfif" => Format::Jpeg,
            "png" => Format::Png,
            "webp" => Format::Webp,
            "gif" => Format::Gif,
            "bmp" | "dib" => Format::Bmp,
            "tif" | "tiff" => Format::Tiff,
            "svg" | "svgz" => Format::Svg,
            _ => return None,
        })
    }

    /// The name shared-mime-info gives the type in English, which is what
    /// Strider sorts by when it sorts by type.
    pub fn description(self) -> &'static str {
        match self {
            Format::Jpeg => "JPEG image",
            Format::Png => "PNG image",
            Format::Webp => "WebP image",
            Format::Gif => "GIF image",
            Format::Bmp => "Windows BMP image",
            Format::Tiff => "TIFF image",
            Format::Svg => "SVG image",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Jpeg => "JPEG",
            Format::Png => "PNG",
            Format::Webp => "WebP",
            Format::Gif => "GIF",
            Format::Bmp => "BMP",
            Format::Tiff => "TIFF",
            Format::Svg => "SVG",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_matched_without_case() {
        assert_eq!(Format::of(Path::new("/a/IMG_0001.JPG")), Some(Format::Jpeg));
        assert_eq!(Format::of(Path::new("x.Tiff")), Some(Format::Tiff));
        assert_eq!(Format::of(Path::new("notes.txt")), None);
        assert_eq!(Format::of(Path::new("jpg")), None);
    }
}
