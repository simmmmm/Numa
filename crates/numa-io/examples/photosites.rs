use std::path::Path;
use std::time::Instant;

use numa_io::raw::photosites::{find, MARGIN, RATIO};
use rawler::rawimage::{RawImage, RawImageData, RawPhotometricInterpretation};

const CROP: usize = 31;
const SCALE: u32 = 8;

fn main() {
    let grid = [(2.0, 0.02), (2.0, 0.04), (3.0, 0.02), (RATIO, MARGIN), (3.0, 0.08)];
    let crops = std::env::var_os("CROPS");
    for path in std::env::args().skip(1) {
        let raw = match decode(&path) {
            Ok(raw) => raw,
            Err(err) => {
                println!("{path}\tnot decoded: {err}");
                continue;
            }
        };
        let mut times = Vec::new();
        let mut fired = None;
        for _ in 0..3 {
            let at = Instant::now();
            fired = find(&raw, RATIO, MARGIN);
            times.push(at.elapsed().as_secs_f32() * 1000.0);
        }
        times.sort_by(f32::total_cmp);
        let Some(fired) = fired else {
            println!("{path}\tnot read");
            continue;
        };
        let counts: Vec<String> =
            grid.iter().map(|&(r, m)| format!("{r}/{m}:{}", find(&raw, r, m).map_or(0, |f| f.len()))).collect();
        println!(
            "{path}\t{}x{}\trepair {:.1} ms\tfired {}\t{}",
            raw.width,
            raw.height,
            times[1],
            fired.len(),
            counts.join(" ")
        );
        let RawImageData::Integer(pixels) = &raw.data else { continue };
        if std::env::var_os("INJECT").is_some() {
            println!("  injected found: {}", inject(&raw, pixels));
        }
        if std::env::var_os("SITES").is_some() {
            for &(at, value) in &fired {
                println!("  site {} {}\twas {}\tnow {}", at % raw.width, at / raw.width, pixels[at], value);
                if std::env::var_os("DUMP").is_some() {
                    dump(&raw, pixels, at);
                }
            }
        }
        if let Some(dir) = &crops {
            let mut after = pixels.clone();
            for &(at, value) in &fired {
                after[at] = value;
            }
            let stem = Path::new(&path).file_stem().unwrap().to_string_lossy().into_owned();
            for (n, &(at, _)) in fired.iter().take(4).enumerate() {
                let out = Path::new(dir).join(format!("{stem}-{n}-x{}-y{}.png", at % raw.width, at / raw.width));
                side_by_side(&raw, pixels, &after, at).save(&out).unwrap();
                println!("  crop {}", out.display());
            }
        }
    }
}

fn decode(path: &str) -> Result<RawImage, String> {
    let source = rawler::rawsource::RawSource::new(Path::new(path)).map_err(|e| e.to_string())?;
    let decoder = rawler::get_decoder(&source).map_err(|e| e.to_string())?;
    decoder.raw_image(&source, &rawler::decoders::RawDecodeParams::default(), false).map_err(|e| e.to_string())
}

