use crate::export::{Description, ExportSettings};

pub fn description(settings: &ExportSettings, about: &Description, extra: Option<(String, String)>) -> Option<String> {
    let mut attributes = String::new();
    let mut elements = String::new();
    let list = |kind: &str, items: &[String]| {
        let items: String = items.iter().map(|item| format!("<rdf:li>{}</rdf:li>", escape(item))).collect();
        format!("<rdf:{kind}>{items}</rdf:{kind}>")
    };
    if !settings.creator.trim().is_empty() {
        elements += &format!("<dc:creator>{}</dc:creator>", list("Seq", &[settings.creator.trim().to_string()]));
    }

    let copyright =
        Some(about.info.copyright.trim()).filter(|own| !own.is_empty()).unwrap_or(settings.copyright.trim());
    if !copyright.is_empty() {
        let rights = escape(copyright);
        elements +=
            &format!(r#"<dc:rights><rdf:Alt><rdf:li xml:lang="x-default">{rights}</rdf:li></rdf:Alt></dc:rights>"#);
        attributes += r#" xmpRights:Marked="True""#;
    }
    if settings.no_ai_training {
        attributes += r#" plus:DataMining="http://ns.useplus.org/ldf/vocab/DMI-PROHIBITED-AIMLTRAINING""#;
    }
    if settings.keywords {
        if about.rating > 0 {
            attributes += &format!(r#" xmp:Rating="{}""#, about.rating.min(5));
        }

        if let Some(caption) = about.caption.as_deref().map(str::trim).filter(|caption| !caption.is_empty()) {
            elements += &format!(
                r#"<dc:description><rdf:Alt><rdf:li xml:lang="x-default">{}</rdf:li></rdf:Alt></dc:description>"#,
                escape(caption)
            );
        }
        if let Some(label) = Some(about.label).filter(|label| *label != crate::catalog::Label::None) {
            attributes += &format!(r#" xmp:Label="{}""#, label.word());
        }
        if !about.info.title.is_empty() {
            elements += &format!(
                r#"<dc:title><rdf:Alt><rdf:li xml:lang="x-default">{}</rdf:li></rdf:Alt></dc:title>"#,
                escape(&about.info.title)
            );
        }

        if !about.info.location.is_empty() && !settings.strip_location {
            attributes += &format!(r#" Iptc4xmpCore:Location="{}""#, escape(&about.info.location));
        }
        let keywords = subjects(about);
        if !keywords.is_empty() {
            elements += &format!("<dc:subject>{}</dc:subject>", list("Bag", &keywords));
        }

        if !about.info.keywords.is_empty() {
            elements +=
                &format!("<lr:hierarchicalSubject>{}</lr:hierarchicalSubject>", list("Bag", &about.info.keywords));
        }
        if !about.people.is_empty() {
            elements +=
                &format!("<Iptc4xmpExt:PersonInImage>{}</Iptc4xmpExt:PersonInImage>", list("Bag", &about.people));
        }
    }
    if let Some((more_attributes, more_elements)) = extra {
        attributes += &more_attributes;
        elements += &more_elements;
    }
    if attributes.is_empty() && elements.is_empty() {
        return None;
    }
    Some(format!(
        r#"<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:Iptc4xmpExt="http://iptc.org/std/Iptc4xmpExt/2008-02-29/" xmlns:xmpRights="http://ns.adobe.com/xap/1.0/rights/" xmlns:plus="http://ns.useplus.org/ldf/xmp/1.0/" xmlns:lr="http://ns.adobe.com/lightroom/1.0/" xmlns:Iptc4xmpCore="http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/"{attributes}>{elements}</rdf:Description>"#
    ))
}

pub fn subjects(about: &Description) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    about
        .people
        .iter()
        .chain(&about.albums)
        .cloned()
        .chain(about.info.every_level())
        .filter(|keyword| seen.insert(keyword.to_lowercase()))
        .collect()
}

pub fn packet(description: &str) -> String {
    format!(
        r#"<?xpacket begin="﻿" id="W5M0MpCehiHzreSzNTczkc9d"?><x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Numa"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">{description}</rdf:RDF></x:xmpmeta><?xpacket end="w"?>"#
    )
}

pub fn segment(description: &str) -> Vec<u8> {
    let body = [b"http://ns.adobe.com/xap/1.0/\0".as_slice(), packet(description).as_bytes()].concat();
    let mut segment = vec![0xFF, 0xE1];
    segment.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
    segment.extend_from_slice(&body);
    segment
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_and_the_photographer_are_described() {
        let settings =
            ExportSettings { creator: "Sam".into(), copyright: "© 2026 T & co".into(), ..ExportSettings::default() };
        let caption = Some(" Low tide & a <red> boat,\nbefore six. ".to_string());
        let about = Description {
            rating: 4,
            people: vec!["Anna".into()],
            albums: vec!["Portfolio".into()],
            caption,
            ..Description::default()
        };
        let text = description(&settings, &about, None).unwrap();
        assert!(text.contains(r#"xmp:Rating="4""#));
        assert!(text.contains("<dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">Low tide &amp; a &lt;red&gt; boat,\nbefore six.</rdf:li></rdf:Alt></dc:description>"), "{text}");
        assert!(text.contains("<dc:creator><rdf:Seq><rdf:li>Sam</rdf:li></rdf:Seq></dc:creator>"));
        assert!(text.contains("© 2026 T &amp; co"));
        assert!(text
            .contains("<dc:subject><rdf:Bag><rdf:li>Anna</rdf:li><rdf:li>Portfolio</rdf:li></rdf:Bag></dc:subject>"));
        assert!(text.contains("<Iptc4xmpExt:PersonInImage><rdf:Bag><rdf:li>Anna</rdf:li>"));
        assert!(text.contains(r#"xmpRights:Marked="True""#), "a copyright marks the file as rights-managed");
        assert!(
            text.contains(r#"plus:DataMining="http://ns.useplus.org/ldf/vocab/DMI-PROHIBITED-AIMLTRAINING""#),
            "no AI training, by default"
        );

        let quiet = ExportSettings { keywords: false, no_ai_training: false, ..ExportSettings::default() };
        assert_eq!(description(&quiet, &about, None), None, "nothing asked for, nothing written");
        let plain = Description { caption: Some("  ".into()), ..Description::default() };
        assert!(
            !description(&ExportSettings::default(), &plain, None).unwrap_or_default().contains("dc:description"),
            "no words, no caption"
        );
    }

    #[test]
    fn labels_and_keywords_are_described() {
        use crate::catalog::{Info, Label};
        let info = Info {
            title: "Low <tide>".into(),
            copyright: "© Alex".into(),
            location: "Harbour".into(),
            keywords: vec!["Places|Coast|Harbour".into(), "Boats".into(), "anna".into()],
        };
        let about = Description { people: vec!["Anna".into()], label: Label::Green, info, ..Description::default() };
        let settings = ExportSettings { copyright: "© Sam".into(), ..ExportSettings::default() };
        let text = description(&settings, &about, None).unwrap();
        assert!(text.contains(r#"xmp:Label="Green""#), "{text}");
        assert!(text.contains(
            r#"<dc:title><rdf:Alt><rdf:li xml:lang="x-default">Low &lt;tide&gt;</rdf:li></rdf:Alt></dc:title>"#
        ));
        assert!(text.contains("© Alex") && !text.contains("© Sam"), "its own copyright wins");
        assert!(text.contains(r#"Iptc4xmpCore:Location="Harbour""#));
        assert!(text.contains("<dc:subject><rdf:Bag><rdf:li>Anna</rdf:li><rdf:li>Places</rdf:li><rdf:li>Coast</rdf:li><rdf:li>Harbour</rdf:li><rdf:li>Boats</rdf:li></rdf:Bag></dc:subject>"), "{text}");
        assert!(text.contains("<lr:hierarchicalSubject><rdf:Bag><rdf:li>Places|Coast|Harbour</rdf:li><rdf:li>Boats</rdf:li><rdf:li>anna</rdf:li></rdf:Bag></lr:hierarchicalSubject>"));
        let away = ExportSettings { strip_location: true, ..settings };
        assert!(!description(&away, &about, None).unwrap().contains("Location"), "the place stays behind with the GPS");
    }
}
