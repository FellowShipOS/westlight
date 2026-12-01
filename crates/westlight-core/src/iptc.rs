//! IPTC on save (spec, "Metadata"): the IPTC-IIM block that JPEGs carry in
//! Photoshop's resources (APP13), sorted like the XMP. Only JPEG holds it;
//! PNG and WebP keep the same details through XMP, which tools write
//! alongside.
//!
//! - **Location**: City, Sub-location, Province or State, Country and its
//!   code (2:90, 2:92, 2:95, 2:100, 2:101).
//! - **Photo details**: the rest of the application record (caption,
//!   keywords, by-line, credit, copyright, dates).
//! - Record version and character set go with whatever is kept.
//! - Other records (envelope, preview) and other Photoshop resources are
//!   kept only on a lossless save that keeps everything, less the
//!   thumbnails, which show the picture as it was.

use crate::metadata::Keep;

/// What starts the APP13 segment's payload.
pub const SIGNATURE: &[u8] = b"Photoshop 3.0\0";
const IIM: u16 = 0x0404;
const THUMBNAILS: [u16; 2] = [0x0409, 0x040C];

struct Resource<'a> {
    id: u16,
    /// The whole resource as stored, padding included.
    raw: &'a [u8],
    data: &'a [u8],
}

fn resources(irb: &[u8]) -> Option<Vec<Resource<'_>>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + 12 <= irb.len() {
        let begin = at;
        if !matches!(&irb[at..at + 4], b"8BIM" | b"MeSa" | b"PHUT" | b"AgHg" | b"DCSR") {
            return None;
        }
        let id = u16::from_be_bytes([irb[at + 4], irb[at + 5]]);
        let name_len = irb[at + 6] as usize;
        let mut name = 1 + name_len;
        name += name % 2;
        at += 6 + name;
        let size = u32::from_be_bytes(irb.get(at..at + 4)?.try_into().ok()?) as usize;
        at += 4;
        let data = irb.get(at..at + size)?;
        at += size + size % 2;
        found.push(Resource { id, raw: &irb[begin..at.min(irb.len())], data });
    }
    Some(found)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Detail,
    Location,
    /// Record version and character set: kept with anything else.
    Frame,
    Other,
}

fn kind(record: u8, dataset: u8) -> Kind {
    match (record, dataset) {
        (1, 90) | (2, 0) => Kind::Frame,
        (2, 90 | 92 | 95 | 100 | 101) => Kind::Location,
        (2, _) => Kind::Detail,
        _ => Kind::Other,
    }
}

/// The IIM datasets: (record, dataset, whole bytes).
fn datasets(iim: &[u8]) -> Option<Vec<(u8, u8, &[u8])>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + 5 <= iim.len() {
        if iim[at] != 0x1C {
            // Padding at the end.
            if iim[at..].iter().all(|&b| b == 0) {
                break;
            }
            return None;
        }
        let len = u16::from_be_bytes([iim[at + 3], iim[at + 4]]);
        if len & 0x8000 != 0 {
            // Extended lengths are only for previews and object data.
            return None;
        }
        let end = at + 5 + len as usize;
        found.push((iim[at + 1], iim[at + 2], iim.get(at..end)?));
        at = end;
    }
    Some(found)
}

fn resource(id: u16, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 13);
    out.extend_from_slice(b"8BIM");
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    out
}

/// The APP13 payload to save (signature included), or `None` when nothing
/// in it is kept. `irb` is the payload as found.
pub fn rewrite(payload: &[u8], keep: Keep, everything: bool) -> Option<Vec<u8>> {
    let irb = payload.strip_prefix(SIGNATURE)?;
    let all = everything && keep.details && keep.location;
    let mut out = SIGNATURE.to_vec();
    let mut kept_any = false;
    for r in resources(irb)? {
        if r.id == IIM {
            let sets = datasets(r.data)?;
            let wanted = |k: Kind| match k {
                Kind::Detail => keep.details,
                Kind::Location => keep.location,
                Kind::Other => all,
                Kind::Frame => false,
            };
            if !sets.iter().any(|(rec, ds, _)| wanted(kind(*rec, *ds))) {
                continue;
            }
            let iim: Vec<u8> = sets.iter().filter(|(rec, ds, _)| matches!(kind(*rec, *ds), Kind::Frame) || wanted(kind(*rec, *ds))).flat_map(|(_, _, b)| b.iter().copied()).collect();
            if all {
                out.extend_from_slice(r.raw);
            } else {
                out.extend_from_slice(&resource(IIM, &iim));
            }
            kept_any = true;
        } else if all && !THUMBNAILS.contains(&r.id) {
            // The digest stays only here, where the block it digests does.
            out.extend_from_slice(r.raw);
        }
    }
    kept_any.then_some(out)
}

