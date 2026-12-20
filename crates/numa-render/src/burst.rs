use rayon::prelude::*;

use numa_core::image::LinearImage;

use crate::align;

pub const MOST: usize = 64;

const RADIUS: usize = 2;

const READ_NOISE: f32 = 0.002;

const AGREE: f32 = 3.0;

const SLACK: f32 = 0.04;

const SAME_EXPOSURE: f32 = 1.26;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    LessNoise,
    LongExposure,
}

pub fn merge(
    count: usize,
    mode: Mode,
    load: impl FnMut(usize) -> Result<(LinearImage, Option<f32>), String>,
) -> Result<LinearImage, String> {
    merge_counted(count, mode, load).map(|(image, _)| image)
}

pub fn merge_counted(
    count: usize,
    mode: Mode,
    mut load: impl FnMut(usize) -> Result<(LinearImage, Option<f32>), String>,
) -> Result<(LinearImage, Vec<f32>), String> {
    if count < 2 {
        return Err("Choose at least two frames of a burst.".to_string());
    }
    let count = count.min(MOST);

    let (mut merged, exposure) = load(0)?;
    let target = align::Target::of(&merged);
    let (width, height) = (merged.width as usize, merged.height as usize);
    let reference = match mode {
        Mode::LessNoise => blurred(&luma(&merged, (0, 0), 1.0)?, width, height),
        Mode::LongExposure => Vec::new(),
    };

    let mut sum = std::mem::take(&mut merged.data);
    let mut given = vec![1.0f32; width * height];

    for index in 1..count {
        let (frame, light) = load(index)?;
        if frame.width as usize != width || frame.height as usize != height {
            return Err("The frames differ in size, so they are not one burst.".to_string());
        }

        let scale = match (exposure, light) {
            (Some(first), Some(this)) if first > 0.0 && this > 0.0 => first / this,
            _ => 1.0,
        };
        if !(1.0 / SAME_EXPOSURE..=SAME_EXPOSURE).contains(&scale) {
            return Err("The frames differ in exposure. Merge to HDR is for a bracket.".to_string());
        }
        let shift = target.offset(&frame);
        let weights = match mode {
            Mode::LessNoise => agreement(&reference, &blurred(&luma(&frame, shift, scale)?, width, height)),
            Mode::LongExposure => Vec::new(),
        };
        add(&mut sum, &mut given, &frame, shift, scale, &weights, width, height);
    }

    sum.par_chunks_exact_mut(3).zip(given.par_iter()).for_each(|(pixel, &weight)| {
        for value in pixel {
            *value /= weight;
        }
    });

    merged.data = sum;
    Ok((merged, given))
}

fn luma(frame: &LinearImage, shift: (i32, i32), scale: f32) -> Result<Vec<f32>, String> {
    let (width, height) = (frame.width as i64, frame.height as i64);
    let mut out = vec![0.0f32; (width * height) as usize];
    if width == 0 {
        return Err("A frame has no pixels.".to_string());
    }
    out.par_chunks_mut(width as usize).enumerate().for_each(|(y, row)| {
        let fy = y as i64 + shift.1 as i64;
        for (x, value) in row.iter_mut().enumerate() {
            let fx = x as i64 + shift.0 as i64;
            *value = if (0..width).contains(&fx) && (0..height).contains(&fy) {
                let p = &frame.data[((fy * width + fx) * 3) as usize..][..3];
                (0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]) * scale
            } else {
                f32::NAN
            };
        }
    });
    Ok(out)
}

fn blurred(values: &[f32], width: usize, height: usize) -> Vec<f32> {
    let span = (2 * RADIUS + 1) as f32;
    let mut across = vec![0.0f32; values.len()];
    across.par_chunks_mut(width).zip(values.par_chunks(width)).for_each(|(out, row)| {
        for (x, value) in out.iter_mut().enumerate() {
            let taps = (x as i64 - RADIUS as i64..=x as i64 + RADIUS as i64)
                .map(|at| row[at.clamp(0, width as i64 - 1) as usize]);
            *value = taps.sum::<f32>() / span;
        }
    });
    let mut out = vec![0.0f32; values.len()];
    out.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
        for (x, value) in row.iter_mut().enumerate() {
            let taps = (y as i64 - RADIUS as i64..=y as i64 + RADIUS as i64)
                .map(|at| across[at.clamp(0, height as i64 - 1) as usize * width + x]);
            *value = taps.sum::<f32>() / span;
        }
    });
    out
}

