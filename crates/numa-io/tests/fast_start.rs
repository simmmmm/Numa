use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use numa_io::catalog::{Catalog, Filter, Scan};
use numa_io::exif::Stamp;

const LIBRARIES: usize = 39;
const PHOTOS: usize = 850;

fn root(name: &str) -> PathBuf {
    let base = std::env::var_os("NUMA_FAST_START_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let root = base.join(format!("numa-fast-start-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    numa_core::paths::use_test_cache(root.join("cache"));
    root
}

fn build(root: &Path, libraries: usize, photos: usize) -> PathBuf {
    let home = root.join("data/catalog.db");
    let catalog = Catalog::open(&home).unwrap();
    for at in 0..libraries {
        let folder = root.join(format!("libraries/{at}"));
        std::fs::create_dir_all(&folder).unwrap();
        let library = catalog.add_library(&folder).unwrap();

        let files = (0..photos)
            .map(|k| {
                let (file, mtime) = (folder.join(format!("DSC{k:05}.JPG")), 1_700_000_000 + k as i64);
                std::fs::File::create(&file)
                    .unwrap()
                    .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(mtime as u64))
                    .unwrap();
                (file, mtime, Stamp { taken: Some(1_600_000_000 + k as i64 * 60), camera: "FUJIFILM|X-T5|1".into() })
            })
            .collect();
        catalog.apply_scan(&library, &Scan { files, complete: true, ..Scan::default() }).unwrap();
    }
    drop(catalog);
    home
}

fn lists(home: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(home.parent().unwrap().join("offline"))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "db"))
                .collect()
        })
        .unwrap_or_default()
}

fn age(paths: &[PathBuf], by: Duration) {
    for path in paths {
        std::fs::File::options().write(true).open(path).unwrap().set_modified(SystemTime::now() - by).unwrap();
    }
}

fn open_all(home: &Path) -> (Duration, Duration, Catalog) {
    let catalog = Catalog::open(home).unwrap();
    let started = Instant::now();
    for library in catalog.libraries().unwrap() {
        catalog.photo_count(library.id).unwrap();
    }
    let opened = started.elapsed();
    let started = Instant::now();
    let photos = catalog.photos_everywhere(&Filter::default()).unwrap();
    assert_eq!(photos.len(), LIBRARIES * PHOTOS);
    (opened, started.elapsed(), catalog)
}

#[test]
#[ignore = "a measurement; run it on the disk to measure"]
fn many_libraries_open_quickly() {
    let root = root("many");
    let home = build(&root, LIBRARIES, PHOTOS);

    drop(open_all(&home).2);
    let backups: Vec<PathBuf> = (0..LIBRARIES).map(|at| root.join(format!("libraries/{at}/.numa/backups"))).collect();

    let (opened, read, catalog) = open_all(&home);
    eprintln!(
        "ordinary start: {} ms opening {LIBRARIES} folders, {} ms reading every photograph",
        opened.as_millis(),
        read.as_millis()
    );
    drop(catalog);

    age(&lists(&home), Duration::from_secs(2 * 24 * 3600));
    let (opened, _, catalog) = open_all(&home);
    eprintln!("a day later (offline lists): {} ms opening", opened.as_millis());
    drop(catalog);

    for dir in &backups {
        std::fs::remove_dir_all(dir).unwrap();
    }
    let (opened, _, catalog) = open_all(&home);
    eprintln!("a week later (copies): {} ms opening", opened.as_millis());
    drop(catalog);
    numa_io::catalog::finish_chores();
    assert!(
        backups.iter().all(|dir| std::fs::read_dir(dir).is_ok_and(|mut found| found.next().is_some())),
        "every folder copied"
    );

    if std::env::var_os("NUMA_FAST_START_KEEP").is_none() {
        let _ = std::fs::remove_dir_all(&root);
    }
}

fn listed(list: &Path) -> i64 {
    let conn = rusqlite::Connection::open_with_flags(list, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    conn.query_row("SELECT COUNT(*) FROM photos", [], |row| row.get(0)).unwrap()
}

#[test]
fn a_day_old_offline_list_is_written_again_whole() {
    let root = root("list");
    let home = build(&root, 3, 50);
    let lists = lists(&home);
    assert_eq!(lists.len(), 3, "the close kept a list of each");
    for list in &lists {
        let conn = rusqlite::Connection::open(list).unwrap();
        conn.execute("DELETE FROM photos WHERE id > 10", []).unwrap();
    }
    age(&lists, Duration::from_secs(2 * 24 * 3600));

    let catalog = Catalog::open(&home).unwrap();
    for library in catalog.libraries().unwrap() {
        catalog.photo_count(library.id).unwrap();
    }
    for list in &lists {
        assert!([10, 50].contains(&listed(list)), "the old list or the new, never part of one");
    }
    numa_io::catalog::finish_chores();
    for list in &lists {
        assert_eq!(listed(list), 50, "every photograph listed again");
        assert!(!list.with_extension("db-new").exists(), "nothing half-written left");
        let age = std::fs::metadata(list).unwrap().modified().unwrap().elapsed().unwrap();
        assert!(age < Duration::from_secs(3600), "and the list is today's");
    }
    drop(catalog);
    let _ = std::fs::remove_dir_all(&root);
}
