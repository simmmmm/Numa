use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub file: String,
    pub name: String,

    pub rgb: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {

    pub file: String,

    pub perceptual: bool,
}

pub fn dir() -> PathBuf {
    numa_core::paths::data_dir().join("print-profiles")
}

pub fn profiles() -> Vec<Profile> {
    let Ok(entries) = std::fs::read_dir(dir()) else { return Vec::new() };
    let mut found: Vec<Profile> = entries
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name().to_str()?.to_string();
            let bytes = std::fs::read(entry.path()).ok()?;
            match numa_render::proof::describe(&bytes) {
                Ok(about) => Some(Profile { file, name: about.name, rgb: about.rgb }),
                Err(err) => {
                    log::warn!("{}: {err}", entry.path().display());
                    None
                }
            }
        })
        .collect();
    found.sort_by_key(|profile| profile.name.to_lowercase());
    found
}

pub fn add(path: &Path) -> Result<Profile, String> {
    let bytes = std::fs::read(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let about = numa_render::proof::describe(&bytes)?;
    let dir = dir();
    std::fs::create_dir_all(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let stem = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("profile");
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or("icc");
    for number in 1..1000 {
        let file = match number {
            1 => format!("{stem}.{extension}"),
            n => format!("{stem} {n}.{extension}"),
        };
        let into = dir.join(&file);
        match std::fs::read(&into) {
            Ok(there) if there == bytes => return Ok(Profile { file, name: about.name, rgb: about.rgb }),
            Ok(_) => continue,
            Err(_) => {
                std::fs::write(&into, &bytes).map_err(|err| format!("{}: {err}", into.display()))?;
                return Ok(Profile { file, name: about.name, rgb: about.rgb });
            }
        }
    }
    Err(format!("no free name for {stem} in {}", dir.display()))
}

pub fn bytes(file: &str) -> Result<Vec<u8>, String> {

    if file.contains(['/', '\\']) || file.starts_with('.') {
        return Err(format!("{file} is not a profile's name"));
    }
    std::fs::read(dir().join(file)).map_err(|err| format!("the profile {file} is gone: {err}"))
}

pub fn convert(frame: &crate::export::Developed, target: &Target) -> Result<crate::export::Developed, String> {
    use crate::export::Developed;
    let bytes = bytes(&target.file)?;
    Ok(match frame {
        Developed::Eight(image) => Developed::Eight(numa_render::proof::convert8(image, &bytes, target.perceptual)?),
        Developed::Sixteen(image) => {
            Developed::Sixteen(numa_render::proof::convert16(image, &bytes, target.perceptual)?)
        }
        Developed::Hdr(..) | Developed::Dng(..) => return Err("a print profile is for JPEG, PNG and TIFF".to_string()),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintSize {

    pub long: u32,

    #[serde(default)]
    pub short: u32,

    pub ppi: u16,

    #[serde(default)]
    pub inches: bool,
    #[serde(default)]
    pub paper: Paper,
    #[serde(default)]
    pub strength: Strength,
}

pub const PPIS: [u16; 3] = [240, 300, 360];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Paper {
    #[default]
    None,
    Matte,
    Glossy,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Strength {
    Low,
    #[default]
    Standard,
    High,
}

impl Paper {
    pub const ALL: [Paper; 3] = [Paper::None, Paper::Matte, Paper::Glossy];
    pub fn name(self) -> &'static str {
        match self {
            Paper::None => "None",
            Paper::Matte => "Matte Paper",
            Paper::Glossy => "Glossy Paper",
        }
    }
}

impl Strength {
    pub const ALL: [Strength; 3] = [Strength::Low, Strength::Standard, Strength::High];
    pub fn name(self) -> &'static str {
        match self {
            Strength::Low => "Low",
            Strength::Standard => "Standard",
            Strength::High => "High",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaperSize {
    pub name: &'static str,

    pub long: u32,
    pub short: u32,
    pub inches: bool,
}

const fn cm(name: &'static str, long: u32, short: u32) -> PaperSize {
    PaperSize { name, long: long * 1000, short: short * 1000, inches: false }
}
const fn mm(name: &'static str, long: u32, short: u32) -> PaperSize {
    PaperSize { name, long: long * 100, short: short * 100, inches: false }
}
const fn inch(name: &'static str, long: u32, short: u32) -> PaperSize {
    PaperSize { name, long: long * 2540, short: short * 2540, inches: true }
}

const METRIC: [PaperSize; 8] = [
    cm("10 × 15 cm", 15, 10),
    cm("13 × 18 cm", 18, 13),
    cm("20 × 30 cm", 30, 20),
    cm("30 × 40 cm", 40, 30),
    cm("40 × 60 cm", 60, 40),
    mm("A4", 297, 210),
    mm("A3", 420, 297),
    mm("A3+", 483, 329),
];
const IMPERIAL: [PaperSize; 4] =
    [inch("4 × 6 in", 6, 4), inch("5 × 7 in", 7, 5), inch("8 × 10 in", 10, 8), inch("11 × 14 in", 14, 11)];

pub fn inches_first(locale: &str) -> bool {
    ["_US", "_LR", "_MM"].iter().any(|region| locale.contains(region))
}

pub fn papers(inches_first: bool) -> Vec<PaperSize> {
    match inches_first {
        true => IMPERIAL.iter().chain(&METRIC).copied().collect(),
        false => METRIC.iter().chain(&IMPERIAL).copied().collect(),
    }
}

impl PrintSize {

    pub fn of(paper: PaperSize, ppi: u16) -> Self {
        Self {
            long: paper.long,
            short: paper.short,
            ppi,
            inches: paper.inches,
            paper: Paper::None,
            strength: Strength::Standard,
        }
    }

    pub fn pixels(self) -> u32 {
        (self.long as f64 / 2540.0 * self.ppi as f64).round().max(1.0) as u32
    }

    pub fn paper_size(self) -> Option<PaperSize> {
        METRIC
            .iter()
            .chain(&IMPERIAL)
            .copied()
            .find(|paper| paper.long == self.long && paper.short == self.short && self.short > 0)
    }

    pub fn name(self) -> String {
        match self.paper_size() {
            Some(paper) => paper.name.to_string(),
            None => format!("{} on the long side", length(self.long, self.inches)),
        }
    }

    pub fn sharpening(self) -> Option<(f32, f32, f32)> {
        let base = match self.paper {
            Paper::None => return None,
            Paper::Glossy => 1.0,
            Paper::Matte => 1.5,
        };
        let strength = match self.strength {
            Strength::Low => 0.25,
            Strength::Standard => 0.4,
            Strength::High => 0.6,
        };
        Some((self.ppi as f32 / 250.0, base * strength, 0.02))
    }
}

fn length(hundredths_mm: u32, inches: bool) -> String {
    format!("{} {}", number(hundredths_mm, inches), if inches { "in" } else { "cm" })
}

fn number(hundredths_mm: u32, inches: bool) -> String {
    let value = hundredths_mm as f64 / if inches { 2540.0 } else { 1000.0 };
    let text = format!("{value:.1}");
    text.strip_suffix(".0").map(str::to_string).unwrap_or(text)
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrintFit {

    pub pixels: (u32, u32),

    pub short_of: Option<String>,

    pub shape: Option<String>,

    pub ratio: Option<(f32, f32)>,

    pub ratio_name: Option<String>,
}

pub fn fit(kept: (u32, u32), print: PrintSize) -> PrintFit {
    let (width, height) = (kept.0.max(1), kept.1.max(1));
    let (long, short) = (width.max(height), width.min(height));
    let wanted = print.pixels();
    let scale = (wanted as f64 / long as f64).min(1.0);
    let pixels = ((width as f64 * scale).round().max(1.0) as u32, (height as f64 * scale).round().max(1.0) as u32);

    let short_of = (long < wanted).then(|| {
        let side = |pixels: u32| (pixels as f64 / print.ppi as f64 * 2540.0) as u32;

        let floor = |hundredths: u32| match print.inches {
            true => hundredths / 254 * 254,
            false => hundredths / 1000 * 1000,
        };
        format!(
            "Enough pixels for {} × {} at {} ppi. The file keeps its {long} px and the print is made larger from it; a smaller size or 240 ppi prints sharper.",
            number(floor(side(long)), print.inches),
            length(floor(side(short)), print.inches),
            print.ppi,
        )
    });

    let paper = print.paper_size();
    let mut fit = PrintFit { pixels, short_of, shape: None, ratio: None, ratio_name: None };
    let Some(paper) = paper else { return fit };
    let photo = long as f64 / short as f64;
    let sheet = paper.long as f64 / paper.short as f64;
    if (photo / sheet - 1.0).abs() < 0.01 {
        return fit;
    }

    let across = paper.long as f64 / photo;
    fit.shape = Some(match photo < sheet {
        true => format!(
            "{} is longer and narrower than this photo: the lab crops {} % off its short side, or prints it smaller with a border.",
            paper.name,
            ((1.0 - paper.short as f64 / across) * 100.0).round().max(1.0)
        ),
        false => format!(
            "{} is squarer than this photo: the print has {} of paper left over, or the lab crops its long side.",
            paper.name,
            length((paper.short as f64 - across).round() as u32, paper.inches)
        ),
    });
    fit.ratio = Some((paper.long as f32, paper.short as f32));
    let whole = |hundredths: u32| hundredths.is_multiple_of(if paper.inches { 2540 } else { 1000 });
    fit.ratio_name = Some(match whole(paper.long) && whole(paper.short) {
        true => {
            let unit = if paper.inches { 2540 } else { 1000 };
            let (a, b) = (paper.long / unit, paper.short / unit);
            let g = gcd(a, b);
            format!("{}:{}", a / g, b / g)
        }
        false => paper.name.to_string(),
    });
    fit
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a.max(1)
    } else {
        gcd(b, a % b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> PaperSize {
        papers(false).into_iter().find(|paper| paper.name == name).unwrap()
    }

    #[test]
    fn a_print_size_works_out_the_pixels() {
        let print = PrintSize::of(named("20 × 30 cm"), 300);
        assert_eq!(print.pixels(), 3543);
        assert_eq!(fit((6000, 4000), print).pixels, (3543, 2362));
        assert_eq!(fit((4000, 6000), print).pixels, (2362, 3543));
        let small = fit((3000, 2000), print);
        assert_eq!(small.pixels, (3000, 2000), "never enlarged");
        let said = small.short_of.expect("too few pixels is said");
        assert!(said.starts_with("Enough pixels for 25 × 16 cm at 300 ppi"), "{said}");
        assert!(fit((6000, 4000), print).short_of.is_none());
        assert_eq!(PrintSize { ppi: 240, ..print }.pixels(), 2835);
        assert_eq!(PrintSize::of(papers(true)[0], 300).pixels(), 1800, "4 × 6 in at 300 ppi");
    }

    #[test]
    fn a_paper_of_another_shape_is_said() {
        let three_two = PrintSize::of(named("20 × 30 cm"), 300);
        assert!(fit((6000, 4000), three_two).shape.is_none());
        let squarer = fit((5000, 4000), three_two);
        assert!(squarer.shape.as_deref().unwrap().contains("crops 17 %"), "{squarer:?}");
        assert_eq!(squarer.ratio_name.as_deref(), Some("3:2"));
        let a4 = fit((6000, 4000), PrintSize::of(named("A4"), 300));
        assert!(a4.shape.as_deref().unwrap().contains("left over"), "{a4:?}");
        assert_eq!(a4.ratio_name.as_deref(), Some("A4"));
        assert_eq!(papers(true)[0].name, "4 × 6 in", "the locale's unit first");
        assert!(inches_first("en_US.UTF-8") && !inches_first("nl_NL.UTF-8") && !inches_first("en_GB.UTF-8"));
    }

    #[test]
    fn a_print_size_is_kept() {
        let print = PrintSize { paper: Paper::Matte, strength: Strength::High, ..PrintSize::of(named("A3"), 360) };
        let text = serde_json::to_string(&print).unwrap();
        assert_eq!(serde_json::from_str::<PrintSize>(&text).unwrap(), print);
        let old: PrintSize = serde_json::from_str(r#"{"long":30000,"ppi":300}"#).unwrap();
        assert_eq!((old.paper, old.strength, old.short), (Paper::None, Strength::Standard, 0));
    }
}
