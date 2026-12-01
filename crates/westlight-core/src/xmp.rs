//! XMP on save (spec, "Metadata"): each property of the packet's
//! `rdf:Description`s is sorted into the spec's categories and kept or
//! dropped by the save's choices. The packet is edited in place, so what is
//! kept stays byte for byte as it was.
//!
//! - **Photo details**: Dublin Core (title, description, creator, rights,
//!   keywords), XMP basic (dates, rating, label), rights, Photoshop's and
//!   IPTC's descriptive fields, EXIF and TIFF descriptions (camera, lens,
//!   exposure), Lightroom's and digiKam's keyword trees.
//! - **Location**: EXIF's GPS fields, the named place (Photoshop's City,
//!   State and Country; IPTC Core's Location and CountryCode; IPTC
//!   Extension's LocationCreated and LocationShown).
//! - **Derived**, always dropped: orientation, sizes and encoding (the saved
//!   picture has its own), thumbnails, face and region boxes (their places
//!   are the original's), Google's motion photo, depth and extended-XMP
//!   notes (they describe bytes that aren't carried).
//! - **Unrecognised** (edit history, raw settings, other makers' fields):
//!   kept only on a lossless save that keeps everything, as the spec says
//!   of maker notes; they may hold anything, a drone's position included.

use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use quick_xml::reader::NsReader;

use crate::metadata::Keep;

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Detail,
    Location,
    Derived,
    Unrecognised,
}

/// The category of the property `local` in namespace `ns`.
pub fn kind(ns: &str, local: &str) -> Kind {
    use Kind::*;
    match ns {
        "http://purl.org/dc/elements/1.1/" | "http://ns.adobe.com/xap/1.0/rights/" | "http://cipa.jp/exif/1.0/" | "http://ns.adobe.com/exif/1.0/aux/" => Detail,
        "http://ns.adobe.com/xap/1.0/" => match local {
            "Thumbnails" => Derived,
            "CreateDate" | "ModifyDate" | "MetadataDate" | "CreatorTool" | "Rating" | "Label" | "Nickname" | "Identifier" => Detail,
            _ => Unrecognised,
        },
        "http://ns.adobe.com/photoshop/1.0/" => match local {
            "City" | "State" | "Country" => Location,
            "DateCreated" | "Headline" | "Credit" | "Source" | "Instructions" | "AuthorsPosition" | "CaptionWriter" | "Category" | "SupplementalCategories"
            | "TransmissionReference" | "Urgency" => Detail,
            _ => Unrecognised,
        },
        "http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/" => match local {
            "Location" | "CountryCode" => Location,
            _ => Detail,
        },
        "http://iptc.org/std/Iptc4xmpExt/2008-02-29/" => match local {
            "LocationCreated" | "LocationShown" => Location,
            "ImageRegion" => Derived,
            _ => Detail,
        },
        "http://ns.adobe.com/exif/1.0/" => match local {
            l if l.starts_with("GPS") => Location,
            "PixelXDimension" | "PixelYDimension" | "ColorSpace" | "ComponentsConfiguration" | "CompressedBitsPerPixel" | "NativeDigest" => Derived,
            _ => Detail,
        },
        "http://ns.adobe.com/tiff/1.0/" => match local {
            "Make" | "Model" | "Artist" | "Copyright" | "ImageDescription" | "DateTime" | "Software" => Detail,
            "Orientation" | "ImageWidth" | "ImageLength" | "BitsPerSample" | "Compression" | "PhotometricInterpretation" | "SamplesPerPixel"
            | "PlanarConfiguration" | "YCbCrSubSampling" | "YCbCrPositioning" | "XResolution" | "YResolution" | "ResolutionUnit" | "NativeDigest" => Derived,
            _ => Unrecognised,
        },
        "http://ns.adobe.com/lightroom/1.0/" => match local {
            "hierarchicalSubject" => Detail,
            _ => Unrecognised,
        },
        "http://www.digikam.org/ns/1.0/" => match local {
            "TagsList" => Detail,
            _ => Unrecognised,
        },
        "http://ns.microsoft.com/photo/1.0/" => match local {
            "Rating" | "LastKeywordXMP" => Detail,
            _ => Unrecognised,
        },
        "http://www.metadataworkinggroup.com/schemas/regions/"
        | "http://ns.microsoft.com/photo/1.2/"
        | "http://ns.adobe.com/xmp/note/"
        | "http://ns.google.com/photos/1.0/camera/"
        | "http://ns.google.com/photos/1.0/container/"
        | "http://ns.google.com/photos/1.0/depthmap/"
        | "http://ns.google.com/photos/1.0/image/"
        | "http://ns.google.com/photos/dd/1.0/device/" => Derived,
        _ => Unrecognised,
    }
}

