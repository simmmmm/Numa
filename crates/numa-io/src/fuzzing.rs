use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use numa_core::document::Document;
use numa_core::image::LinearImage;
use rawler::decoders::RawDecodeParams;
use rawler::rawsource::RawSource;

pub fn rawler(data: &[u8]) {
    let source = RawSource::new_from_slice(data);
    let Ok(decoder) = rawler::get_decoder(&source) else { return };
    let params = RawDecodeParams::default();
    let _ = decoder.raw_metadata(&source, &params);
    let _ = decoder.raw_image(&source, &params, false);
    let _ = decoder.preview_image(&source, &params);
    let _ = decoder.full_image(&source, &params);
    let _ = decoder.thumbnail_image(&source, &params);
}

pub fn metadata(data: &[u8]) {
    let path = written(data, extension(data));
    let _ = crate::exif::stamp(&path);
    let _ = crate::exif::rating(&path);
    let _ = crate::exif::photograph_and_file(&path);
    let _ = crate::exif::position(&path);
    let _ = crate::capture::read(&path);
    let _ = crate::raw::summary(&path);
    let _ = crate::raw::camera_jpeg(&path, 256);
    if crate::video::is_video(&path) {
        let _ = crate::video::probe(&path);
    }
    let _ = std::fs::remove_file(&path);
}

pub fn sidecar(data: &[u8]) {
    let _ = crate::sidecar::parse(&String::from_utf8_lossy(data));
}

pub fn lightroom(data: &[u8]) {
    let Some((kind, text)) = data.split_first() else { return };
    let kind = ["xmp", "lrtemplate", "costyle"][*kind as usize % 3];
    let _ = crate::foreign::translate(&String::from_utf8_lossy(text), kind, "fuzz");
}

pub fn document(data: &[u8]) {
    if let Ok(document) = serde_json::from_slice::<Document>(data) {
        developed(&document);
    }
}

pub fn preset(data: &[u8]) {
    if let Ok(preset) = serde_json::from_slice::<crate::presets::Preset>(data) {
        let base = Document::new("fuzz.raf".into());
        developed(&crate::presets::at_strength(&base, &preset, 0.5));
    }
}

fn developed(document: &Document) {
    let source = LinearImage::new(8, 8, vec![0.25; 8 * 8 * 3]);
    let _ = numa_render::develop(document, source, &Default::default());
}

fn extension(data: &[u8]) -> &'static str {
    match data {
        [b'F', b'U', b'J', b'I', b'F', b'I', b'L', b'M', ..] => "raf",
        [0xFF, 0xD8, ..] => "jpg",
        [_, _, _, _, b'f', b't', b'y', b'p', b'c', b'r', b'x', ..] => "cr3",
        [_, _, _, _, b'f', b't', b'y', b'p', b'h', b'e', b'i', ..]
        | [_, _, _, _, b'f', b't', b'y', b'p', b'm', b'i', b'f', ..] => "heic",
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => "mov",
        [b'I', b'I', b'R', b'O', ..] | [b'I', b'I', b'R', b'S', ..] => "orf",
        _ => "dng",
    }
}

fn written(data: &[u8], extension: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::var_os("NUMA_FUZZ_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let name = format!("numa-fuzz-{}-{}.{extension}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    let path = Path::new(&dir).join(name);
    std::fs::write(&path, data).expect("the fuzz folder is writable");
    path
}
