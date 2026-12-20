use rawler::cfa::CFALayout;
use rawler::imgop::{Dim2, Point, Rect};
use rawler::rawimage::{RawImage, RawImageData, RawPhotometricInterpretation};
use rayon::prelude::*;

pub const RATIO: f32 = 3.0;

pub const MARGIN: f32 = 0.04;

pub const QUIET: f32 = 3.0;

pub const HUSH: f32 = 0.005;

pub fn fix(raw: &mut RawImage) -> usize {
    let Some(fixes) = find(raw, RATIO, MARGIN) else { return 0 };
    if let RawImageData::Integer(pixels) = &mut raw.data {
        for &(at, value) in &fixes {
            pixels[at] = value;
        }
    }
    fixes.len()
}

pub fn find(raw: &RawImage, ratio: f32, margin: f32) -> Option<Vec<(usize, u16)>> {
    let RawPhotometricInterpretation::Cfa(config) = &raw.photometric else { return None };
    let RawImageData::Integer(pixels) = &raw.data else { return None };
    let cfa = &config.cfa;
    if raw.cpp != 1 || !cfa.is_rgb() || config.layout != CFALayout::Rectangular || raw.linearization_table.is_some() {
        return None;
    }

    let (pw, ph) = (cfa.width, cfa.height);
    if pw == 0 || ph == 0 || 48 % pw != 0 || 48 % ph != 0 {
        return None;
    }
    let width = raw.width;
    let active = raw.active_area.unwrap_or(Rect::new(Point::new(0, 0), Dim2::new(width, raw.height)));
    let black = raw.blacklevel.max_level(0, active);
    let range = *raw.whitelevel.0.first()? as f32 - black;
    if !(range > 0.0) || active.d.w < 9 || active.d.h < 9 {
        return None;
    }
    let (margin, hush) = (margin * range, HUSH * range);

    let colour = |row: usize, col: usize, dy: isize, dx: isize| {
        cfa.color_at((row + 48).wrapping_add_signed(dy), (col + 48).wrapping_add_signed(dx))
    };
    let same: Vec<Vec<isize>> = (0..pw * ph)
        .map(|phase| {
            let (row, col) = (phase / pw, phase % pw);
            let mut same = Vec::new();
            for dy in -2..=2isize {
                for dx in -2..=2isize {
                    if (dy, dx) != (0, 0) && colour(row, col, dy, dx) == colour(row, col, 0, 0) {
                        same.push(dy * width as isize + dx);
                    }
                }
            }
            same
        })
        .collect();

    let ring = |r: isize| -> Vec<isize> {
        (-r..=r)
            .flat_map(|dy| (-r..=r).map(move |dx| (dy, dx)))
            .filter(|&(dy, dx)| dy.abs().max(dx.abs()) == r)
            .map(|(dy, dx)| dy * width as isize + dx)
            .collect()
    };
    let (touching, outer) = (ring(1), ring(2));

    let near: Vec<Vec<isize>> = same
        .iter()
        .map(|same| {
            let mut near: Vec<isize> = same.iter().chain(&touching).copied().collect();
            near.sort_unstable();
            near.dedup();
            near
        })
        .collect();

    let (touching, outer, near) = (&touching, &outer, &near);
    let level = |at: usize| pixels[at] as f32;
    let lit = |at: usize| (level(at) - black).max(0.0);
    let same_at = |at: usize| &same[(at / width % ph) * pw + at % width % pw];
    let median_at = |at: usize| median(same_at(at).iter().map(|&o| pixels[at.wrapping_add_signed(o)]));
    let deviation = |at: usize| (level(at) - median_at(at) as f32).abs();

    let (left, right) = (active.p.x + 4, active.p.x + active.d.w - 4);
    let rows = active.p.y + 4..active.p.y + active.d.h - 4;
    let fixes = rows
        .into_par_iter()
        .flat_map_iter(|y| {
            (left..right).filter_map(move |x| {
                let at = y * width + x;
                let value = lit(at);
                let near = &near[(y % ph) * pw + x % pw];
                let hot =
                    value > margin && near.iter().all(|&o| value > ratio * lit(at.wrapping_add_signed(o)) + margin);
                let dead = !hot && near.iter().all(|&o| lit(at.wrapping_add_signed(o)) > ratio * value + margin);
                if !hot && !dead {
                    return None;
                }
                let noise =
                    outer.iter().map(|&o| deviation(at.wrapping_add_signed(o))).sum::<f32>() / outer.len() as f32;
                let quiet = touching.iter().all(|&o| deviation(at.wrapping_add_signed(o)) <= QUIET * noise + hush);
                quiet.then(|| (at, median_at(at)))
            })
        })
        .collect();
    Some(fixes)
}

fn median(values: impl Iterator<Item = u16>) -> u16 {
    let mut values: Vec<u16> = values.collect();
    values.sort_unstable();
    values[values.len() / 2]
}