/// Whether a property of `kind` goes into the save. `everything` is a
/// lossless save keeping details and location: only then do unrecognised
/// fields go too.
fn wanted(kind: Kind, keep: Keep, everything: bool) -> bool {
    match kind {
        Kind::Detail => keep.details,
        Kind::Location => keep.location,
        Kind::Derived => false,
        Kind::Unrecognised => everything && keep.details && keep.location,
    }
}

/// One top-level property, as the walk finds it.
struct Property {
    kind: Kind,
    ns: String,
    local: String,
    /// Its text, when it is a simple value.
    text: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Frame {
    Rdf,
    Description,
    Other,
}

/// Walk the packet's properties, `decide` saying which stay; returns the
/// packet with the others cut out, and every property found.
fn walk(packet: &str, mut decide: impl FnMut(Kind) -> bool) -> Option<(String, Vec<Property>)> {
    let mut reader = NsReader::from_str(packet);
    let mut stack: Vec<Frame> = Vec::new();
    let mut cuts: Vec<(usize, usize, String)> = Vec::new();
    let mut found: Vec<Property> = Vec::new();
    // The element property being skipped: its depth and where it began.
    let mut skipping: Option<(usize, usize)> = None;
    // The element property being read (depth), to catch its simple text.
    let mut reading: Option<usize> = None;
    loop {
        let start = reader.buffer_position() as usize;
        let (ns, event) = reader.read_resolved_event().ok()?;
        let ns = match ns {
            ResolveResult::Bound(n) => Some(String::from_utf8_lossy(n.as_ref()).into_owned()),
            _ => None,
        };
        let end = reader.buffer_position() as usize;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                if skipping.is_some() {
                    if !empty {
                        stack.push(Frame::Other);
                    }
                    continue;
                }
                let local = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                let parent = stack.last().copied();
                if parent == Some(Frame::Description) {
                    let kind = ns.as_deref().map(|n| kind(n, &local)).unwrap_or(Kind::Unrecognised);
                    let keep = decide(kind);
                    found.push(Property { kind, ns: ns.clone().unwrap_or_default(), local: local.clone(), text: None });
                    if !keep {
                        if empty {
                            cuts.push((start, end, String::new()));
                        } else {
                            skipping = Some((stack.len(), start));
                            stack.push(Frame::Other);
                        }
                        continue;
                    }
                    if !empty {
                        reading = Some(stack.len());
                    }
                }
                let is_rdf = ns.as_deref() == Some(RDF);
                let frame = match (is_rdf, local.as_str(), parent) {
                    (true, "RDF", _) => Frame::Rdf,
                    (true, "Description", Some(Frame::Rdf)) => Frame::Description,
                    _ => Frame::Other,
                };
                if frame == Frame::Description {
                    // Properties written as attributes.
                    let mut kept_attrs = String::new();
                    let mut cut_any = false;
                    for attr in e.attributes().flatten() {
                        let key = String::from_utf8_lossy(attr.key.as_ref()).into_owned();
                        let raw = String::from_utf8_lossy(&attr.value).into_owned();
                        let quote = if raw.contains('"') { '\'' } else { '"' };
                        let text = format!(" {key}={quote}{raw}{quote}");
                        let structural = key == "xmlns" || key.starts_with("xmlns:");
                        let (ans, alocal) = reader.resolver().resolve_attribute(attr.key);
                        let ans = match ans {
                            ResolveResult::Bound(n) => Some(String::from_utf8_lossy(n.as_ref()).into_owned()),
                            _ => None,
                        };
                        if structural || ans.as_deref() == Some(RDF) || ans.is_none() {
                            kept_attrs.push_str(&text);
                            continue;
                        }
                        let alocal = String::from_utf8_lossy(alocal.as_ref()).into_owned();
                        let k = kind(ans.as_deref().unwrap_or_default(), &alocal);
                        let keep = decide(k);
                        found.push(Property { kind: k, ns: ans.unwrap_or_default(), local: alocal, text: Some(unescape(&raw)) });
                        if keep {
                            kept_attrs.push_str(&text);
                        } else {
                            cut_any = true;
                        }
                    }
                    if cut_any {
                        let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                        let close = if empty { "/>" } else { ">" };
                        cuts.push((start, end, format!("<{name}{kept_attrs}{close}")));
                    }
                }
                if !empty {
                    stack.push(frame);
                }
            }
            Event::Text(t) => {
                if skipping.is_none()
                    && let Some(depth) = reading
                    && stack.len() == depth + 1
                    && let Some(p) = found.last_mut()
                {
                    let s = String::from_utf8_lossy(t.as_ref()).trim().to_string();
                    if !s.is_empty() {
                        p.text = Some(unescape(&s));
                    }
                }
            }
            Event::End(_) => {
                stack.pop();
                if let Some((depth, from)) = skipping
                    && stack.len() == depth
                {
                    cuts.push((from, end, String::new()));
                    skipping = None;
                }
                if reading == Some(stack.len()) {
                    reading = None;
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let mut out = String::with_capacity(packet.len());
    let mut at = 0;
    for (mut from, to, with) in cuts {
        // An element cut out takes its line's indent with it.
        if with.is_empty() {
            let before = packet[at..from].trim_end_matches([' ', '\t']);
            if before.ends_with('\n') {
                from = at + before.len() - 1;
            }
        }
        out.push_str(&packet[at..from]);
        out.push_str(&with);
        at = to;
    }
    out.push_str(&packet[at..]);
    Some((out, found))
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The packet to save, or `None` when nothing in it is kept (or it can't
/// be read, so can't be sorted safely).
pub fn rewrite(packet: &[u8], keep: Keep, everything: bool) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(packet).ok()?;
    let mut kept = 0;
    let (out, _) = walk(text, |k| {
        let w = wanted(k, keep, everything);
        kept += w as usize;
        w
    })?;
    (kept > 0).then(|| out.into_bytes())
}

/// What a packet holds, for the save dialog.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Survey {
    pub details: usize,
    pub location: bool,
    pub unrecognised: bool,
    /// Coordinates from EXIF's GPS fields in the packet.
    pub at: Option<(f64, f64)>,
    /// The named place: city, state, country.
    pub place: Option<String>,
}

pub fn survey(packet: &[u8]) -> Survey {
    let Some((_, found)) = std::str::from_utf8(packet).ok().and_then(|t| walk(t, |_| true)) else { return Survey::default() };
    let mut s = Survey::default();
    let text = |ns: &str, local: &str| found.iter().find(|p| p.ns == ns && p.local == local).and_then(|p| p.text.clone()).filter(|t| !t.is_empty());
    for p in &found {
        match p.kind {
            Kind::Detail => s.details += 1,
            Kind::Location => s.location = true,
            Kind::Unrecognised => s.unrecognised = true,
            Kind::Derived => {}
        }
    }
    const EXIF: &str = "http://ns.adobe.com/exif/1.0/";
    if let (Some(lat), Some(lon)) = (text(EXIF, "GPSLatitude"), text(EXIF, "GPSLongitude")) {
        s.at = coordinate(&lat).zip(coordinate(&lon));
    }
    const PS: &str = "http://ns.adobe.com/photoshop/1.0/";
    let parts: Vec<String> = ["City", "State", "Country"].iter().filter_map(|l| text(PS, l)).collect();
    if !parts.is_empty() {
        s.place = Some(parts.join(", "));
    }
    s
}

/// An XMP GPS coordinate, "51,45.12N" or "51,45,7.2N", in degrees.
fn coordinate(s: &str) -> Option<f64> {
    let s = s.trim();
    let sign = match s.chars().last()? {
        'N' | 'E' => 1.0,
        'S' | 'W' => -1.0,
        _ => return None,
    };
    let parts: Vec<f64> = s[..s.len() - 1].split(',').map(|p| p.trim().parse::<f64>()).collect::<Result<_, _>>().ok()?;
    let deg = match parts.as_slice() {
        [d, m] => d + m / 60.0,
        [d, m, sec] => d + m / 60.0 + sec / 3600.0,
        _ => return None,
    };
    Some(sign * deg)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const PACKET: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:dc="http://purl.org/dc/elements/1.1/"
    xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/"
    xmlns:exif="http://ns.adobe.com/exif/1.0/"
    xmlns:tiff="http://ns.adobe.com/tiff/1.0/"
    xmlns:xmpMM="http://ns.adobe.com/xap/1.0/mm/"
    xmlns:GCamera="http://ns.google.com/photos/1.0/camera/"
    xmlns:drone-dji="http://www.dji.com/drone-dji/1.0/"
    tiff:Orientation="6"
    tiff:Model="Canon EOS R6"
    photoshop:City="Oxford"
    photoshop:Country="United Kingdom"
    exif:GPSLatitude="51,45.12N"
    exif:GPSLongitude="1,15.6W"
    xmpMM:DocumentID="xmp.did:1234"
    GCamera:MotionPhoto="1"
    drone-dji:GpsLatitude="51.752">
   <dc:title><rdf:Alt><rdf:li xml:lang="x-default">Radcliffe Camera &amp; sky</rdf:li></rdf:Alt></dc:title>
   <dc:subject><rdf:Bag><rdf:li>library</rdf:li><rdf:li>dusk</rdf:li></rdf:Bag></dc:subject>
   <exif:PixelXDimension>6000</exif:PixelXDimension>
   <xmpMM:History><rdf:Seq><rdf:li rdf:parseType="Resource"/></rdf:Seq></xmpMM:History>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#;

    fn kept(keep: Keep, everything: bool) -> String {
        String::from_utf8(rewrite(PACKET.as_bytes(), keep, everything).unwrap()).unwrap()
    }

    #[test]
    fn properties_are_sorted_into_the_spec_categories() {
        let s = survey(PACKET.as_bytes());
        assert_eq!(s.details, 3, "model, title, keywords");
        assert!(s.location && s.unrecognised);
        let (lat, lon) = s.at.unwrap();
        assert!((lat - 51.752).abs() < 1e-6 && (lon + 1.26).abs() < 1e-6, "{lat} {lon}");
        assert_eq!(s.place.as_deref(), Some("Oxford, United Kingdom"));
    }

    #[test]
    fn a_re_encoded_save_keeps_details_and_location_but_nothing_derived_or_unknown() {
        let out = kept(Keep::default(), false);
        for want in ["tiff:Model=\"Canon EOS R6\"", "Radcliffe Camera &amp; sky", "<rdf:li>dusk</rdf:li>", "photoshop:City", "exif:GPSLatitude"] {
            assert!(out.contains(want), "{want} kept:\n{out}");
        }
        for gone in ["tiff:Orientation", "PixelXDimension", "xmpMM:DocumentID", "xmpMM:History", "GCamera:MotionPhoto", "drone-dji:GpsLatitude"] {
            assert!(!out.contains(gone), "{gone} dropped:\n{out}");
        }
        assert!(out.starts_with("<?xpacket begin") && out.ends_with("<?xpacket end=\"w\"?>"), "the packet's wrapper stays");
        assert!(quick_xml::Reader::from_str(&out).read_event().is_ok());
    }

    #[test]
    fn location_and_details_go_separately_and_unknown_fields_only_on_a_lossless_save_keeping_all() {
        let no_place = kept(Keep { details: true, location: false }, true);
        for gone in ["photoshop:City=", "photoshop:Country=", "exif:GPSLatitude=", "drone-dji:GpsLatitude=", "xmpMM:DocumentID=", "<xmpMM:History>"] {
            assert!(!no_place.contains(gone), "{gone} dropped without the location:\n{no_place}");
        }
        assert!(no_place.contains("tiff:Model") && no_place.contains("dc:subject"));

        let place_only = kept(Keep { details: false, location: true }, false);
        assert!(place_only.contains("photoshop:City") && place_only.contains("exif:GPSLongitude"));
        assert!(!place_only.contains("tiff:Model=") && !place_only.contains("<dc:title>"));

        let all = kept(Keep::default(), true);
        assert!(all.contains("xmpMM:DocumentID") && all.contains("xmpMM:History") && all.contains("drone-dji:GpsLatitude"));
        assert!(!all.contains("tiff:Orientation") && !all.contains("GCamera:MotionPhoto"), "derived fields go even then");

        assert!(rewrite(PACKET.as_bytes(), Keep { details: false, location: false }, true).is_none());
        assert!(rewrite(b"<not xml", Keep::default(), false).is_none());
    }

    #[test]
    fn coordinates_read_both_ways() {
        assert_eq!(coordinate("10,30S"), Some(-10.5));
        assert_eq!(coordinate("10,30,36E"), Some(10.51));
        assert_eq!(coordinate("10.5"), None);
    }
}