fn side_by_side(raw: &RawImage, before: &[u16], after: &[u16], at: usize) -> image::RgbImage {
    let side = CROP as u32 * SCALE;
    let mut out = image::RgbImage::from_pixel(side * 2 + SCALE, side, image::Rgb([128, 128, 128]));
    let RawPhotometricInterpretation::Cfa(config) = &raw.photometric else { return out };
    let (cx, cy) = (at % raw.width, at / raw.width);
    let (x0, y0) = (cx.saturating_sub(CROP / 2), cy.saturating_sub(CROP / 2));
    let (x1, y1) = ((x0 + CROP).min(raw.width), (y0 + CROP).min(raw.height));
    let active = raw.active_area.unwrap_or(rawler::imgop::Rect::new(
        rawler::imgop::Point::new(0, 0),
        rawler::imgop::Dim2::new(raw.width, raw.height),
    ));
    let black = raw.blacklevel.max_level(0, active);
    let wb = if raw.wb_coeffs[0].is_nan() { [1.0; 4] } else { raw.wb_coeffs };
    let level = |data: &[u16], x: usize, y: usize| {
        let c = config.cfa.color_at(y, x);
        ((data[y * raw.width + x] as f32 - black).max(0.0) * wb[c] / wb[1].max(1e-6), c)
    };

    let develop = |data: &[u16], x: usize, y: usize| {
        let mut sum = [0f32; 3];
        let mut n = [0f32; 3];
        for yy in y.saturating_sub(2)..(y + 3).min(raw.height) {
            for xx in x.saturating_sub(2)..(x + 3).min(raw.width) {
                let (v, c) = level(data, xx, yy);
                let c = if c == 3 { 1 } else { c };
                sum[c] += v;
                n[c] += 1.0;
            }
        }
        let (own, c) = level(data, x, y);
        let mut rgb = [0f32; 3];
        for k in 0..3 {
            rgb[k] = if k == if c == 3 { 1 } else { c } { own } else { sum[k] / n[k].max(1.0) };
        }
        rgb
    };

    let peak = (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .map(|(x, y)| develop(after, x, y).into_iter().fold(0f32, f32::max))
        .fold(1e-6, f32::max);
    for (offset, data) in [(0, before), (side + SCALE, after)] {
        for y in y0..y1 {
            for x in x0..x1 {
                let rgb = develop(data, x, y).map(|v| ((v / peak).min(1.0).powf(1.0 / 2.2) * 255.0) as u8);
                for dy in 0..SCALE {
                    for dx in 0..SCALE {
                        out.put_pixel(
                            offset + (x - x0) as u32 * SCALE + dx,
                            (y - y0) as u32 * SCALE + dy,
                            image::Rgb(rgb),
                        );
                    }
                }
            }
        }
    }
    out
}

fn inject(raw: &RawImage, pixels: &[u16]) -> String {
    let active = raw.active_area.unwrap_or(rawler::imgop::Rect::new(
        rawler::imgop::Point::new(0, 0),
        rawler::imgop::Dim2::new(raw.width, raw.height),
    ));
    let black = raw.blacklevel.max_level(0, active);
    let white = raw.whitelevel.0[0] as f32;
    let kinds: [(&str, Box<dyn Fn(u16) -> u16>); 5] = [
        ("+1%", Box::new(move |v| (v as f32 + 0.01 * (white - black)).min(white) as u16)),
        ("+3%", Box::new(move |v| (v as f32 + 0.03 * (white - black)).min(white) as u16)),
        ("+10%", Box::new(move |v| (v as f32 + 0.10 * (white - black)).min(white) as u16)),
        ("sat", Box::new(move |_| white as u16)),
        ("dead", Box::new(move |_| black as u16)),
    ];
    let mut out = Vec::new();
    for (name, plant) in &kinds {
        let mut planted = pixels.to_vec();
        let mut sites = Vec::new();
        let mut state = 7u64;
        while sites.len() < 60 {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let x = active.p.x + 8 + (state >> 33) as usize % (active.d.w - 16);
            let y = active.p.y + 8 + (state >> 13) as usize % 1_000_003 % (active.d.h - 16);
            let at = y * raw.width + x;
            if sites.iter().all(|&s: &usize| (s % raw.width).abs_diff(x) > 6 || (s / raw.width).abs_diff(y) > 6) {
                planted[at] = plant(planted[at]);
                sites.push(at);
            }
        }
        let mut copy = raw.clone();
        copy.data = RawImageData::Integer(planted);
        let found = find(&copy, RATIO, MARGIN).unwrap_or_default();
        let hits = sites.iter().filter(|s| found.iter().any(|f| f.0 == **s)).count();

        let dark: Vec<_> = sites.iter().filter(|&&s| (pixels[s] as f32 - black) < 0.02 * (white - black)).collect();
        let dark_hits = dark.iter().filter(|s| found.iter().any(|f| f.0 == ***s)).count();
        out.push(format!("{name} {hits}/60 (dark {dark_hits}/{})", dark.len()));
    }
    out.join("  ")
}

fn dump(raw: &RawImage, pixels: &[u16], at: usize) {
    let RawPhotometricInterpretation::Cfa(config) = &raw.photometric else { return };
    let (x, y) = (at % raw.width, at / raw.width);
    for yy in y - 3..=y + 3 {
        let row: Vec<String> = (x - 3..=x + 3)
            .map(|xx| format!("{}{:5}", ['R', 'G', 'B', 'g'][config.cfa.color_at(yy, xx)], pixels[yy * raw.width + xx]))
            .collect();
        println!("    {}", row.join(" "));
    }
}
