//! What Properties shows about a picture beyond its file: when it was taken,
//! with what, how, and where, from its EXIF. Read only; nothing is written.

use std::path::Path;

use exif::{In, Tag, Value};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Details {
    pub taken: Option<String>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    /// "1/250 s, f/2.8, ISO 100, 35 mm"
    pub exposure: Option<String>,
    /// Latitude and longitude in degrees, north and east positive.
    pub location: Option<(f64, f64)>,
}

impl Details {
    pub fn is_empty(&self) -> bool {
        *self == Details::default()
    }
}

/// The picture's EXIF details; empty when it has none or they can't be read.
pub fn read(path: &Path) -> Details {
    let Ok(file) = std::fs::File::open(path) else { return Details::default() };
    let Ok(exif) = exif::Reader::new().read_from_container(&mut std::io::BufReader::new(file)) else {
        return Details::default();
    };
    let text = |tag: Tag| {
        exif.get_field(tag, In::PRIMARY)
            .map(|f| f.display_value().with_unit(&exif).to_string().trim_matches('"').trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let camera = match (text(Tag::Make), text(Tag::Model)) {
        // Most cameras repeat the maker in the model: "Canon" + "Canon EOS R6".
        (Some(make), Some(model)) if model.to_lowercase().starts_with(&make.to_lowercase()) => Some(model),
        (Some(make), Some(model)) => Some(format!("{make} {model}")),
        (one, other) => one.or(other),
    };
    let exposure: Vec<String> = [Tag::ExposureTime, Tag::FNumber, Tag::PhotographicSensitivity, Tag::FocalLength]
        .into_iter()
        .filter_map(|tag| {
            let shown = text(tag)?;
            Some(if tag == Tag::PhotographicSensitivity { format!("ISO {shown}") } else { shown })
        })
        .collect();
    Details {
        taken: text(Tag::DateTimeOriginal).or_else(|| text(Tag::DateTime)),
        camera,
        lens: text(Tag::LensModel),
        exposure: (!exposure.is_empty()).then(|| exposure.join(", ")),
        location: location_of(&exif),
    }
}

fn degrees(exif: &exif::Exif, tag: Tag, reference: Tag, negative: &str) -> Option<f64> {
    let Value::Rational(parts) = &exif.get_field(tag, In::PRIMARY)?.value else { return None };
    let [d, m, s] = parts.as_slice() else { return None };
    let value = d.to_f64() + m.to_f64() / 60.0 + s.to_f64() / 3600.0;
    let sign = exif
        .get_field(reference, In::PRIMARY)
        .map(|f| f.display_value().to_string())
        .is_some_and(|r| r.trim_matches('"').eq_ignore_ascii_case(negative));
    value.is_finite().then_some(if sign { -value } else { value })
}

pub fn location_of(exif: &exif::Exif) -> Option<(f64, f64)> {
    Some((
        degrees(exif, Tag::GPSLatitude, Tag::GPSLatitudeRef, "S")?,
        degrees(exif, Tag::GPSLongitude, Tag::GPSLongitudeRef, "W")?,
    ))
}

/// "51.7520° N, 1.2577° W"
pub fn location_text((lat, lon): (f64, f64)) -> String {
    format!(
        "{:.4}\u{b0} {}, {:.4}\u{b0} {}",
        lat.abs(),
        if lat < 0.0 { "S" } else { "N" },
        lon.abs(),
        if lon < 0.0 { "W" } else { "E" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_without_exif_has_no_details() {
        let dir = std::env::temp_dir().join(format!("westlight-details-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("plain.png");
        image::RgbaImage::new(2, 2).save(&path).unwrap();
        assert!(read(&path).is_empty());
        assert!(read(Path::new("/no/such.jpg")).is_empty());
    }

    #[test]
    fn locations_read_as_people_write_them() {
        assert_eq!(location_text((51.752, -1.2577)), "51.7520\u{b0} N, 1.2577\u{b0} W");
        assert_eq!(location_text((-33.8688, 151.2093)), "33.8688\u{b0} S, 151.2093\u{b0} E");
    }
}
