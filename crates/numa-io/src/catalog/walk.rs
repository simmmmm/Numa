use super::*;

pub type Known = HashMap<PathBuf, (i64, Option<crate::exif::Stamp>)>;

#[derive(Debug, Default)]
pub struct Scan {

    pub files: Vec<(PathBuf, i64, crate::exif::Stamp)>,
    pub complete: bool,

    pub unchanged: bool,

    pub folders: Vec<(PathBuf, Option<std::time::SystemTime>)>,

    pub videos: bool,

    pub sidecars: Vec<(PathBuf, crate::sidecar::Sidecar)>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Changes {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,

    pub sidecars: SidecarReport,
}

impl Changes {
    pub fn any(&self) -> bool {
        self.added + self.updated + self.removed > 0
    }
}

pub fn scan(root: &Path, known: &Known) -> Scan {
    scan_in(root, known, false, None)
}

pub fn scan_counted(root: &Path, known: &Known, walk: &Walk) -> Scan {
    scan_in(root, known, false, Some(walk))
}

#[derive(Default)]
pub struct Walk {
    pub read: std::sync::atomic::AtomicUsize,
    pub paused: std::sync::atomic::AtomicBool,
    pub stopped: std::sync::atomic::AtomicBool,
}

impl Walk {

    fn go_on(&self) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        while self.paused.load(Relaxed) && !self.stopped.load(Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        !self.stopped.load(Relaxed)
    }
}

pub fn scan_with_videos(root: &Path, known: &Known) -> Scan {
    scan_in(root, known, true, None)
}

fn scan_in(root: &Path, known: &Known, videos: bool, walk: Option<&Walk>) -> Scan {
    let (paths, mut complete, folders) = walk_images(root, videos, walk);
    let all = paths.len();
    let read = |path: PathBuf| {

        if walk.is_some_and(|walk| !walk.go_on()) {
            return None;
        }
        let mtime = mtime_secs(&path);

        let stamp = match known.get(&path) {
            Some((was, Some(stamp))) if *was == mtime => stamp.clone(),
            _ if crate::video::is_video(&path) => crate::video::stamp(&path),
            _ => crate::exif::stamp(&path),
        };
        if let Some(walk) = walk {
            walk.read.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        Some((path, mtime, stamp))
    };

    let files: Vec<(PathBuf, i64, crate::exif::Stamp)> =
        match rayon::ThreadPoolBuilder::new().num_threads(rayon::current_num_threads().min(8)).build() {
            Ok(pool) => pool.install(|| {
                use rayon::prelude::*;
                paths.into_par_iter().filter_map(read).collect()
            }),
            Err(_) => paths.into_iter().map_while(read).collect(),
        };
    complete &= files.len() == all;

    let unchanged = complete
        && files.len() == known.len()
        && files
            .iter()
            .all(|(path, mtime, _)| known.get(path).is_some_and(|(was, stamp)| was == mtime && stamp.is_some()));
    let sidecars = sidecars::read_new(&files, known);
    let mut scan = Scan { files, complete, unchanged, folders, videos, sidecars };
    if videos {
        scan.marks_only();
    }
    scan
}

impl Scan {

    pub fn marks_only(&mut self) {
        for (_, sidecar) in &mut self.sidecars {
            sidecar.edit = None;
            sidecar.ignored.clear();
        }
        self.sidecars.retain(|(_, sidecar)| !sidecar.is_empty());
    }

    pub fn offer_sidecars_on_first_walk(&mut self, known: &Known) {
        if known.is_empty() {
            self.sidecars.clear();
        }
    }
}

pub fn moved(folders: &[(PathBuf, Option<std::time::SystemTime>)]) -> bool {
    folders.iter().any(|(folder, was)| std::fs::metadata(folder).and_then(|meta| meta.modified()).ok() != *was)
}

fn mtime_secs(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|delta| delta.as_secs() as i64)
        .unwrap_or(0)
}

pub fn skipped(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy();
    matches!(
        name.as_ref(),
        "edited"
            | LIBRARY_DIR
            | "@eaDir"
            | "#recycle"
            | "#snapshot"
            | "@Recycle"
            | "@Recently-Snapshot"
            | ".@__thumb"
            | "$RECYCLE.BIN"
            | "System Volume Information"
            | "lost+found"
            | ".AppleDouble"
            | ".Spotlight-V100"
            | ".fseventsd"
            | ".Trashes"
            | ".thumbnails"
    ) || name.starts_with(".Trash-")
}

pub fn photo_folders(root: &Path) -> Vec<(PathBuf, usize)> {
    let (found, _, folders) = walk_images(root, false, None);
    let mut counts: std::collections::BTreeMap<PathBuf, usize> =
        folders.into_iter().map(|(folder, _)| (folder, 0)).collect();
    for file in found {
        if let Some(count) = file.parent().and_then(|folder| counts.get_mut(folder)) {
            *count += 1;
        }
    }
    counts.into_iter().collect()
}

fn walk_images(
    root: &Path,
    videos: bool,
    walk: Option<&Walk>,
) -> (Vec<PathBuf>, bool, Vec<(PathBuf, Option<std::time::SystemTime>)>) {
    let mut found = Vec::new();
    let mut complete = true;
    let mut pending = vec![root.to_path_buf()];
    let mut folders = Vec::new();

    while let Some(dir) = pending.pop() {
        if walk.is_some_and(|walk| !walk.go_on()) {
            complete = false;
            break;
        }

        folders.push((dir.clone(), std::fs::metadata(&dir).and_then(|meta| meta.modified()).ok()));
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(err) => {
                log::warn!("{}: {err}", dir.display());
                complete = false;
                continue;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(err) => {
                    log::warn!("{}: {err}", dir.display());
                    complete = false;
                    continue;
                }
            };
            let path = entry.path();

            let is_dir = match entry.file_type() {
                Ok(kind) if kind.is_symlink() => path.is_dir(),
                Ok(kind) => kind.is_dir(),
                Err(_) => path.is_dir(),
            };
            if is_dir {
                if path.file_name().is_some_and(skipped) {
                    continue;
                }
                pending.push(path);
            } else if raw::is_supported(&path) || videos && crate::video::is_video(&path) {
                found.push(path);
            }
        }
    }

