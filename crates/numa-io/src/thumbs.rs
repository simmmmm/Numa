use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use image::{DynamicImage, RgbImage};

use crate::catalog::LIBRARY_DIR;
use crate::raw;

mod edited;

pub fn cache_dir() -> PathBuf {
    numa_core::paths::cache_dir().join("thumbs")
}

const CACHE_VERSION: u32 = 3;

fn cache_path(path: &Path, mtime: i64, max_edge: u32, edits: Option<&str>) -> PathBuf {
    cache_dir().join(key(path, mtime, max_edge, edits))
}

pub fn in_cache(path: &Path, mtime: i64, max_edge: u32, edits: Option<&str>) -> PathBuf {
    cache_path(path, mtime, max_edge, edits)
}

fn key(path: &Path, mtime: i64, max_edge: u32, edits: Option<&str>) -> String {
    let joined: Vec<String> = path.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
    let mut text = format!("{CACHE_VERSION}\0{}\0{mtime}\0{max_edge}", joined.join("/"));

    if let Some(edits) = edits {
        text.push('\0');
        text.push_str(&unstamped(edits));

        text.push_str(&format!("\0{:?}", crate::dcp::automatic()));

        if edits.contains(r#""type":"Beautify""#) {
            text.push_str("\0faces");
        }
    }
    let hash =
        text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ byte as u64).wrapping_mul(0x100_0000_01b3));
    format!("{hash:016x}.jpg")
}

fn unstamped(edits: &str) -> std::borrow::Cow<'_, str> {
    const STAMP: &str = r#","schema":"#;
    let Some(at) = edits.rfind(STAMP) else { return edits.into() };
    let digits = edits[at + STAMP.len()..].bytes().take_while(u8::is_ascii_digit).count();

    match digits > 0 && &edits[at + STAMP.len() + digits..] == "}" {
        true => format!("{}}}", &edits[..at]).into(),
        false => edits.into(),
    }
}

pub const LIBRARY_EDGE: u32 = 320;

fn library_path(path: &Path, mtime: i64, max_edge: u32, edits: Option<&str>) -> Option<PathBuf> {
    if max_edge != LIBRARY_EDGE {
        return None;
    }
    let root = library_root(path)?;
    let within = path.strip_prefix(&root).ok()?;
    Some(root.join(LIBRARY_DIR).join("thumbs").join(key(within, mtime, max_edge, edits)))
}

pub(crate) fn library_root(path: &Path) -> Option<PathBuf> {
    static ROOTS: Mutex<Option<HashMap<PathBuf, Option<PathBuf>>>> = Mutex::new(None);
    let dir = path.parent()?;
    let mut roots = ROOTS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    roots
        .get_or_insert_with(HashMap::new)
        .entry(dir.to_path_buf())
        .or_insert_with(|| dir.ancestors().find(|folder| folder.join(LIBRARY_DIR).is_dir()).map(Path::to_path_buf))
        .clone()
}

pub const STEPS: [u32; 4] = [640, 960, 1280, 1920];

fn at_least(max_edge: u32) -> impl Iterator<Item = u32> {

    let ladder = if max_edge != LIBRARY_EDGE { STEPS } else { Default::default() };
    std::iter::once(max_edge).chain(ladder.into_iter().filter(move |step| *step > max_edge))
}

fn found(path: &Path, mtime: i64, max_edge: u32, edits: Option<&str>) -> impl Iterator<Item = PathBuf> {
    stood_in(path).into_iter().chain(candidates(path, mtime, max_edge, edits))
}

static STAND_INS: Mutex<Option<HashMap<PathBuf, PathBuf>>> = Mutex::new(None);

fn stood_in(path: &Path) -> Option<PathBuf> {
    STAND_INS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref()?.get(path).cloned()
}

pub(crate) fn stand_in(path: PathBuf, file: PathBuf) {
    STAND_INS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(path, file);
}

pub(crate) fn forget_stand_in(path: &Path) {
    if let Some(map) = STAND_INS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_mut() {
        map.remove(path);
    }
}

