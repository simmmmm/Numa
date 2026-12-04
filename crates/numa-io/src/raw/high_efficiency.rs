use std::io::Read;
use std::path::Path;

pub const SENTENCE: &str = "This photo is a Nikon High Efficiency raw, which Numa cannot read. \
The file is not changed. Set the camera to Lossless compressed, or convert the file to DNG.";

pub(crate) fn explained(path: &Path, err: impl ToString) -> String {
    match is_high_efficiency(path) {
        true => SENTENCE.to_string(),
        false => err.to_string(),
    }
}

pub fn is_high_efficiency(path: &Path) -> bool {
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path).and_then(|file| file.take(2 * 1024 * 1024).read_to_end(&mut bytes));
    read.is_ok() && matches!(nef_compression(&bytes), Some(13 | 14))
}

fn nef_compression(file: &[u8]) -> Option<u16> {
    use super::{tiff_entry, tiff_u32};
    let exif = tiff_u32(file, tiff_entry(file, tiff_u32(file, 4)? as usize, 0x8769)? + 8)? as usize;
    let note = tiff_u32(file, tiff_entry(file, exif, 0x927c)? + 8)? as usize;

    let note = file.get(note..)?.strip_prefix(b"Nikon\0")?.get(4..)?;
    let ifd = tiff_u32(note, 4)? as usize;
    let u16_at = |tiff: &[u8], at: usize, big: bool| {
        let raw: [u8; 2] = tiff.get(at..at + 2)?.try_into().ok()?;
        Some(if big { u16::from_be_bytes(raw) } else { u16::from_le_bytes(raw) })
    };
    if let Some(entry) = tiff_entry(note, ifd, 0x0093) {
        return u16_at(note, entry + 8, note.starts_with(b"MM"));
    }
    let block = tiff_u32(note, tiff_entry(note, ifd, 0x0051)? + 8)? as usize;
    u16_at(note, block + 10, false)
}
