use std::path::PathBuf;

use numa_core::document::Document;
use numa_core::image::LinearImage;
use numa_io::export::{self, Description, ExportSettings, Format, Size};
use numa_render::{bracket, burst};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    let out = PathBuf::from(args.next().ok_or("usage: merge_dng hdr|less|long OUT_DIR FRAME…")?);
    let paths: Vec<PathBuf> = args.map(PathBuf::from).collect();
    std::fs::create_dir_all(&out).map_err(|err| err.to_string())?;

    let merged = match mode.as_str() {
        "hdr" => {
            let mut frames = Vec::new();
            for path in &paths {
                let (image, exposure) = numa_io::raw::decode_with_exposure(path)?;
                frames.push(bracket::Frame { image, exposure: exposure.ok_or("no exposure")? });
            }
            bracket::merge(&frames)?
        }
        "less" | "long" => {
            let how = if mode == "less" { burst::Mode::LessNoise } else { burst::Mode::LongExposure };
            burst::merge(paths.len(), how, |index| numa_io::raw::decode_with_exposure(&paths[index]))?
        }
        _ => return Err("hdr, less or long".into()),
    };
    let brightest = merged.data.iter().fold(0.0f32, |high, value| high.max(*value));
    println!("merge {}x{}, brightest {brightest:.3}, clip {:?}", merged.width, merged.height, merged.clip);

    let document = Document::new("merged".to_string());
    let dng = out.join("merge.dng");
    let settings = ExportSettings { format: Format::Dng, ..ExportSettings::default() };
    let started = std::time::Instant::now();
    let frame = export::develop_merge(&document, merged.clone(), &paths[0], &Default::default(), &settings);
    export::write(&frame, &dng, &settings, None, &Description::default())?;
    let size = std::fs::metadata(&dng).map_err(|err| err.to_string())?.len();
    println!("wrote {} ({:.1} MB) in {:.1} s", dng.display(), size as f64 / 1e6, started.elapsed().as_secs_f32());

    let back = numa_io::raw::decode_linear_best(&dng)?;
    println!("read back {}x{}", back.width, back.height);
    let shown = render(&document, merged, &out.join("merge.png"))?;
    let again = render(&document, back, &out.join("dng-read-by-numa.png"))?;
    let (mut total, mut worst) = (0u64, 0u8);
    for (a, b) in shown.iter().zip(again.iter()) {
        let off = a.abs_diff(*b);
        total += off as u64;
        worst = worst.max(off);
    }
    let mean = |pixels: &[u8]| pixels.iter().map(|v| *v as f64).sum::<f64>() / pixels.len() as f64;
    println!(
        "render of the merge against Numa's render of its DNG: mean level {:.1} and {:.1}, mean difference {:.2} levels, largest {worst}",
        mean(&shown),
        mean(&again),
        total as f64 / shown.len() as f64
    );
    Ok(())
}

fn render(document: &Document, image: LinearImage, to: &std::path::Path) -> Result<Vec<u8>, String> {
    let settings = ExportSettings { format: Format::Png, size: Size::LongEdge(1600), ..ExportSettings::default() };
    let developed = export::develop(document, image, &Default::default(), &settings);
    export::write(&developed, to, &settings, None, &Description::default())?;
    match developed {
        export::Developed::Eight(image) => Ok(image.into_raw()),
        _ => Err("an eight-bit frame".into()),
    }
}