    (found, complete, folders)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_counted_walk_counts_every_file_it_reads() {
        let root = std::env::temp_dir().join(format!("numa-walk-counted-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Day 2")).unwrap();
        for name in ["A.RAF", "B.JPG", "Day 2/C.NEF"] {
            std::fs::write(root.join(name), b"").unwrap();
        }
        let walk = super::Walk::default();
        let found = super::scan_counted(&root, &Default::default(), &walk);
        assert_eq!((found.files.len(), walk.read.into_inner()), (3, 3));
        let stopped = super::Walk::default();
        stopped.stopped.store(true, std::sync::atomic::Ordering::Relaxed);
        let found = super::scan_counted(&root, &Default::default(), &stopped);
        assert!(found.files.is_empty() && !found.complete, "a stopped walk is incomplete, so nothing is pruned");

        let walk = std::sync::Arc::new(super::Walk::default());
        walk.paused.store(true, std::sync::atomic::Ordering::Relaxed);
        let (held, at) = (walk.clone(), root.clone());
        let running = std::thread::spawn(move || super::scan_counted(&at, &Default::default(), &held));
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(walk.read.load(std::sync::atomic::Ordering::Relaxed), 0);
        walk.paused.store(false, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(running.join().unwrap().files.len(), 3);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn photo_folders_count_what_is_directly_in_each_folder() {
        let root = std::env::temp_dir().join(format!("numa-photo-folders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for name in [
            "2024/Japan/A.RAF",
            "2024/Japan/B.JPG",
            "2024/Rome/C.NEF",
            "top.JPG",
            "2024/Rome/@eaDir/D.JPG",
            "notes.txt",
        ] {
            std::fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
            std::fs::write(root.join(name), b"").unwrap();
        }
        let found: Vec<_> = super::photo_folders(&root)
            .into_iter()
            .map(|(folder, count)| (folder.strip_prefix(&root).unwrap().to_string_lossy().into_owned(), count))
            .collect();
        let expected = [("", 1), ("2024", 0), ("2024/Japan", 2), ("2024/Rome", 1)];
        assert_eq!(found, expected.map(|(folder, count)| (folder.to_string(), count)));
        let _ = std::fs::remove_dir_all(&root);
    }
}
