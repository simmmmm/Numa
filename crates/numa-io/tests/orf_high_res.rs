fn entry(tag: u16, kind: u16, count: u32, value: u32) -> Vec<u8> {
    [&tag.to_le_bytes()[..], &kind.to_le_bytes(), &count.to_le_bytes(), &value.to_le_bytes()].concat()
}

fn orf(width: u32) -> Vec<u8> {
    let (ascii, short, long, undefined) = (2u16, 3u16, 4u16, 7u16);
    let (make, model) = (b"OLYMPUS CORPORATION\0", b"PEN-F\0");
    let pixels = width * 2 * 2;

    let make_at = 8 + 2 + 7 * 12 + 4;
    let model_at = make_at + make.len() as u32;
    let exif_at = model_at + model.len() as u32;
    let note_at = exif_at + 2 + 12 + 4;

    let mut note = b"OLYMPUS\0II\x03\0".to_vec();
    note.extend_from_slice(&2u16.to_le_bytes());
    note.extend(entry(0x1017, short, 1, 420));
    note.extend(entry(0x1018, short, 1, 536));
    note.extend_from_slice(&0u32.to_le_bytes());
    let strip_at = note_at + note.len() as u32;

    let mut file = b"II\x2a\0\x08\0\0\0".to_vec();
    file.extend_from_slice(&7u16.to_le_bytes());
    file.extend(entry(0x0100, long, 1, width));
    file.extend(entry(0x0101, long, 1, 2));
    file.extend(entry(0x010f, ascii, make.len() as u32, make_at));
    file.extend(entry(0x0110, ascii, model.len() as u32, model_at));
    file.extend(entry(0x0111, long, 1, strip_at));
    file.extend(entry(0x0117, long, 1, pixels));
    file.extend(entry(0x8769, long, 1, exif_at));
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(make);
    file.extend_from_slice(model);
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend(entry(0x927c, undefined, note.len() as u32, note_at));
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend(note);
    file.resize(file.len() + pixels as usize, 0);
    file
}

fn pattern(width: u32) -> String {
    let source = rawler::rawsource::RawSource::new_from_slice(&orf(width));
    let decoder = rawler::get_decoder(&source).expect("an ORF");
    let raw = decoder.raw_image(&source, &Default::default(), false).expect("it decodes");
    assert_eq!(raw.width, width as usize);
    match raw.photometric {
        rawler::rawimage::RawPhotometricInterpretation::Cfa(config) => config.cfa.name,
        other => panic!("not a mosaic: {other:?}"),
    }
}

#[test]
fn a_high_res_shot_is_read_with_its_own_pattern() {

    assert_eq!(pattern(5200), "RGGB");
    assert_eq!(pattern(10400), "GRBG");
}
