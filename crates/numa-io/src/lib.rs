pub mod album_export;
pub mod album_page;
pub mod analysis;
pub mod avif;
pub mod camera_look;
pub mod capture;
pub mod catalog;
pub mod catalogues;
pub mod chapters;
pub mod clocks;
pub mod copy;
pub mod dcp;
pub mod denoised;
pub mod dng;
pub mod error;
pub mod exif;
pub mod export;
pub mod fit;
pub mod folder_card;
pub mod foreign;
#[doc(hidden)]
pub mod fuzzing;
pub mod gainmap;
pub mod glyphs;
pub mod history;
pub mod home;
pub mod icc;
pub mod import;
pub mod inputs;
pub mod jxl;
pub mod layers;
pub mod lensfun;
pub mod luts;
pub mod made;
pub mod map;
pub mod markdown;
pub mod mask_store;
pub mod masks;
pub mod models;
pub mod moments;
pub mod notes;
pub mod offload;
pub mod pages;
pub mod paragraphs;
pub mod picks;
pub mod places;
pub mod presets;
pub mod previews;
pub mod print;
pub mod raw;
pub mod receipt;
pub mod sidecar;
pub mod stand_in;
pub mod style;
pub mod thumbs;
pub mod tidy;
pub mod track;
pub mod trip_card;
pub mod trip_plan;
pub mod trip_today;
pub mod update;
pub mod upscale;
pub mod video;
pub mod whats_new;
pub mod words;
pub mod xmp;

use numa_core::paths::NAME;

const FORMER_NAME: &str = "photoeditor";

pub fn adopt_former_name() {
    for base in [dirs::data_dir(), dirs::cache_dir()].into_iter().flatten() {
        adopt_within(&base);
    }
}

fn adopt_within(base: &std::path::Path) {
    let (old, new) = (base.join(FORMER_NAME), base.join(NAME));

    if new.exists() || !old.is_dir() {
        return;
    }
    match std::fs::rename(&old, &new) {
        Ok(()) => log::info!("moved {} to {}", old.display(), new.display()),

        Err(err) => log::warn!(
            "could not move {} to {}: {err} — the previous catalog is still there",
            old.display(),
            new.display()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_name_takes_its_catalog_with_it() {
        let base = std::env::temp_dir().join(format!("numa-adopt-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join(FORMER_NAME).join("models")).unwrap();
        std::fs::write(base.join(FORMER_NAME).join("catalog.db"), b"ratings and edits").unwrap();

        adopt_within(&base);

        assert!(!base.join(FORMER_NAME).exists(), "the old directory is gone");
        assert_eq!(
            std::fs::read(base.join(NAME).join("catalog.db")).unwrap(),
            b"ratings and edits",
            "the catalog came across whole"
        );
        assert!(base.join(NAME).join("models").is_dir(), "and so did everything beside it");

        adopt_within(&base);
        assert!(base.join(NAME).join("catalog.db").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_catalog_under_the_new_name_wins() {
        let base = std::env::temp_dir().join(format!("numa-adopt-keeps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join(FORMER_NAME)).unwrap();
        std::fs::create_dir_all(base.join(NAME)).unwrap();
        std::fs::write(base.join(FORMER_NAME).join("catalog.db"), b"old").unwrap();
        std::fs::write(base.join(NAME).join("catalog.db"), b"current").unwrap();

        adopt_within(&base);

        assert_eq!(std::fs::read(base.join(NAME).join("catalog.db")).unwrap(), b"current");
        assert!(base.join(FORMER_NAME).exists(), "and the old one is left where it is");
        let _ = std::fs::remove_dir_all(&base);
    }
}
