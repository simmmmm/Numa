use std::path::PathBuf;

use image::{imageops, RgbImage};
use numa_infer::Model;

use crate::local::{self, Plane};
use numa_core::mask::Alpha;
use rayon::prelude::*;

const EDGE: usize = 1024;

const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];

pub(crate) const REFINE: usize = 2048;

const REFINE_RADIUS: f32 = 1.0 / 256.0;
const REFINE_EPSILON: f32 = 1e-5;

const CERTAINTY: f32 = 3.0;

pub fn model_path() -> PathBuf {

    let file = std::env::var("NUMA_SEGMENTER").unwrap_or_else(|_| "efficientvit_seg_b2_ade20k_1024.onnx".to_string());
    numa_cull::faces::model_dir().join(file)
}

pub fn asked() -> String {
    model_path().file_name().unwrap_or_default().to_string_lossy().to_string()
}

pub fn is_installed() -> bool {
    PLAN.loaded().unwrap_or_else(|| model_path().exists())
}

static PLAN: numa_infer::Kept = numa_infer::Kept::new();

fn plan() -> Option<std::sync::Arc<Model>> {
    PLAN.get_or_init(|| {
        let path = model_path();
        if !path.exists() {
            return None;
        }

        Model::load(&path)
    })
}

pub struct Segmentation {

    width: usize,
    height: usize,

    probability: Vec<f32>,

    winner: Vec<u16>,

    guide: Plane,

    photo: RgbImage,
}

impl Segmentation {

    pub fn class_at(&self, u: f32, v: f32) -> u16 {
        let x = ((u * self.width as f32) as usize).min(self.width.saturating_sub(1));
        let y = ((v * self.height as f32) as usize).min(self.height.saturating_sub(1));
        self.winner.get(y * self.width + x).copied().unwrap_or(0)
    }

    pub fn present(&self) -> Vec<(u16, f32)> {
        let cells = self.winner.len().max(1) as f32;
        let mut counts = vec![0usize; LABELS.len()];
        for class in &self.winner {

            if let Some(count) = counts.get_mut(*class as usize) {
                *count += 1;
            }
        }
        let mut found: Vec<(u16, f32)> = counts
            .into_iter()
            .enumerate()
            .filter(|(_, count)| *count > 0)
            .map(|(class, count)| (class as u16, count as f32 / cells))
            .collect();
        found.sort_by(|a, b| b.1.total_cmp(&a.1));
        found
    }

    pub fn centre_of(&self, class: u16) -> Option<[f32; 2]> {
        let (mut x, mut y, mut n) = (0.0f64, 0.0f64, 0u32);
        for (cell, winner) in self.winner.iter().enumerate() {
            if *winner != class {
                continue;
            }
            x += (cell % self.width) as f64;
            y += (cell / self.width) as f64;
            n += 1;
        }
        (n > 0).then(|| {
            [((x / n as f64 + 0.5) / self.width as f64) as f32, ((y / n as f64 + 0.5) / self.height as f64) as f32]
        })
    }

    pub fn winners(&self) -> (usize, usize, &[u16]) {
        (self.width, self.height, &self.winner)
    }

    pub fn photo(&self) -> &RgbImage {
        &self.photo
    }

    pub fn guide(&self) -> &Plane {
        &self.guide
    }

    pub fn alpha(&self, classes: &[u16]) -> Alpha {

        let mut coarse = self.coarse(classes);
        drop_specks(&mut coarse);
        let mut alpha = self.refine(coarse);

        let sky = classes.contains(&SKY);
        let through = classes.iter().any(|class| SEE_THROUGH.contains(class));
        if sky != through {
            if let Some((like, reach)) = self.sky_through() {
                for ((value, like), reach) in alpha.data.iter_mut().zip(&like.data).zip(&reach.data) {
                    *value = match sky {
                        true => *value * (1.0 - reach) + like * reach,
                        false => *value * (1.0 - like * reach),
                    };
                }
            }
        }
        alpha
    }

