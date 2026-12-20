use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FolderRule {

    One,

    EachTop,

    Every,
}

impl FolderRule {

    pub fn title(self) -> &'static str {
        match self {
            FolderRule::One => "Default",
            FolderRule::EachTop => "Each top folder",
            FolderRule::Every => "Every folder with photographs",
        }
    }

    pub fn caption(self) -> &'static str {
        match self {
            FolderRule::One => "One folder. Its subfolders stay as they are.",
            FolderRule::EachTop => "One folder for each top folder. Subfolders stay inside them.",
            FolderRule::Every => "One folder for each folder with photographs.",
        }
    }
}

pub const NOTHING_BEFORE_ADD: &str = "nothing is processed until you add";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Made {
    pub libraries: Vec<(PathBuf, usize)>,
    pub loose: usize,
}

pub fn top_folders(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && path.file_name().is_some_and(|name| !super::skipped(name)))
        .collect();
    found.sort();
    found
}

pub fn asks(root: &Path, folders: &[(PathBuf, usize)]) -> bool {
    each_top(root, folders).len() >= 2
}

pub fn made(root: &Path, folders: &[(PathBuf, usize)], rule: FolderRule) -> Made {
    let loose = folders.iter().find(|(folder, _)| folder == root).map_or(0, |(_, count)| *count);
    match rule {
        FolderRule::One => {
            Made { libraries: vec![(root.to_path_buf(), folders.iter().map(|(_, count)| count).sum())], loose: 0 }
        }
        FolderRule::EachTop => Made { libraries: each_top(root, folders), loose },
        FolderRule::Every => Made { libraries: first_with_photographs(root, folders), loose: 0 },
    }
}

pub fn first_with_photographs(root: &Path, folders: &[(PathBuf, usize)]) -> Vec<(PathBuf, usize)> {
    let mut sorted: Vec<&(PathBuf, usize)> = folders.iter().filter(|(folder, _)| folder.starts_with(root)).collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut libraries: Vec<(PathBuf, usize)> = Vec::new();
    for (folder, count) in sorted {
        if let Some(holder) = libraries.iter_mut().find(|(library, _)| folder.starts_with(library)) {
            holder.1 += count;
            continue;
        }
        if *count == 0 {
            continue;
        }

        let mut library = folder.as_path();
        while library != root && library.file_name().is_some_and(|name| unnamed(&name.to_string_lossy())) {
            library = library.parent().unwrap_or(root);
        }
        match libraries.iter_mut().find(|(held, _)| held == library) {
            Some(held) => held.1 += count,
            None => {

                let inside: usize =
                    libraries.iter().filter(|(held, _)| held.starts_with(library)).map(|(_, count)| count).sum();
                libraries.retain(|(held, _)| !held.starts_with(library));
                libraries.push((library.to_path_buf(), count + inside));
            }
        }
    }
    libraries
}

pub fn unnamed(name: &str) -> bool {
    let chars: Vec<char> = name.chars().collect();
    let digits =
        |range: std::ops::Range<usize>| chars.get(range).is_some_and(|part| part.iter().all(char::is_ascii_digit));
    let year = digits(0..4) && matches!(&name[..2], "19" | "20");
    let dashed = year && digits(5..7) && digits(8..10) && matches!(chars[4], '-' | '_' | '.') && chars[4] == chars[7];
    let packed = year && digits(4..8) && !chars.get(8).is_some_and(char::is_ascii_digit);
    let hash = chars.len() == 32 && chars.iter().all(char::is_ascii_hexdigit);
    let camera = chars.len() == 8
        && digits(0..3)
        && !chars[3].is_ascii_digit()
        && chars[3..].iter().all(|c| c.is_ascii_alphanumeric() || *c == '_');
    dashed || packed || hash || camera || name.eq_ignore_ascii_case("DCIM")
}

