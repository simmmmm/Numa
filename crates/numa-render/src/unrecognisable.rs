use rayon::prelude::*;

const LEAST: f32 = 0.01;
const MOST: f32 = 0.05;

const OF_EXTENT: f32 = 0.125;

pub fn apply(data: &mut [f32], width: usize, height: usize, rows: [f32; 4], amount: f32, field: &[f32]) {
    if amount == 0.0 || width == 0 || height == 0 {
        return;
    }
    let frame = [width as f32 / rows[2].max(1e-6), height as f32 / rows[3].max(1e-6)];
    let strength = (amount.abs() / 100.0).clamp(0.0, 1.0);
    let by_edge = frame[0].max(frame[1]) * (LEAST + (MOST - LEAST) * strength);
    let size = by_edge.max(extent(field, width) as f32 * OF_EXTENT).round().max(2.0) as usize;
    if amount < 0.0 {
        let origin = [(rows[0] * frame[0]).round() as usize, (rows[1] * frame[1]).round() as usize];
        pixelate(data, width, height, size, origin);
    } else {
        blur(data, width, height, size);
    }
}

pub fn harden(field: &mut [f32], amount: f32, opacity: f32) -> bool {
    if amount != 0.0 && opacity > 0.0 {
        field.iter_mut().for_each(|weight| *weight = (*weight * 4.0 / opacity.min(1.0)).min(1.0));
    }
    amount != 0.0
}

fn extent(field: &[f32], width: usize) -> usize {
    let (mut left, mut right, mut top, mut bottom) = (usize::MAX, 0, usize::MAX, 0);
    for (y, row) in field.chunks(width).enumerate() {
        if let (Some(first), Some(last)) = (row.iter().position(|w| *w > 0.0), row.iter().rposition(|w| *w > 0.0)) {
            (left, right, top, bottom) = (left.min(first), right.max(last), top.min(y), y);
        }
    }
    if left == usize::MAX {
        return 0;
    }
    (right - left + 1).max(bottom - top + 1)
}

fn pixelate(data: &mut [f32], width: usize, height: usize, size: usize, origin: [usize; 2]) {
    let first = [origin[0] / size, origin[1] / size];
    let column = |x: usize| (origin[0] + x) / size - first[0];
    let across = column(width - 1) + 1;
    let band = |y: usize| (origin[1] + y) / size - first[1];
    let bands = band(height - 1) + 1;

    let mut starts: Vec<usize> = (0..height).filter(|&y| y == 0 || band(y) != band(y - 1)).collect();
    starts.push(height);
    debug_assert_eq!(starts.len(), bands + 1);
    let mut slices = Vec::with_capacity(bands);
    let mut rest = data;
    for pair in starts.windows(2) {
        let (this, after) = rest.split_at_mut((pair[1] - pair[0]) * width * 3);
        slices.push(this);
        rest = after;
    }
    slices.into_par_iter().for_each(|rows| {
        let mut sums = vec![[0.0f64; 4]; across];
        for pixel in 0..rows.len() / 3 {
            let sum = &mut sums[column(pixel % width)];
            for channel in 0..3 {
                sum[channel] += rows[pixel * 3 + channel] as f64;
            }
            sum[3] += 1.0;
        }
        for pixel in 0..rows.len() / 3 {
            let sum = sums[column(pixel % width)];
            for channel in 0..3 {
                rows[pixel * 3 + channel] = (sum[channel] / sum[3]) as f32;
            }
        }
    });
}

fn blur(data: &mut [f32], width: usize, height: usize, size: usize) {
    for _ in 0..3 {
        rows(data, width, size);
    }
    let mut turned = transpose(data, width, height);
    for _ in 0..3 {
        rows(&mut turned, height, size);
    }
    data.copy_from_slice(&transpose(&turned, height, width));
}

fn rows(data: &mut [f32], width: usize, radius: usize) {
    data.par_chunks_mut(width * 3).for_each(|row| {
        let source = row.to_vec();
        let at = |x: isize, channel: usize| source[x.clamp(0, width as isize - 1) as usize * 3 + channel] as f64;
        let span = (2 * radius + 1) as f64;
        for channel in 0..3 {
            let mut sum: f64 = (-(radius as isize)..=radius as isize).map(|x| at(x, channel)).sum();
            for x in 0..width {
                row[x * 3 + channel] = (sum / span) as f32;
                sum += at(x as isize + radius as isize + 1, channel) - at(x as isize - radius as isize, channel);
            }
        }
    });
}

fn transpose(data: &[f32], width: usize, height: usize) -> Vec<f32> {
    let mut out = vec![0.0; data.len()];
    out.par_chunks_mut(height * 3).enumerate().for_each(|(x, column)| {
        for y in 0..height {
            column[y * 3..y * 3 + 3].copy_from_slice(&data[(y * width + x) * 3..(y * width + x) * 3 + 3]);
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fine_detail_is_gone() {
        let (width, height) = (200, 120);
        let field = vec![1.0; width * height];
        let flat: Vec<f32> = (0..width * height * 3).map(|_| 0.5).collect();

        let checked: Vec<f32> = (0..width * height * 3)
            .map(|i| if ((i / 3) % width + (i / 3) / width) % 2 == 0 { 0.25 } else { 0.75 })
            .collect();
        for amount in [-100.0, -1.0, 1.0, 100.0] {
            let (mut a, mut b) = (flat.clone(), checked.clone());
            apply(&mut a, width, height, [0.0, 0.0, 1.0, 1.0], amount, &field);
            apply(&mut b, width, height, [0.0, 0.0, 1.0, 1.0], amount, &field);

            let inside = |i: &usize| {
                (40..width - 40).contains(&((i / 3) % width)) && (40..height - 40).contains(&((i / 3) / width))
            };
            let worst = (0..a.len()).filter(inside).map(|i| (a[i] - b[i]).abs()).fold(0.0, f32::max);
            assert!(worst < 0.02, "{amount}: {worst} left of the detail");
        }
    }

    #[test]
    fn a_strip_agrees_with_the_frame() {
        let (width, height) = (160, 100);
        let field = vec![1.0; width * height];
        let picture: Vec<f32> = (0..width * height * 3).map(|i| ((i * 7919) % 101) as f32 / 100.0).collect();
        let mut whole = picture.clone();
        apply(&mut whole, width, height, [0.0, 0.0, 1.0, 1.0], -60.0, &field);
        let size = (160.0f32 * (LEAST + (MOST - LEAST) * 0.6)).max(160.0 * OF_EXTENT).round() as usize;
        let (top, bottom) = (size * 2, size * 4);
        let mut strip = picture[top * width * 3..bottom * width * 3].to_vec();
        let rows = [0.0, top as f32 / height as f32, 1.0, (bottom - top) as f32 / height as f32];
        apply(&mut strip, width, bottom - top, rows, -60.0, &field[..(bottom - top) * width]);
        assert_eq!(strip, whole[top * width * 3..bottom * width * 3]);
    }
}
