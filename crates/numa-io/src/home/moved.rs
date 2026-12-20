use std::collections::HashMap;

use super::sync::{Link, Way};
use crate::catalog::{Catalog, Filter};

fn inside(catalog: &Catalog, library: i64) -> Result<(std::path::PathBuf, HashMap<i64, String>), String> {
    let root = catalog
        .libraries()?
        .into_iter()
        .find(|it| it.id == library)
        .ok_or_else(|| format!("no folder {library}"))?
        .path;

    let paths = catalog
        .photos(library, &Filter::default())?
        .into_iter()
        .map(|photo| (photo.id, photo.path.strip_prefix(&root).unwrap_or(&photo.path).to_string_lossy().into_owned()))
        .collect();
    Ok((root, paths))
}

pub fn home_ids(catalog: &Catalog, library: i64, link: &Link, photos: &[i64]) -> Result<Option<Vec<String>>, String> {
    if link.way == Some(Way::Up) {
        return Ok(None);
    }
    let at_home = catalog.at_home(library)?;
    let (_, paths) = inside(catalog, library)?;
    Ok(photos
        .iter()
        .map(|id| {
            at_home
                .get(id)
                .map(|(home, _)| home.clone())
                .or_else(|| paths.get(id).and_then(|path| link.photos.get(path)).map(|kept| kept.id.clone()))
        })
        .collect())
}

pub fn moved_away(catalog: &Catalog, library: i64, link: &mut Link, photos: &[i64]) -> Result<(), String> {
    if link.way == Some(Way::Up) {
        return Err("Only a folder of Numa Home's moves its photographs there".into());
    }
    let (root, paths) = inside(catalog, library)?;
    for id in photos {
        if let Some(path) = paths.get(id) {
            link.photos.remove(path);

            let _ = std::fs::remove_file(root.join(path));
        }
        catalog.remove_photo(*id)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::sync::Kept;

    #[test]
    fn a_moved_photograph_is_forgotten_here_and_never_sent_up_again() {
        numa_core::paths::use_test_cache(
            std::env::temp_dir().join(format!("numa-thumbs-test-cache-{}", std::process::id())),
        );
        let root = std::env::temp_dir().join(format!("numa-test-moved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        for name in ["a.RAF", "b.RAF", "new.RAF"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let id = |name: &str| {
            catalog
                .photos(library.id, &Filter::default())
                .unwrap()
                .into_iter()
                .find(|p| p.path.ends_with(name))
                .unwrap()
                .id
        };
        let (a, b, new) = (id("a.RAF"), id("b.RAF"), id("new.RAF"));
        let kept = |id: &str| Kept { id: id.into(), ..Kept::default() };
        let mut link = Link {
            way: Some(Way::Down),
            photos: [("a.RAF".to_string(), kept("7")), ("b.RAF".to_string(), kept("8"))].into(),
            ..Link::default()
        };

        assert_eq!(home_ids(&catalog, library.id, &link, &[b, a]).unwrap(), Some(vec!["8".into(), "7".into()]));
        assert_eq!(home_ids(&catalog, library.id, &link, &[a, new]).unwrap(), None, "not at Home yet");

        moved_away(&catalog, library.id, &mut link, &[a]).unwrap();
        assert!(!link.photos.contains_key("a.RAF") && link.photos.contains_key("b.RAF"));
        assert!(!root.join("a.RAF").exists() && root.join("b.RAF").exists());
        let left: Vec<i64> = catalog.photos(library.id, &Filter::default()).unwrap().iter().map(|p| p.id).collect();
        assert!(!left.contains(&a) && left.contains(&b));

        let own = Link { way: Some(Way::Up), ..link.clone() };
        assert_eq!(home_ids(&catalog, library.id, &own, &[b]).unwrap(), None, "this device's own");
        assert!(moved_away(&catalog, library.id, &mut own.clone(), &[b]).is_err());
        assert!(root.join("b.RAF").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
