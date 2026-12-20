use std::path::{Path, PathBuf};

use numa_core::color::WhiteBalance;
use numa_core::document::Document;

use crate::catalog::{Info, Label};
use crate::foreign::{self, Settings, Value};

#[derive(Debug, Default, Clone)]
pub struct Sidecar {

    pub edit: Option<Document>,

    pub ignored: Vec<&'static str>,

    pub rating: Option<u8>,

    pub label: Label,

    pub info: Info,
}

impl Sidecar {
    pub fn is_empty(&self) -> bool {
        self.edit.is_none() && self.rating.is_none() && self.label == Label::None && self.info.is_empty()
    }
}

pub fn beside(raw: &Path) -> Option<PathBuf> {
    if !crate::raw::is_raw(raw) {
        return None;
    }
    let with = |suffix: &str| {
        let mut name = raw.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    [raw.with_extension("xmp"), raw.with_extension("XMP"), with(".xmp"), with(".XMP")]
        .into_iter()
        .find(|path| std::fs::read_to_string(path).is_ok_and(|text| text.contains(CRS)))
}

const CRS: &str = "ns.adobe.com/camera-raw-settings";

pub fn copy_beside(card: &Path, to: &Path) {
    let Some(from) = beside(card) else { return };
    let there = to.with_extension("xmp");
    if there.exists() {
        return;
    }
    if let Err(err) = std::fs::copy(&from, &there) {
        log::warn!("{}: {err}", there.display());
    }
}

pub fn read(raw: &Path) -> Option<Sidecar> {
    let text = std::fs::read_to_string(beside(raw)?).ok()?;
    Some(parse(&text)).filter(|sidecar| !sidecar.is_empty())
}

pub fn parse(text: &str) -> Sidecar {
    let rating = field(text, "xmp:Rating")
        .and_then(|stars| stars.trim().parse::<i32>().ok())
        .filter(|stars| (1..=5).contains(stars));
    let (edit, ignored) = edit(text).unwrap_or_default();
    Sidecar {
        edit,
        ignored,
        rating: rating.map(|stars| stars as u8),
        label: field(text, "xmp:Label").map_or(Label::None, |label| Label::from_name(&label)),
        info: info(text),
    }
}

fn info(text: &str) -> Info {
    let first = |name: &str| bag(text, name).into_iter().next().unwrap_or_default();
    let levels = Info { keywords: bag(text, "lr:hierarchicalSubject"), ..Info::default() }.tidy();
    let known: std::collections::HashSet<String> =
        levels.every_level().iter().map(|level| level.to_lowercase()).collect();
    let flat: Vec<String> =
        bag(text, "dc:subject").into_iter().filter(|keyword| !known.contains(&keyword.trim().to_lowercase())).collect();

    let mut place: Vec<String> = Vec::new();
    for name in ["Iptc4xmpCore:Location", "photoshop:City", "photoshop:State", "photoshop:Country"] {
        if let Some(part) = field(text, name)
            .map(|part| part.trim().to_string())
            .filter(|part| !part.is_empty() && !place.contains(part))
        {
            place.push(part);
        }
    }
    Info {
        title: first("dc:title"),
        copyright: first("dc:rights"),
        location: place.join(", "),
        keywords: levels.keywords,
    }
    .with_keywords(&flat)
}

fn edit(text: &str) -> Option<(Option<Document>, Vec<&'static str>)> {

    if !text.contains(CRS)
        || field(text, "crs:AlreadyApplied").is_some_and(|applied| applied.eq_ignore_ascii_case("true"))
    {
        return None;
    }
    let (top, nested) = top_level(text);
    let (all, _, _) = foreign::read_xmp(&top).ok()?;

    let mut ignored = Vec::new();
    let mut ignore = |what: &'static str, present: bool| {
        if present && !ignored.contains(&what) {
            ignored.push(what);
        }
    };
    for (key, body) in &nested {
        let items = body.contains("<rdf:li");
        match key.as_str() {
            "MaskGroupBasedCorrections" => ignore("masks", items),
            "PaintBasedCorrections" | "GradientBasedCorrections" | "CircularGradientBasedCorrections" => {
                ignore("local corrections", items)
            }
            "RetouchAreas" => ignore("healing", items),

            "Look" => ignore(
                "camera profile",
                field(body, "crs:Name").is_some_and(|name| !name.is_empty() && name != "Adobe Color"),
            ),
            _ => {}
        }
    }
    ignore("healing", matches!(all.get("RetouchInfo"), Some(Value::Text(info)) if !info.is_empty()));

    let mut moved: Settings = all.clone();
    moved.retain(|key, value| !matches!(value, Value::Number(number) if (*number - default_of(key)).abs() < 1e-4));
    let mut translated = foreign::from_lightroom(&moved);
    for what in translated.ignored.drain(..) {
        ignore(what, true);
    }
    let mut document = translated.preset.document;

    let text_of = |key: &str| match all.get(key) {
        Some(Value::Text(text)) => Some(text.as_str()),
        _ => None,
    };
    let number = |key: &str| match all.get(key) {
        Some(Value::Number(number)) => Some(*number),
        _ => None,
    };
    if document.white_balance.is_none() && text_of("WhiteBalance").is_some_and(|wb| wb != "As Shot") {
        if let Some(temperature) = number("Temperature") {

            document.white_balance = Some(WhiteBalance { temperature, tint: -number("Tint").unwrap_or(0.0) });
        }
    }

    if text_of("HasCrop").is_some_and(|has| has.eq_ignore_ascii_case("true")) {
        let side = |key: &str, otherwise: f32| number(key).unwrap_or(otherwise);
        let edges = [side("CropLeft", 0.0), side("CropTop", 0.0), side("CropRight", 1.0), side("CropBottom", 1.0)];

        let upright = field(text, "tiff:Orientation").is_some_and(|turn| turn.trim() == "1");
        let straight = side("CropAngle", 0.0).abs() < 1e-3;
        match (upright, straight) {
            (true, true) => document.set_crop(crop(edges), 0.0),
            (false, _) => ignore("crop on a turned photograph", true),
            (true, false) => ignore("straightened crop", true),
        }
    }

    Some(((!document.is_untouched()).then_some(document), ignored))
}