fn agreement(reference: &[f32], frame: &[f32]) -> Vec<f32> {
    let level = |r: f32| (r.max(0.0) + READ_NOISE).sqrt();
    let median = |mut sample: Vec<f32>| {
        let middle = sample.len() / 2;
        (!sample.is_empty()).then(|| *sample.select_nth_unstable_by(middle, f32::total_cmp).1)
    };
    let pairs = || reference.iter().zip(frame).step_by(7).filter(|(r, f)| **r > 0.01 && f.is_finite());
    let Some(gain) = median(pairs().map(|(&r, &f)| f / r).collect()) else {
        return vec![0.0; frame.len()];
    };
    let gain = gain.max(1e-3);
    let Some(spread) = median(pairs().map(|(&r, &f)| ((f / gain - r) / level(r)).abs()).collect()) else {
        return vec![0.0; frame.len()];
    };

    let width = (spread * 1.4826).max(1e-6);
    reference
        .par_iter()
        .zip(frame.par_iter())
        .map(|(&r, &f)| {
            let z = ((f / gain - r) / level(r)).abs();
            let allowed = (AGREE * width).hypot(SLACK * r.max(0.0) / level(r));

            if z <= allowed {
                1.0
            } else if z < 2.0 * allowed {
                2.0 - z / allowed
            } else {
                0.0
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn add(
    sum: &mut [f32],
    given: &mut [f32],
    frame: &LinearImage,
    shift: (i32, i32),
    scale: f32,
    weights: &[f32],
    width: usize,
    height: usize,
) {
    sum.par_chunks_mut(width * 3).zip(given.par_chunks_mut(width)).enumerate().for_each(|(y, (row, counts))| {
        let fy = y as i64 + shift.1 as i64;
        if !(0..height as i64).contains(&fy) {
            return;
        }
        for x in 0..width {
            let fx = x as i64 + shift.0 as i64;
            if !(0..width as i64).contains(&fx) {
                continue;
            }
            let w = weights.get(y * width + x).copied().unwrap_or(1.0);
            if w <= 0.0 {
                continue;
            }
            let from = (fy as usize * width + fx as usize) * 3;
            for channel in 0..3 {
                row[x * 3 + channel] += w * frame.data[from + channel] * scale;
            }
            counts[x] += w;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (usize, usize) = (320, 240);

    fn hash(a: u32, b: u32, salt: u32) -> f32 {
        let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77) ^ salt.wrapping_mul(0xC2B2_AE3D);
        h ^= h >> 15;
        h = h.wrapping_mul(0x2C1B_3C6D);
        h ^= h >> 12;
        (h & 0xFFFF) as f32 / 65535.0
    }

    fn scene(x: i32, y: i32) -> f32 {
        if (0..40).contains(&x) && (0..40).contains(&y) {
            return 0.2;
        }
        0.05 + 0.4 * hash(x.div_euclid(9) as u32, y.div_euclid(7) as u32, 1)
    }

    fn frame(shift: (i32, i32), seed: u32, extra: impl Fn(i32, i32) -> Option<f32>) -> LinearImage {
        let (width, height) = SIZE;
        let mut data = Vec::with_capacity(width * height * 3);
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                let clean = extra(x, y).unwrap_or_else(|| scene(x - shift.0, y - shift.1));
                for channel in 0..3u32 {
                    let at = (y as u32 * width as u32 + x as u32) * 3 + channel;
                    let noise: f32 = (0..4).map(|k| hash(at, seed, k + 10) - 0.5).sum::<f32>() * 0.035;
                    data.push(clean + noise);
                }
            }
        }
        LinearImage::new(width as u32, height as u32, data)
    }

    fn flat_noise(image: &LinearImage, shift: (i32, i32)) -> f32 {
        let values: Vec<f32> = (10..30)
            .flat_map(|y: i32| (10..30).map(move |x: i32| (x + shift.0, y + shift.1)))
            .map(|(x, y)| image.data[(y as usize * SIZE.0 + x as usize) * 3 + 1])
            .collect();
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        (values.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / values.len() as f32).sqrt()
    }

    fn burst(frames: Vec<LinearImage>, mode: Mode) -> (LinearImage, Vec<f32>) {
        let mut frames: Vec<Option<LinearImage>> = frames.into_iter().map(Some).collect();
        merge_counted(frames.len(), mode, |index| Ok((frames[index].take().unwrap(), Some(1.0)))).unwrap()
    }

    #[test]
    fn eight_frames_have_a_third_of_the_noise() {
        let shifts = [(0, 0), (2, -1), (-3, 2), (1, 1), (0, -2), (4, 0), (-1, -3), (2, 3)];
        let frames = || shifts.iter().enumerate().map(|(n, &s)| frame(s, n as u32, |_, _| None)).collect::<Vec<_>>();
        let one = flat_noise(&frames()[0], (0, 0));
        for mode in [Mode::LessNoise, Mode::LongExposure] {
            let (merged, given) = burst(frames(), mode);
            let ratio = one / flat_noise(&merged, (0, 0));
            assert!(ratio > 2.4, "{mode:?}: noise only {ratio:.2}× lower");
            let patch = given[20 * SIZE.0 + 20];
            assert!(patch > 7.5, "{mode:?}: the flat patch was made of {patch} frames");
        }
    }

    #[test]
    fn what_moved_is_left_out_or_faded() {
        let walker = |x: i32, y: i32| ((100..120).contains(&x) && (50..80).contains(&y)).then_some(0.95);
        let frames = || {
            (0..8u32)
                .map(|n| if n == 5 { frame((0, 0), n, walker) } else { frame((0, 0), n, |_, _| None) })
                .collect::<Vec<_>>()
        };
        let at = (65 * SIZE.0 + 110) * 3 + 1;
        let clean = scene(110, 65);

        let (less, _) = burst(frames(), Mode::LessNoise);
        assert!((less.data[at] - clean).abs() < 0.03, "a ghost: {} where the scene is {clean}", less.data[at]);

        let (long, _) = burst(frames(), Mode::LongExposure);
        let faded = clean + (0.95 - clean) / 8.0;
        assert!((long.data[at] - faded).abs() < 0.03, "{} where an eighth of the walker is {faded}", long.data[at]);
    }

    #[test]
    fn refuses_what_is_not_a_burst() {
        let one = |_: usize| Ok((frame((0, 0), 0, |_, _| None), Some(1.0)));
        assert!(merge(1, Mode::LessNoise, one).is_err());

        let bracket = |index: usize| Ok((frame((0, 0), index as u32, |_, _| None), Some(1.0 + 3.0 * index as f32)));
        assert!(merge(2, Mode::LongExposure, bracket).unwrap_err().contains("Merge to HDR"));
    }

    #[test]
    fn takes_no_more_than_the_most() {
        let mut asked = 0;
        merge(100, Mode::LongExposure, |_| {
            asked += 1;
            Ok((LinearImage::new(2, 2, vec![0.5; 12]), None))
        })
        .unwrap();
        assert_eq!(asked, MOST);
    }
}
