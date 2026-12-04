use std::sync::Arc;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::curve::Curve;
use crate::document::Basic;
use crate::grading::Grading;
use crate::mixer::Mixer;
use crate::point::PointColours;
use crate::plane::{blur, Plane};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Shape {

    Linear { from: [f32; 2], to: [f32; 2] },

    Radial {
        centre: [f32; 2],
        radius: [f32; 2],

        feather: f32,
    },

    Segment { classes: Vec<u16> },

    Subject,

    ColourRange {
        hue: f32,
        spread: f32,
        saturation: f32,

        #[serde(default)]
        picked: bool,
    },

    LuminanceRange {
        low: f32,
        high: f32,
        softness: f32,
        #[serde(default)]
        picked: bool,
    },

    Painted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stroke {

    pub points: Vec<[f32; 2]>,

    pub radius: f32,

    pub feather: f32,

    pub erase: bool,

    #[serde(default)]
    pub fill: bool,

    #[serde(default = "shown")]
    pub enabled: bool,
}

impl Stroke {
    pub fn new(radius: f32, feather: f32, erase: bool) -> Self {
        Self { points: Vec::new(), radius, feather, erase, fill: false, enabled: true }
    }

    pub fn lasso(erase: bool) -> Self {
        Self { points: Vec::new(), radius: 0.0, feather: 0.0, erase, fill: true, enabled: true }
    }

    pub fn soft_lasso(radius: f32, feather: f32, erase: bool) -> Self {
        Self { radius, feather, ..Self::lasso(erase) }
    }

    pub fn draw(&self, alpha: &mut impl Coverage) {
        if self.fill {
            self.fill_outline(alpha);
            return;
        }
        for pair in self.points.windows(2) {
            self.draw_segment(alpha, pair[0], pair[1]);
        }

        if self.points.len() == 1 {
            self.draw_segment(alpha, self.points[0], self.points[0]);
        }
    }

    fn fill_outline(&self, alpha: &mut impl Coverage) {
        if self.points.len() < 3 || alpha.width() == 0 || alpha.height() == 0 {
            return;
        }
        let (width, height) = (alpha.width(), alpha.height());
        let corners: Vec<[f32; 2]> = self
            .points
            .iter()
            .map(|p| [p[0] * width as f32, p[1] * height as f32])
            .collect();

        let band = self.radius.max(0.0) * self.feather.clamp(0.0, 1.0) * width.max(height) as f32;
        match (band / 2.0).round() as usize {
            0 => fill_polygon(&corners, self.erase, alpha),
            reach => self.fill_soft(&corners, reach, alpha),
        }
    }

    fn fill_soft(&self, corners: &[[f32; 2]], reach: usize, alpha: &mut impl Coverage) {
        let (width, height) = (alpha.width(), alpha.height());

        let pad = reach as f32 + 1.0;
        let span = |axis: usize, size: usize| {
            let low = corners.iter().map(|p| p[axis]).fold(f32::MAX, f32::min);
            let high = corners.iter().map(|p| p[axis]).fold(f32::MIN, f32::max);
            let clip = |at: f32| at.clamp(0.0, size as f32) as usize;
            (clip((low - pad).floor()), clip((high + pad).ceil()))
        };
        let ((left, right), (top, bottom)) = (span(0, width), span(1, height));
        if right <= left || bottom <= top {
            return;
        }
        let (w, h) = (right - left, bottom - top);

        let shifted: Vec<[f32; 2]> =
            corners.iter().map(|p| [p[0] - left as f32, p[1] - top as f32]).collect();
        let mut hard = Alpha::new(w, h, vec![0.0; w * h]);
        fill_polygon(&shifted, false, &mut hard);

        let mut plane = Plane::new(w, h, hard.data);
        for pass in [reach - reach / 2, reach / 2] {
            if pass > 0 {
                plane = blur(&plane, pass);
            }
        }

        for y in 0..h {
            for x in 0..w {

                let covered = match plane.data[y * w + x] {
                    c if c < 1e-5 => continue,
                    c if c > 1.0 - 1e-5 => 1.0,
                    c => c,
                };
                lay(alpha, (top + y) * width + left + x, covered, self.erase);
            }
        }
    }

    pub fn draw_segment(&self, alpha: &mut impl Coverage, from: [f32; 2], to: [f32; 2]) {
        if alpha.width() == 0 || alpha.height() == 0 {
            return;
        }
        let long = alpha.width().max(alpha.height()) as f32;
        let radius = (self.radius * long).max(0.5);
        let (width, height) = (alpha.width() as f32, alpha.height() as f32);

        let a = [from[0] * width, from[1] * height];
        let b = [to[0] * width, to[1] * height];

        let left = ((a[0].min(b[0]) - radius).floor().max(0.0)) as usize;
        let right = ((a[0].max(b[0]) + radius).ceil().min(width - 1.0)).max(0.0) as usize;
        let top = ((a[1].min(b[1]) - radius).floor().max(0.0)) as usize;
        let bottom = ((a[1].max(b[1]) + radius).ceil().min(height - 1.0)).max(0.0) as usize;

        let inner = radius * (1.0 - self.feather.clamp(0.0, 1.0));
        for y in top..=bottom {
            for x in left..=right {
                let distance = distance_to_segment([x as f32 + 0.5, y as f32 + 0.5], a, b);
                if distance >= radius {
                    continue;
                }
                let coverage = if distance <= inner {
                    1.0
                } else {
                    let t = ((distance - inner) / (radius - inner).max(1e-6)).clamp(0.0, 1.0);
                    1.0 - t * t * (3.0 - 2.0 * t)
                };

                lay(alpha, y * alpha.width() + x, coverage, self.erase);
            }
        }
    }
}

fn fill_polygon(corners: &[[f32; 2]], erase: bool, alpha: &mut impl Coverage) {
    let (width, height) = (alpha.width(), alpha.height());
    let top = corners.iter().map(|p| p[1]).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
    let bottom = (corners.iter().map(|p| p[1]).fold(f32::MIN, f32::max).ceil())
        .min(height as f32 - 1.0)
        .max(0.0) as usize;

    let mut coverage = vec![0.0f32; width];
    for y in top..=bottom {
        coverage.iter_mut().for_each(|value| *value = 0.0);

        for sub in 0..2 {
            let scan = y as f32 + 0.25 + 0.5 * sub as f32;
            let mut crossings: Vec<f32> = Vec::new();
            for pair in 0..corners.len() {
                let a = corners[pair];
                let b = corners[(pair + 1) % corners.len()];

                if (a[1] <= scan) != (b[1] <= scan) {
                    let t = (scan - a[1]) / (b[1] - a[1]);
                    crossings.push(a[0] + (b[0] - a[0]) * t);
                }
            }
            crossings.sort_by(f32::total_cmp);

            for span in crossings.chunks_exact(2) {
                let (from, to) = (span[0].max(0.0), span[1].min(width as f32));
                if to <= from {
                    continue;
                }
                for x in from.floor() as usize..(to.ceil() as usize).min(width) {
                    let overlap = (to.min(x as f32 + 1.0) - from.max(x as f32)).clamp(0.0, 1.0);
                    coverage[x] += overlap * 0.5;
                }
            }
        }

        for x in 0..width {
            let covered = coverage[x].clamp(0.0, 1.0);
            if covered <= 0.0 {
                continue;
            }
            lay(alpha, y * width + x, covered, erase);
        }
    }
}

fn lay(alpha: &mut impl Coverage, index: usize, covered: f32, erase: bool) {
    let was = alpha.at(index);
    alpha.set(
        index,
        match erase {
            true => was * (1.0 - covered),

            false => was + (1.0 - was) * covered,
        },
    );
}

fn distance_to_segment(point: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let axis = [b[0] - a[0], b[1] - a[1]];
    let length = axis[0] * axis[0] + axis[1] * axis[1];
    let along = if length <= f32::EPSILON {
        0.0
    } else {
        (((point[0] - a[0]) * axis[0] + (point[1] - a[1]) * axis[1]) / length).clamp(0.0, 1.0)
    };
    let nearest = [a[0] + axis[0] * along, a[1] + axis[1] * along];
    let (dx, dy) = (point[0] - nearest[0], point[1] - nearest[1]);
    (dx * dx + dy * dy).sqrt()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Alpha {
    pub width: usize,
    pub height: usize,
    pub data: Vec<f32>,
}

impl Alpha {
    pub fn new(width: usize, height: usize, data: Vec<f32>) -> Self {
        debug_assert_eq!(data.len(), width * height);
        Self { width, height, data }
    }

    pub fn sample(&self, u: f32, v: f32) -> f32 {
        if self.width == 0 || self.height == 0 {
            return 0.0;
        }
        let x = (u * self.width as f32 - 0.5).clamp(0.0, self.width as f32 - 1.0);
        let y = (v * self.height as f32 - 0.5).clamp(0.0, self.height as f32 - 1.0);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);

        let at = |x: usize, y: usize| self.data[y * self.width + x];
        let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * fx;
        let bottom = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * fx;
        top + (bottom - top) * fy
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RegionPoint {
    pub at: [f32; 2],

    pub subtract: bool,

    #[serde(default = "shown")]
    pub enabled: bool,
}

pub trait Coverage {
    fn width(&self) -> usize;
    fn height(&self) -> usize;
    fn at(&self, index: usize) -> f32;
    fn set(&mut self, index: usize, value: f32);
    fn len(&self) -> usize {
        self.width() * self.height()
    }
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Coverage for Alpha {
    fn width(&self) -> usize {
        self.width
    }
    fn height(&self) -> usize {
        self.height
    }
    fn at(&self, index: usize) -> f32 {
        self.data[index]
    }
    fn set(&mut self, index: usize, value: f32) {
        self.data[index] = value;
    }
}

impl Coverage for Stored {
    fn width(&self) -> usize {
        self.width
    }
    fn height(&self) -> usize {
        self.height
    }
    fn at(&self, index: usize) -> f32 {
        Stored::at(self, index)
    }
    fn set(&mut self, index: usize, value: f32) {
        Stored::set(self, index, value)
    }
}

#[derive(Debug, Clone)]
pub struct Stored {
    pub width: usize,
    pub height: usize,
    data: Vec<u16>,

    covers: Option<[f32; 4]>,
}

impl Stored {

    const STEPS: f32 = 65535.0;

    pub fn new(alpha: &Alpha) -> Self {
        let data: Vec<u16> = alpha
            .data
            .par_iter()
            .map(|value| (value.clamp(0.0, 1.0) * Self::STEPS + 0.5) as u16)
            .collect();
        Self::of_cells(alpha.width, alpha.height, data)
    }

    pub fn cells(&self) -> &[u16] {
        &self.data
    }

    pub fn of_cells(width: usize, height: usize, data: Vec<u16>) -> Self {
        let covers = Self::box_of(&data, width, height);
        Self { width, height, data, covers }
    }

    fn box_of(data: &[u16], width: usize, height: usize) -> Option<[f32; 4]> {
        if width == 0 || height == 0 {
            return None;
        }
        let (mut left, mut top, mut right, mut bottom) = (width, height, 0usize, 0usize);
        for (index, _) in data.iter().enumerate().filter(|(_, cell)| **cell > 0) {
            let (x, y) = (index % width, index / width);
            left = left.min(x);
            right = right.max(x);
            top = top.min(y);
            bottom = bottom.max(y);
        }
        (right >= left && bottom >= top).then(|| {
            [
                (left.saturating_sub(1)) as f32 / width as f32,
                (top.saturating_sub(1)) as f32 / height as f32,
                ((right + 2) as f32 / width as f32).min(1.0),
                ((bottom + 2) as f32 / height as f32).min(1.0),
            ]
        })
    }

    pub fn covers(&self) -> Option<[f32; 4]> {
        self.covers
    }

    pub fn turned(&self) -> Self {
        let (width, height) = (self.width, self.height);
        let mut data = vec![0u16; self.data.len()];
        for y in 0..height {
            for x in 0..width {
                data[x * height + (height - 1 - y)] = self.data[y * width + x];
            }
        }
        Self::of_cells(height, width, data)
    }

    pub fn remapped(&self, map: [f32; 6], width: usize, height: usize) -> Self {
        let mut data = vec![0u16; width * height];
        for row in 0..height {
            for column in 0..width {
                let (u, v) = ((column as f32 + 0.5) / width as f32, (row as f32 + 0.5) / height as f32);
                let (s, t) = (map[0] * u + map[1] * v + map[2], map[3] * u + map[4] * v + map[5]);
                let (x, y) = (s * self.width as f32 - 0.5, t * self.height as f32 - 0.5);
                if x < -1.0 || y < -1.0 || x > self.width as f32 || y > self.height as f32 {
                    continue;
                }
                let (x0, y0) = (x.floor(), y.floor());
                let (fx, fy) = (x - x0, y - y0);
                let at = |x: f32, y: f32| {
                    let (x, y) = (x.clamp(0.0, self.width as f32 - 1.0) as usize, y.clamp(0.0, self.height as f32 - 1.0) as usize);
                    self.data[y * self.width + x] as f32
                };
                let top = at(x0, y0) * (1.0 - fx) + at(x0 + 1.0, y0) * fx;
                let bottom = at(x0, y0 + 1.0) * (1.0 - fx) + at(x0 + 1.0, y0 + 1.0) * fx;
                data[row * width + column] = (top * (1.0 - fy) + bottom * fy).round() as u16;
            }
        }
        Self::of_cells(width, height, data)
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn at(&self, index: usize) -> f32 {
        self.data[index] as f32 * (1.0 / Self::STEPS)
    }

    pub fn set(&mut self, index: usize, value: f32) {
        self.data[index] = (value.clamp(0.0, 1.0) * Self::STEPS + 0.5) as u16;
    }

    pub fn values(&self) -> impl Iterator<Item = f32> + '_ {
        self.data.iter().map(|value| *value as f32 * (1.0 / Self::STEPS))
    }

    pub fn to_alpha(&self) -> Alpha {
        Alpha::new(self.width, self.height, self.data.par_iter().map(|v| *v as f32 * (1.0 / Self::STEPS)).collect())
    }

    pub fn sample(&self, u: f32, v: f32) -> f32 {
        if self.width == 0 || self.height == 0 {
            return 0.0;
        }
        let x = (u * self.width as f32 - 0.5).clamp(0.0, self.width as f32 - 1.0);
        let y = (v * self.height as f32 - 0.5).clamp(0.0, self.height as f32 - 1.0);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);

        let at = |x: usize, y: usize| self.data[y * self.width + x] as f32;
        let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * fx;
        let bottom = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * fx;
        (top + (bottom - top) * fy) * (1.0 / Self::STEPS)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Pixels(pub Option<Arc<Stored>>);

impl Pixels {

    pub fn of(alpha: &Alpha) -> Self {
        Self(Some(Arc::new(Stored::new(alpha))))
    }
}

impl PartialEq for Pixels {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Tint {
    pub hue: f32,
    pub saturation: f32,
}

impl Tint {
    pub fn is_identity(&self) -> bool {
        self.saturation <= 0.0
    }
}

impl Shape {

    pub fn is_found(&self) -> bool {
        matches!(self, Shape::Segment { .. } | Shape::Subject)
    }
}

pub const SUBJECT_CLASSES: [u16; 2] = [12, 126];

pub const AUTO_SUBJECT: &str = "Subject · Auto";

impl<'de> Deserialize<'de> for Mask {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut mask = Mask::deserialize(deserializer)?;
        mask.upgrade();
        Ok(mask)
    }
}

impl Serialize for Mask {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Mask::serialize(self, serializer)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Mask {
    pub shape: Shape,

    #[serde(default)]
    pub curve: Curve,

    #[serde(default)]
    pub channel_curves: [Curve; 3],

    #[serde(default)]
    pub mixer: Mixer,

    #[serde(default)]
    pub point_colours: PointColours,

    #[serde(default)]
    pub grading: Grading,

    #[serde(default)]
    pub colour: Tint,

    #[serde(default = "Basic::local")]
    pub basic: Basic,

    #[serde(default)]
    pub inverted: bool,

    #[serde(default)]
    pub points: Vec<RegionPoint>,

    #[serde(default)]
    pub strokes: Vec<Stroke>,

    #[serde(default)]
    pub minus: Vec<u16>,

    #[serde(default)]
    pub minus_masks: Vec<u32>,

    #[serde(default)]
    pub id: u32,

    #[serde(default = "shown")]
    pub visible: bool,

    #[serde(default)]
    pub matte: bool,

    #[serde(default)]
    pub matte_edge: f32,

    #[serde(default)]
    pub fine: bool,

    #[serde(default = "some_feather")]
    pub feather: f32,

    #[serde(default)]
    pub shift: f32,

    #[serde(default = "fully")]
    pub opacity: f32,

    #[serde(default)]
    pub name: Option<String>,

    #[serde(default)]
    pub muted: Vec<u16>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<Basic>,

    #[serde(default, skip_serializing_if = "is_nought")]
    pub unrecognisable: f32,

    #[serde(skip)]
    pub matted: bool,
    #[serde(skip)]
    pub map: Pixels,

    #[serde(skip)]
    pub unshaped: Pixels,

    #[serde(skip)]
    pub cut: Pixels,
}

fn turned_point(at: [f32; 2]) -> [f32; 2] {
    [1.0 - at[1], at[0]]
}

fn inverted_map(map: [f32; 6]) -> Option<[f32; 6]> {
    let determinant = map[0] * map[4] - map[1] * map[3];
    if determinant.abs() < 1e-12 {
        return None;
    }
    let (a, b, c, d) = (map[4] / determinant, -map[1] / determinant, -map[3] / determinant, map[0] / determinant);
    Some([a, b, -(a * map[2] + b * map[5]), c, d, -(c * map[2] + d * map[5])])
}

fn mapped_point(map: [f32; 6], at: [f32; 2]) -> [f32; 2] {
    [map[0] * at[0] + map[1] * at[1] + map[2], map[3] * at[0] + map[4] * at[1] + map[5]]
}

impl Mask {

    pub fn remap(&mut self, map: [f32; 6], width: usize, height: usize) {
        let Some(forward) = inverted_map(map) else { return };

        let scale = ((forward[0].hypot(forward[3])) * (forward[1].hypot(forward[4]))).sqrt();
        match &mut self.shape {
            Shape::Linear { from, to } => {
                *from = mapped_point(forward, *from);
                *to = mapped_point(forward, *to);
            }
            Shape::Radial { centre, radius, .. } => {
                *centre = mapped_point(forward, *centre);
                *radius = [radius[0] * forward[0].hypot(forward[3]), radius[1] * forward[1].hypot(forward[4])];
            }
            Shape::Segment { .. } | Shape::Subject | Shape::ColourRange { .. } | Shape::LuminanceRange { .. } | Shape::Painted => {}
        }
        for point in &mut self.points {
            point.at = mapped_point(forward, point.at);
        }
        for stroke in &mut self.strokes {
            for point in &mut stroke.points {
                *point = mapped_point(forward, *point);
            }
            stroke.radius *= scale;
        }
        for pixels in [&mut self.map, &mut self.unshaped, &mut self.cut] {
            if let Some(stored) = pixels.0.as_deref() {
                *pixels = Pixels(Some(Arc::new(stored.remapped(map, width, height))));
            }
        }
    }

    pub fn turn(&mut self) {
        self.shape.turn();
        for point in &mut self.points {
            point.at = turned_point(point.at);
        }
        for stroke in &mut self.strokes {
            for point in &mut stroke.points {
                *point = turned_point(*point);
            }
        }
        for pixels in [&mut self.map, &mut self.unshaped, &mut self.cut] {
            if let Some(stored) = pixels.0.as_deref() {
                *pixels = Pixels(Some(Arc::new(stored.turned())));
            }
        }
    }
}

impl Shape {

    pub fn turn(&mut self) {
        match self {
            Shape::Linear { from, to } => {
                *from = turned_point(*from);
                *to = turned_point(*to);
            }
            Shape::Radial { centre, radius, .. } => {
                *centre = turned_point(*centre);
                *radius = [radius[1], radius[0]];
            }

            Shape::Segment { .. } | Shape::Subject | Shape::ColourRange { .. } | Shape::LuminanceRange { .. } | Shape::Painted => {}
        }
    }

    pub fn linear() -> Self {
        Shape::Linear { from: [0.5, 0.45], to: [0.5, 0.05] }
    }

    pub fn radial() -> Self {
        Shape::Radial { centre: [0.5, 0.5], radius: [0.28, 0.28], feather: 0.5 }
    }

    pub fn colour_range() -> Self {
        Shape::ColourRange { hue: 30.0, spread: 30.0, saturation: 0.2, picked: false }
    }

    pub fn luminance_range() -> Self {
        Shape::LuminanceRange { low: 0.3, high: 0.7, softness: 0.35, picked: false }
    }

    pub fn weight(&self, u: f32, v: f32) -> f32 {
        match self {
            Shape::Linear { from, to } => {
                let axis = [to[0] - from[0], to[1] - from[1]];
                let length = axis[0] * axis[0] + axis[1] * axis[1];

                if length <= f32::EPSILON {
                    return 1.0;
                }
                let along = ((u - from[0]) * axis[0] + (v - from[1]) * axis[1]) / length;
                along.clamp(0.0, 1.0)
            }

            Shape::Segment { .. }
            | Shape::Subject
            | Shape::Painted
            | Shape::ColourRange { .. }
            | Shape::LuminanceRange { .. } => 0.0,
            Shape::Radial { centre, radius, feather } => {
                let safe = |r: f32| if r.abs() < 1e-4 { 1e-4 } else { r.abs() };
                let dx = (u - centre[0]) / safe(radius[0]);
                let dy = (v - centre[1]) / safe(radius[1]);
                let distance = (dx * dx + dy * dy).sqrt();

                let inner = 1.0 - feather.clamp(0.0, 1.0);
                if distance <= inner {
                    return 1.0;
                }
                if distance >= 1.0 {
                    return 0.0;
                }
                let t = (distance - inner) / (1.0 - inner);

                let t = t.clamp(0.0, 1.0);
                1.0 - t * t * (3.0 - 2.0 * t)
            }
        }
    }
}

fn shown() -> bool {
    true
}

fn fully() -> f32 {
    1.0
}

fn is_nought(value: &f32) -> bool {
    *value == 0.0
}

const FEATHER_REACH: f32 = 0.11;

const SHIFT_REACH: f32 = 0.035;

fn some_feather() -> f32 {
    12.0
}

impl Mask {

    pub fn set_matte(&mut self, matte: bool) {
        self.matte = matte;
        if matte {
            self.feather = 0.0;
        }
    }

    pub fn upgrade(&mut self) {
        let Shape::Segment { classes } = &self.shape else { return };
        let subjects = !classes.is_empty() && classes.iter().all(|class| SUBJECT_CLASSES.contains(class));
        let was = match self.name.as_deref() {
            Some("Subject") => Some(false),
            Some("Background") if self.inverted => Some(true),
            _ => None,
        };
        let (true, Some(background)) = (subjects, was) else { return };
        self.shape = Shape::Subject;
        if background == self.inverted {
            self.name = None;
        }
    }

    pub fn new(shape: Shape) -> Self {
        Self {
            matted: false,
            shape,
            basic: Basic::local(),
            curve: Curve::identity(),
            channel_curves: Default::default(),
            mixer: Mixer::default(),
            point_colours: PointColours::default(),
            grading: Grading::default(),
            colour: Tint::default(),
            inverted: false,
            matte: false,
            matte_edge: 0.0,
            fine: false,
            feather: some_feather(),
            shift: 0.0,
            muted: Vec::new(),
            visible: shown(),
            opacity: fully(),
            name: None,
            points: Vec::new(),
            strokes: Vec::new(),
            minus: Vec::new(),
            minus_masks: Vec::new(),
            auto: None,
            unrecognisable: 0.0,
            id: 0,
            map: Pixels::default(),
            unshaped: Pixels::default(),
            cut: Pixels::default(),
        }
    }

    pub fn wants_pixels(&self) -> bool {
        !self.strokes.is_empty()
            || !self.points.is_empty()
            || !self.minus.is_empty()
            || matches!(
                self.shape,
                Shape::Segment { .. }
                    | Shape::Subject
                    | Shape::Painted
                    | Shape::ColourRange { .. }
                    | Shape::LuminanceRange { .. }
            )
    }

    pub fn is_pending(&self) -> bool {
        self.wants_pixels() && self.map.0.is_none()
    }

    pub fn rasterise(
        &self,
        found: Option<&Alpha>,
        regions: &[(Alpha, bool)],
        width: usize,
        height: usize,
    ) -> Alpha {
        let mut alpha = Alpha::new(width, height, vec![0.0; width * height]);

        let rows = |alpha: &mut Alpha, each: &(dyn Fn(f32, f32, &mut f32) + Sync)| {
            alpha.data.par_chunks_mut(width.max(1)).enumerate().for_each(|(y, row)| {
                let v = (y as f32 + 0.5) / height as f32;
                for (x, value) in row.iter_mut().enumerate() {
                    each((x as f32 + 0.5) / width as f32, v, value);
                }
            });
        };
        match (&self.shape, found) {
            (Shape::Segment { .. } | Shape::Subject, Some(base)) => rows(&mut alpha, &|u, v, value| *value = base.sample(u, v)),

            (Shape::Segment { .. } | Shape::Subject, None) | (Shape::Painted, _) => {}
            (shape, _) => rows(&mut alpha, &|u, v, value| *value = shape.weight(u, v)),
        }

        for (region, subtract) in regions {
            rows(&mut alpha, &|u, v, value| {
                let covered = region.sample(u, v);
                *value = if *subtract { *value * (1.0 - covered) } else { *value + (1.0 - *value) * covered };
            });
        }

        for stroke in self.strokes.iter().filter(|stroke| stroke.enabled) {
            stroke.draw(&mut alpha);
        }

        alpha
    }

    pub fn reshape_edge_draft(&mut self, width: usize, height: usize) -> bool {
        let Some(unshaped) = self.unshaped.0.as_ref() else {
            return false;
        };
        if unshaped.width != width || unshaped.height != height {
            return false;
        }

        let (half_w, half_h) = ((width / 2).max(1), (height / 2).max(1));
        let mut data = vec![0.0f32; half_w * half_h];
        data.par_chunks_mut(half_w).enumerate().for_each(|(y, row)| {
            for (x, cell) in row.iter_mut().enumerate() {
                let (sx, sy) = (x * 2, y * 2);
                let at = |dx: usize, dy: usize| {
                    unshaped.at((sy + dy).min(height - 1) * width + (sx + dx).min(width - 1))
                };
                *cell = (at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) * 0.25;
            }
        });
        let mut alpha = Alpha::new(half_w, half_h, data);
        self.shape_the_edge(&mut alpha);
        self.map = Pixels::of(&alpha);
        true
    }

    pub fn edge_is_draft(&self, width: usize, height: usize) -> bool {
        self.map.0.as_ref().is_some_and(|map| map.width != width || map.height != height)
            && self.unshaped.0.as_ref().is_some_and(|un| un.width == width && un.height == height)
    }

    pub fn reshape_edge(&mut self, width: usize, height: usize) -> bool {
        let Some(unshaped) = self.unshaped.0.as_ref() else {
            return false;
        };
        if unshaped.width != width || unshaped.height != height {
            return false;
        }
        let mut alpha = unshaped.to_alpha();
        self.shape_the_edge(&mut alpha);
        self.map = Pixels::of(&alpha);
        true
    }

    pub fn shape_the_edge(&self, alpha: &mut Alpha) {
        let searched = if self.matte { self.matte_edge } else { 0.0 };
        shape_edge(alpha, self.feather, self.shift - searched, self.matted);
    }

    pub fn edge_to_search_from(&self, alpha: &mut Alpha) {

        shape_edge(alpha, 0.0, self.matte_edge, false);
    }
}

fn shape_edge(alpha: &mut Alpha, feather_setting: f32, shift_setting: f32, matted: bool) {
    let feather = feather_setting.clamp(0.0, 100.0) / 100.0;
    let shift = shift_setting.clamp(-100.0, 100.0) / 100.0;
    if feather <= 0.0 && shift.abs() < 1e-4 {
        return;
    }

    let long_edge = alpha.width.max(alpha.height) as f32;
    let reach = (feather * feather).max(shift.abs() * SHIFT_REACH / FEATHER_REACH);
    let radius = (reach * FEATHER_REACH * long_edge) as usize;
    if radius >= 1 {
        let plane = crate::plane::blur(
            &crate::plane::Plane::new(
                alpha.width,
                alpha.height,
                std::mem::take(&mut alpha.data),
            ),
            radius,
        );
        alpha.data = plane.data;
    }

    let steepness = match matted {
        true => 1.0,
        false => (24.0 / (1.0 + feather_setting.clamp(0.0, 100.0) * 0.45)).max(1.0),
    };

    let target = 0.5 + shift * 0.45;
    let bend = 1.0 / target - 2.0;

    for value in alpha.data.iter_mut() {
        let moved = *value / (bend * (1.0 - *value) + 1.0);
        let t = ((moved - 0.5) * steepness + 0.5).clamp(0.0, 1.0);
        *value = t * t * (3.0 - 2.0 * t);
    }
}

impl Mask {
    pub fn weight(&self, u: f32, v: f32) -> f32 {

        if self.is_pending() {
            return 0.0;
        }

        if !self.visible {
            return 0.0;
        }

        let weight = match &self.map.0 {
            Some(alpha) if self.wants_pixels() => alpha.sample(u, v),
            _ => self.shape.weight(u, v),
        };
        let weight = if self.inverted { 1.0 - weight } else { weight };

        weight * self.opacity.clamp(0.0, 1.0)
    }

    pub fn is_idle(&self) -> bool {
        self.basic.is_local_identity()
            && self.curve.is_identity()
            && self.channel_curves.iter().all(Curve::is_identity)
            && self.mixer.is_identity()
            && self.point_colours.is_identity()
            && self.grading.is_identity()
            && self.colour.is_identity()
            && self.unrecognisable == 0.0
    }

    pub fn over_face(at: [f32; 4]) -> Self {
        let mut mask = Mask::new(Shape::Radial {
            centre: [at[0] + at[2] / 2.0, at[1] + at[3] / 2.0],
            radius: [at[2] * 0.75, at[3] * 0.8],
            feather: 0.2,
        });
        mask.unrecognisable = -60.0;
        mask.name = Some("Face".to_string());
        mask
    }

    pub fn auto_subject(lift: Basic) -> Self {
        let mut mask = Mask::new(Shape::Subject);
        mask.set_matte(true);
        mask.basic = lift;
        mask.auto = Some(lift);
        mask.name = Some(AUTO_SUBJECT.to_string());
        mask
    }

    pub fn as_auto_left_it(&self) -> bool {
        let Some(lift) = self.auto else { return false };
        let made = Mask { id: self.id, ..Mask::auto_subject(lift) };
        serde_json::to_value(self).ok() == serde_json::to_value(&made).ok()
    }

    pub fn from_old_auto(&self) -> bool {
        self.auto.is_none()
            && self.shape == Shape::Subject
            && self.matte
            && !self.inverted
            && self.name.is_none()
            && self.basic.tone.exposure > 0.0
            && self.basic == Basic::with(|b| b.tone.exposure = self.basic.tone.exposure)
            && self.feather == 0.0
            && self.shift == 0.0
            && self.matte_edge == 0.0
            && !self.fine
            && self.muted.is_empty()
            && self.curve.is_identity()
            && self.channel_curves.iter().all(Curve::is_identity)
            && self.mixer.is_identity()
            && self.point_colours.is_identity()
            && self.grading.is_identity()
            && self.colour.is_identity()
            && self.visible
            && self.opacity >= 1.0
            && self.points.is_empty()
            && self.strokes.is_empty()
            && self.minus.is_empty()
            && self.minus_masks.is_empty()
    }

    pub fn field_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let shape = Mask {
            basic: Basic::local(),
            curve: Curve::identity(),
            channel_curves: Default::default(),
            mixer: Mixer::default(),
            point_colours: PointColours::default(),
            grading: Grading::default(),
            colour: Tint::default(),
            name: None,
            auto: None,
            ..self.clone()
        };
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_string(&shape).unwrap_or_default().hash(&mut hasher);
        if let Some(stored) = &self.map.0 {
            (Arc::as_ptr(stored) as usize, stored.width, stored.height).hash(&mut hasher);
            stored.data.iter().step_by(997).for_each(|cell| cell.hash(&mut hasher));
        }
        hasher.finish()
    }

    pub fn covers_nothing(&self) -> bool {
        !self.visible || self.opacity <= 0.0 || self.is_pending()
    }

    pub fn region_weight(&self, u: f32, v: f32) -> f32 {
        if self.is_pending() {
            return 0.0;
        }
        let weight = match &self.map.0 {
            Some(alpha) if self.wants_pixels() => alpha.sample(u, v),
            _ => self.shape.weight(u, v),
        };
        if self.inverted { 1.0 - weight } else { weight }
    }

    pub fn field(&self, width: usize, height: usize, region: [f32; 4]) -> Vec<f32> {
        self.field_through(width, height, region, [1.0, 0.0, 0.0, 0.0, 1.0, 0.0])
    }

    pub fn field_through(&self, width: usize, height: usize, region: [f32; 4], map: [f32; 6]) -> Vec<f32> {
        let mut field = vec![0.0f32; width * height];
        if width == 0 || height == 0 {
            return field;
        }

        let (first, last) = match self.rows_reached(height, region, map) {
            Some(rows) => rows,
            None => (0, height.saturating_sub(1)),
        };
        if first > last {
            return field;
        }

        field[first * width..(last + 1) * width].par_chunks_mut(width).enumerate().for_each(|(row, cells)| {
            let y = first + row;

            let v = region[1] + (y as f32 + 0.5) / height as f32 * region[3];
            for (x, cell) in cells.iter_mut().enumerate() {
                let u = region[0] + (x as f32 + 0.5) / width as f32 * region[2];
                *cell = self.weight(map[0] * u + map[1] * v + map[2], map[3] * u + map[4] * v + map[5]);
            }
        });

        field
    }

    fn rows_reached(&self, height: usize, region: [f32; 4], map: [f32; 6]) -> Option<(usize, usize)> {
        if self.inverted || !self.visible || height == 0 {
            return None;
        }

        let covers = match (&self.map.0, &self.shape) {
            (Some(alpha), _) if self.wants_pixels() => alpha.covers()?,
            (_, Shape::Radial { centre, radius, .. }) => [
                centre[0] - radius[0].abs(),
                centre[1] - radius[1].abs(),
                centre[0] + radius[0].abs(),
                centre[1] + radius[1].abs(),
            ],
            _ => return None,
        };

        let back = inverted_map(map)?;
        let corners = [
            [covers[0], covers[1]],
            [covers[2], covers[1]],
            [covers[0], covers[3]],
            [covers[2], covers[3]],
        ];
        let (mut top, mut bottom) = (f32::MAX, f32::MIN);
        for corner in corners {
            let v = mapped_point(back, corner)[1];
            top = top.min(v);
            bottom = bottom.max(v);
        }

        if region[3] <= 0.0 {
            return None;
        }
        let row_of = |v: f32| ((v - region[1]) / region[3] * height as f32).floor();
        let first = row_of(top).max(0.0) as usize;
        let last = (row_of(bottom).max(0.0) as usize + 1).min(height - 1);
        Some((first.min(height - 1), last))
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_skipped_row_is_a_row_of_noughts() {
        let identity = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let region = [0.0, 0.0, 1.0, 1.0];
        let brute = |mask: &Mask, width: usize, height: usize| -> Vec<f32> {
            (0..width * height)
                .map(|index| {
                    let (x, y) = (index % width, index / width);
                    let u = (x as f32 + 0.5) / width as f32;
                    let v = (y as f32 + 0.5) / height as f32;
                    mask.weight(u, v)
                })
                .collect()
        };

        let radial = Mask::new(Shape::Radial { centre: [0.5, 0.8], radius: [0.2, 0.1], feather: 0.5 });
        assert_eq!(radial.field(40, 40, region), brute(&radial, 40, 40));

        let mut data = vec![0.0f32; 32 * 32];
        for y in 20..28 {
            data[y * 32 + 4..y * 32 + 12].fill(1.0);
        }
        let mut painted = Mask::new(Shape::Painted);
        painted.map = Pixels::of(&Alpha::new(32, 32, data));
        painted.strokes.push(Stroke {
            points: vec![[0.25, 0.75]],
            radius: 0.1,
            feather: 0.5,
            erase: false,
            fill: false,
            enabled: true,
        });
        let field = painted.field_through(40, 40, region, identity);
        assert_eq!(field, brute(&painted, 40, 40));
        assert!(field.iter().any(|weight| *weight > 0.5), "and it does cover something");
    }

    #[test]
    fn carried_into_a_crop() {
        let map = crate::image::between_frames(
            1000.0,
            1000.0,
            ([0.25, 0.25, 0.5, 0.5], 0.0),
            ([0.0, 0.0, 1.0, 1.0], 0.0),
            crate::document::Perspective::default(),
        );
        let mut mask = Mask::new(Shape::Painted);

        mask.points.push(RegionPoint { at: [0.5, 0.5], subtract: false, enabled: true });
        mask.points.push(RegionPoint { at: [0.375, 0.375], subtract: false, enabled: true });
        mask.strokes.push(Stroke {
            points: vec![[0.5, 0.5]],
            radius: 0.1,
            feather: 0.5,
            erase: false,
            fill: false,
            enabled: true,
        });

        let mut data = vec![0.0; 64 * 64];
        for y in 0..32 {
            data[y * 64..y * 64 + 32].fill(1.0);
        }
        mask.map = Pixels::of(&Alpha::new(64, 64, data));

        mask.remap(map, 64, 64);

        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert!(near(mask.points[0].at[0], 0.5) && near(mask.points[0].at[1], 0.5), "the middle stays");
        assert!(near(mask.points[1].at[0], 0.25), "{:?}", mask.points[1].at);
        assert!(near(mask.strokes[0].radius, 0.2), "{}", mask.strokes[0].radius);
        let alpha = mask.map.0.as_ref().unwrap().to_alpha();
        assert!(alpha.data[10 * 64 + 10] > 0.9, "the covered quarter is still covered");
        assert!(alpha.data[40 * 64 + 40] < 0.1, "and the rest is not");
    }

    #[test]
    fn four_turns_come_back() {
        let alpha = Alpha::new(4, 2, vec![0.0, 0.25, 0.5, 1.0, 0.1, 0.2, 0.3, 0.4]);
        let mut mask = Mask::new(Shape::Radial { centre: [0.25, 0.75], radius: [0.3, 0.1], feather: 0.5 });
        mask.points.push(RegionPoint { at: [0.2, 0.9], subtract: false, enabled: true });
        mask.strokes.push(Stroke {
            points: vec![[0.1, 0.2], [0.8, 0.4]],
            radius: 0.05,
            feather: 0.5,
            erase: false,
            fill: false,
            enabled: true,
        });
        mask.map = Pixels::of(&alpha);
        let before = mask.clone();

        mask.turn();
        assert_ne!(mask.points[0].at, before.points[0].at, "a turn moves the clicks");
        let turned = mask.map.0.as_ref().unwrap();
        assert_eq!((turned.width, turned.height), (2, 4), "and swaps the raster");

        for _ in 0..3 {
            mask.turn();
        }

        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5;
        assert!(near(mask.points[0].at, before.points[0].at), "{:?}", mask.points[0].at);
        assert!(near(mask.strokes[0].points[1], before.strokes[0].points[1]));
        match (&mask.shape, &before.shape) {
            (Shape::Radial { centre, radius, .. }, Shape::Radial { centre: was, radius: had, .. }) => {
                assert!(near(*centre, *was) && near(*radius, *had), "{centre:?} {radius:?}");
            }
            _ => panic!("a radial stays a radial"),
        }
        let back = mask.map.0.as_ref().unwrap();
        assert_eq!((back.width, back.height), (4, 2));

        for (back, was) in back.to_alpha().data.iter().zip(&alpha.data) {
            assert!((back - was).abs() < 1e-4, "{back} != {was}");
        }
    }

    use super::*;

    #[test]
    #[ignore]
    fn measure_feather_at_full_size() {
        let (w, h) = (2048usize, 1365usize);
        let hard: Vec<f32> = (0..w * h).map(|i| if i % w < w / 2 { 1.0 } else { 0.0 }).collect();
        for (feather, shift) in
            [(0.0, 0.0), (12.0, 0.0), (25.0, 0.0), (50.0, 0.0), (100.0, 0.0), (0.0, 100.0), (0.0, -100.0)]
        {
            let mut alpha = Alpha::new(w, h, hard.clone());
            let mut mask = Mask::new(Shape::radial());
            mask.feather = feather;
            mask.shift = shift;
            mask.shape_the_edge(&mut alpha);
            let row = h / 2;
            let band = (0..w).filter(|x| (0.02..0.98).contains(&alpha.data[row * w + x])).count();
            let border = (0..w).find(|x| alpha.data[row * w + x] < 0.5).unwrap_or(w);
            println!("feather {feather:5.0} shift {shift:5.0}: overgang {band:5} px, rand {border:5} (was 1024)");
        }
    }

    #[test]
    fn feather_widens_a_hard_edge_and_edge_moves_it() {

        let (w, h) = (1024usize, 64usize);
        let hard: Vec<f32> = (0..w * h).map(|i| if i % w < w / 2 { 1.0 } else { 0.0 }).collect();
        let shaped = |feather: f32, shift: f32| {
            let mut alpha = Alpha::new(w, h, hard.clone());
            let mut mask = Mask::new(Shape::radial());
            mask.feather = feather;
            mask.shift = shift;
            mask.shape_the_edge(&mut alpha);
            let row = h / 2;
            let band =
                (0..w).filter(|x| (0.02..0.98).contains(&alpha.data[row * w + x])).count();
            let border = (0..w).find(|x| alpha.data[row * w + x] < 0.5).unwrap_or(w);
            (band, border)
        };

        let (none, _) = shaped(0.0, 0.0);
        let (some, _) = shaped(25.0, 0.0);
        let (lots, _) = shaped(100.0, 0.0);
        assert_eq!(none, 0, "no feather is still a step");
        assert!(some >= 5, "a quarter of the way is already visible: {some}");
        assert!(lots > w / 16, "and full feather is soft: {lots} of {w}");
        assert!(lots > some * 3, "the slider keeps giving: {some} then {lots}");

        let (out_band, out_border) = shaped(0.0, 100.0);
        let (in_band, in_border) = shaped(0.0, -100.0);
        assert!(out_border > w / 2 + 8, "pushed out: {out_border}");
        assert!(in_border < w / 2 - 8, "pulled in: {in_border}");
        assert!(out_band < 4 && in_band < 4, "and still a hard edge: {out_band}, {in_band}");

        for (feather, shift) in [(100.0, 0.0), (0.0, 100.0), (100.0, 100.0)] {
            let mut alpha = Alpha::new(w, h, hard.clone());
            let mut mask = Mask::new(Shape::radial());
            mask.feather = feather;
            mask.shift = shift;
            mask.shape_the_edge(&mut alpha);
            let row = h / 2;
            assert!(alpha.data[row * w] > 0.99, "inside stays covered at {feather}/{shift}");
            assert!(alpha.data[row * w + w - 1] < 0.01, "outside stays clear at {feather}/{shift}");
        }
    }

    #[test]
    fn a_wide_feather_still_covers_nothing_outside_and_everything_inside() {
        for (feather, shift) in [(100.0, 0.0), (80.0, 0.0), (0.0, 100.0), (0.0, -100.0), (100.0, 60.0)] {
            let mut alpha = Alpha::new(3, 1, vec![0.0, 0.5, 1.0]);
            let mut mask = Mask::new(Shape::radial());
            mask.feather = feather;
            mask.shift = shift;
            mask.shape_the_edge(&mut alpha);
            assert!(alpha.data[0].abs() < 1e-5, "feather {feather} shift {shift}: outside {}", alpha.data[0]);
            assert!((alpha.data[2] - 1.0).abs() < 1e-5, "feather {feather} shift {shift}: inside {}", alpha.data[2]);
        }
    }

    #[test]
    fn feather_decides_how_wide_the_border_is() {

        let mut mask = Mask::new(Shape::Radial {
            centre: [0.5, 0.5],
            radius: [0.3, 0.3],
            feather: 0.0,
        });

        let width_of_border = |mask: &Mask| {
            let mut alpha = mask.rasterise(None, &[], 256, 256);
            mask.shape_the_edge(&mut alpha);
            alpha.data.iter().filter(|v| **v > 0.02 && **v < 0.98).count()
        };

        mask.feather = 0.0;
        let hard = width_of_border(&mask);
        mask.feather = 100.0;
        let soft = width_of_border(&mask);
        assert!(soft > hard * 2, "soft {soft} against hard {hard}");
    }

    #[test]
    fn shifting_the_edge_shrinks_and_grows_the_mask() {
        let mut mask = Mask::new(Shape::Radial {
            centre: [0.5, 0.5],
            radius: [0.3, 0.3],
            feather: 0.4,
        });

        let covered = |mask: &Mask| {
            let mut alpha = mask.rasterise(None, &[], 128, 128);
            mask.shape_the_edge(&mut alpha);
            alpha.data.iter().map(|v| *v as f64).sum::<f64>()
        };

        let middle = covered(&mask);
        mask.shift = -40.0;
        let pulled_in = covered(&mask);
        mask.shift = 40.0;
        let pushed_out = covered(&mask);

        assert!(pulled_in < middle, "in: {pulled_in} against {middle}");
        assert!(pushed_out > middle, "out: {pushed_out} against {middle}");
    }

    #[test]
    fn a_mask_saved_before_the_edge_controls_is_unchanged() {
        let mask = Mask::new(Shape::Linear { from: [0.0, 0.5], to: [1.0, 0.5] });
        let mut json: serde_json::Value = serde_json::to_value(&mask).unwrap();
        let fields = json.as_object_mut().unwrap();
        assert!(fields.remove("feather").is_some());
        assert!(fields.remove("shift").is_some());

        let older: Mask = serde_json::from_value(json).expect("an older mask still reads");
        assert_eq!(older.feather, mask.feather, "the default is what it always did");
        assert_eq!(older.shift, 0.0);
    }

    #[test]
    fn a_square_traces_to_one_closed_path() {
        let (w, h) = (64usize, 64usize);
        let mut alpha = Alpha::new(w, h, vec![0.0; w * h]);
        for y in 16..48 {
            for x in 16..48 {
                alpha.data[y * w + x] = 1.0;
            }
        }

        let paths = outline(&Stored::new(&alpha), 64);
        assert_eq!(paths.len(), 1, "one shape, one path");
        let path = &paths[0];
        assert!(path.len() > 20, "and it is traced, not a stub: {}", path.len());

        for at in path {
            let near = (at[0] - 0.25).abs() < 0.06
                || (at[0] - 0.75).abs() < 0.06
                || (at[1] - 0.25).abs() < 0.06
                || (at[1] - 0.75).abs() < 0.06;
            assert!(near, "{at:?} is not on the square's edge");
        }

        let (first, last) = (path[0], *path.last().unwrap());
        assert!(
            (first[0] - last[0]).abs() < 0.03 && (first[1] - last[1]).abs() < 0.03,
            "the path should close: {first:?} to {last:?}"
        );
    }

    #[test]
    fn two_shapes_trace_to_two_paths() {
        let (w, h) = (64usize, 32usize);
        let mut alpha = Alpha::new(w, h, vec![0.0; w * h]);
        for y in 8..24 {
            for x in 4..20 {
                alpha.data[y * w + x] = 1.0;
            }
            for x in 44..60 {
                alpha.data[y * w + x] = 1.0;
            }
        }
        assert_eq!(outline(&Stored::new(&alpha), 64).len(), 2);
    }

    #[test]
    fn tracing_a_real_mask_is_affordable() {
        let (w, h) = (2048usize, 1365usize);
        let mut alpha = Alpha::new(w, h, vec![0.0; w * h]);

        for y in 0..h {
            for x in 0..w {
                let dx = (x as f32 - 900.0) / 500.0;
                let dy = (y as f32 - 700.0) / 400.0;
                let wobble = ((x as f32 * 0.05).sin() + (y as f32 * 0.07).cos()) * 0.06;
                if dx * dx + dy * dy + wobble < 1.0 {
                    alpha.data[y * w + x] = 1.0;
                }
            }
        }

        let stored = Stored::new(&alpha);
        let started = thread_time();
        let paths = outline(&stored, 640);
        let elapsed = thread_time() - started;
        assert!(!paths.is_empty(), "the blob has an edge");
        assert!(elapsed.as_millis() < 120, "tracing took {elapsed:?}");
    }

    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    fn thread_time() -> std::time::Duration {
        let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };

        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut now) };
        std::time::Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
    }

    #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
    fn thread_time() -> std::time::Duration {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed()
    }

    #[test]
    fn a_face_mask_covers_the_face_and_hides_it() {
        let mask = Mask::over_face([0.4, 0.2, 0.1, 0.15]);
        assert!(!mask.is_idle(), "a mask that only hides is still work");
        assert!(mask.unrecognisable < 0.0, "Pixelate");
        assert_eq!(mask.shape.weight(0.45, 0.275), 1.0, "the middle of the face");
        assert_eq!(mask.shape.weight(0.8, 0.8), 0.0, "far from it");
        let stored = serde_json::to_string(&Mask::new(Shape::radial())).unwrap();
        assert!(!stored.contains("unrecognisable"), "not written while nought");
    }

    #[test]
    fn nothing_selected_has_no_outline() {
        assert!(outline(&Stored::new(&Alpha::new(32, 32, vec![0.0; 32 * 32])), 32).is_empty());
        assert!(outline(&Stored::new(&Alpha::new(32, 32, vec![1.0; 32 * 32])), 32).is_empty());
    }

    #[test]
    fn a_linear_gradient_ramps_along_its_own_axis() {

        let shape = Shape::Linear { from: [0.5, 0.0], to: [0.5, 1.0] };
        assert_eq!(shape.weight(0.5, 0.0), 0.0);
        assert!((shape.weight(0.5, 0.5) - 0.5).abs() < 1e-5);
        assert_eq!(shape.weight(0.5, 1.0), 1.0);

        assert_eq!(shape.weight(0.5, -2.0), 0.0);
        assert_eq!(shape.weight(0.5, 3.0), 1.0);

        assert_eq!(shape.weight(0.0, 0.5), shape.weight(1.0, 0.5));
    }

    #[test]
    fn a_gradient_with_no_length_covers_everything() {

        let shape = Shape::Linear { from: [0.5, 0.5], to: [0.5, 0.5] };
        assert_eq!(shape.weight(0.1, 0.9), 1.0);
    }

    #[test]
    fn a_radial_is_solid_inside_and_gone_outside() {
        let shape = Shape::Radial { centre: [0.5, 0.5], radius: [0.2, 0.2], feather: 0.5 };

        assert_eq!(shape.weight(0.5, 0.5), 1.0, "the middle is fully covered");
        assert_eq!(shape.weight(0.5, 0.9), 0.0, "well outside is not covered at all");

        assert_eq!(shape.weight(0.7, 0.5), 0.0);

        let mut previous = 1.1;
        for step in 0..=40 {
            let u = 0.5 + 0.2 * step as f32 / 40.0;
            let weight = shape.weight(u, 0.5);
            assert!(weight <= previous + 1e-6, "the falloff turned back at {u}");
            previous = weight;
        }
    }

    #[test]
    fn feather_widens_the_transition_without_moving_the_edge() {
        let hard = Shape::Radial { centre: [0.5, 0.5], radius: [0.3, 0.3], feather: 0.0 };
        let soft = Shape::Radial { centre: [0.5, 0.5], radius: [0.3, 0.3], feather: 1.0 };

        assert_eq!(hard.weight(0.81, 0.5), 0.0);
        assert_eq!(soft.weight(0.81, 0.5), 0.0);

        assert_eq!(hard.weight(0.65, 0.5), 1.0);
        assert!(soft.weight(0.65, 0.5) < 0.9);
    }

    #[test]
    fn a_radius_of_zero_does_not_divide_by_it() {
        let shape = Shape::Radial { centre: [0.5, 0.5], radius: [0.0, 0.0], feather: 0.5 };
        for (u, v) in [(0.5, 0.5), (0.0, 0.0), (1.0, 1.0)] {
            assert!(shape.weight(u, v).is_finite(), "at {u},{v}");
        }
    }

    #[test]
    fn a_mask_cuts_another_out_even_switched_off() {
        let mut document = crate::document::Document::new("frame.raf".into());
        let gradient = Mask::new(Shape::Linear { from: [0.0, 0.0], to: [0.0, 0.01] });
        let mut circle = Mask::new(Shape::Radial { centre: [0.75, 0.5], radius: [0.2, 0.2], feather: 0.0 });
        circle.visible = false;
        document.set_masks(vec![gradient, circle]);
        let mut masks = document.masks();
        assert!(masks[0].id != 0 && masks[1].id != 0 && masks[0].id != masks[1].id);
        masks[0].minus_masks = vec![masks[1].id];
        let identity = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let field = field_among(&masks, 0, 40, 40, [0.0, 0.0, 1.0, 1.0], identity);
        assert!(field[20 * 40 + 10] > 0.99, "the gradient where the circle is not");
        assert!(field[20 * 40 + 30] < 0.01, "the circle was not cut out");

        let original = masks[1].id;
        masks.insert(2, masks[1].clone());
        document.set_masks(masks);
        let masks = document.masks();
        assert_eq!(masks[1].id, original);
        assert_ne!(masks[2].id, original);
    }

    #[test]
    fn inverting_is_the_other_side_of_the_same_shape() {
        let mut mask = Mask::new(Shape::Linear { from: [0.5, 0.0], to: [0.5, 1.0] });
        let before = mask.weight(0.5, 0.25);
        mask.inverted = true;
        assert!((mask.weight(0.5, 0.25) - (1.0 - before)).abs() < 1e-6);
    }

    #[test]
    fn a_tile_gets_the_same_mask_as_the_whole_frame() {
        let mask = Mask::new(Shape::Linear { from: [0.5, 0.0], to: [0.5, 1.0] });

        let whole = mask.field(40, 40, [0.0, 0.0, 1.0, 1.0]);
        let quarter = mask.field(80, 80, [0.5, 0.5, 0.5, 0.5]);

        let middle = quarter[40 * 80 + 40];
        assert!((middle - 0.75).abs() < 0.02, "the tile disagrees: {middle}");

        let same = whole[30 * 40 + 30];
        assert!((middle - same).abs() < 0.02, "{middle} against {same}");
    }

    #[test]
    fn a_found_mask_samples_its_pixels_and_covers_nothing_until_it_has_any() {
        let mut mask = Mask::new(Shape::Segment { classes: vec![2] });

        assert!(mask.is_pending());
        assert_eq!(mask.weight(0.5, 0.5), 0.0);
        mask.inverted = true;
        assert_eq!(mask.weight(0.5, 0.5), 0.0);
        mask.inverted = false;

        let mut painted = Mask::new(Shape::Painted);
        painted.inverted = true;
        assert!(painted.is_pending());
        assert_eq!(painted.weight(0.5, 0.5), 0.0, "an inverted painted mask covered the frame");

        let mut ramp = Mask::new(Shape::Linear { from: [0.5, 0.0], to: [0.5, 1.0] });
        ramp.strokes.push(Stroke::new(0.1, 0.5, true));
        assert!(ramp.is_pending());
        assert_eq!(ramp.weight(0.5, 0.9), 0.0);

        mask.map = Pixels::of(&Alpha::new(2, 1, vec![0.0, 1.0]));
        assert!(!mask.is_pending());
        assert_eq!(mask.weight(0.0, 0.5), 0.0);
        assert_eq!(mask.weight(1.0, 0.5), 1.0);

        assert!((mask.weight(0.5, 0.5) - 0.5).abs() < 1e-5);

        mask.inverted = true;
        assert_eq!(mask.weight(1.0, 0.5), 0.0);
    }

    #[test]
    fn a_found_mask_is_the_same_mask_on_a_tile() {
        let mut mask = Mask::new(Shape::Segment { classes: vec![2] });
        mask.map = Pixels::of(&Alpha::new(
            2,
            2,
            vec![0.0, 0.0, 1.0, 1.0],
        ));

        let whole = mask.field(20, 20, [0.0, 0.0, 1.0, 1.0]);
        let quarter = mask.field(40, 40, [0.5, 0.5, 0.5, 0.5]);
        assert!((quarter[20 * 40 + 20] - whole[15 * 20 + 15]).abs() < 0.02);
    }

    #[test]
    fn a_stroke_covers_the_line_between_its_points() {
        let mut alpha = Alpha::new(100, 100, vec![0.0; 100 * 100]);
        let mut stroke = Stroke::new(0.05, 0.5, false);
        stroke.points = vec![[0.2, 0.5], [0.8, 0.5]];
        stroke.draw(&mut alpha);

        let at = |alpha: &Alpha, u: f32, v: f32| alpha.sample(u, v);

        assert!(at(&alpha, 0.2, 0.5) > 0.9, "{}", at(&alpha, 0.2, 0.5));
        assert!(at(&alpha, 0.5, 0.5) > 0.9, "the middle of the stroke is a gap: {}", at(&alpha, 0.5, 0.5));
        assert!(at(&alpha, 0.8, 0.5) > 0.9);

        assert_eq!(at(&alpha, 0.5, 0.05), 0.0);
        assert_eq!(at(&alpha, 0.02, 0.5), 0.0);

        stroke.draw(&mut alpha);
        assert!(alpha.data.iter().all(|value| *value <= 1.0 + 1e-6));

        let mut rubber = Stroke::new(0.05, 0.5, true);
        rubber.points = vec![[0.2, 0.5], [0.8, 0.5]];
        rubber.draw(&mut alpha);
        assert!(at(&alpha, 0.5, 0.5) < 0.05, "the rubber left {}", at(&alpha, 0.5, 0.5));
    }

    #[test]
    fn painting_on_a_gradient_keeps_the_gradient_under_it() {
        let mut mask = Mask::new(Shape::Linear { from: [0.5, 0.0], to: [0.5, 1.0] });
        let mut rubber = Stroke::new(0.1, 0.5, true);
        rubber.points = vec![[0.5, 0.9]];
        mask.strokes.push(rubber);

        let alpha = mask.rasterise(None, &[], 64, 64);

        assert!((alpha.sample(0.1, 0.5) - 0.5).abs() < 0.05);

        assert!(alpha.sample(0.5, 0.9) < 0.1, "{}", alpha.sample(0.5, 0.9));
    }

    #[test]
    fn a_lasso_fills_what_it_encloses() {
        let mut alpha = Alpha::new(100, 100, vec![0.0; 100 * 100]);
        let mut lasso = Stroke::lasso(false);
        lasso.points = vec![[0.2, 0.2], [0.8, 0.2], [0.8, 0.8], [0.2, 0.8]];
        lasso.draw(&mut alpha);

        assert!(alpha.sample(0.5, 0.5) > 0.95, "the middle is not filled");
        assert_eq!(alpha.sample(0.05, 0.05), 0.0, "it leaked outside");

        let edge = alpha.data[50 * 100 + 20];
        assert!(edge > 0.0 && edge <= 1.0, "edge pixel reads {edge}");

        let mut cut = Stroke::lasso(true);
        cut.points = vec![[0.4, 0.4], [0.6, 0.4], [0.6, 0.6], [0.4, 0.6]];
        cut.draw(&mut alpha);
        assert!(alpha.sample(0.5, 0.5) < 0.05, "the hole is still filled");
        assert!(alpha.sample(0.3, 0.5) > 0.95, "it cut more than it was asked to");
    }

    fn fill_outline_as_it_was(stroke: &Stroke, alpha: &mut impl Coverage) {
        if stroke.points.len() < 3 || alpha.width() == 0 || alpha.height() == 0 {
            return;
        }
        let (width, height) = (alpha.width(), alpha.height());
        let corners: Vec<[f32; 2]> = stroke
            .points
            .iter()
            .map(|p| [p[0] * width as f32, p[1] * height as f32])
            .collect();

        let top = corners.iter().map(|p| p[1]).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
        let bottom = (corners.iter().map(|p| p[1]).fold(f32::MIN, f32::max).ceil())
            .min(height as f32 - 1.0)
            .max(0.0) as usize;

        let mut coverage = vec![0.0f32; width];
        for y in top..=bottom {
            coverage.iter_mut().for_each(|value| *value = 0.0);

            for sub in 0..2 {
                let scan = y as f32 + 0.25 + 0.5 * sub as f32;
                let mut crossings: Vec<f32> = Vec::new();
                for pair in 0..corners.len() {
                    let a = corners[pair];
                    let b = corners[(pair + 1) % corners.len()];
                    if (a[1] <= scan) != (b[1] <= scan) {
                        let t = (scan - a[1]) / (b[1] - a[1]);
                        crossings.push(a[0] + (b[0] - a[0]) * t);
                    }
                }
                crossings.sort_by(f32::total_cmp);

                for span in crossings.chunks_exact(2) {
                    let (from, to) = (span[0].max(0.0), span[1].min(width as f32));
                    if to <= from {
                        continue;
                    }
                    for x in from.floor() as usize..(to.ceil() as usize).min(width) {
                        let overlap = (to.min(x as f32 + 1.0) - from.max(x as f32)).clamp(0.0, 1.0);
                        coverage[x] += overlap * 0.5;
                    }
                }
            }

            for x in 0..width {
                let covered = coverage[x].clamp(0.0, 1.0);
                if covered <= 0.0 {
                    continue;
                }
                let index = y * width + x;
                let was = alpha.at(index);
                alpha.set(
                    index,
                    match stroke.erase {
                        true => was * (1.0 - covered),
                        false => was + (1.0 - was) * covered,
                    },
                );
            }
        }
    }

    #[test]
    fn a_lasso_without_softness_fills_as_it_always_did() {

        let star: Vec<[f32; 2]> = (0..40)
            .map(|i| {
                let angle = i as f32 * std::f32::consts::TAU / 40.0;
                let reach = if i % 2 == 0 { 0.45 } else { 0.2 };
                [0.5 + reach * angle.cos(), 0.5 + reach * 1.3 * angle.sin()]
            })
            .collect();
        let background: Vec<f32> = (0..160 * 120).map(|i| (i % 7) as f32 / 7.0).collect();

        for erase in [false, true] {
            let mut reference = Alpha::new(160, 120, background.clone());
            let mut before = Stroke::lasso(erase);
            before.points = star.clone();
            fill_outline_as_it_was(&before, &mut reference);

            for mut lasso in
                [Stroke::lasso(erase), Stroke::soft_lasso(0.1, 0.0, erase), Stroke::soft_lasso(0.0, 1.0, erase)]
            {
                lasso.points = star.clone();
                let mut alpha = Alpha::new(160, 120, background.clone());
                lasso.draw(&mut alpha);
                assert!(
                    alpha.data.iter().zip(&reference.data).all(|(a, b)| a.to_bits() == b.to_bits()),
                    "radius {} feather {} erase {erase} differs",
                    lasso.radius,
                    lasso.feather
                );
            }
        }
    }

    #[test]
    fn a_soft_lasso_ramps_across_its_edge_and_covers_as_much() {
        let fill = |mut lasso: Stroke| {
            let mut alpha = Alpha::new(200, 200, vec![0.0; 200 * 200]);
            lasso.points = vec![[0.25, 0.25], [0.75, 0.25], [0.75, 0.75], [0.25, 0.75]];
            lasso.draw(&mut alpha);
            alpha.data
        };

        let (hard, soft) = (fill(Stroke::lasso(false)), fill(Stroke::soft_lasso(0.1, 0.5, false)));

        let row = &soft[100 * 200..101 * 200];
        assert_eq!(row[100], 1.0, "the middle is not solid");
        assert_eq!(row[60], 1.0, "ten cells in is not solid");
        assert_eq!(row[40], 0.0, "ten cells out is covered");
        assert_eq!(soft[5 * 200 + 5], 0.0, "it leaked into the corner");

        let edge = &row[40..=60];
        assert!(edge.windows(2).all(|pair| pair[1] >= pair[0]), "not a ramp: {edge:?}");
        let ramp = edge.iter().filter(|v| **v > 0.0 && **v < 1.0).count();
        assert!((8..=11).contains(&ramp), "the ramp is {ramp} cells for a band of 10: {edge:?}");

        assert!((row[49] + row[50] - 1.0).abs() < 0.02, "{edge:?}");

        let (was, is): (f32, f32) = (hard.iter().sum(), soft.iter().sum());
        assert!((is / was - 1.0).abs() < 0.03, "hard covers {was}, soft {is}");
    }

    #[test]
    fn a_soft_lasso_erases_with_the_same_edge() {
        let points = vec![[0.3, 0.2], [0.8, 0.4], [0.5, 0.9], [0.1, 0.6]];
        let mut added = Alpha::new(128, 96, vec![0.0; 128 * 96]);
        let mut lasso = Stroke::soft_lasso(0.08, 0.6, false);
        lasso.points = points.clone();
        lasso.draw(&mut added);

        let mut kept = Stored::new(&Alpha::new(128, 96, vec![1.0; 128 * 96]));
        let mut rubber = Stroke::soft_lasso(0.08, 0.6, true);
        rubber.points = points;
        rubber.draw(&mut kept);

        let soft = added.data.iter().filter(|v| **v > 0.0 && **v < 1.0).count();
        assert!(soft > 100, "only {soft} cells of soft edge to compare");
        for (index, (add, left)) in added.data.iter().zip(kept.values()).enumerate() {
            assert!((add + left - 1.0).abs() < 1e-4, "cell {index}: added {add}, left {left}");
        }
    }

    #[test]
    fn softness_changes_only_how_a_stroke_falls_off() {

        let (width, height) = (256usize, 129usize);
        let draw = |softness: f32| {
            let mut alpha = Alpha::new(width, height, vec![0.0; width * height]);
            let mut stroke = Stroke::new(10.0 / 256.0, softness, false);
            stroke.points = vec![[64.5 / 256.0, 0.5], [191.5 / 256.0, 0.5]];
            stroke.draw(&mut alpha);
            alpha.data
        };
        let (hard, soft) = (draw(0.0), draw(1.0));
        let distance = |index: usize| {
            let centre = [(index % width) as f32 + 0.5, (index / width) as f32 + 0.5];
            distance_to_segment(centre, [64.5, 64.5], [191.5, 64.5])
        };

        for index in 0..width * height {
            assert_eq!(hard[index] > 0.0, soft[index] > 0.0, "cell {index} is covered by one only");
            assert_eq!(hard[index], if distance(index) < 10.0 { 1.0 } else { 0.0 }, "cell {index}");
            assert!(soft[index] <= hard[index], "cell {index}");
        }
        for x in 64..=191 {
            assert_eq!((hard[64 * width + x], soft[64 * width + x]), (1.0, 1.0), "the line at {x}");
        }

        let mut profile: Vec<(f32, f32)> =
            (0..width * height).filter(|&i| soft[i] > 0.0).map(|i| (distance(i), soft[i])).collect();
        profile.sort_by(|p, q| p.0.total_cmp(&q.0));
        assert!(profile.windows(2).all(|pair| pair[1].1 <= pair[0].1), "not a falloff");
        assert!(soft.iter().filter(|v| (0.05..0.95).contains(*v)).count() > 1000);
    }

    #[test]
    #[ignore]
    fn measure_a_soft_lasso_at_full_size() {
        let (w, h) = (4096usize, 2731usize);
        let outline: Vec<[f32; 2]> = (0..600)
            .map(|i| {
                let angle = i as f32 * std::f32::consts::TAU / 600.0;
                let reach = 0.45 + 0.03 * (angle * 17.0).sin();
                [0.5 + reach * angle.cos(), 0.5 + reach * angle.sin()]
            })
            .collect();
        for (radius, feather) in [(0.0, 0.0), (0.02, 0.5), (0.1, 1.0)] {
            let mut lasso = Stroke::soft_lasso(radius, feather, false);
            lasso.points = outline.clone();
            let mut alpha = Alpha::new(w, h, vec![0.0; w * h]);
            let start = std::time::Instant::now();
            lasso.draw(&mut alpha);
            let working = start.elapsed();
            let mut kept = Stored::new(&Alpha::new(w, h, vec![0.0; w * h]));
            let start = std::time::Instant::now();
            lasso.draw(&mut kept);
            println!("radius {radius} feather {feather}: {working:?} on Alpha, {:?} on Stored", start.elapsed());
        }
    }

    #[test]
    fn a_mask_with_nothing_set_is_idle() {
        let mut mask = Mask::new(Shape::radial());
        assert!(mask.is_idle());

        mask.basic.tone.exposure = -0.5;
        assert!(!mask.is_idle());
    }

    #[test]
    fn a_hidden_or_faded_mask_covers_nothing() {
        let mut mask = Mask::new(Shape::radial());
        mask.basic.tone.exposure = 1.0;
        assert!(!mask.covers_nothing());
        mask.inverted = true;
        for (visible, opacity) in [(false, 1.0), (true, 0.0)] {
            mask.visible = visible;
            mask.opacity = opacity;
            assert!(mask.covers_nothing());
            assert!([(0.5, 0.5), (0.0, 0.0), (0.9, 0.1)].iter().all(|&(u, v)| mask.weight(u, v) == 0.0));
        }
    }

    #[test]
    fn a_hidden_mask_covers_nothing_even_inverted() {
        let mut mask = Mask::new(Shape::Radial {
            centre: [0.5, 0.5],
            radius: [0.4, 0.4],
            feather: 0.0,
        });
        assert!(mask.weight(0.5, 0.5) > 0.9, "it covers its middle to start with");

        mask.visible = false;
        assert_eq!(mask.weight(0.5, 0.5), 0.0);

        mask.inverted = true;
        assert_eq!(mask.weight(0.0, 0.0), 0.0);
        assert_eq!(mask.weight(0.5, 0.5), 0.0);
    }

    #[test]
    fn opacity_fades_the_region_the_mask_settled_on() {
        let mut mask = Mask::new(Shape::Radial {
            centre: [0.5, 0.5],
            radius: [0.4, 0.4],
            feather: 0.0,
        });
        mask.opacity = 0.5;
        assert!((mask.weight(0.5, 0.5) - 0.5).abs() < 1e-6);
        assert_eq!(mask.weight(0.0, 0.0), 0.0);

        mask.inverted = true;

        assert!((mask.weight(0.0, 0.0) - 0.5).abs() < 1e-6);
        assert!(mask.weight(0.5, 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_stack_saved_before_this_reads_back_visible_and_solid() {

        let mask = Mask::new(Shape::Linear { from: [0.5, 0.0], to: [0.5, 1.0] });
        let mut json: serde_json::Value = serde_json::to_value(&mask).unwrap();
        let fields = json.as_object_mut().unwrap();
        for added in ["visible", "opacity", "name"] {
            assert!(fields.remove(added).is_some(), "{added} should have been there to remove");
        }

        let older: Mask = serde_json::from_value(json).expect("an older mask still reads");
        assert!(older.visible);
        assert_eq!(older.opacity, 1.0);
        assert_eq!(older.name, None);
    }

    #[test]
    fn a_muted_stroke_draws_nothing_and_stays() {
        let mut mask = Mask::new(Shape::Painted);
        let mut stroke = Stroke::lasso(false);
        stroke.points = vec![[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9]];
        mask.strokes.push(stroke);

        let covered = mask.rasterise(None, &[], 32, 32);
        assert!(covered.data.iter().any(|v| *v > 0.5), "the lasso should cover something");

        mask.strokes[0].enabled = false;
        let empty = mask.rasterise(None, &[], 32, 32);
        assert!(empty.data.iter().all(|v| *v < 1e-6), "a muted stroke covers nothing");
        assert_eq!(mask.strokes.len(), 1, "and it is still there");
    }

    #[test]
    fn parts_saved_before_this_read_back_switched_on() {
        let mut mask = Mask::new(Shape::Segment { classes: vec![2] });
        mask.points.push(RegionPoint { at: [0.3, 0.3], subtract: false, enabled: true });
        mask.strokes.push(Stroke::new(0.05, 0.5, false));

        let mut json: serde_json::Value = serde_json::to_value(&mask).unwrap();
        let object = json.as_object_mut().unwrap();
        assert!(object.remove("muted").is_some());
        for list in ["points", "strokes"] {
            for item in object[list].as_array_mut().unwrap() {
                assert!(item.as_object_mut().unwrap().remove("enabled").is_some());
            }
        }

        let older: Mask = serde_json::from_value(json).expect("an older mask still reads");
        assert!(older.muted.is_empty());
        assert!(older.points[0].enabled);
        assert!(older.strokes[0].enabled);
    }
}

pub fn field_among(masks: &[Mask], index: usize, width: usize, height: usize, region: [f32; 4], map: [f32; 6]) -> Vec<f32> {
    let Some(mask) = masks.get(index) else { return vec![0.0; width * height] };
    let mut field = mask.field_through(width, height, region, map);
    let others: Vec<&Mask> = mask
        .minus_masks
        .iter()
        .filter(|id| **id != 0 && **id != mask.id)
        .filter_map(|id| masks.iter().find(|other| other.id == *id))
        .collect();
    if others.is_empty() || width == 0 || height == 0 {
        return field;
    }
    field.par_chunks_mut(width).enumerate().for_each(|(y, cells)| {
        let v = region[1] + (y as f32 + 0.5) / height as f32 * region[3];
        for (x, cell) in cells.iter_mut().enumerate() {
            if *cell <= 0.0 {
                continue;
            }
            let u = region[0] + (x as f32 + 0.5) / width as f32 * region[2];
            let (mu, mv) = (map[0] * u + map[1] * v + map[2], map[3] * u + map[4] * v + map[5]);
            for other in &others {
                *cell *= 1.0 - other.region_weight(mu, mv);
            }
        }
    });
    field
}

pub fn outline(alpha: &Stored, long_edge: usize) -> Vec<Vec<[f32; 2]>> {
    if alpha.width < 2 || alpha.height < 2 || long_edge < 2 {
        return Vec::new();
    }

    let scale = long_edge as f32 / alpha.width.max(alpha.height) as f32;
    let width = ((alpha.width as f32 * scale).round() as usize).clamp(2, alpha.width);
    let height = ((alpha.height as f32 * scale).round() as usize).clamp(2, alpha.height);

    let at = |x: usize, y: usize| -> bool {
        let u = (x as f32 + 0.5) / width as f32;
        let v = (y as f32 + 0.5) / height as f32;
        alpha.sample(u, v) >= 0.5
    };

    let mut segments: Vec<([f32; 2], [f32; 2])> = Vec::new();
    let point = |x: f32, y: f32| [x / width as f32, y / height as f32];

    for y in 0..height - 1 {
        for x in 0..width - 1 {
            let corners =
                [at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)];
            let case = (corners[0] as u8) | (corners[1] as u8) << 1
                | (corners[2] as u8) << 2
                | (corners[3] as u8) << 3;

            let (fx, fy) = (x as f32, y as f32);
            let top = point(fx + 1.0, fy + 0.5);
            let right = point(fx + 1.5, fy + 1.0);
            let bottom = point(fx + 1.0, fy + 1.5);
            let left = point(fx + 0.5, fy + 1.0);

            match case {
                1 | 14 => segments.push((left, top)),
                2 | 13 => segments.push((top, right)),
                3 | 12 => segments.push((left, right)),
                4 | 11 => segments.push((right, bottom)),
                5 => {
                    segments.push((left, top));
                    segments.push((right, bottom));
                }
                6 | 9 => segments.push((top, bottom)),
                7 | 8 => segments.push((left, bottom)),
                10 => {
                    segments.push((top, right));
                    segments.push((left, bottom));
                }
                _ => {}
            }
        }
    }

    chain(segments)
}

fn chain(segments: Vec<([f32; 2], [f32; 2])>) -> Vec<Vec<[f32; 2]>> {
    use std::collections::HashMap;

    fn key(at: [f32; 2]) -> (i32, i32) {
        ((at[0] * 8192.0).round() as i32, (at[1] * 8192.0).round() as i32)
    }

    let mut starts: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (index, (from, to)) in segments.iter().enumerate() {
        starts.entry(key(*from)).or_default().push(index);
        starts.entry(key(*to)).or_default().push(index);
    }

    let mut used = vec![false; segments.len()];
    let mut paths: Vec<Vec<[f32; 2]>> = Vec::new();

    for seed in 0..segments.len() {
        if used[seed] {
            continue;
        }
        used[seed] = true;
        let mut path = vec![segments[seed].0, segments[seed].1];

        for forward in [true, false] {
            loop {
                let tip = if forward { *path.last().unwrap() } else { path[0] };
                let Some(candidates) = starts.get(&key(tip)) else { break };
                let Some(&next) = candidates.iter().find(|index| !used[**index]) else {
                    break;
                };
                used[next] = true;
                let (from, to) = segments[next];
                let far = if key(from) == key(tip) { to } else { from };
                if forward {
                    path.push(far);
                } else {
                    path.insert(0, far);
                }
            }
        }

        if path.len() > 2 {
            paths.push(path);
        }
    }

    paths
}