    fn sky_through(&self) -> Option<(Plane, Plane)> {
        let (width, height) = (self.photo.width() as usize, self.photo.height() as usize);
        let sky = local::upsample(&self.coarse(&[SKY]), width, height);
        let through = local::upsample(&self.coarse(&SEE_THROUGH), width, height);
        let solid = local::upsample(&self.coarse(&BEHIND), width, height);
        if !through.data.iter().zip(&sky.data).any(|(t, s)| *t > 0.05 && *s > 0.03) {
            return None;
        }
        let colour: Vec<Plane> = (0..3)
            .map(|c| Plane::new(width, height, self.photo.pixels().map(|p| p[c] as f32 / 255.0).collect()))
            .collect();
        let long = width.max(height) as f32;

        let sure = Plane::new(width, height, sky.data.iter().map(|s| (*s > 0.9) as u8 as f32).collect());
        let far = ((long / 8.0) as usize).max(1);
        let (sky_colour, spread, weight) = weighted_mean(&colour, &sure, far);
        let tolerance: Vec<f32> = spread.iter().map(|s| (2.5 * s.sqrt()).max(0.06)).collect();
        let off_sky: Vec<f32> = (0..width * height).map(|i| distance(&colour, &sky_colour, i)).collect();

        let branch = Plane::new(
            width,
            height,
            (0..width * height)
                .map(|i| through.data[i].clamp(0.0, 1.0) * smooth(tolerance[i], 3.0 * tolerance[i], off_sky[i]))
                .collect(),
        );
        let near = ((long / 128.0) as usize).max(1);
        let (branch_colour, _, branch_weight) = weighted_mean(&colour, &branch, near);

        let mut like = Plane::new(width, height, vec![0.0; width * height]);
        let mut reach = Plane::new(width, height, vec![0.0; width * height]);
        like.data.par_iter_mut().zip(reach.data.par_iter_mut()).enumerate().for_each(|(i, (like, reach))| {
            let tol = tolerance[i];
            let axis: [f32; 3] = std::array::from_fn(|c| sky_colour[c][i] - branch_colour[c][i]);
            let length = axis.iter().map(|a| a * a).sum::<f32>() + 1e-6;
            let branches = branch_weight[i] > 1e-3;
            *like = if off_sky[i] < 0.5 * tol {
                1.0
            } else if branches {

                let from: [f32; 3] = std::array::from_fn(|c| colour[c].data[i] - branch_colour[c][i]);
                let along = (from.iter().zip(&axis).map(|(f, a)| f * a).sum::<f32>() / length).clamp(0.0, 1.0);
                let aside = (from.iter().map(|f| f * f).sum::<f32>() - along * along * length).max(0.0).sqrt();
                along * (1.0 - smooth(tol, 2.0 * tol, aside))
            } else {
                0.0
            };

            let contrast = match branches {
                true => smooth(1.5 * tol, 3.0 * tol, length.sqrt()),
                false => 1.0,
            };
            *reach = contrast
                * smooth(0.005, 0.03, weight[i])
                * smooth(0.05, 0.3, through.data[i])
                * smooth(0.03, 0.12, sky.data[i])
                * (1.0 - smooth(0.1, 0.4, solid.data[i]));
        });
        Some((like, reach))
    }

    pub fn coarse(&self, classes: &[u16]) -> Plane {
        let mut coarse = Plane::new(self.width, self.height, vec![0.0; self.width * self.height]);
        for class in classes {
            let offset = *class as usize * self.width * self.height;
            let Some(plane) = self.probability.get(offset..offset + coarse.data.len()) else {
                continue;
            };

            for (total, value) in coarse.data.iter_mut().zip(plane) {
                *total += value;
            }
        }
        coarse
    }

    pub fn found(&self) -> Vec<Found> {
        let present = self.present();
        let share_of = |class: u16| present.iter().find(|(c, _)| *c == class).map(|(_, share)| *share).unwrap_or(0.0);

        let mut found: Vec<Found> = Vec::new();
        for (name, classes) in PRESETS {
            let here: Vec<u16> = classes.iter().copied().filter(|class| share_of(*class) > 0.001).collect();
            let share: f32 = here.iter().map(|class| share_of(*class)).sum();
            if share >= FOUND_FLOOR {
                found.push(Found { name: name.to_string(), classes: here, share });
            }
        }
        found.sort_by(|a, b| b.share.total_cmp(&a.share));
        found
    }