pub(crate) fn forget_stand_ins(root: &Path) {
    if let Some(map) = STAND_INS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_mut() {
        map.retain(|path, _| !path.starts_with(root));
    }
}

pub(crate) fn largest_cached(path: &Path, mtime: i64, edits: Option<&str>) -> Option<PathBuf> {
    let edges = || STEPS.into_iter().rev().chain([LIBRARY_EDGE]);
    let wanted = edits.into_iter().flat_map(move |edits| edges().map(move |edge| (edge, Some(edits))));
    wanted
        .chain(edges().map(|edge| (edge, None)))
        .map(|(edge, edits)| cache_path(path, mtime, edge, edits))
        .find(|file| file.exists())
}

fn candidates(path: &Path, mtime: i64, max_edge: u32, edits: Option<&str>) -> impl Iterator<Item = PathBuf> {
    library_path(path, mtime, max_edge, edits).into_iter().chain([cache_path(path, mtime, max_edge, edits)])
}

pub fn cached(path: &Path, mtime: i64, max_edge: u32, edits: Option<&str>) -> Option<PathBuf> {
    at_least(max_edge).find_map(|edge| found(path, mtime, edge, edits).find(|cached| cached.exists()))
}

pub fn any_cached(path: &Path, mtime: i64, edits: Option<&str>) -> Option<PathBuf> {
    std::iter::once(LIBRARY_EDGE)
        .chain(STEPS)
        .find_map(|edge| found(path, mtime, edge, edits).find(|cached| cached.exists()))
}

pub fn is_cached(path: &Path, mtime: i64, max_edge: u32, edits: Option<&str>) -> bool {
    cached(path, mtime, max_edge, edits).is_some()
}

pub fn load_cached(path: &Path, mtime: i64, max_edge: u32, edits: Option<&str>) -> Option<RgbImage> {
    let found = at_least(max_edge).find_map(|edge| {
        found(path, mtime, edge, edits).find_map(|cached| {
            let image = image::open(&cached).ok()?;
            used(&cached);
            Some(image)
        })
    })?;
    Some(
        match found.width().max(found.height()) > max_edge {
            true => shrunk(found, max_edge),
            false => found,
        }
        .into_rgb8(),
    )
}

pub fn developed(path: &Path, edits: Option<String>) -> Option<String> {
    edits.or_else(|| {
        crate::raw::is_raw(path)
            .then(|| serde_json::to_string(&numa_core::document::Document::new(path.display().to_string())).ok())
            .flatten()
    })
}

pub fn cover_edge(asked: u32) -> u32 {
    asked.clamp(1024, 4096).div_ceil(512) * 512
}

pub fn load(path: &Path, mtime: i64, max_edge: u32, edits: Option<&str>) -> Result<RgbImage, String> {
    make(path, mtime, max_edge, edits, false)
}

pub fn load_card(path: &Path, mtime: i64, max_edge: u32, edits: Option<&str>) -> Result<RgbImage, String> {
    make(path, mtime, max_edge, edits, true)
}

fn make(path: &Path, mtime: i64, max_edge: u32, edits: Option<&str>, card: bool) -> Result<RgbImage, String> {
    if let Some(image) = load_cached(path, mtime, max_edge, edits) {
        return Ok(image);
    }
    let smaller = from_larger(path, mtime, max_edge, edits);
    if smaller.is_none() && card && edits.is_some() && cfg!(target_vendor = "apple") && numa_core::power::frugal() {
        return make(path, mtime, max_edge, None, card);
    }
    let image = match (smaller, edits) {
        (Some(image), _) => image,
        (None, Some(edits)) if card => numa_core::power::cards(|| edited::render(path, max_edge, edits))?,
        (None, Some(edits)) => edited::render(path, max_edge, edits)?,
        (None, None) => raw::load_thumbnail(path, max_edge)?,
    };

    let _ = candidates(path, mtime, max_edge, edits).find(|cached| {
        cached.parent().is_some_and(|parent| std::fs::create_dir_all(parent).is_ok())
            && save_atomic(cached, |out| write_jpeg(&image, out)).is_ok()
    });

    if edits.is_some() {
        forget(path, mtime, max_edge, None);
    }

    Ok(image)
}

