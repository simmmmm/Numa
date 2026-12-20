use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::{dcp, raw};

pub const CAMERA_SAMPLE: usize = 300;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Cameras {

    pub cameras: BTreeMap<String, (usize, bool)>,

    pub unread: usize,

    pub sampled: usize,
}

pub fn cameras_under(root: &Path, sample: usize) -> Cameras {
    cameras_of(&super::photo_folders(root), sample)
}

pub fn cameras_of(folders: &[(PathBuf, usize)], sample: usize) -> Cameras {
    cameras_in(&sample_of(folders, sample))
}

pub fn cameras_in(paths: &[PathBuf]) -> Cameras {
    let mut found = Cameras { sampled: paths.len(), ..Cameras::default() };
    for path in paths {
        match raw::summary(path) {
            Some(summary) if raw::is_raw(path) => {
                let name = summary.camera.clone().unwrap_or_else(|| format!("{} {}", summary.make, summary.model));
                let entry = found
                    .cameras
                    .entry(name)
                    .or_insert_with(|| (0, dcp::find(&summary.make, &summary.model).is_some()));
                entry.0 += 1;
            }
            Some(_) => {}
            None if raw::is_raw(path) => found.unread += 1,
            None => {}
        }
    }
    found
}

fn sample_of(folders: &[(PathBuf, usize)], sample: usize) -> Vec<PathBuf> {
    let holding: Vec<&PathBuf> = folders.iter().filter(|(_, count)| *count > 0).map(|(folder, _)| folder).collect();
    let each = (sample / holding.len().max(1)).max(1);
    holding
        .into_iter()
        .flat_map(|folder| {
            let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_file() && raw::is_supported(path))
                .collect();
            files.sort();
            files.truncate(each);
            files
        })
        .take(sample)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_takes_a_share_of_each_folder_and_reads_no_camera_from_a_jpeg() {
        let root = std::env::temp_dir().join(format!("numa-cameras-under-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for trip in ["2024/Rome", "2025/Alps", "2025/Card"] {
            std::fs::create_dir_all(root.join(trip)).unwrap();
            for frame in 0..5 {
                std::fs::write(root.join(trip).join(format!("{frame}.JPG")), b"not a photograph").unwrap();
            }
        }
        std::fs::write(root.join("2025/Card/broken.RAF"), b"not a raw").unwrap();
        let folders = crate::catalog::photo_folders(&root);
        let sampled = sample_of(&folders, 6);
        assert_eq!(sampled.len(), 6);
        assert_eq!(sampled.iter().filter(|path| path.starts_with(root.join("2024/Rome"))).count(), 2);
        let found = cameras_under(&root, CAMERA_SAMPLE);
        assert!(found.cameras.is_empty());
        assert_eq!(found.sampled, 16);
        assert_eq!(found.unread, 1);
        let _ = std::fs::remove_dir_all(&root);
    }
}