    pub fn region_at(&self, u: f32, v: f32) -> (u16, Alpha) {
        let class = self.class_at(u, v);
        let cells = self.width * self.height;
        let start = {
            let x = ((u * self.width as f32) as usize).min(self.width.saturating_sub(1));
            let y = ((v * self.height as f32) as usize).min(self.height.saturating_sub(1));
            y * self.width + x
        };

        let mut inside = vec![false; cells];
        let mut queue = vec![start];
        inside[start] = true;
        while let Some(cell) = queue.pop() {
            let (x, y) = (cell % self.width, cell / self.width);
            let mut visit = |x: usize, y: usize, queue: &mut Vec<usize>| {
                let next = y * self.width + x;
                if !inside[next] && self.winner[next] == class {
                    inside[next] = true;
                    queue.push(next);
                }
            };
            if x > 0 {
                visit(x - 1, y, &mut queue);
            }
            if x + 1 < self.width {
                visit(x + 1, y, &mut queue);
            }
            if y > 0 {
                visit(x, y - 1, &mut queue);
            }
            if y + 1 < self.height {
                visit(x, y + 1, &mut queue);
            }
        }

        let offset = class as usize * cells;
        let mut coarse = Plane::new(self.width, self.height, vec![0.0; cells]);
        for cell in 0..cells {
            if inside[cell] {
                coarse.data[cell] = self.probability.get(offset + cell).copied().unwrap_or(0.0);
            }
        }

        (class, self.refine(coarse))
    }

    fn refine(&self, coarse: Plane) -> Alpha {
        refine(&self.guide, &coarse)
    }
}

pub(crate) fn refine(guide: &Plane, coarse: &Plane) -> Alpha {
    let (width, height) = (guide.width, guide.height);
    let upsampled = local::upsample(coarse, width, height);
    let radius = ((width.max(height) as f32 * REFINE_RADIUS) as usize).max(1);
    let refined = local::guided_by(guide, &upsampled, radius, REFINE_EPSILON);

    Alpha::new(
        width,
        height,
        refined
            .data
            .iter()
            .map(|value| {
                let t = ((value - 0.5) * CERTAINTY + 0.5).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            })
            .collect(),
    )
}

pub fn of(image: &RgbImage) -> Option<Segmentation> {
    let plan = plan()?;

    let edge = plan.side().unwrap_or(EDGE);

    let square = imageops::resize(image, edge as u32, edge as u32, imageops::FilterType::Triangle);
    let mut input = ndarray::Array4::<f32>::zeros((1, 3, edge, edge));
    for (x, y, pixel) in square.enumerate_pixels() {
        for channel in 0..3 {
            input[[0, channel, y as usize, x as usize]] =
                (pixel[channel] as f32 / 255.0 - MEAN[channel]) / STD[channel];
        }
    }

    let outputs = match plan.run(vec![input.into_dyn().into()]) {
        Ok(outputs) => outputs,
        Err(err) => {
            log::warn!("segmentation failed: {err}");
            return None;
        }
    };

    let logits = &outputs[0];
    let shape = logits.shape();
    if shape.len() != 4 || shape[1] != LABELS.len() {
        log::warn!("the segmentation model answered with {shape:?}, not a grid of {} classes", LABELS.len());
        return None;
    }
    let (classes, height, width) = (shape[1], shape[2], shape[3]);
    let cells = width * height;

    let mut probability = vec![0.0f32; classes * cells];
    let mut winner = vec![0u16; cells];
    for cell in 0..cells {
        let (y, x) = (cell / width, cell % width);
        let mut highest = f32::MIN;
        let mut best = 0u16;
        for class in 0..classes {
            let value = logits[[0, class, y, x]];
            if value > highest {
                highest = value;
                best = class as u16;
            }
        }
        winner[cell] = best;

        let mut total = 0.0;
        for class in 0..classes {
            let value = (logits[[0, class, y, x]] - highest).exp();
            probability[class * cells + cell] = value;
            total += value;
        }
        if total > 0.0 {
            for class in 0..classes {
                probability[class * cells + cell] /= total;
            }
        }
    }

    Some(Segmentation {
        width,
        height,
        probability,
        winner,
        guide: luminance(image, REFINE),
        photo: fit(image, REFINE),
    })
}

fn fit(image: &RgbImage, long_edge: usize) -> RgbImage {
    let scale = long_edge as f32 / image.width().max(image.height()) as f32;
    let width = ((image.width() as f32 * scale).round() as u32).max(1);
    let height = ((image.height() as f32 * scale).round() as u32).max(1);

    imageops::resize(image, width, height, imageops::FilterType::Lanczos3)
}