pub fn made_in(roots: &[PathBuf], folders: &[(PathBuf, usize)], rule: FolderRule) -> Made {
    let mut all = Made::default();
    for root in roots {
        let inside: Vec<(PathBuf, usize)> =
            folders.iter().filter(|(folder, _)| folder.starts_with(root)).cloned().collect();
        let made = made(root, &inside, rule);
        if made.libraries.is_empty() && made.loose > 0 {

            all.libraries.push((root.clone(), made.loose));
            continue;
        }
        all.libraries.extend(made.libraries);
        all.loose += made.loose;
    }
    all
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Kept {
    pub root: PathBuf,
    pub rule: FolderRule,

    pub added: Vec<PathBuf>,

    pub excluded: Vec<PathBuf>,
}

impl Kept {

    pub fn new_folders(&self, folders: &[(PathBuf, usize)], libraries: &[PathBuf]) -> Vec<(PathBuf, usize)> {
        made(&self.root, folders, self.rule)
            .libraries
            .into_iter()
            .filter(|(folder, _)| !self.added.contains(folder) && !self.excluded.contains(folder))
            .filter(|(folder, _)| {
                !libraries.iter().any(|library| library.starts_with(folder) || folder.starts_with(library))
            })
            .collect()
    }
}

fn each_top(root: &Path, folders: &[(PathBuf, usize)]) -> Vec<(PathBuf, usize)> {
    let mut tops: std::collections::BTreeMap<PathBuf, usize> = Default::default();
    for (folder, count) in folders {
        let Ok(inside) = folder.strip_prefix(root) else { continue };
        let Some(first) = inside.components().next() else { continue };
        *tops.entry(root.join(first)).or_default() += count;
    }
    tops.into_iter().filter(|(_, count)| *count > 0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(lines: &[(&str, usize)]) -> (PathBuf, Vec<(PathBuf, usize)>) {
        let root = PathBuf::from("/photos");
        (root.clone(), lines.iter().map(|(folder, count)| (root.join(folder), *count)).collect())
    }

    fn names(root: &Path, made: &Made) -> Vec<(String, usize)> {
        made.libraries
            .iter()
            .map(|(folder, count)| (folder.strip_prefix(root).unwrap().to_string_lossy().into_owned(), *count))
            .collect()
    }

    fn of(list: &[(&str, usize)]) -> Vec<(String, usize)> {
        list.iter().map(|(name, count)| (name.to_string(), *count)).collect()
    }

    #[test]
    fn the_question_needs_two_folders_with_photographs() {
        let (root, top_only) = tree(&[("", 40), ("Empty", 0), ("Japan", 3)]);
        assert!(!asks(&root, &top_only), "one folder with photographs");
        let (root, flat) = tree(&[("", 2), ("Japan", 3), ("Rome", 1)]);
        assert!(asks(&root, &flat), "loose photographs do not stop it");
        let (root, deep) = tree(&[("", 0), ("2024", 0), ("2024/Japan", 3), ("2025", 0), ("2025/Rome", 1)]);
        assert!(asks(&root, &deep), "photographs at any depth count");
        let (root, none) = tree(&[("", 12)]);
        assert!(!asks(&root, &none), "no subfolders");
    }

    #[test]
    fn a_kept_rule_offers_only_folders_it_never_made_nor_was_refused() {
        let (root, folders) = tree(&[
            ("", 0),
            ("2024", 0),
            ("2024/Japan", 3),
            ("2024/Rome", 1),
            ("2025", 0),
            ("2025/Wales", 5),
            ("2025/Oslo", 2),
        ]);
        let kept = Kept {
            root: root.clone(),
            rule: FolderRule::Every,
            added: vec![root.join("2024/Japan"), root.join("2024/Rome")],
            excluded: vec![root.join("2025/Oslo")],
        };
        assert_eq!(kept.new_folders(&folders, &[]), vec![(root.join("2025/Wales"), 5)]);

        let (_, loose) = tree(&[("", 0), ("2024", 1), ("2024/Japan", 3), ("2024/Rome", 1)]);
        let libraries = [root.join("2024/Japan"), root.join("2024/Rome")];
        assert_eq!(kept.new_folders(&loose, &libraries), vec![]);
        let each = Kept { rule: FolderRule::EachTop, added: vec![root.join("2024")], excluded: vec![], ..kept };
        assert_eq!(each.new_folders(&folders, &[]), vec![(root.join("2025"), 7)]);
    }

    #[test]
    fn flat_folders() {
        let (root, folders) = tree(&[("", 2), ("Japan", 3), ("Rome", 1), ("Wales", 5)]);
        assert_eq!(names(&root, &made(&root, &folders, FolderRule::One)), of(&[("", 11)]));
        let each = made(&root, &folders, FolderRule::EachTop);
        assert_eq!((names(&root, &each), each.loose), (of(&[("Japan", 3), ("Rome", 1), ("Wales", 5)]), 2));

        assert_eq!(names(&root, &made(&root, &folders, FolderRule::Every)), of(&[("", 11)]));
        let (root, folders) = tree(&[("", 0), ("Japan", 3), ("Rome", 1), ("Wales", 5)]);
        assert_eq!(
            names(&root, &made(&root, &folders, FolderRule::Every)),
            of(&[("Japan", 3), ("Rome", 1), ("Wales", 5)])
        );
    }

    #[test]
    fn years_with_trips() {
        let (root, folders) =
            tree(&[("", 0), ("2024", 0), ("2024/Japan", 3), ("2024/Rome", 1), ("2025", 0), ("2025/Wales", 5)]);
        assert_eq!(names(&root, &made(&root, &folders, FolderRule::One)), of(&[("", 9)]));
        assert_eq!(names(&root, &made(&root, &folders, FolderRule::EachTop)), of(&[("2024", 4), ("2025", 5)]));
        assert_eq!(
            names(&root, &made(&root, &folders, FolderRule::Every)),
            of(&[("2024/Japan", 3), ("2024/Rome", 1), ("2025/Wales", 5)])
        );
    }

    #[test]
    fn ragged_folders() {
        let (root, folders) = tree(&[
            ("", 1),
            ("2024", 2),
            ("2024/Japan", 3),
            ("2024/Japan/Day 2", 4),
            ("Phone", 6),
            ("Scans", 0),
            ("Scans/Old", 0),
        ]);
        assert_eq!(names(&root, &made(&root, &folders, FolderRule::One)), of(&[("", 16)]));
        let each = made(&root, &folders, FolderRule::EachTop);
        assert_eq!((names(&root, &each), each.loose), (of(&[("2024", 9), ("Phone", 6)]), 1));

        assert_eq!(names(&root, &made(&root, &folders, FolderRule::Every)), of(&[("", 16)]));
    }

    #[test]
    fn days_hashes_and_cards_join_at_their_parent() {
        let hash = "0123456789abcdef0123456789ABCDEF";
        let (root, folders) = tree(&[
            ("2024", 0),
            ("2024/2024-03-15", 3),
            ("2024/2024-06-02", 2),
            ("2025", 0),
            ("2025/20250110_wedding", 4),
            (&format!("2025/{hash}"), 1),
            ("Japan", 5),
            ("Japan/Japan JPEG", 5),
            ("Camera/DCIM/100MSDCF", 2),
            ("Camera/DCIM/101_FUJI", 1),
        ]);
        assert_eq!(
            first_with_photographs(&root, &folders)
                .iter()
                .map(|(path, count)| (path.strip_prefix(&root).unwrap().to_string_lossy().into_owned(), *count))
                .collect::<Vec<_>>(),
            of(&[("2024", 5), ("2025", 5), ("Camera", 3), ("Japan", 10)])
        );
        for name in ["2024-03-15", "2024_03_15", "20240315", "20240315_job", "100MSDCF", "101_FUJI", "DCIM", hash] {
            assert!(unnamed(name), "{name}");
        }
        for name in ["2024", "Japan", "2024 Japan", "2024Rome", "Japan JPEG", "2024-Rome", "1999 Paris"] {
            assert!(!unnamed(name), "{name}");
        }
    }

    #[test]
    fn a_catalogue_on_two_disks() {
        let (root, folders) = tree(&[("Trips/2024/Japan", 3), ("Trips/2025/Wales", 5), ("Trips/2025", 1)]);
        let card = PathBuf::from("/card");
        let mut folders = folders;
        folders.push((card.join("DCIM/100"), 2));
        let roots = [root.join("Trips"), card.clone()];
        let one = made_in(&roots, &folders, FolderRule::One);
        assert_eq!(one.libraries, vec![(root.join("Trips"), 9), (card.clone(), 2)]);
        let each = made_in(&roots, &folders, FolderRule::EachTop);
        assert_eq!(
            each.libraries,
            vec![(root.join("Trips/2024"), 3), (root.join("Trips/2025"), 6), (card.join("DCIM"), 2)]
        );
        let every = made_in(&roots, &folders, FolderRule::Every);
        assert_eq!(
            every.libraries,
            vec![(root.join("Trips/2024/Japan"), 3), (root.join("Trips/2025"), 6), (card.join("DCIM/100"), 2)]
        );

        let leaf = [(card.clone(), 5)];
        for rule in [FolderRule::One, FolderRule::EachTop, FolderRule::Every] {
            assert_eq!(
                made_in(std::slice::from_ref(&card), &leaf, rule).libraries,
                vec![(card.clone(), 5)],
                "{rule:?}"
            );
        }
    }
}