pub fn shrunk(image: DynamicImage, edge: u32) -> DynamicImage {
    let (width, height) = (image.width(), image.height());
    if width.max(height) <= edge || width.min(height) == 0 {
        return image;
    }
    let ratio = f64::min(f64::from(edge) / f64::from(width), f64::from(edge) / f64::from(height));
    let fit = |side: u32| ((f64::from(side) * ratio).round() as u32).max(1);
    shrunk_to(image, fit(width), fit(height))
}

pub fn shrunk_to(image: DynamicImage, width: u32, height: u32) -> DynamicImage {
    shrunk_from(&image, width, height)
}

pub fn shrunk_from(image: &DynamicImage, width: u32, height: u32) -> DynamicImage {
    use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions, Resizer};
    let mut small = DynamicImage::new(width, height, image.color());
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Box));
    match Resizer::new().resize(image, &mut small, &options) {
        Ok(()) => small,

        Err(_) => image.thumbnail_exact(width, height),
    }
}

fn from_larger(path: &Path, mtime: i64, max_edge: u32, edits: Option<&str>) -> Option<RgbImage> {
    if max_edge != LIBRARY_EDGE {
        return None;
    }
    let larger = STEPS
        .into_iter()
        .find_map(|step| candidates(path, mtime, step, edits).find_map(|cached| image::open(&cached).ok()))?;
    Some(shrunk(larger, max_edge).into_rgb8())
}

fn write_jpeg(image: &RgbImage, out: &mut impl std::io::Write) -> std::io::Result<()> {
    let size = (u16::try_from(image.width()), u16::try_from(image.height()));
    let (Ok(width), Ok(height)) = size else { return Err(std::io::Error::other("too large for a JPEG")) };
    let mut bytes = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut bytes, 75);
    encoder.set_sampling_factor(jpeg_encoder::SamplingFactor::F_1_1);
    encoder.encode(image.as_raw(), width, height, jpeg_encoder::ColorType::Rgb).map_err(std::io::Error::other)?;
    out.write_all(&bytes)
}