fn crop([left, top, right, bottom]: [f32; 4]) -> [f32; 4] {
    let (left, right) = (left.min(right), left.max(right));
    let (top, bottom) = (top.min(bottom), top.max(bottom));
    [left, top, right - left, bottom - top]
}

fn default_of(key: &str) -> f32 {
    match key {
        "Sharpness" => 40.0,
        "SharpenRadius" => 1.0,
        "SharpenDetail" => 25.0,
        "ColorNoiseReduction" => 25.0,
        "LuminanceNoiseReductionDetail" | "ColorNoiseReductionDetail" | "ColorNoiseReductionSmoothness" => 50.0,
        "PostCropVignetteMidpoint" | "PostCropVignetteFeather" | "GrainFrequency" | "ColorGradeBlending" => 50.0,
        "GrainSize" | "ParametricShadowSplit" => 25.0,
        "ParametricMidtoneSplit" => 50.0,
        "ParametricHighlightSplit" => 75.0,
        "Brightness" => 50.0,
        _ => 0.0,
    }
}

fn top_level(text: &str) -> (String, Vec<(String, String)>) {
    let mut kept = String::with_capacity(text.len());
    let mut nested = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("<crs:") {
        let after = &rest[at + 5..];
        let key: String = after.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        let close = format!("</crs:{key}>");
        let body_end = after.find(&close);
        match body_end.map(|end| &after[key.len()..end]) {
            Some(body) if body.contains("crs:") => {
                kept.push_str(&rest[..at]);
                nested.push((key.clone(), body.to_string()));
                rest = &after[body_end.unwrap() + close.len()..];
            }
            _ => {
                kept.push_str(&rest[..at + 5]);
                rest = after;
            }
        }
    }
    kept.push_str(rest);
    (kept, nested)
}

fn field(text: &str, name: &str) -> Option<String> {
    let attribute = format!("{name}=\"");
    if let Some(at) = text.find(&attribute) {
        let value = &text[at + attribute.len()..];
        return Some(unescape(&value[..value.find('"')?]));
    }
    let open = format!("<{name}>");
    let at = text.find(&open)? + open.len();
    let value = &text[at..];
    let value = &value[..value.find('<')?];
    Some(unescape(value.trim()))
}

