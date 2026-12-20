use std::path::PathBuf;

use numa_render::burst::{merge_counted, Mode};

const BLOCK: usize = 64;

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mode = match args.next().as_deref() {
        Some("less") => Mode::LessNoise,
        Some("long") => Mode::LongExposure,
        _ => return Err("usage: burst_noise less|long FRAME…".into()),
    };
    let paths: Vec<PathBuf> = args.map(PathBuf::from).collect();
    let first = numa_io::raw::decode_with_exposure(&paths[0])?.0;
    let started = std::time::Instant::now();
    let (merged, given) = merge_counted(paths.len(), mode, |index| numa_io::raw::decode_with_exposure(&paths[index]))?;
    let seconds = started.elapsed().as_secs_f32();

    let width = merged.width as usize;

    let block = |image: &[f32], bx: usize, by: usize| {
        let green = |x: usize, y: usize| image[(y * width + x) * 3 + 1];
        let (mut sum, mut residual) = (0.0f64, Vec::with_capacity(BLOCK * BLOCK));
        for y in by..by + BLOCK {
            for x in bx..bx + BLOCK {
                sum += green(x, y) as f64;
                let around = (green(x - 1, y) + green(x + 1, y) + green(x, y - 1) + green(x, y + 1)) / 4.0;
                residual.push((green(x, y) - around) as f64);
            }
        }
        let mean = residual.iter().sum::<f64>() / residual.len() as f64;
        let spread = (residual.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / residual.len() as f64).sqrt();
        ((sum / residual.len() as f64) as f32, spread as f32)
    };

    let given_at = std::env::var("AT").ok().and_then(|at| {
        let (x, y) = at.split_once(',')?;
        Some((x.parse().ok()?, y.parse().ok()?))
    });
    let (mut best, mut at) = (f32::MAX, given_at.unwrap_or((0, 0)));
    for by in (BLOCK..merged.height as usize - 2 * BLOCK).step_by(BLOCK) {
        for bx in (BLOCK..width - 2 * BLOCK).step_by(BLOCK) {
            let (mean, spread) = block(&first.data, bx, by);
            let still =
                (0..BLOCK).all(|y| (0..BLOCK).all(|x| given[(by + y) * width + bx + x] > paths.len() as f32 - 0.5));
            if given_at.is_none() && (0.08..0.5).contains(&mean) && spread / mean < best && still {
                (best, at) = (spread / mean, (bx, by));
            }
        }
    }
    let (mean, one) = block(&first.data, at.0, at.1);
    let (_, many) = block(&merged.data, at.0, at.1);
    let frames = (0..BLOCK)
        .flat_map(|y| (0..BLOCK).map(move |x| (at.1 + y) * width + at.0 + x))
        .map(|i| given[i] as f64)
        .sum::<f64>()
        / (BLOCK * BLOCK) as f64;
    let whole = given.iter().map(|&n| n as f64).sum::<f64>() / given.len() as f64;
    println!(
        "{mode:?}, {} frames, {seconds:.1} s: square at {at:?}, mean {mean:.3}; spread {one:.5} alone, {many:.5} merged, {:.2}× less (√n = {:.2}); made of {frames:.2} frames there, {whole:.2} over the frame",
        paths.len(),
        one / many,
        (paths.len() as f32).sqrt()
    );
    Ok(())
}