fn save_atomic(
    path: &Path,
    write: impl FnOnce(&mut std::io::BufWriter<std::fs::File>) -> std::io::Result<()>,
) -> std::io::Result<()> {
    use std::io::Write;
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temp = path.with_file_name(format!(".{name}.{}.{count}.tmp", std::process::id()));
    let done = (|| {
        let mut out = std::io::BufWriter::new(std::fs::File::create(&temp)?);
        write(&mut out)?;
        out.flush()?;
        out.into_inner().map_err(|err| err.into_error())?.sync_all()?;
        std::fs::rename(&temp, path)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    done
}

pub fn render(path: &Path, max_edge: u32, edits: &str) -> Result<RgbImage, String> {
    edited::render(path, max_edge, edits)
}

pub const CACHE_BUDGET: u64 = 2 << 30;

const DAY: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

fn used(cached: &Path) {
    if !cached.starts_with(cache_dir()) {
        return;
    }
    let now = std::time::SystemTime::now();
    let stale = std::fs::metadata(cached)
        .and_then(|meta| meta.modified())
        .is_ok_and(|modified| now.duration_since(modified).is_ok_and(|age| age > DAY));
    if stale {
        let _ = std::fs::File::options().write(true).open(cached).and_then(|file| file.set_modified(now));
    }
}

pub fn prune(budget: u64) -> u64 {
    prune_dir(&cache_dir(), budget)
}

fn prune_dir(dir: &Path, budget: u64) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok().filter(|meta| meta.is_file())?;
            Some((meta.modified().ok()?, meta.len(), entry.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
    if total <= budget {
        return 0;
    }
    files.sort_by_key(|(modified, _, _)| *modified);
    let target = budget / 4 * 3;
    let mut removed = 0;
    for (_, size, path) in files {
        if total <= target {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= size;
            removed += size;
        }
    }
    removed
}

pub fn store(path: &Path, mtime: i64, max_edge: u32, edits: Option<&str>, image: &RgbImage) {
    let _ = candidates(path, mtime, max_edge, edits).find(|cached| {
        cached.parent().is_some_and(|parent| std::fs::create_dir_all(parent).is_ok())
            && save_atomic(cached, |out| write_jpeg(image, out)).is_ok()
    });
    if edits.is_some() {
        forget(path, mtime, max_edge, None);
    }
}

pub fn forget(path: &Path, mtime: i64, max_edge: u32, edits: Option<&str>) {
    for cached in candidates(path, mtime, max_edge, edits) {
        let _ = std::fs::remove_file(cached);
    }
}

pub fn cached_size(path: &Path, mtime: i64, max_edge: u32) -> Option<(u32, u32)> {
    use std::io::Read;

    let file = found(path, mtime, max_edge, None).find_map(|cached| std::fs::File::open(cached).ok())?;
    let mut reader = std::io::BufReader::with_capacity(1024, file);
    let mut marker = [0u8; 4];
    reader.read_exact(&mut marker[..2]).ok()?;
    if marker[..2] != [0xFF, 0xD8] {
        return None;
    }

    loop {
        reader.read_exact(&mut marker).ok()?;
        if marker[0] != 0xFF {
            return None;
        }
        let length = u16::from_be_bytes([marker[2], marker[3]]) as usize;

        if matches!(marker[1], 0xC0..=0xCF) && !matches!(marker[1], 0xC4 | 0xC8 | 0xCC) {
            let mut frame = [0u8; 5];
            reader.read_exact(&mut frame).ok()?;
            let height = u16::from_be_bytes([frame[1], frame[2]]) as u32;
            let width = u16::from_be_bytes([frame[3], frame[4]]) as u32;
            return (width > 0 && height > 0).then_some((width, height));
        }
        std::io::copy(&mut reader.by_ref().take(length.checked_sub(2)? as u64), &mut std::io::sink()).ok()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_forgets_what_was_used_longest_ago() {
        let dir = std::env::temp_dir().join(format!("numa-thumbs-prune-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let now = std::time::SystemTime::now();
        for (index, days) in [5u64, 1, 3, 0].into_iter().enumerate() {
            let file = dir.join(format!("{index}.jpg"));
            std::fs::write(&file, vec![0u8; 100]).unwrap();
            let file = std::fs::File::options().write(true).open(&file).unwrap();
            file.set_modified(now - DAY * days as u32).unwrap();
        }
        assert_eq!(prune_dir(&dir, 400), 0, "at the budget");
        assert_eq!(prune_dir(&dir, 300), 200, "down to 225: the two oldest go");
        let mut left: Vec<String> =
            std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["1.jpg", "3.jpg"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_write_leaves_nothing_under_the_final_name() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("numa-thumbs-atomic-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("0123.jpg");
        let cut = save_atomic(&target, |out| {
            out.write_all(b"half a jpeg")?;
            Err(std::io::Error::other("power cut"))
        });
        assert!(cut.is_err());
        assert!(!target.exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "no temporary file stays");
        save_atomic(&target, |out| out.write_all(b"whole")).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"whole");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_schema_stamp_does_not_rename_an_edited_thumbnail() {
        let before = r#"{"source":{"path":"a/b.RAF"},"operations":[],"moment":7}"#;
        assert_eq!(
            key(Path::new("a/b.RAF"), 1, 320, Some(before)),
            "fd0348f10de28b8e.jpg",
            "the name it was made under"
        );
        for stamp in [1, numa_core::document::SCHEMA, 12] {
            let stamped = format!("{},\"schema\":{stamp}}}", &before[..before.len() - 1]);
            assert_eq!(key(Path::new("a/b.RAF"), 1, 320, Some(&stamped)), "fd0348f10de28b8e.jpg", "{stamped}");
        }

        let document: numa_core::document::Document = serde_json::from_str(before).unwrap();
        let written = serde_json::to_string(&document).unwrap();
        assert!(written.ends_with(&format!(",\"schema\":{}}}", numa_core::document::SCHEMA)), "{written}");
        assert_eq!(unstamped(&written), written.rsplit_once(",\"schema\"").unwrap().0.to_string() + "}");
        assert_eq!(unstamped(r#"{"caption":"x,\"schema\":2"}"#), r#"{"caption":"x,\"schema\":2"}"#);
        assert_ne!(
            key(Path::new("a/b.RAF"), 1, 320, Some(r#"{"moment":8}"#)),
            key(Path::new("a/b.RAF"), 1, 320, Some(r#"{"moment":7}"#))
        );
    }

    #[test]
    fn a_thumbnail_name_does_not_depend_on_the_build() {
        assert_eq!(
            key(Path::new("2024/Holiday/DSCF0001.RAF"), 1_700_000_000, 320, None),
            key(Path::new("2024/Holiday/DSCF0001.RAF"), 1_700_000_000, 320, None)
        );
        let text = format!("{CACHE_VERSION}\0a/b.RAF\01\0320");
        let expected = text
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ byte as u64).wrapping_mul(0x100_0000_01b3));
        assert_eq!(key(Path::new("a/b.RAF"), 1, 320, None), format!("{expected:016x}.jpg"));

        let edited = key(Path::new("a/b.RAF"), 1, 320, Some(r#"{"exposure":0.5}"#));
        assert_ne!(edited, key(Path::new("a/b.RAF"), 1, 320, None));
        assert_ne!(edited, key(Path::new("a/b.RAF"), 1, 320, Some(r#"{"exposure":0.6}"#)));

        let mut document = numa_core::document::Document::new("a/b.RAF".into());
        document.set_beautify(numa_core::beautify::Beautify { skin: 50.0, ..Default::default() });
        assert!(serde_json::to_string(&document).unwrap().contains(r#""type":"Beautify""#));
    }

    #[test]
    fn second_load_comes_from_cache() {
        const MTIME: i64 = 1_700_000_000;

        let dir = std::env::temp_dir().join(format!("numa-thumbs-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        numa_core::paths::use_test_cache(
            std::env::temp_dir().join(format!("numa-thumbs-test-cache-{}", std::process::id())),
        );
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("photo.png");
        RgbImage::from_fn(900, 600, |x, y| image::Rgb([x as u8, y as u8, 9])).save(&source).unwrap();

        let first = load(&source, MTIME, 200, None).unwrap();
        assert_eq!((first.width(), first.height()), (200, 133));

        let cached = cache_path(&source, MTIME, 200, None);
        assert!(cached.exists(), "first load must populate the cache");

        assert_eq!(cached_size(&source, MTIME, 200), Some((200, 133)));
        assert_eq!(cached_size(&source, MTIME, 400), None);

        std::fs::remove_file(&source).unwrap();
        let second = load(&source, MTIME, 200, None).unwrap();
        assert_eq!((second.width(), second.height()), (200, 133));

        assert!(load(&source, MTIME + 1, 200, None).is_err(), "newer mtime must invalidate");
        assert!(load(&source, MTIME, 400, None).is_err(), "another size is another entry");

        std::fs::remove_file(&cached).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_librarys_size_is_made_from_a_bigger_one_kept() {
        const MTIME: i64 = 1_700_000_000;
        numa_core::paths::use_test_cache(
            std::env::temp_dir().join(format!("numa-thumbs-test-cache-{}", std::process::id())),
        );
        let gone = std::env::temp_dir().join(format!("numa-thumbs-larger-{}", std::process::id())).join("photo.raf");
        for edits in [None, Some("{\"an\":\"edit\"}")] {
            assert!(load(&gone, MTIME, LIBRARY_EDGE, edits).is_err(), "nothing kept, nothing to decode");
            store(&gone, MTIME, 1280, edits, &RgbImage::from_fn(1280, 853, |x, y| image::Rgb([x as u8, y as u8, 9])));
            let small = load(&gone, MTIME, LIBRARY_EDGE, edits).unwrap();
            assert_eq!((small.width(), small.height()), (320, 213));
            let kept = cache_path(&gone, MTIME, LIBRARY_EDGE, edits);
            assert!(kept.exists(), "and it is kept");
            for edge in [LIBRARY_EDGE, 1280] {
                std::fs::remove_file(cache_path(&gone, MTIME, edge, edits)).unwrap();
            }
        }
    }

    #[test]
    fn an_edited_thumbnail_is_the_edit() {
        use numa_core::document::{Basic, Document};

        const MTIME: i64 = 1_700_000_000;

        let dir = std::env::temp_dir().join(format!("numa-thumbs-edited-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        numa_core::paths::use_test_cache(
            std::env::temp_dir().join(format!("numa-thumbs-test-cache-{}", std::process::id())),
        );
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("photo.png");
        RgbImage::from_pixel(300, 200, image::Rgb([128, 128, 128])).save(&source).unwrap();

        let stack = |exposure: f32| {
            let mut document = Document::new(source.display().to_string());
            document.set_basic(Basic::with(|b| b.tone.exposure = exposure));
            serde_json::to_string(&document).unwrap()
        };
        let (dark, bright) = (stack(-1.0), stack(1.0));

        let grey = |image: &RgbImage| image.get_pixel(image.width() / 2, image.height() / 2).0[0];
        assert!(
            grey(&load(&source, MTIME, 64, Some(&dark)).unwrap())
                < grey(&load(&source, MTIME, 64, Some(&bright)).unwrap()),
            "two stops apart has to look two stops apart"
        );

        assert!(cache_path(&source, MTIME, 64, Some(&dark)).exists());
        assert!(cache_path(&source, MTIME, 64, Some(&bright)).exists());
        assert!(!cache_path(&source, MTIME, 64, None).exists(), "nothing was asked for unedited");

        std::fs::remove_file(&source).unwrap();
        assert!(load(&source, MTIME, 64, Some(&dark)).is_ok(), "an edited thumbnail is cached too");
        assert!(load(&source, MTIME, 64, Some(&stack(0.5))).is_err(), "a changed stack is a miss");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_moved_library_brings_its_thumbnails() {
        const MTIME: i64 = 1_700_000_000;

        let dir = std::env::temp_dir().join(format!("numa-thumbs-library-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        numa_core::paths::use_test_cache(
            std::env::temp_dir().join(format!("numa-thumbs-test-cache-{}", std::process::id())),
        );
        let here = dir.join("here");
        std::fs::create_dir_all(here.join(LIBRARY_DIR)).unwrap();
        std::fs::create_dir_all(here.join("shoot")).unwrap();
        let source = here.join("shoot/photo.png");
        RgbImage::from_fn(900, 600, |x, y| image::Rgb([x as u8, y as u8, 9])).save(&source).unwrap();

        load(&source, MTIME, LIBRARY_EDGE, None).unwrap();
        assert!(!cache_path(&source, MTIME, LIBRARY_EDGE, None).exists(), "the grid's size is not in the cache");
        load(&source, MTIME, 640, None).unwrap();
        assert!(cache_path(&source, MTIME, 640, None).exists(), "a larger size is");

        let there = dir.join("there");
        std::fs::rename(&here, &there).unwrap();
        let moved = there.join("shoot/photo.png");
        std::fs::remove_file(&moved).unwrap();
        assert_eq!(cached_size(&moved, MTIME, LIBRARY_EDGE), Some((320, 213)));
        assert!(load(&moved, MTIME, LIBRARY_EDGE, None).is_ok());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_cover_of_a_raw_without_edits_is_developed_and_its_edge_is_kept_to_a_few_sizes() {
        assert!(developed(Path::new("/p/DSCF0001.RAF"), None).is_some_and(|json| json.contains("DSCF0001.RAF")));
        assert_eq!(developed(Path::new("/p/a.jpg"), None), None, "a JPEG is its own picture");
        assert_eq!(
            developed(Path::new("/p/a.RAF"), Some("{mine}".into())).as_deref(),
            Some("{mine}"),
            "its own edits stay"
        );
        assert_eq!((cover_edge(300), cover_edge(2304), cover_edge(9000)), (1024, 2560, 4096));
    }
}
