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
    scan_in(root, known, false)
}

pub fn scan_with_videos(root: &Path, known: &Known) -> Scan {
    scan_in(root, known, true)
}

fn scan_in(root: &Path, known: &Known, videos: bool) -> Scan {
    let (paths, complete, folders) = walk_images(root, videos);
    let files: Vec<(PathBuf, i64, crate::exif::Stamp)> = paths
            .into_iter()
            .map(|path| {
                let mtime = mtime_secs(&path);

                let stamp = match known.get(&path) {
                    Some((was, Some(stamp))) if *was == mtime => stamp.clone(),
                    _ if crate::video::is_video(&path) => crate::video::stamp(&path),
                    _ => crate::exif::stamp(&path),
                };
                (path, mtime, stamp)
            })
            .collect();

    let unchanged = complete
        && files.len() == known.len()
        && files.iter().all(|(path, mtime, _)| known.get(path).is_some_and(|(was, stamp)| was == mtime && stamp.is_some()));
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

fn walk_images(root: &Path, videos: bool) -> (Vec<PathBuf>, bool, Vec<(PathBuf, Option<std::time::SystemTime>)>) {
    let mut found = Vec::new();
    let mut complete = true;
    let mut pending = vec![root.to_path_buf()];
    let mut folders = Vec::new();

    while let Some(dir) = pending.pop() {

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

                if path.file_name().is_some_and(|name| name == "edited" || name == LIBRARY_DIR) {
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