/// What the block holds, for the save dialog: details, any place, and the
/// place's name.
pub fn survey(payload: &[u8]) -> (usize, bool, Option<String>) {
    let Some(irb) = payload.strip_prefix(SIGNATURE) else { return (0, false, None) };
    let Some(iim) = resources(irb).and_then(|rs| rs.into_iter().find(|r| r.id == IIM)) else { return (0, false, None) };
    let Some(sets) = datasets(iim.data) else { return (0, false, None) };
    let details = sets.iter().filter(|(r, d, _)| kind(*r, *d) == Kind::Detail).count();
    let location = sets.iter().any(|(r, d, _)| kind(*r, *d) == Kind::Location);
    let text = |ds: u8| sets.iter().find(|(r, d, _)| *r == 2 && *d == ds).map(|(_, _, b)| String::from_utf8_lossy(&b[5..]).trim().to_string()).filter(|t| !t.is_empty());
    let parts: Vec<String> = [90, 95, 101].into_iter().filter_map(text).collect();
    (details, location, (!parts.is_empty()).then(|| parts.join(", ")))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn set(record: u8, dataset: u8, text: &str) -> Vec<u8> {
        let mut v = vec![0x1C, record, dataset];
        v.extend_from_slice(&(text.len() as u16).to_be_bytes());
        v.extend_from_slice(text.as_bytes());
        v
    }

    /// An APP13 payload: IIM with caption, keywords, city and country, a
    /// thumbnail, a digest and a resolution resource.
    pub(crate) fn payload() -> Vec<u8> {
        let mut iim = Vec::new();
        for (r, d, t) in [(1, 90, "\x1b%G"), (2, 0, "\0\x04"), (2, 120, "Radcliffe Camera"), (2, 25, "library"), (2, 25, "dusk"), (2, 90, "Oxford"), (2, 101, "United Kingdom")] {
            iim.extend(set(r, d, t));
        }
        let mut out = SIGNATURE.to_vec();
        out.extend(resource(0x03ED, &[0; 16]));
        out.extend(resource(IIM, &iim));
        out.extend(resource(0x040C, &[1, 2, 3]));
        out.extend(resource(0x0425, &[9; 16]));
        out
    }

    fn ids(p: &[u8]) -> Vec<u16> {
        resources(p.strip_prefix(SIGNATURE).unwrap()).unwrap().iter().map(|r| r.id).collect()
    }

    fn texts(p: &[u8]) -> Vec<String> {
        let rs = resources(p.strip_prefix(SIGNATURE).unwrap()).unwrap();
        let iim = rs.iter().find(|r| r.id == IIM).unwrap();
        datasets(iim.data).unwrap().iter().filter(|(r, _, _)| *r == 2).map(|(_, _, b)| String::from_utf8_lossy(&b[5..]).into_owned()).collect()
    }

    #[test]
    fn iptc_is_sorted_and_kept_by_the_save_choices() {
        let p = payload();
        assert_eq!(survey(&p), (3, true, Some("Oxford, United Kingdom".into())));

        let both = rewrite(&p, Keep::default(), false).unwrap();
        assert_eq!(ids(&both), [IIM], "a re-encoded save keeps only the IPTC");
        assert_eq!(texts(&both), ["\0\x04", "Radcliffe Camera", "library", "dusk", "Oxford", "United Kingdom"]);

        let no_place = rewrite(&p, Keep { details: true, location: false }, true).unwrap();
        assert_eq!(texts(&no_place), ["\0\x04", "Radcliffe Camera", "library", "dusk"]);
        assert_eq!(ids(&no_place), [IIM], "the digest goes with the change");

        let place_only = rewrite(&p, Keep { details: false, location: true }, false).unwrap();
        assert_eq!(texts(&place_only), ["\0\x04", "Oxford", "United Kingdom"]);

        let all = rewrite(&p, Keep::default(), true).unwrap();
        assert_eq!(ids(&all), [0x03ED, IIM, 0x0425], "a lossless save keeps all but the thumbnail, the digest too");

        assert!(rewrite(&p, Keep { details: false, location: false }, true).is_none());
        assert!(rewrite(b"Photoshop 3.0\0junkjunkjunkjunk", Keep::default(), false).is_none());
    }
}