pub(crate) fn luminance(image: &RgbImage, long_edge: usize) -> Plane {
    let scale = long_edge as f32 / image.width().max(image.height()) as f32;
    let (width, height) = (
        ((image.width() as f32 * scale).round() as u32).max(1),
        ((image.height() as f32 * scale).round() as u32).max(1),
    );
    let small = imageops::resize(image, width, height, imageops::FilterType::Triangle);

    Plane::new(
        width as usize,
        height as usize,
        small.pixels().map(|p| (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0).collect(),
    )
}

pub const MATTEABLE: [u16; 2] = [12, 126];

pub fn named_something(alpha: &Alpha) -> bool {
    alpha.data.iter().map(|value| *value as f64).sum::<f64>() / alpha.data.len().max(1) as f64 > 0.001
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub name: String,
    pub classes: Vec<u16>,
    pub share: f32,
}

const SKY: u16 = 2;

fn drop_specks(grid: &mut Plane) {
    const CELLS: usize = 5;
    const SURE: f32 = 0.7;
    let (width, height) = (grid.width, grid.height);
    let mut seen = vec![false; grid.data.len()];
    for start in 0..grid.data.len() {
        if seen[start] || grid.data[start] <= 0.5 {
            continue;
        }
        seen[start] = true;
        let (mut island, mut stack) = (vec![start], vec![start]);
        while let Some(cell) = stack.pop() {
            let (x, y) = (cell % width, cell / width);
            let neighbours = [
                (x > 0).then(|| cell - 1),
                (x + 1 < width).then(|| cell + 1),
                (y > 0).then(|| cell - width),
                (y + 1 < height).then(|| cell + width),
            ];
            for next in neighbours.into_iter().flatten() {
                if !seen[next] && grid.data[next] > 0.5 {
                    seen[next] = true;
                    island.push(next);
                    stack.push(next);
                }
            }
        }
        if island.len() < CELLS && island.iter().all(|cell| grid.data[*cell] < SURE) {
            for cell in island {
                grid.data[cell] = grid.data[cell].min(0.99 - grid.data[cell]);
            }
        }
    }
}

const SEE_THROUGH: [u16; 9] = [4, 17, 72, 32, 38, 93, 87, 136, 95];

const BEHIND: [u16; 7] = [0, 1, 25, 48, 84, 16, 68];

fn weighted_mean(colour: &[Plane], weight: &Plane, radius: usize) -> ([Vec<f32>; 3], Vec<f32>, Vec<f32>) {
    let covered = local::blur(weight, radius);
    let mut spread = vec![0.0f32; weight.data.len()];
    let mean = std::array::from_fn(|c| {
        let product = |power: i32| {
            Plane::new(
                weight.width,
                weight.height,
                colour[c].data.iter().zip(&weight.data).map(|(v, w)| v.powi(power) * w).collect(),
            )
        };
        let first = local::blur(&product(1), radius);
        let second = local::blur(&product(2), radius);
        let mean: Vec<f32> = first.data.iter().zip(&covered.data).map(|(v, w)| v / (w + 1e-6)).collect();
        for (i, s) in spread.iter_mut().enumerate() {
            *s += (second.data[i] / (covered.data[i] + 1e-6) - mean[i] * mean[i]).max(0.0);
        }
        mean
    });
    (mean, spread, covered.data)
}

fn distance(colour: &[Plane], to: &[Vec<f32>; 3], i: usize) -> f32 {
    (0..3).map(|c| (colour[c].data[i] - to[c][i]).powi(2)).sum::<f32>().sqrt()
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

const FOUND_FLOOR: f32 = 0.005;

pub const PRESETS: &[(&str, &[u16])] = &[
    ("Sky", &[2]),
    ("Buildings", &[0, 1, 5, 8, 14, 25, 42, 43, 48, 79, 84, 86]),

    ("Person", &[12]),
    ("Animal", &[126]),
    ("Greenery", &[4, 9, 17, 66, 72]),
    ("Ground", &[3, 6, 11, 13, 29, 34, 46, 52, 54, 91, 94]),
    ("Mountains", &[16, 68]),
    ("Water", &[21, 26, 60, 109, 113, 128]),
];

pub fn name_for(classes: &[u16]) -> String {
    named(classes).to_string()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Named {

    Preset(&'static str),

    Classes {
        labels: Vec<&'static str>,
        more: usize,
    },
    Empty,
}

pub fn named(classes: &[u16]) -> Named {
    if let Some((name, _)) = PRESETS.iter().find(|(_, preset)| *preset == classes) {
        return Named::Preset(name);
    }
    let mut labels: Vec<&'static str> = classes.iter().filter_map(|class| label(*class)).collect();
    match labels.len() {
        0 => Named::Empty,
        1..=2 => Named::Classes { labels, more: 0 },
        _ => {
            labels.truncate(2);
            Named::Classes { labels, more: classes.len() - 2 }
        }
    }
}

impl std::fmt::Display for Named {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Named::Preset(name) => f.write_str(name),
            Named::Classes { labels, more: 0 } => f.write_str(&labels.join(" + ")),
            Named::Classes { labels, more } => write!(f, "{} + {more} more", labels.join(" + ")),
            Named::Empty => f.write_str("Empty"),
        }
    }
}

pub fn label(class: u16) -> Option<&'static str> {
    LABELS.get(class as usize).copied()
}

pub const LABELS: [&str; 150] = [
    "wall",
    "building",
    "sky",
    "floor",
    "tree",
    "ceiling",
    "road",
    "bed",
    "windowpane",
    "grass",
    "cabinet",
    "sidewalk",
    "person",
    "earth",
    "door",
    "table",
    "mountain",
    "plant",
    "curtain",
    "chair",
    "car",
    "water",
    "painting",
    "sofa",
    "shelf",
    "house",
    "sea",
    "mirror",
    "rug",
    "field",
    "armchair",
    "seat",
    "fence",
    "desk",
    "rock",
    "wardrobe",
    "lamp",
    "bathtub",
    "railing",
    "cushion",
    "base",
    "box",
    "column",
    "signboard",
    "chest of drawers",
    "counter",
    "sand",
    "sink",
    "skyscraper",
    "fireplace",
    "refrigerator",
    "grandstand",
    "path",
    "stairs",
    "runway",
    "case",
    "pool table",
    "pillow",
    "screen door",
    "stairway",
    "river",
    "bridge",
    "bookcase",
    "blind",
    "coffee table",
    "toilet",
    "flower",
    "book",
    "hill",
    "bench",
    "countertop",
    "stove",
    "palm",
    "kitchen island",
    "computer",
    "swivel chair",
    "boat",
    "bar",
    "arcade machine",
    "hovel",
    "bus",
    "towel",
    "light",
    "truck",
    "tower",
    "chandelier",
    "awning",
    "streetlight",
    "booth",
    "television receiver",
    "airplane",
    "dirt track",
    "apparel",
    "pole",
    "land",
    "bannister",
    "escalator",
    "ottoman",
    "bottle",
    "buffet",
    "poster",
    "stage",
    "van",
    "ship",
    "fountain",
    "conveyer belt",
    "canopy",
    "washer",
    "plaything",
    "swimming pool",
    "stool",
    "barrel",
    "basket",
    "waterfall",
    "tent",
    "bag",
    "minibike",
    "cradle",
    "oven",
    "ball",
    "food",
    "step",
    "tank",
    "trade name",
    "microwave",
    "pot",
    "animal",
    "bicycle",
    "lake",
    "dishwasher",
    "screen",
    "blanket",
    "sculpture",
    "hood",
    "sconce",
    "vase",
    "traffic light",
    "tray",
    "ashcan",
    "fan",
    "pier",
    "crt screen",
    "plate",
    "monitor",
    "bulletin board",
    "shower",
    "radiator",
    "glass",
    "clock",
    "flag",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(width: usize, height: usize, winner: Vec<u16>) -> Segmentation {
        let cells = width * height;
        let mut probability = vec![0.0f32; LABELS.len() * cells];
        for (cell, class) in winner.iter().enumerate() {
            probability[*class as usize * cells + cell] = 1.0;
        }
        Segmentation {
            width,
            height,
            probability,
            winner,
            guide: Plane::new(width, height, vec![0.5; cells]),
            photo: RgbImage::new(width as u32, height as u32),
        }
    }

    #[test]
    fn specks_the_model_hesitated_over_are_dropped() {
        let (width, height) = (20usize, 10usize);
        let mut grid = Plane::new(width, height, vec![0.1; width * height]);
        for y in 0..height {
            for x in 0..8 {
                grid.data[y * width + x] = 0.6;
            }
        }
        grid.data[2 * width + 12] = 0.6;
        grid.data[2 * width + 13] = 0.55;
        grid.data[7 * width + 16] = 0.9;
        drop_specks(&mut grid);
        assert!(grid.data[2 * width + 12] < 0.5 && grid.data[2 * width + 13] < 0.5, "the speck goes");
        assert!(grid.data[2 * width + 12] > 0.3, "softly: {}", grid.data[2 * width + 12]);
        assert_eq!(grid.data[7 * width + 16], 0.9, "the sure one stays");
        assert_eq!(grid.data[5 * width + 3], 0.6, "the body stays");
    }

    #[test]
    fn the_sky_between_the_branches_is_sky() {
        let (grid, size) = (16usize, 256u32);
        let crown = |behind: f32| {
            let cells = grid * grid;
            let mut probability = vec![0.0f32; LABELS.len() * cells];
            let mut winner = vec![0u16; cells];
            for cell in 0..cells {
                let (sky, tree) = match cell / grid < grid / 2 {
                    true => (1.0, 0.0),
                    false => (0.1, 0.9 - behind),
                };
                probability[SKY as usize * cells + cell] = sky;
                probability[4 * cells + cell] = tree;
                probability[cells + cell] = behind;
                winner[cell] = if sky == 1.0 { SKY } else { 4 };
            }

            let photo = RgbImage::from_fn(size, size, |x, y| match y >= size / 2 && (x % 4 == 0 || y % 4 == 0) {
                true => image::Rgb([30, 25, 20]),
                false => image::Rgb([150, 190, 230]),
            });
            Segmentation {
                width: grid,
                height: grid,
                probability,
                winner,
                guide: luminance(&photo, size as usize),
                photo,
            }
        };
        let at = |alpha: &Alpha, x: usize, y: usize| alpha.data[y * alpha.width + x];
        let (gap, twig) = ((2, 146), (4, 146));

        let bare = crown(0.0);
        let (sky, greenery) = (bare.alpha(&[SKY]), bare.alpha(&[4]));
        assert!(at(&sky, gap.0, gap.1) > 0.8, "a gap is sky: {}", at(&sky, gap.0, gap.1));
        assert!(at(&sky, twig.0, twig.1) < 0.2, "a twig is not: {}", at(&sky, twig.0, twig.1));
        assert!(at(&greenery, gap.0, gap.1) < 0.2, "and the gap leaves the tree: {}", at(&greenery, gap.0, gap.1));
        assert!(at(&greenery, twig.0, twig.1) > 0.8, "the twig stays: {}", at(&greenery, twig.0, twig.1));

        let both = bare.alpha(&[SKY, 4]);
        assert!(at(&both, twig.0, twig.1) > 0.8);

        let walled = crown(0.5).alpha(&[SKY]);
        assert!(at(&walled, gap.0, gap.1) < 0.2, "a building behind: {}", at(&walled, gap.0, gap.1));
    }

    #[test]
    fn what_was_found_is_named_and_ordered_by_size() {
        let (w, h) = (40usize, 20usize);

        let winner: Vec<u16> = (0..w * h)
            .map(|cell| {
                let (x, y) = (cell % w, cell / w);
                match (y < 10, x < 16, y == 19, cell == 799) {
                    (_, _, _, true) => 138,
                    (true, _, _, _) => 2,
                    (false, true, false, _) => 1,
                    (false, false, false, _) => 4,
                    (false, _, true, _) => 20,
                }
            })
            .collect();
        let found = drawn(w, h, winner).found();
        let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();

        assert_eq!(names[0], "Sky", "the biggest thing first: {names:?}");
        assert!(names.contains(&"Buildings"), "a preset name for a preset class: {names:?}");
        assert!(names.contains(&"Greenery"), "{names:?}");
        assert!(
            !names.iter().any(|n| n.eq_ignore_ascii_case("car")),
            "a class outside the groups is not a chip, whatever its share: {names:?}"
        );
        assert!(!names.iter().any(|n| n.eq_ignore_ascii_case("ashcan")), "one cell is a smudge: {names:?}");

        let buildings = found.iter().find(|f| f.name == "Buildings").unwrap();
        assert_eq!(buildings.classes, vec![1], "only the preset's classes that are actually here");
    }

    #[test]
    #[ignore]
    fn another_segmenter_on_a_frame() {
        let (Ok(model), Ok(photo), Ok(out)) = (std::env::var("MODEL"), std::env::var("PHOTO"), std::env::var("OUT"))
        else {
            return;
        };
        let edge: usize = std::env::var("SEG_EDGE").ok().and_then(|v| v.parse().ok()).unwrap_or(512);
        let class: usize = std::env::var("CLASS").ok().and_then(|v| v.parse().ok()).unwrap_or(126);
        let tag = std::env::var("TAG").unwrap_or("model".into());
        let photo = image::open(photo).unwrap().to_rgb8();

        if let Ok(dir) = std::env::var("GPU") {
            numa_infer::enable_gpu(std::path::Path::new(&dir), &std::env::temp_dir().join("numa-gpu-attempt"));
        }
        let started = std::time::Instant::now();
        let plan = Model::load(std::path::Path::new(&model)).unwrap();
        println!("{tag}: planned in {:?}", started.elapsed());

        let square = imageops::resize(&photo, edge as u32, edge as u32, imageops::FilterType::Triangle);
        let mut input = ndarray::Array4::<f32>::zeros((1, 3, edge, edge));
        for (x, y, pixel) in square.enumerate_pixels() {
            for c in 0..3 {
                input[[0, c, y as usize, x as usize]] = (pixel[c] as f32 / 255.0 - MEAN[c]) / STD[c];
            }
        }
        let started = std::time::Instant::now();
        let outputs = plan.run(vec![input.into_dyn().into()]).unwrap();
        let logits = &outputs[0];
        let shape = logits.shape().to_vec();
        println!("{tag}: ran in {:?}, output {:?}", started.elapsed(), shape);
        let (classes, h, w) = (shape[1], shape[2], shape[3]);

        let mut counts = vec![0usize; classes];
        let mut alpha = image::GrayImage::new(w as u32, h as u32);
        for y in 0..h {
            for x in 0..w {
                let mut best = 0;
                let mut top = f32::MIN;
                let mut sum = 0.0f32;
                let mut chosen = 0.0f32;
                let peak = (0..classes).map(|c| logits[[0, c, y, x]]).fold(f32::MIN, f32::max);
                for c in 0..classes {
                    let v = logits[[0, c, y, x]];
                    if v > top {
                        top = v;
                        best = c;
                    }
                    let e = (v - peak).exp();
                    sum += e;
                    if c == class {
                        chosen = e;
                    }
                }
                counts[best] += 1;
                alpha.put_pixel(x as u32, y as u32, image::Luma([(chosen / sum * 255.0) as u8]));
            }
        }
        let cells = (w * h) as f32;
        let mut seen: Vec<(usize, f32)> =
            counts.iter().enumerate().map(|(c, n)| (c, *n as f32 / cells)).filter(|(_, f)| *f > 0.0005).collect();
        seen.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        for (c, f) in seen.iter().take(10) {
            println!("  class {c:>3} {:<14} {:>6.2}%", label(*c as u16).unwrap_or("?"), f * 100.0);
        }
        imageops::resize(&alpha, photo.width(), photo.height(), imageops::FilterType::Triangle)
            .save(format!("{out}/seg-{tag}-class{class}.png"))
            .unwrap();
    }

    #[test]
    #[ignore]
    fn where_a_click_lands() {
        let Ok(path) = std::env::var("FRAME") else { return };
        let path = std::path::PathBuf::from(path);
        let linear = numa_io::raw::decode_linear(&path).unwrap();
        let document = numa_core::document::Document::new(path.display().to_string());
        let working = crate::to_working_space(&document, &linear, &Default::default());
        let frame = crate::apply_stack(&document, &working, 1.0);
        let Some(embedding) = crate::sam::encode(&frame) else { return };

        print!("        ");
        for column in 0..11 {
            print!("{:>6.2}", 0.30 + column as f32 * 0.04);
        }
        println!();
        for row in 0..9 {
            let v = 0.34 + row as f32 * 0.04;
            print!("v={v:>5.2} ");
            for column in 0..11 {
                let u = 0.30 + column as f32 * 0.04;
                let share = embedding
                    .at(u, v)
                    .map(|alpha| {
                        alpha.data.iter().map(|value| *value as f64).sum::<f64>() / alpha.data.len() as f64 * 100.0
                    })
                    .unwrap_or(-1.0);
                print!("{share:>6.1}");
            }
            println!();
        }
    }

    #[test]
    #[ignore]
    fn what_is_found() {
        let Ok(path) = std::env::var("FRAME") else {
            println!("set FRAME to a RAW file");
            return;
        };
        let path = std::path::PathBuf::from(path);
        let linear = numa_io::raw::decode_linear(&path).unwrap();
        let document = numa_core::document::Document::new(path.display().to_string());
        let working = crate::to_working_space(&document, &linear, &Default::default());
        let frame = crate::apply_stack(&document, &working, 1.0);
        println!("frame {} x {}", frame.width(), frame.height());

        let found = of(&frame).expect("the semantic model");
        println!("\nwat het model ziet:");
        let mut present = found.present();
        present.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (class, share) in present.iter().take(10) {
            println!("  {:>3} {:<28} {:>6.2}%", class, label(*class).unwrap_or("?"), share * 100.0);
        }

        let animal = found.alpha(&[126]);
        let covered: f64 = animal.data.iter().map(|v| *v as f64).sum::<f64>() / animal.data.len() as f64;
        println!("\n'Animal' (klasse 126) dekt {:.3}% van het beeld", covered * 100.0);

        let at: Vec<f32> = std::env::var("AT")
            .unwrap_or_else(|_| "0.45,0.42".to_string())
            .split(',')
            .filter_map(|n| n.trim().parse().ok())
            .collect();
        let (u, v) = (at[0], at[1]);
        println!("klik op ({u}, {v}) — klasse daar: {}", label(found.class_at(u, v)).unwrap_or("?"));

        let (class, region) = found.region_at(u, v);
        let flood: f64 = region.data.iter().map(|v| *v as f64).sum::<f64>() / region.data.len() as f64;
        println!("  flood fill van klasse {} ({}): {:.3}%", class, label(class).unwrap_or("?"), flood * 100.0);

        match crate::sam::encode(&frame) {
            Some(embedding) => match embedding.at(u, v) {
                Some(alpha) => {
                    let share: f64 = alpha.data.iter().map(|v| *v as f64).sum::<f64>() / alpha.data.len() as f64;
                    println!("  SAM: {:.3}% van het beeld", share * 100.0);
                }
                None => println!("  SAM gaf niets terug"),
            },
            None => println!("  SAM niet geinstalleerd"),
        }
    }

    #[test]
    fn the_labels_line_up_with_the_classes_the_presets_name() {
        assert_eq!(label(2), Some("sky"));
        assert_eq!(label(12), Some("person"));
        assert_eq!(label(150), None);

        for (name, classes) in PRESETS {
            assert!(!classes.is_empty(), "{name} names nothing");
            for class in *classes {
                assert!(label(*class).is_some(), "{name} names class {class}, which is not one");
            }
        }
    }

    #[test]
    fn the_matting_classes_are_the_two_subject_ones() {
        assert!(MATTEABLE.contains(&12), "person");
        assert!(MATTEABLE.contains(&126), "animal");
        for (name, preset) in PRESETS {
            let all = preset.iter().all(|class| MATTEABLE.contains(class));
            assert_eq!(
                all,
                matches!(*name, "Person" | "Animal"),
                "{name} should{} turn the matte on",
                if all { "" } else { " not" }
            );
        }
    }

    #[test]
    fn a_mask_is_named_after_the_preset_it_matches_or_what_is_in_it() {
        assert_eq!(name_for(&[2]), "Sky");
        assert_eq!(name_for(&[12]), "Person");
        assert_eq!(name_for(&[126]), "Animal");

        assert_eq!(name_for(&[12, 126]), "person + animal");
        assert_eq!(name_for(&[2, 4]), "sky + tree");
        assert_eq!(name_for(&[2, 4, 9, 16]), "sky + tree + 2 more");
        assert_eq!(name_for(&[]), "Empty");

        assert_eq!(named(&[2]), Named::Preset("Sky"));
        assert_eq!(named(&[2, 4, 9, 16]), Named::Classes { labels: vec!["sky", "tree"], more: 2 });
    }
}
