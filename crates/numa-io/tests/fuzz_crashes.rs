use std::sync::atomic::{AtomicUsize, Ordering};

static PANICS: AtomicUsize = AtomicUsize::new(0);

#[test]
fn no_crash_input_panics() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        PANICS.fetch_add(1, Ordering::SeqCst);
        default(info);
    }));
    let targets: [(&str, fn(&[u8])); 6] = [
        ("rawler", numa_io::fuzzing::rawler),
        ("metadata", numa_io::fuzzing::metadata),
        ("sidecar", numa_io::fuzzing::sidecar),
        ("lightroom", numa_io::fuzzing::lightroom),
        ("document", numa_io::fuzzing::document),
        ("preset", numa_io::fuzzing::preset),
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fuzz-crashes");
    let mut failed = Vec::new();
    for (target, run) in targets {
        let Ok(files) = std::fs::read_dir(root.join(target)) else { continue };
        for file in files.flatten() {
            let data = std::fs::read(file.path()).unwrap();
            let before = PANICS.load(Ordering::SeqCst);
            let _ = std::panic::catch_unwind(|| run(&data));
            if PANICS.load(Ordering::SeqCst) != before {
                failed.push(format!("{target}/{}", file.file_name().to_string_lossy()));
            }
        }
    }
    assert!(failed.is_empty(), "these still panic: {failed:?}");
}

#[test]
fn a_forged_thumbnail_size_is_an_error() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fuzz-crashes/rawler/dng-thumbnail-21-gb");
    let source = rawler::rawsource::RawSource::new_from_slice(&std::fs::read(path).unwrap());
    let decoder = rawler::get_decoder(&source).unwrap();
    let thumbnail = decoder.thumbnail_image(&source, &rawler::decoders::RawDecodeParams::default());
    assert!(thumbnail.is_err(), "the thumbnail was read");
}