fn bag(text: &str, name: &str) -> Vec<String> {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    let Some(at) = text.find(&open) else { return Vec::new() };
    let body = &text[at + open.len()..];
    let body = &body[..body.find(&close).unwrap_or(body.len())];
    body.split("<rdf:li")
        .skip(1)
        .filter_map(|item| Some(unescape(item.split_once('>')?.1.split('<').next()?.trim())))
        .filter(|item| !item.is_empty())
        .collect()
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNTOUCHED: &str = include_str!("../tests/sidecars/untouched.xmp");
    const EDITED: &str = include_str!("../tests/sidecars/edited.xmp");
    const TURNED: &str = include_str!("../tests/sidecars/turned.xmp");
    const MARKED: &str = include_str!("../tests/sidecars/marked.xmp");

    #[test]
    fn an_untouched_sidecar_is_no_edit_but_keeps_its_stars() {
        let sidecar = parse(UNTOUCHED);
        assert!(sidecar.edit.is_none(), "{:?}", sidecar.edit);
        assert_eq!(sidecar.rating, Some(3));
        assert!(sidecar.ignored.is_empty(), "{:?}", sidecar.ignored);
    }

    #[test]
    fn an_edited_sidecar_comes_across() {
        let sidecar = parse(EDITED);
        let edit = sidecar.edit.expect("an edit");
        let basic = edit.basic();
        assert_eq!((basic.tone.exposure, basic.tone.highlights, basic.presence.vibrance), (0.65, -40.0, 12.0));

        assert_eq!(basic.detail.sharpen, numa_core::document::Basic::default().detail.sharpen);
        let wb = edit.white_balance.expect("a white balance");
        assert_eq!((wb.temperature, wb.tint), (5900.0, -6.0));

        assert!(!edit.curve().is_identity());
        assert!(
            (edit.curve().value_at(64.0 / 255.0) - 70.0 / 255.0).abs() < 0.02,
            "{}",
            edit.curve().value_at(64.0 / 255.0)
        );
        let (rect, angle) = edit.crop().expect("a crop");
        assert!(rect.iter().zip([0.1, 0.05, 0.8, 0.9]).all(|(a, b)| (a - b).abs() < 1e-5), "{rect:?}");
        assert_eq!(angle, 0.0);
        for what in ["masks", "local corrections", "healing", "camera profile"] {
            assert!(sidecar.ignored.contains(&what), "{what} in {:?}", sidecar.ignored);
        }
        assert_eq!(sidecar.rating, Some(4));
        assert_eq!(sidecar.label, Label::Red);
        assert_eq!(
            sidecar.info.keywords,
            ["Places|Coast|beach", "sea & sky"],
            "a flat keyword that is a level is that keyword"
        );
    }

    #[test]
    fn a_lightroom_sidecar_brings_its_label_keywords_and_info() {
        let sidecar = parse(MARKED);
        assert!(sidecar.edit.is_none(), "every slider at its default");
        assert_eq!(sidecar.label, Label::Yellow);
        assert_eq!(sidecar.info.keywords, ["Places|Coast|Harbour", "Boats|Ferry", "evening"]);
        assert_eq!(sidecar.info.title, "Low tide & the ferry");
        assert_eq!(sidecar.info.copyright, "© Example Photographer");
        assert_eq!(sidecar.info.location, "Old Harbour, Port Town, Coast Region, Exampleland");
        assert!(!sidecar.is_empty());

        let purple = parse(&MARKED.replace("xmp:Label=\"Yellow\"", "xmp:Label=\"Purple\""));
        assert_eq!(purple.label, Label::None);
        assert_eq!(purple.info, sidecar.info);
    }

    #[test]
    fn numa_s_own_keywords_read_back() {
        let keywords = vec!["Places|Coast|Harbour".to_string(), "Boats".to_string(), "anna".to_string()];
        let flat = Info { keywords: keywords.clone(), ..Info::default() }.every_level();
        let li = |items: &[String]| items.iter().map(|item| format!("<rdf:li>{item}</rdf:li>")).collect::<String>();
        let text = format!("<dc:subject><rdf:Bag>{}</rdf:Bag></dc:subject><lr:hierarchicalSubject><rdf:Bag>{}</rdf:Bag></lr:hierarchicalSubject>", li(&flat), li(&keywords));
        assert_eq!(info(&text).keywords, keywords);
    }

    #[test]
    fn a_crop_on_a_turned_or_straightened_frame_is_listed_not_guessed() {
        let sidecar = parse(TURNED);
        let edit = sidecar.edit.expect("an edit");
        assert!(edit.crop().is_none());
        assert!(sidecar.ignored.contains(&"crop on a turned photograph"));

        let sidecar = parse(&EDITED.replace("crs:CropAngle=\"0\"", "crs:CropAngle=\"1.5\""));
        assert!(sidecar.edit.expect("an edit").crop().is_none());
        assert!(sidecar.ignored.contains(&"straightened crop"));
    }

    #[test]
    fn a_settings_file_already_applied_is_no_edit() {
        let text = EDITED.replace("crs:HasSettings=\"True\"", "crs:AlreadyApplied=\"True\" crs:HasSettings=\"True\"");
        assert!(parse(&text).edit.is_none());
    }

    #[test]
    fn the_sidecar_beside_a_raw_is_found_and_another_apps_is_not() {
        let root = std::env::temp_dir().join(format!("numa-sidecar-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let raw = root.join("A.RAF");
        std::fs::write(&raw, b"").unwrap();
        assert!(read(&raw).is_none());
        std::fs::write(
            root.join("A.RAF.xmp"),
            "<x:xmpmeta><rdf:Description xmlns:darktable=\"http://darktable.sf.net/\" xmp:Rating=\"2\"/></x:xmpmeta>",
        )
        .unwrap();
        assert!(read(&raw).is_none(), "a sidecar with no Camera Raw settings is another app's");
        std::fs::write(root.join("A.xmp"), EDITED).unwrap();
        assert_eq!(beside(&raw), Some(root.join("A.xmp")));
        assert!(read(&raw).is_some_and(|sidecar| sidecar.edit.is_some()));

        let library = root.join("library");
        std::fs::create_dir_all(&library).unwrap();
        copy_beside(&raw, &library.join("A.RAF"));
        assert_eq!(std::fs::read_to_string(library.join("A.xmp")).unwrap(), EDITED);
        std::fs::write(library.join("B.xmp"), "mine").unwrap();
        copy_beside(&raw, &library.join("B.RAF"));
        assert_eq!(std::fs::read_to_string(library.join("B.xmp")).unwrap(), "mine");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