#[cfg(test)]
mod tests {
    use super::*;
    use rawler::rawimage::{BlackLevel, CFAConfig, WhiteLevel};

    const XTRANS: &str = "GGRGGBGGBGGRBRGRBGGGBGGRGGRGGBRBGBRG";

    fn mosaic(pattern: &str, size: usize, grey: u16) -> RawImage {
        let mut camera = rawler::decoders::Camera::new();
        camera.cfa = rawler::CFA::new(pattern);
        let photometric = RawPhotometricInterpretation::Cfa(CFAConfig::new_from_camera(&camera));
        RawImage::new(
            camera,
            rawler::pixarray::PixU16::new_with(vec![grey; size * size], size, size),
            1,
            [1.0; 4],
            photometric,
            Some(BlackLevel::new(&[100_u32], 1, 1, 1)),
            Some(WhiteLevel::new(vec![4100])),
            false,
        )
    }

    fn pixels(raw: &mut RawImage) -> &mut Vec<u16> {
        match &mut raw.data {
            RawImageData::Integer(pixels) => pixels,
            RawImageData::Float(_) => unreachable!(),
        }
    }

    fn noisy(pattern: &str, size: usize, grey: u16, spread: u16) -> RawImage {
        let mut raw = mosaic(pattern, size, grey);
        let mut state = 1u32;
        for v in pixels(&mut raw).iter_mut() {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *v = grey - spread + (state >> 16) as u16 % (2 * spread);
        }
        raw
    }

    #[test]
    fn a_lone_hot_or_dead_site_takes_its_neighbours_median_and_nothing_else_moves() {
        for pattern in ["RGGB", XTRANS] {
            let mut raw = mosaic(pattern, 24, 600);
            let (hot, dead) = (10 * 24 + 10, 15 * 24 + 13);
            pixels(&mut raw)[hot] = 4000;
            pixels(&mut raw)[dead] = 100;
            assert_eq!(fix(&mut raw), 2, "{pattern}");
            assert!(pixels(&mut raw).iter().all(|&v| v == 600), "{pattern}");
        }
    }

    #[test]
    fn a_hot_site_in_a_noisy_night_sky_is_found() {

        for pattern in ["RGGB", XTRANS] {
            let mut raw = noisy(pattern, 32, 130, 10);
            pixels(&mut raw)[16 * 32 + 16] = 530;
            let fixes = find(&raw, RATIO, MARGIN).unwrap();
            assert_eq!(fixes.iter().map(|f| f.0).collect::<Vec<_>>(), [16 * 32 + 16], "{pattern}");
        }
    }

    #[test]
    fn a_site_with_a_bright_neighbour_stays() {
        for pattern in ["RGGB", XTRANS] {

            let mut raw = mosaic(pattern, 24, 600);
            pixels(&mut raw)[10 * 24 + 10] = 4000;
            pixels(&mut raw)[10 * 24 + 11] = 2500;
            assert_eq!(fix(&mut raw), 0, "{pattern}");
        }
    }

    #[test]
    fn a_highlight_of_one_colour_stays() {

        let lamp = [
            [3431, 1811, 1506, 1241, 1702, 1716, 1979],
            [1321, 1534, 2220, 4047, 1850, 1765, 1201],
            [1562, 5462, 1436, 3678, 1326, 3123, 1500],
            [1177, 2191, 3649, 15565, 2367, 1697, 1240],
            [2137, 1963, 2510, 1727, 2025, 1644, 3312],
            [1376, 1284, 3645, 1811, 2858, 1196, 1862],
            [1899, 1351, 1490, 1272, 1417, 1406, 2920],
        ];
        let mut raw = mosaic(XTRANS, 24, 1500);
        raw.blacklevel = BlackLevel::new(&[1024_u32], 1, 1, 1);
        raw.whitelevel = WhiteLevel::new(vec![16383]);
        for (y, row) in lamp.iter().enumerate() {
            for (x, &v) in row.iter().enumerate() {
                pixels(&mut raw)[(6 + y) * 24 + 8 + x] = v;
            }
        }
        let site = 9 * 24 + 11;
        assert_eq!(find(&raw, RATIO, MARGIN).unwrap(), []);

        pixels(&mut raw)[site - 1] = 1500;
        pixels(&mut raw)[site - 24] = 1500;
        pixels(&mut raw)[site - 25] = 1500;
        pixels(&mut raw)[site + 1] = 1500;
        assert_eq!(find(&raw, RATIO, MARGIN).unwrap().iter().map(|f| f.0).collect::<Vec<_>>(), [site]);
    }

    #[test]
    fn noise_does_not_fire() {
        for pattern in ["RGGB", XTRANS] {
            let mut raw = noisy(pattern, 64, 600, 150);
            assert_eq!(fix(&mut raw), 0, "{pattern}");
        }
    }
}
