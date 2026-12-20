use std::path::{Path, PathBuf};

use std::borrow::Cow;

use crate::catalog::SetTime;
use image::codecs::png::PngEncoder;
use image::{ImageEncoder, RgbImage};
use numa_core::image::LinearImage;
use numa_render::{Frame, RenderInputs};
use rawler::formats::tiff::writer::TiffWriter;
use rawler::formats::tiff::{Value, IFD};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    Jpeg,
    Png,

    Tiff,

    Avif,

    Jxl,

    Dng,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Jpeg => "jpg",
            Format::Png => "png",
            Format::Tiff => "tif",
            Format::Avif => "avif",
            Format::Jxl => "jxl",
            Format::Dng => "dng",
        }
    }

    pub fn is_lossy(self) -> bool {
        matches!(self, Format::Jpeg | Format::Avif | Format::Jxl)
    }

    pub fn is_deep(self) -> bool {
        matches!(self, Format::Tiff | Format::Avif | Format::Jxl)
    }

    pub fn carries_metadata(self) -> bool {
        self != Format::Png
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Size {
    Full,

    LongEdge(u32),

    Double,

    Print(crate::print::PrintSize),
}

impl Size {

    pub fn long_edge(self) -> Option<u32> {
        match self {
            Size::LongEdge(edge) => Some(edge),
            Size::Print(print) => Some(print.pixels()),
            Size::Full | Size::Double => None,
        }
    }

    pub fn print(self) -> Option<crate::print::PrintSize> {
        match self {
            Size::Print(print) => Some(print),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportSettings {

    pub template: String,
    pub format: Format,
    pub quality: u8,
    pub size: Size,

    pub sharpen: bool,

    pub metadata: bool,

    pub folder: Option<PathBuf>,

    #[serde(default)]
    pub space: numa_core::space::ColourSpace,

    #[serde(default)]
    pub hdr: bool,

    #[serde(default)]
    pub creator: String,
    #[serde(default)]
    pub copyright: String,

    #[serde(default = "yes")]
    pub keywords: bool,

    #[serde(default)]
    pub strip_location: bool,

    #[serde(default)]
    pub strip_serials: bool,

    #[serde(default = "yes")]
    pub no_ai_training: bool,
    #[serde(default)]
    pub watermark: Watermark,

    #[serde(default)]
    pub proof: Option<crate::print::Target>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Watermark {
    pub on: bool,
    pub text: String,
    pub corner: Corner,

    pub size: u16,
}

impl Default for Watermark {
    fn default() -> Self {
        Self { on: false, text: String::new(), corner: Corner::BottomRight, size: 20 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Corner {
    BottomRight,
    BottomLeft,
    TopRight,
    TopLeft,
}

impl Corner {
    pub const ALL: [Corner; 4] = [Corner::BottomRight, Corner::BottomLeft, Corner::TopRight, Corner::TopLeft];

    pub fn name(self) -> &'static str {
        match self {
            Corner::BottomRight => "Bottom right",
            Corner::BottomLeft => "Bottom left",
            Corner::TopRight => "Top right",
            Corner::TopLeft => "Top left",
        }
    }
}

pub fn stamp(
    frame: &mut Developed,
    watermark: &Watermark,
    fallback: &str,
    set: impl Fn(&str, f64) -> Option<(Vec<u8>, i64, i64)>,
) {
    let text = match watermark.text.trim() {
        "" => fallback.trim(),
        text => text,
    };
    if !watermark.on || text.is_empty() || matches!(frame, Developed::Dng(..)) {
        return;
    }
    let (width, height) = frame.size();
    let Some((stamp, stamp_width, stamp_height)) = set(text, width.max(height) as f64 * watermark.size as f64 / 1000.0)
    else {
        return;
    };
    let inset = (width.min(height) as f64 / 40.0) as i64;
    let (left, top) = match watermark.corner {
        Corner::BottomRight => (width as i64 - stamp_width - inset, height as i64 - stamp_height - inset),
        Corner::BottomLeft => (inset, height as i64 - stamp_height - inset),
        Corner::TopRight => (width as i64 - stamp_width - inset, inset),
        Corner::TopLeft => (inset, inset),
    };

    let over = |x: i64, y: i64, blend: &mut dyn FnMut([f32; 4])| {
        if x < 0 || y < 0 || x >= stamp_width || y >= stamp_height {
            return;
        }
        let at = ((y * stamp_width + x) * 4) as usize;
        let [b, g, r, a] = [stamp[at], stamp[at + 1], stamp[at + 2], stamp[at + 3]].map(|v| v as f32 / 255.0);
        if a > 0.0 {
            blend([r, g, b, a]);
        }
    };
    let (x0, y0) = (left.max(0), top.max(0));
    let (x1, y1) = ((left + stamp_width).min(width as i64), (top + stamp_height).min(height as i64));
    for y in y0..y1 {
        for x in x0..x1 {
            match frame {
                Developed::Eight(image) | Developed::Hdr(image, _) => {
                    let pixel = image.get_pixel_mut(x as u32, y as u32);
                    over(x - left, y - top, &mut |[r, g, b, a]| {
                        for (channel, source) in pixel.0.iter_mut().zip([r, g, b]) {
                            *channel = ((source + *channel as f32 / 255.0 * (1.0 - a)) * 255.0)
                                .round()
                                .clamp(0.0, 255.0) as u8;
                        }
                    });
                }
                Developed::Sixteen(image) => {
                    let pixel = image.get_pixel_mut(x as u32, y as u32);
                    over(x - left, y - top, &mut |[r, g, b, a]| {
                        for (channel, source) in pixel.0.iter_mut().zip([r, g, b]) {
                            *channel = ((source + *channel as f32 / 65535.0 * (1.0 - a)) * 65535.0)
                                .round()
                                .clamp(0.0, 65535.0) as u16;
                        }
                    });
                }
                Developed::Dng(..) => return,
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Description {
    pub rating: u8,
    pub people: Vec<String>,
    pub albums: Vec<String>,

    pub caption: Option<String>,

    pub position: Option<(f64, f64)>,

    pub label: crate::catalog::Label,

    pub info: crate::catalog::Info,

    pub time: Option<crate::catalog::SetTime>,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            template: "{stem} - edited #{index}".to_string(),
            format: Format::Jpeg,
            quality: 92,
            size: Size::Full,
            sharpen: true,
            metadata: true,
            folder: None,
            space: numa_core::space::ColourSpace::Srgb,
            hdr: false,
            creator: String::new(),
            copyright: String::new(),
            keywords: true,
            strip_location: false,
            strip_serials: false,
            no_ai_training: true,
            watermark: Watermark::default(),
            proof: None,
        }
    }
}

pub const COPY_EDGES: [u32; 3] = [4096, 2048, 1080];

pub fn copy_edge(kept: Option<u64>) -> u32 {
    COPY_EDGES.into_iter().find(|&edge| Some(edge as u64) == kept).unwrap_or(COPY_EDGES[0])
}

impl ExportSettings {

    pub fn copy(edge: u32) -> Self {
        Self { format: Format::Png, size: Size::LongEdge(edge), metadata: false, keywords: false, ..Self::default() }
    }

    pub fn summary(&self) -> String {
        let size = match self.size {
            Size::Full => "full size".to_string(),
            Size::LongEdge(edge) => format!("{edge} px"),
            Size::Double => "twice the size".to_string(),
            Size::Print(print) => format!("{} at {} ppi", print.name(), print.ppi),
        };
        let size = match self.proof_applies() {
            Some(target) => {
                format!("{size}, for {}", Path::new(&target.file).file_stem().unwrap_or_default().to_string_lossy())
            }
            None => size,
        };
        match self.format {
            Format::Jpeg if self.hdr => format!("JPEG {} with HDR, {size}", self.quality),
            Format::Jpeg => format!("JPEG {}, {size}", self.quality),
            Format::Png => format!("PNG, {size}"),
            Format::Tiff => format!("TIFF 16-bit, {size}"),
            Format::Avif => format!("AVIF {}, {size}", self.quality),
            Format::Jxl => format!("JPEG XL {}, {size}", self.quality),
            Format::Dng => "DNG".to_string(),
        }
    }

    pub fn written_space(&self) -> numa_core::space::ColourSpace {

        if self.proof_applies().is_some() {
            return numa_core::space::ColourSpace::Srgb;
        }
        match self.format {
            Format::Avif => crate::avif::space_for(self.space),

            Format::Dng => numa_core::space::ColourSpace::Srgb,
            _ => self.space,
        }
    }

    pub fn proof_applies(&self) -> Option<&crate::print::Target> {
        self.proof.as_ref().filter(|_| matches!(self.format, Format::Jpeg | Format::Png | Format::Tiff))
    }

    fn embedded(&self) -> Result<Vec<u8>, String> {
        match self.proof_applies() {
            Some(target) => crate::print::bytes(&target.file),
            None => Ok(crate::icc::profile(self.space)),
        }
    }
}

pub fn render_name(template: &str, source: &Path, index: u32, format: Format) -> String {
    let stem = source.file_stem().and_then(|stem| stem.to_str()).unwrap_or("image");
    format!("{}.{}", template.replace("{stem}", stem).replace("{index}", &format!("{index:03}")), format.extension())
}

pub fn next_path(dir: &Path, source: &Path, settings: &ExportSettings) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|err| format!("{}: {}", dir.display(), err))?;

    for index in 1..10_000 {
        let mut name = render_name(&settings.template, source, index, settings.format);

        if index > 1 && !settings.template.contains("{index}") {
            let extension = settings.format.extension();
            name = format!("{} {index}.{extension}", name.strip_suffix(&format!(".{extension}")).unwrap_or(&name));
        }
        let candidate = dir.join(name);
        if !candidate.exists() {
            return Ok(candidate);
        }
    }

    Err(format!("no free file name in {}", dir.display()))
}

pub fn fit<T: Channel>(image: Frame<T>, settings: &ExportSettings) -> Frame<T>
where
    image::Rgb<T>: image::Pixel<Subpixel = T>,
{
    let Some(edge) = settings.size.long_edge() else { return image };
    let longest = image.width().max(image.height());
    if edge == 0 || longest <= edge {
        return image;
    }

    let scale = edge as f32 / longest as f32;
    let width = ((image.width() as f32 * scale).round() as u32).max(1);
    let height = ((image.height() as f32 * scale).round() as u32).max(1);
    let mut reduced = image::imageops::resize(&image, width, height, image::imageops::FilterType::Lanczos3);

    if settings.sharpen && settings.size.print().is_none() {
        sharpen_for_output(&mut reduced, 0.35, 0.7, 0.08);
    }
    reduced
}

pub fn sharpen_for_print<T: Channel>(image: &mut Frame<T>, settings: &ExportSettings)
where
    image::Rgb<T>: image::Pixel<Subpixel = T>,
{
    if let Some((radius, amount, threshold)) = settings.size.print().and_then(crate::print::PrintSize::sharpening) {
        sharpen_for_output(image, amount, radius, threshold);
    }
}

fn sharpen_for_output<T: Channel>(image: &mut Frame<T>, amount: f32, radius: f32, threshold: f32)
where
    image::Rgb<T>: image::Pixel<Subpixel = T>,
{
    let (width, height) = (image.width() as usize, image.height() as usize);
    let to_linear = |v: T| {
        let v = v.unit();
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let to_display = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        T::from_unit(if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 })
    };

    let mut data: Vec<f32> = image.iter().map(|value| to_linear(*value)).collect();
    numa_render::detail::sharpen(&mut data, width, height, amount, radius, threshold, 1.0);
    for (byte, value) in image.iter_mut().zip(data) {
        *byte = to_display(value);
    }
}

pub trait Channel: numa_render::Sample {
    fn unit(self) -> f32;
    fn from_unit(unit: f32) -> Self;
}

impl Channel for u8 {
    fn unit(self) -> f32 {
        self as f32 / 255.0
    }
    fn from_unit(unit: f32) -> u8 {
        (unit * 255.0).round().clamp(0.0, 255.0) as u8
    }
}

impl Channel for u16 {
    fn unit(self) -> f32 {
        self as f32 / 65535.0
    }
    fn from_unit(unit: f32) -> u16 {
        (unit * 65535.0).round().clamp(0.0, 65535.0) as u16
    }
}

pub enum Developed {
    Eight(RgbImage),
    Sixteen(Frame<u16>),

    Hdr(RgbImage, crate::gainmap::Gains),

    Dng(RgbImage, String, Option<Merged>),
}

pub struct Merged {
    pub pixels: LinearImage,
    pub frame: PathBuf,
}

impl Developed {

    pub fn size(&self) -> (u32, u32) {
        match self {
            Developed::Eight(image) | Developed::Hdr(image, _) | Developed::Dng(image, ..) => image.dimensions(),
            Developed::Sixteen(image) => image.dimensions(),
        }
    }
}

pub fn develop<'a>(
    document: &numa_core::document::Document,
    source: impl Into<Cow<'a, LinearImage>>,
    inputs: &RenderInputs,
    settings: &ExportSettings,
) -> Developed {
    if settings.format == Format::Dng {

        let preview = ExportSettings { size: Size::LongEdge(2048), sharpen: true, ..settings.clone() };
        let (source, scale) = for_size(document, source.into(), &preview);
        let frame = fit(numa_render::develop_at(document, source, inputs, scale), &preview);
        return Developed::Dng(frame, crate::foreign::to_lightroom(document), None);
    }
    let (source, scale) = for_size(document, source.into(), settings);
    if settings.hdr && settings.format == Format::Jpeg && settings.proof_applies().is_none() {
        let (frame, gains) = numa_render::develop_hdr(document, source, inputs, scale);
        let gains = crate::gainmap::Gains::from_raw(frame.width(), frame.height(), gains).expect("a gain per pixel");
        let mut frame = fit(frame, settings);
        sharpen_for_print(&mut frame, settings);

        const RANGE: f32 = 8.0;
        let (width, height) = (frame.width().div_ceil(2), frame.height().div_ceil(2));
        let stops = crate::gainmap::Gains::from_fn(gains.width(), gains.height(), |x, y| {
            image::Luma([(gains.get_pixel(x, y).0[0].max(1.0).log2() / RANGE).min(1.0)])
        });
        let mut gains = image::imageops::resize(&stops, width, height, image::imageops::FilterType::Triangle);
        gains.pixels_mut().for_each(|gain| gain.0[0] = (gain.0[0] * RANGE).exp2());
        return Developed::Hdr(frame, gains);
    }
    match settings.format.is_deep() {
        true => {
            let mut frame = fit(numa_render::develop16_at(document, source, inputs, scale), settings);
            sharpen_for_print(&mut frame, settings);
            Developed::Sixteen(frame)
        }
        false => {
            let mut frame = fit(numa_render::develop_at(document, source, inputs, scale), settings);
            sharpen_for_print(&mut frame, settings);
            Developed::Eight(frame)
        }
    }
}

#[cfg(feature = "gpu")]
pub fn develop_on_card(
    document: &numa_core::document::Document,
    source: &LinearImage,
    inputs: &RenderInputs,
    settings: &ExportSettings,
) -> Option<Developed> {
    if settings.format.is_deep() || settings.format == Format::Dng || settings.hdr || settings.proof_applies().is_some()
    {
        return None;
    }
    if !numa_gpu::render_enabled() {
        return None;
    }
    let (source, scale) = for_size(document, Cow::Borrowed(source), settings);
    let plan = numa_render::card::plan(document, &source, inputs, scale).ok()?;
    let _card = numa_infer::card_within(std::time::Duration::from_millis(1500))?;
    let rendered = numa_gpu::render(&source, &plan, 0, crate::raw::card_frugal(), numa_gpu::Output::ReadBack);
    numa_gpu::forget_frame(&source);
    let rendered = match rendered {
        Ok(rendered) => rendered,
        Err(err) => {
            log::info!("export on the card: {err}; on the processor");
            return None;
        }
    };

    #[allow(irrefutable_let_patterns)]
    let numa_gpu::Pixels::Rgba { bytes, stride } = rendered.pixels
    else {
        return None;
    };
    let width = rendered.width as usize;
    let rgb = bytes
        .chunks_exact(stride)
        .flat_map(|row| row[..width * 4].as_chunks::<4>().0.iter().flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]))
        .collect();
    let frame = RgbImage::from_raw(rendered.width, rendered.height, rgb)?;
    Some(Developed::Eight(fit(frame, settings)))
}

pub fn develop_merge(
    document: &numa_core::document::Document,
    merged: LinearImage,
    frame: &Path,
    inputs: &RenderInputs,
    settings: &ExportSettings,
) -> Developed {
    if settings.format != Format::Dng {
        return develop(document, merged, inputs, settings);
    }
    match develop(document, &merged, inputs, settings) {
        Developed::Dng(preview, camera_raw, _) => {
            Developed::Dng(preview, camera_raw, Some(Merged { pixels: merged, frame: frame.to_path_buf() }))
        }
        other => other,
    }
}

const DEVELOP_MARGIN: f32 = 2.0;

fn for_size<'a>(
    document: &numa_core::document::Document,
    source: Cow<'a, LinearImage>,
    settings: &ExportSettings,
) -> (Cow<'a, LinearImage>, f32) {
    let Some(edge) = settings.size.long_edge() else { return (source, 1.0) };
    let (width, height) = (source.width as f32, source.height as f32);
    let (kept_width, kept_height) = kept_size(document, source.width, source.height);
    let kept = kept_width.max(kept_height) as f32;
    let scale = edge as f32 * DEVELOP_MARGIN / kept.max(1.0);

    if edge == 0 || scale > 0.6 {
        return (source, 1.0);
    }
    let longest = width.max(height);
    match source.downscaled((longest * scale).ceil() as u32) {
        Some(smaller) => {
            let scale = smaller.width.max(smaller.height) as f32 / longest;
            (Cow::Owned(smaller), scale)
        }
        None => (source, 1.0),
    }
}

pub fn kept_size(document: &numa_core::document::Document, width: u32, height: u32) -> (u32, u32) {
    let (width, height) = match document.rotation() as i32 {
        90 | 270 => (height as f32, width as f32),
        _ => (width as f32, height as f32),
    };
    match document.crop() {
        Some((rect, _)) => ((rect[2] * width).round() as u32, (rect[3] * height).round() as u32),
        None => (width as u32, height as u32),
    }
}

pub fn enlarge(
    frame: Developed,
    settings: &ExportSettings,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<Developed, String> {
    if settings.size != Size::Double {
        return Ok(frame);
    }
    let stopped = || "stopped".to_string();
    Ok(match frame {
        Developed::Eight(image) => {
            Developed::Eight(crate::upscale::double(&image, &mut progress)?.ok_or_else(stopped)?)
        }
        Developed::Sixteen(image) => {
            Developed::Sixteen(crate::upscale::double(&image, &mut progress)?.ok_or_else(stopped)?)
        }
        Developed::Hdr(image, gains) => {
            let image = crate::upscale::double(&image, &mut progress)?.ok_or_else(stopped)?;

            let stops = crate::gainmap::Gains::from_fn(gains.width(), gains.height(), |x, y| {
                image::Luma([gains.get_pixel(x, y).0[0].log2() / 8.0])
            });
            let mut gains = image::imageops::resize(
                &stops,
                image.width().div_ceil(2),
                image.height().div_ceil(2),
                image::imageops::FilterType::Triangle,
            );
            gains.pixels_mut().for_each(|gain| gain.0[0] = (gain.0[0] * 8.0).exp2());
            Developed::Hdr(image, gains)
        }
        dng @ Developed::Dng(..) => dng,
    })
}

pub fn write(
    frame: &Developed,
    path: &Path,
    settings: &ExportSettings,
    source: Option<&Path>,
    about: &Description,
) -> Result<(), String> {
    let converted;
    let frame = match settings.proof_applies() {
        Some(target) => {
            converted = crate::print::convert(frame, target).map_err(|err| format!("{}: {err}", path.display()))?;
            &converted
        }
        None => frame,
    };
    match frame {
        Developed::Eight(image) => save_jpeg_or_png(image, None, path, settings, source, about),
        Developed::Hdr(image, gains) => save_jpeg_or_png(image, Some(gains), path, settings, source, about),
        Developed::Dng(preview, camera_raw, merged) => {
            let description = crate::xmp::description(settings, about, Some((camera_raw.clone(), String::new())));
            let xmp = crate::xmp::packet(&description.unwrap_or_default());
            if let Some(merged) = merged {
                return crate::dng::write_linear(&merged.frame, &merged.pixels, path, preview, &xmp);
            }
            let source = source.ok_or_else(|| format!("{}: a DNG is made from a raw file", path.display()))?;
            crate::dng::write(source, path, preview, &xmp)
        }
        Developed::Sixteen(image) => match settings.format {
            Format::Avif | Format::Jxl => save_coded(image, path, settings, source, about),
            _ => save_tiff_with(image, path, settings, source, about),
        },
    }
}

fn carried_exif(
    settings: &ExportSettings,
    source: Option<&Path>,
    position: Option<(f64, f64)>,
    time: Option<&SetTime>,
) -> Option<Vec<u8>> {
    let block = source.filter(|_| settings.metadata).and_then(exif_block);

    let own = resolution(settings);
    if !own.is_empty() {
        let root = block.and_then(|block| {
            let mut reader = std::io::Cursor::new(block.get(10..)?.to_vec());
            IFD::new_root_with_correction(&mut reader, 0, 0, 0, 10, &[EXIF_IFD, GPS_IFD]).ok()
        });
        return app1_with(root.as_ref(), Carry::of(settings), own, position, time);
    }
    let block = block?;
    if !settings.strip_location && !settings.strip_serials && position.is_none() && time.is_none() {
        return Some(block);
    }
    use std::io::Cursor;
    let mut reader = Cursor::new(block.get(10..)?.to_vec());
    let root = IFD::new_root_with_correction(&mut reader, 0, 0, 0, 10, &[EXIF_IFD, GPS_IFD]).ok()?;
    app1_with(Some(&root), Carry::of(settings), Vec::new(), position, time)
}

fn resolution(settings: &ExportSettings) -> Vec<(u16, Value)> {
    let Some(print) = settings.size.print() else { return Vec::new() };
    let ppi = || Value::Rational(vec![rawler::formats::tiff::Rational::new(print.ppi as u32, 1)]);
    vec![(0x011A, ppi()), (0x011B, ppi()), (0x0128, Value::Short(vec![2]))]
}

fn described_exif(settings: &ExportSettings, source: Option<&Path>, about: &Description) -> Option<Vec<u8>> {
    let mut own: Vec<(u16, Value)> = Vec::new();
    let copyright = Some(&about.info.copyright).filter(|own| !own.trim().is_empty()).unwrap_or(&settings.copyright);
    for (tag, text) in [(0x013B, &settings.creator), (0x8298, copyright)] {
        if !text.trim().is_empty() {
            own.push((tag, Value::from(text.trim())));
        }
    }
    if settings.keywords {
        if about.rating > 0 {
            own.push((0x4746, Value::Short(vec![about.rating.min(5) as u16])));
        }
        if let Some(caption) = about.caption.as_deref().map(str::trim).filter(|caption| !caption.is_empty()) {
            own.push((0x010E, Value::from(caption)));
        }
        if !about.info.title.is_empty() {
            let text = about.info.title.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
            own.push((0x9C9B, Value::Byte(text)));
        }
        let keywords = crate::xmp::subjects(about);
        if !keywords.is_empty() {

            let text = keywords.join(";").encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
            own.push((0x9C9E, Value::Byte(text)));
        }
    }
    if own.is_empty() {
        return carried_exif(settings, source, about.position, about.time.as_ref());
    }
    let block = source.filter(|_| settings.metadata).and_then(exif_block);
    let root = block.and_then(|block| {
        let mut reader = std::io::Cursor::new(block.get(10..)?.to_vec());
        IFD::new_root_with_correction(&mut reader, 0, 0, 0, 10, &[EXIF_IFD, GPS_IFD]).ok()
    });
    app1_with(root.as_ref(), Carry::of(settings), own, about.position, about.time.as_ref())
}

fn save_coded(
    image: &Frame<u16>,
    path: &Path,
    settings: &ExportSettings,
    source: Option<&Path>,
    about: &Description,
) -> Result<(), String> {
    let fail = |err: String| format!("{}: {}", path.display(), err);
    let block = match settings.format {
        Format::Avif => described_exif(settings, source, about),
        _ => carried_exif(settings, source, about.position, about.time.as_ref()),
    };
    let exif = block.as_deref().and_then(|block| block.get(10..));
    let (width, height) = image.dimensions();
    let space = settings.written_space();
    let xmp = crate::xmp::description(settings, about, None).map(|description| crate::xmp::packet(&description));
    let bytes = match settings.format {
        Format::Avif => crate::avif::encode(image.as_raw(), width, height, space, settings.quality, exif),
        _ => crate::jxl::encode(
            image.as_raw(),
            width,
            height,
            space,
            settings.quality,
            exif,
            xmp.as_deref().map(str::as_bytes),
        ),
    }
    .map_err(fail)?;
    std::fs::write(path, bytes).map_err(|err| fail(err.to_string()))
}

pub fn save(image: &RgbImage, path: &Path, settings: &ExportSettings, source: Option<&Path>) -> Result<(), String> {
    save_jpeg_or_png(image, None, path, settings, source, &Description::default())
}

pub fn save_described(
    image: &RgbImage,
    path: &Path,
    settings: &ExportSettings,
    source: Option<&Path>,
    about: &Description,
) -> Result<(), String> {
    save_jpeg_or_png(image, None, path, settings, source, about)
}

fn save_jpeg_or_png(
    image: &RgbImage,
    gains: Option<&crate::gainmap::Gains>,
    path: &Path,
    settings: &ExportSettings,
    source: Option<&Path>,
    about: &Description,
) -> Result<(), String> {
    let fail = |err: String| format!("{}: {}", path.display(), err);

    let icc = settings.embedded().map_err(fail)?;
    let mut bytes: Vec<u8> = Vec::new();
    match settings.format {
        Format::Jpeg => {

            let (width, height) = image.dimensions();
            let (Ok(width), Ok(height)) = (u16::try_from(width), u16::try_from(height)) else {
                return Err(fail("a JPEG is at most 65 535 pixels a side".to_string()));
            };
            let mut encoder = jpeg_encoder::Encoder::new(&mut bytes, settings.quality.clamp(1, 100));
            encoder.set_sampling_factor(jpeg_encoder::SamplingFactor::F_1_1);

            if let Some(print) = settings.size.print() {
                encoder.set_density(jpeg_encoder::Density::Inch { x: print.ppi, y: print.ppi });
            }
            encoder.add_icc_profile(&icc).map_err(|err| fail(err.to_string()))?;
            encoder
                .encode(image.as_raw(), width, height, jpeg_encoder::ColorType::Rgb)
                .map_err(|err| fail(err.to_string()))?
        }
        Format::Png => {
            let mut encoder = PngEncoder::new(&mut bytes);
            encoder.set_icc_profile(icc).map_err(|err| fail(err.to_string()))?;
            image.write_with_encoder(encoder).map_err(|err| fail(err.to_string()))?
        }

        Format::Tiff | Format::Avif | Format::Jxl | Format::Dng => {
            return Err(fail("this format is written from a sixteen-bit frame".to_string()))
        }
    }

    if settings.format == Format::Jpeg {
        if let Some(exif) = carried_exif(settings, source, about.position, about.time.as_ref()) {
            bytes = with_exif(bytes, &exif);
        }

        let map = gains.map(crate::gainmap::gain_map).transpose().map_err(fail)?;
        let container = map.as_ref().map(|(map, _)| crate::gainmap::primary_description(map.len()));
        if let Some(description) = crate::xmp::description(settings, about, container) {
            bytes = crate::gainmap::with_segment(bytes, &crate::xmp::segment(&description));
        }
        if let Some((map, _)) = map {
            bytes = crate::gainmap::attach(bytes, &map);
        }
    }

    std::fs::write(path, &bytes).map_err(|err| fail(err.to_string()))
}

fn save_tiff_with(
    image: &Frame<u16>,
    path: &Path,
    settings: &ExportSettings,
    source: Option<&Path>,
    about: &Description,
) -> Result<(), String> {
    use std::io::Cursor;
    let fail = |err: String| format!("{}: {}", path.display(), err);
    let (width, height) = image.dimensions();

    let mut buffer = Cursor::new(Vec::new());
    let mut tiff = TiffWriter::new(&mut buffer).map_err(|err| fail(err.to_string()))?;

    let carried = match settings.metadata {
        true => source.and_then(exif_block).and_then(|block| {
            let mut reader = Cursor::new(block.get(10..)?.to_vec());
            let root = IFD::new_root_with_correction(&mut reader, 0, 0, 0, 10, &[EXIF_IFD, GPS_IFD]).ok()?;
            carry_tags(&root, &mut tiff, Carry::of(settings), about.position, about.time.as_ref())
        }),
        false => None,
    };

    const ROWS: usize = 64;
    let row = (width as usize * 3).max(1);
    let strips: Vec<Vec<u8>> = image
        .as_raw()
        .par_chunks(row * ROWS)
        .map(|strip| {
            let mut bytes = Vec::with_capacity(strip.len() * 2);
            for line in strip.chunks(row) {

                bytes.extend(line.iter().enumerate().flat_map(|(at, value)| {
                    let before = if at >= 3 { line[at - 3] } else { 0 };
                    value.wrapping_sub(before).to_ne_bytes()
                }));
            }
            let mut deflate = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            std::io::Write::write_all(&mut deflate, &bytes)?;
            deflate.finish()
        })
        .collect::<std::io::Result<_>>()
        .map_err(|err| fail(err.to_string()))?;
    let mut offsets = Vec::with_capacity(strips.len());
    for strip in &strips {
        offsets.push(tiff.write_data(strip).map_err(|err| fail(err.to_string()))?);
    }

    let mut ifd0 = tiff.new_directory();

    for (tag, value) in carried.unwrap_or_default().into_iter().chain(resolution(settings)) {
        ifd0.add_untyped_tag(tag, value);
    }
    ifd0.add_untyped_tag(0x0100, Value::Long(vec![width]));
    ifd0.add_untyped_tag(0x0101, Value::Long(vec![height]));
    ifd0.add_untyped_tag(0x0102, Value::Short(vec![16; 3]));
    ifd0.add_untyped_tag(0x0103, Value::Short(vec![8]));
    ifd0.add_untyped_tag(0x0106, Value::Short(vec![2]));
    ifd0.add_untyped_tag(0x0111, Value::Long(offsets));
    ifd0.add_untyped_tag(ORIENTATION, Value::Short(vec![1]));
    ifd0.add_untyped_tag(0x0115, Value::Short(vec![3]));
    ifd0.add_untyped_tag(0x0116, Value::Long(vec![ROWS as u32]));
    ifd0.add_untyped_tag(0x0117, Value::Long(strips.iter().map(|strip| strip.len() as u32).collect()));
    ifd0.add_untyped_tag(0x011C, Value::Short(vec![1]));
    ifd0.add_untyped_tag(0x013D, Value::Short(vec![2]));

    ifd0.add_untyped_tag(0x8773, Value::Undefined(settings.embedded().map_err(fail)?));
    if let Some(description) = crate::xmp::description(settings, about, None) {
        ifd0.add_untyped_tag(0x02BC, Value::Byte(crate::xmp::packet(&description).into_bytes()));

    }
    tiff.build(ifd0).map_err(|err| fail(err.to_string()))?;

    std::fs::write(path, buffer.into_inner()).map_err(|err| fail(err.to_string()))
}

const EXIF_IFD: u16 = 0x8769;
const GPS_IFD: u16 = 0x8825;
const ORIENTATION: u16 = 0x0112;

#[derive(Clone, Copy)]
struct Carry {
    location: bool,
    serials: bool,
}

impl Carry {
    const ALL: Carry = Carry { location: true, serials: true };

    fn of(settings: &ExportSettings) -> Carry {
        Carry { location: !settings.strip_location, serials: !settings.strip_serials }
    }
}

fn carry_tags<W: std::io::Write + std::io::Seek>(
    root: &IFD,
    tiff: &mut TiffWriter<W>,
    carry: Carry,
    position: Option<(f64, f64)>,
    time: Option<&SetTime>,
) -> Option<Vec<(u16, Value)>> {

    const MAKER_NOTE: u16 = 0x927C;

    const SERIALS: [u16; 2] = [0xA431, 0xA435];

    const INTEROP_IFD: u16 = 0xA005;

    const KEEP: [u16; 10] = [
        0x010E,
        0x010F,
        0x0110,
        0x011A,
        0x011B,
        0x0128,
        0x0131,
        0x0132,
        0x013B,
        0x8298,
    ];

    root.get_entry_recursive(0x010Fu16)?;
    let mut carried: Vec<(u16, Value)> = Vec::new();
    for tag in [EXIF_IFD, GPS_IFD] {
        if tag == GPS_IFD && !carry.location {
            continue;
        }
        let source = root.get_sub_ifd(tag);
        if source.is_none() && (tag != EXIF_IFD || time.is_none()) {
            continue;
        }
        let mut sub = tiff.new_directory();
        for (entry, value) in source.into_iter().flat_map(IFD::value_iter) {
            if matches!(*entry, MAKER_NOTE | INTEROP_IFD) || (!carry.serials && SERIALS.contains(entry)) {
                continue;
            }
            sub.add_untyped_tag(*entry, value.clone());
        }

        if let (EXIF_IFD, Some(time)) = (tag, time) {
            sub.add_untyped_tag(0x9003, Value::from(exif_date(time.seconds).as_str()));
            if let Some(zone) = &time.zone {
                sub.add_untyped_tag(0x9011, Value::from(zone.as_str()));
            }
        }
        if sub.is_empty() {
            continue;
        }
        let offset = sub.build(tiff).ok()?;
        carried.push((tag, Value::Long(vec![offset])));
    }
    if let Some(position) = position.filter(|_| carry.location && !carried.iter().any(|(tag, _)| *tag == GPS_IFD)) {
        carried.push((GPS_IFD, Value::Long(vec![gps_directory(tiff, position)?])));
    }
    for (entry, value) in root.value_iter() {
        if KEEP.contains(entry) {
            carried.push((*entry, value.clone()));
        }
    }
    Some(carried)
}

fn gps_directory<W: std::io::Write + std::io::Seek>(
    tiff: &mut TiffWriter<W>,
    (latitude, longitude): (f64, f64),
) -> Option<u32> {
    use rawler::formats::tiff::Rational;
    let dms = |degrees: f64| {
        let degrees = degrees.abs();
        let minutes = degrees.fract() * 60.0;
        let seconds = minutes.fract() * 60.0;
        Value::Rational(vec![
            Rational::new(degrees.trunc() as u32, 1),
            Rational::new(minutes.trunc() as u32, 1),
            Rational::new((seconds * 10_000.0).round() as u32, 10_000),
        ])
    };
    let mut gps = tiff.new_directory();
    gps.add_untyped_tag(0x0000, Value::Byte(vec![2, 3, 0, 0]));
    gps.add_untyped_tag(0x0001, Value::from(if latitude < 0.0 { "S" } else { "N" }));
    gps.add_untyped_tag(0x0002, dms(latitude));
    gps.add_untyped_tag(0x0003, Value::from(if longitude < 0.0 { "W" } else { "E" }));
    gps.add_untyped_tag(0x0004, dms(longitude));
    gps.build(tiff).ok()
}

pub fn exif_block(source: &Path) -> Option<Vec<u8>> {
    use std::io::Read;

    const SCAN: u64 = 4 * 1024 * 1024;

    const LIMIT: usize = 65_535 + 2;

    let file = std::fs::File::open(source).ok()?;
    let mut head = Vec::new();
    file.take(SCAN).read_to_end(&mut head).ok()?;

    for start in 0..head.len().saturating_sub(16) {

        if head[start..start + 4] != [0xFF, 0xD8, 0xFF, 0xE1] {
            continue;
        }
        if head.get(start + 6..start + 12)? != b"Exif\0\0" {
            continue;
        }

        if !matches!(head.get(start + 12..start + 14), Some(b"II") | Some(b"MM")) {
            continue;
        }

        let at = start + 2;
        let length = u16::from_be_bytes([head[at + 2], head[at + 3]]) as usize;
        let segment = head.get(at..at + 2 + length)?;
        if segment.len() > LIMIT {
            return None;
        }

        let mut exif = segment.to_vec();
        tidy_exif(&mut exif);
        return Some(exif);
    }

    exif_from_tiff(source)
}

fn exif_from_tiff(source: &Path) -> Option<Vec<u8>> {
    let file = std::fs::File::open(source).ok()?;
    let mut reader = std::io::BufReader::new(file);
    let root = IFD::new_root_with_correction(&mut reader, 0, 0, 0, 10, &[EXIF_IFD, GPS_IFD]).ok()?;
    app1_with(Some(&root), Carry::ALL, Vec::new(), None, None)
}

fn exif_date(seconds: i64) -> String {
    let (year, month, day) = crate::import::civil(seconds);
    let time = seconds.rem_euclid(86_400);
    format!("{year:04}:{month:02}:{day:02} {:02}:{:02}:{:02}", time / 3600, time / 60 % 60, time % 60)
}

fn app1_with(
    root: Option<&IFD>,
    carry: Carry,
    own: Vec<(u16, Value)>,
    position: Option<(f64, f64)>,
    time: Option<&SetTime>,
) -> Option<Vec<u8>> {
    use std::io::Cursor;
    let mut buffer = Cursor::new(Vec::new());
    let mut tiff = TiffWriter::new(&mut buffer).ok()?;
    let carried = root.and_then(|root| carry_tags(root, &mut tiff, carry, position, time));
    if carried.is_none() && own.is_empty() {
        return None;
    }
    let turned = own.iter().any(|(tag, _)| *tag == ORIENTATION);
    let mut ifd0 = tiff.new_directory();
    for (tag, value) in carried.into_iter().flatten().chain(own) {
        ifd0.add_untyped_tag(tag, value);
    }

    if !turned {
        ifd0.add_untyped_tag(ORIENTATION, Value::Short(vec![1]));
    }
    tiff.build(ifd0).ok()?;

    let tiff = buffer.into_inner();
    let length = 2 + 6 + tiff.len();
    let size = u16::try_from(length).ok()?;

    let mut block = Vec::with_capacity(length + 2);
    block.extend_from_slice(&[0xFF, 0xE1]);
    block.extend_from_slice(&size.to_be_bytes());
    block.extend_from_slice(b"Exif\0\0");
    block.extend_from_slice(&tiff);
    Some(block)
}

fn tidy_exif(exif: &mut [u8]) {

    const TIFF: usize = 10;
    let Some(header) = exif.get(TIFF..TIFF + 8) else { return };
    let big = match &header[..2] {
        b"MM" => true,
        b"II" => false,
        _ => return,
    };
    let read_u16 = |bytes: &[u8]| {
        if big {
            u16::from_be_bytes([bytes[0], bytes[1]])
        } else {
            u16::from_le_bytes([bytes[0], bytes[1]])
        }
    };
    let read_u32 = |bytes: &[u8]| {
        let raw = [bytes[0], bytes[1], bytes[2], bytes[3]];
        if big {
            u32::from_be_bytes(raw)
        } else {
            u32::from_le_bytes(raw)
        }
    };

    let ifd0 = TIFF + read_u32(&header[4..8]) as usize;
    let Some(count) = exif.get(ifd0..ifd0 + 2).map(read_u16) else { return };
    let entries = ifd0 + 2;

    for index in 0..count as usize {
        let entry = entries + index * 12;
        let Some(bytes) = exif.get(entry..entry + 12) else { return };

        if read_u16(&bytes[..2]) == 0x0112 {
            let one = if big { [0, 1] } else { [1, 0] };
            exif[entry + 8..entry + 10].copy_from_slice(&one);
        }
    }

    let next = entries + count as usize * 12;
    if next + 4 <= exif.len() {
        exif[next..next + 4].copy_from_slice(&[0, 0, 0, 0]);
    }
}

pub fn restamped(jpeg: &[u8], settings: &ExportSettings, time: Option<&SetTime>) -> Option<Vec<u8>> {
    if jpeg.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let (mut kept, mut exif) = (vec![0xFF, 0xD8], None);
    let mut at = 2;
    loop {
        let &[0xFF, marker, high, low, ..] = jpeg.get(at..)? else { return None };
        if marker == 0xDA {
            break;
        }
        let end = at + 2 + u16::from_be_bytes([high, low]) as usize;
        let segment = jpeg.get(at..end)?;
        match marker {
            0xE1 if segment.get(4..10) == Some(&b"Exif\0\0"[..]) => exif = exif.or(Some(segment)),
            0xE1 => {}
            _ => kept.extend_from_slice(segment),
        }
        at = end;
    }
    kept.extend_from_slice(&jpeg[at..]);
    let root = exif.filter(|_| settings.metadata).and_then(|segment| {
        IFD::new_root_with_correction(
            &mut std::io::Cursor::new(segment.get(10..)?.to_vec()),
            0,
            0,
            0,
            10,
            &[EXIF_IFD, GPS_IFD],
        )
        .ok()
    });
    let turn =
        root.as_ref().and_then(|root| root.get_entry(ORIENTATION)).map(|entry| (ORIENTATION, entry.value.clone()));
    if let Some(block) = root
        .as_ref()
        .and_then(|root| app1_with(Some(root), Carry::of(settings), turn.into_iter().collect(), None, time))
    {
        kept = with_exif(kept, &block);
    }
    if let Some(description) = crate::xmp::description(settings, &Description::default(), None) {
        kept = crate::gainmap::with_segment(kept, &crate::xmp::segment(&description));
    }
    Some(kept)
}

pub(crate) fn upright_with_exif(jpeg: Vec<u8>, source: &Path) -> Vec<u8> {
    let block = exif_block(source).and_then(|block| {
        let mut reader = std::io::Cursor::new(block.get(10..)?.to_vec());
        let root = IFD::new_root_with_correction(&mut reader, 0, 0, 0, 10, &[EXIF_IFD, GPS_IFD]).ok()?;
        app1_with(Some(&root), Carry::ALL, Vec::new(), None, None)
    });
    match block {
        Some(block) => with_exif(jpeg, &block),
        None => jpeg,
    }
}

fn with_exif(jpeg: Vec<u8>, exif: &[u8]) -> Vec<u8> {
    if jpeg.len() < 2 || jpeg[..2] != [0xFF, 0xD8] {
        return jpeg;
    }
    let mut out = Vec::with_capacity(jpeg.len() + exif.len());
    out.extend_from_slice(&jpeg[..2]);
    out.extend_from_slice(exif);
    out.extend_from_slice(&jpeg[2..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_print_profile_applies_to_what_a_lab_takes() {
        let target = crate::print::Target { file: "Lab Lustre.icc".into(), perceptual: true };
        for (format, applies) in [
            (Format::Jpeg, true),
            (Format::Png, true),
            (Format::Tiff, true),
            (Format::Avif, false),
            (Format::Jxl, false),
            (Format::Dng, false),
        ] {
            let settings = ExportSettings {
                format,
                space: numa_core::space::ColourSpace::AdobeRgb,
                proof: Some(target.clone()),
                ..ExportSettings::default()
            };
            assert_eq!(settings.proof_applies().is_some(), applies, "{format:?}");
            if applies {
                assert_eq!(settings.written_space(), numa_core::space::ColourSpace::Srgb);
                assert!(settings.summary().ends_with("for Lab Lustre"), "{}", settings.summary());
            }
        }
        assert!(crate::print::bytes("../catalog.db").is_err(), "a setting names a profile, never a path");
    }

    #[test]
    fn an_avif_says_who_made_it_in_its_exif() {
        let settings = ExportSettings {
            format: Format::Avif,
            creator: "Sam".into(),
            copyright: "© 2026 Sam".into(),
            ..ExportSettings::default()
        };
        let about = Description {
            rating: 4,
            people: vec!["Alex".into()],
            albums: vec!["Beach best".into()],
            caption: Some("The tide going out.".into()),
            ..Description::default()
        };
        let block = described_exif(&settings, None, &about).expect("an EXIF block");
        let exif = ::exif::Reader::new().read_raw(block[10..].to_vec()).expect("a TIFF a reader can read");

        let text = |tag| match exif.get_field(tag, ::exif::In::PRIMARY).map(|field| &field.value) {
            Some(::exif::Value::Ascii(parts)) => String::from_utf8(parts.concat()).ok(),
            _ => None,
        };
        assert_eq!(text(::exif::Tag::Artist).as_deref(), Some("Sam"));
        assert_eq!(text(::exif::Tag::Copyright).as_deref(), Some("© 2026 Sam"));
        assert_eq!(text(::exif::Tag::ImageDescription).as_deref(), Some("The tide going out."));
        let rating = exif.fields().find(|field| field.tag.number() == 0x4746).expect("Rating");
        assert_eq!(rating.value.get_uint(0), Some(4));
        let keywords = exif.fields().find(|field| field.tag.number() == 0x9C9E).expect("XPKeywords");
        let ::exif::Value::Byte(bytes) = &keywords.value else { panic!("{:?}", keywords.value) };
        let units: Vec<u16> =
            bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        assert_eq!(String::from_utf16_lossy(&units), "Alex;Beach best\0");

        let bare = ExportSettings { keywords: false, ..ExportSettings::default() };
        assert!(described_exif(&bare, None, &about).is_none());
    }

    #[test]
    fn a_small_export_is_developed_small() {
        let frame = LinearImage::new(4000, 3000, vec![0.18; 4000 * 3000 * 3]);
        let settings = |edge| ExportSettings { size: Size::LongEdge(edge), ..ExportSettings::default() };
        let mut document = numa_core::document::Document::new("a.RAF".into());

        let (small, scale) = for_size(&document, Cow::Borrowed(&frame), &settings(1000));
        assert_eq!((small.width, small.height, scale), (2000, 1500, 0.5));
        let (whole, scale) = for_size(&document, Cow::Borrowed(&frame), &settings(1600));
        assert_eq!((whole.width, scale), (4000, 1.0), "0.8 of it is not worth a second resample");
        let (whole, _) = for_size(&document, Cow::Borrowed(&frame), &ExportSettings::default());
        assert_eq!(whole.width, 4000, "full size");

        document.set_crop([0.0, 0.0, 0.25, 0.25], 0.0);
        let (cropped, scale) = for_size(&document, Cow::Borrowed(&frame), &settings(1000));
        assert_eq!((cropped.width, scale), (4000, 1.0));
    }

    #[test]
    fn names_are_templated_and_never_collide() {
        let dir = std::env::temp_dir().join(format!("numa-export-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let source = Path::new("/photos/DSCF5591.RAF");
        let settings = ExportSettings::default();

        assert_eq!(render_name(&settings.template, source, 7, Format::Jpeg), "DSCF5591 - edited #007.jpg");

        assert_eq!(render_name(&settings.template, source, 7, Format::Png), "DSCF5591 - edited #007.png");

        let first = next_path(&dir, source, &settings).unwrap();
        assert_eq!(first.file_name().unwrap(), "DSCF5591 - edited #001.jpg");

        let image = RgbImage::from_pixel(4, 3, image::Rgb([10, 20, 30]));
        save(&image, &first, &settings, None).unwrap();

        let second = next_path(&dir, source, &settings).unwrap();
        assert_eq!(second.file_name().unwrap(), "DSCF5591 - edited #002.jpg");
        assert!(first.exists());

        let decoded = image::open(&first).unwrap();
        assert_eq!(decoded.width(), 4);
        assert_eq!(decoded.height(), 3);

        let plain = ExportSettings { template: "{stem}".into(), ..ExportSettings::default() };
        let named = next_path(&dir, source, &plain).unwrap();
        assert_eq!(named.file_name().unwrap(), "DSCF5591.jpg");
        save(&image, &named, &plain, None).unwrap();
        assert_eq!(next_path(&dir, source, &plain).unwrap().file_name().unwrap(), "DSCF5591 2.jpg");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_name_is_only_free_until_it_is_written() {
        let dir = std::env::temp_dir().join(format!("numa-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let settings = ExportSettings::default();
        let source = Path::new("DSCF0001.RAF");

        let first = next_path(&dir, source, &settings).unwrap();

        assert_eq!(next_path(&dir, source, &settings).unwrap(), first);

        let tiny = RgbImage::from_pixel(2, 2, image::Rgb([1, 2, 3]));
        save(&tiny, &first, &settings, None).unwrap();
        let second = next_path(&dir, source, &settings).unwrap();
        assert_ne!(second, first, "a written file has to take its name with it");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fitting_shrinks_and_never_enlarges() {
        let at = |edge: u32| ExportSettings { size: Size::LongEdge(edge), sharpen: false, ..Default::default() };
        let wide = RgbImage::from_pixel(400, 200, image::Rgb([1, 2, 3]));

        let small = fit(wide.clone(), &at(100));
        assert_eq!((small.width(), small.height()), (100, 50));

        let same = fit(wide.clone(), &at(4000));
        assert_eq!((same.width(), same.height()), (400, 200));
        assert_eq!(fit(wide, &ExportSettings::default()).width(), 400);

        let tall = RgbImage::from_pixel(200, 400, image::Rgb([1, 2, 3]));
        let small = fit(tall, &at(100));
        assert_eq!((small.width(), small.height()), (50, 100));
    }

    #[test]
    fn a_copy_goes_at_its_long_edge_and_never_larger() {
        let sized = |width, height, edge| {
            let frame = fit(RgbImage::new(width, height), &ExportSettings::copy(edge));
            (frame.width(), frame.height())
        };
        assert_eq!(sized(6000, 4000, 4096), (4096, 2731), "the size Numa Home's toast says");
        assert_eq!(sized(6000, 4000, 2048), (2048, 1365));
        assert_eq!(sized(4000, 6000, 1080), (720, 1080), "a portrait on its own long edge");
        assert_eq!(sized(1200, 800, 4096), (1200, 800), "a smaller photo at its own size");
        let settings = ExportSettings::copy(1080);
        assert!(!settings.format.is_deep() && !settings.hdr && settings.proof.is_none());
        assert_eq!(settings.written_space(), numa_core::space::ColourSpace::Srgb);
        assert_eq!((copy_edge(Some(2048)), copy_edge(Some(2000)), copy_edge(None)), (2048, 4096, 4096));
    }

    #[test]
    fn a_reduced_frame_comes_out_sharper_than_the_reduction_left_it() {

        let full =
            RgbImage::from_fn(
                400,
                80,
                |x, _| {
                    if x < 200 {
                        image::Rgb([20, 20, 20])
                    } else {
                        image::Rgb([220, 220, 220])
                    }
                },
            );

        let soft =
            fit(full.clone(), &ExportSettings { size: Size::LongEdge(100), sharpen: false, ..Default::default() });
        let crisp =
            fit(full.clone(), &ExportSettings { size: Size::LongEdge(100), sharpen: true, ..Default::default() });

        let step = |image: &RgbImage| image.get_pixel(51, 10)[0] as i32 - image.get_pixel(48, 10)[0] as i32;
        assert!(step(&crisp) > step(&soft), "sharpening did nothing: {} against {}", step(&crisp), step(&soft));

        let flat = RgbImage::from_pixel(400, 80, image::Rgb([128, 128, 128]));
        let out = fit(flat, &ExportSettings { size: Size::LongEdge(100), sharpen: true, ..Default::default() });
        assert!(out.pixels().all(|p| (p[0] as i32 - 128).abs() <= 1), "flat grey was not left alone");

        let untouched = fit(full.clone(), &ExportSettings::default());
        assert_eq!(untouched, full);
    }

    #[test]
    fn a_png_is_written_as_a_png() {
        let dir = std::env::temp_dir().join(format!("numa-export-png-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let settings = ExportSettings { format: Format::Png, ..Default::default() };
        let path = next_path(&dir, Path::new("/photos/DSCF1.RAF"), &settings).unwrap();
        assert_eq!(path.extension().unwrap(), "png");

        let image = RgbImage::from_pixel(5, 4, image::Rgb([200, 100, 50]));
        save(&image, &path, &settings, None).unwrap();

        let decoded = image::open(&path).unwrap().to_rgb8();
        assert_eq!(decoded.dimensions(), (5, 4));

        assert_eq!(decoded.get_pixel(2, 2), &image::Rgb([200, 100, 50]));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn tiny_exif() -> Vec<u8> {
        let mut exif: Vec<u8> = vec![0xFF, 0xE1, 0x00, 0x16];
        exif.extend_from_slice(b"Exif\0\0");
        exif.extend_from_slice(b"MM");
        exif.extend_from_slice(&[0x00, 0x2A]);
        exif.extend_from_slice(&8u32.to_be_bytes());
        exif.extend_from_slice(&0u16.to_be_bytes());
        exif.extend_from_slice(&0u32.to_be_bytes());
        exif
    }

    #[test]
    fn the_exif_block_is_found_wherever_it_sits() {
        let dir = std::env::temp_dir().join(format!("numa-exif-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut file: Vec<u8> = vec![0x42; 300];
        file.extend_from_slice(&[0xFF, 0xD8]);
        file.extend_from_slice(&tiny_exif());
        file.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02]);
        let path = dir.join("camera.raw");
        std::fs::write(&path, &file).unwrap();

        let found = exif_block(&path).expect("the block was not found");
        assert_eq!(&found[..2], &[0xFF, 0xE1]);
        assert_eq!(&found[4..10], b"Exif\0\0");
        assert_eq!(found.len(), tiny_exif().len());

        let mut liar: Vec<u8> = vec![0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x16];
        liar.extend_from_slice(b"Exif\0\0");
        liar.extend_from_slice(b"ZZ");
        liar.extend_from_slice(&[0u8; 32]);
        let path = dir.join("not-really.raw");
        std::fs::write(&path, &liar).unwrap();
        assert!(exif_block(&path).is_none(), "a bad TIFF header was accepted");

        let path = dir.join("bare.raw");
        std::fs::write(&path, vec![0u8; 5000]).unwrap();
        assert!(exif_block(&path).is_none());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    pub(super) fn pentax_raw(dir: &Path) -> PathBuf {
        use rawler::formats::tiff::writer::TiffWriter;
        use rawler::formats::tiff::Value;
        use std::io::Cursor;

        let mut buffer = Cursor::new(Vec::new());
        let mut tiff = TiffWriter::new(&mut buffer).unwrap();
        let mut exif = tiff.new_directory();
        exif.add_untyped_tag(0x829Du16, Value::Rational(vec![rawler::formats::tiff::Rational::new(14, 10)]));
        exif.add_untyped_tag(0x8827u16, Value::Short(vec![200]));
        exif.add_untyped_tag(0x927Cu16, Value::Byte(vec![7; 64]));
        exif.add_untyped_tag(0xA431u16, Value::Ascii(rawler::formats::tiff::TiffAscii::new("1234567")));
        exif.add_untyped_tag(0xA435u16, Value::Ascii(rawler::formats::tiff::TiffAscii::new("7654321")));
        let exif_offset = exif.build(&mut tiff).unwrap();

        let mut root = tiff.new_directory();
        root.add_untyped_tag(0x010Fu16, Value::Ascii(rawler::formats::tiff::TiffAscii::new("PENTAX")));
        root.add_untyped_tag(0x0110u16, Value::Ascii(rawler::formats::tiff::TiffAscii::new("K-1")));

        root.add_untyped_tag(0x0112u16, Value::Short(vec![8]));

        root.add_untyped_tag(0x0111u16, Value::Long(vec![900_000]));
        root.add_untyped_tag(0x8769u16, Value::Long(vec![exif_offset]));
        tiff.build(root).unwrap();

        let path = dir.join("camera.tif");
        std::fs::write(&path, buffer.into_inner()).unwrap();
        path
    }

    #[test]
    fn a_block_is_built_from_a_tiff_that_has_no_app1() {
        use rawler::formats::tiff::IFD;
        use std::io::Cursor;

        let dir = std::env::temp_dir().join(format!("numa-exif-build-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = pentax_raw(&dir);

        let block = exif_block(&path).expect("nothing was built");
        assert_eq!(&block[..2], &[0xFF, 0xE1]);
        assert_eq!(&block[4..10], b"Exif\0\0");

        let mut reader = Cursor::new(block[10..].to_vec());
        let read = IFD::new_root_with_correction(&mut reader, 0, 0, 0, 10, &[0x8769]).unwrap();
        let text = |tag: u16| read.get_entry_recursive(tag).map(|entry| format!("{:?}", entry.value));
        assert!(text(0x010F).unwrap().contains("PENTAX"), "the make did not survive");
        assert!(text(0x0110).unwrap().contains("K-1"));
        assert!(text(0x8827).unwrap().contains("200"), "the Exif directory did not survive");
        assert!(text(0x829D).is_some(), "the aperture did not survive");

        assert!(text(0x0112).unwrap().contains('1'), "the orientation was not reset");
        assert!(!text(0x0112).unwrap().contains('8'));
        assert!(text(0x927C).is_none(), "the MakerNote travelled and its offsets did not");
        assert!(text(0x0111).is_none(), "a pointer to image data travelled");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_tracks_place_travels_as_gps() {
        let dir = std::env::temp_dir().join("numa-exif-gps");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = pentax_raw(&dir);
        let settings = ExportSettings::default();
        let block = carried_exif(&settings, Some(&path), Some((35.0116, -135.5)), None).expect("a block");
        let exif = ::exif::Reader::new().read_raw(block[10..].to_vec()).unwrap();
        let field = |tag| exif.get_field(tag, ::exif::In::PRIMARY).map(|field| field.display_value().to_string());
        assert_eq!(field(::exif::Tag::GPSLatitudeRef).as_deref(), Some("N"));
        assert_eq!(field(::exif::Tag::GPSLongitudeRef).as_deref(), Some("W"));
        let ::exif::Value::Rational(latitude) =
            &exif.get_field(::exif::Tag::GPSLatitude, ::exif::In::PRIMARY).unwrap().value
        else {
            panic!()
        };
        let degrees = latitude[0].to_f64() + latitude[1].to_f64() / 60.0 + latitude[2].to_f64() / 3600.0;
        assert!((degrees - 35.0116).abs() < 1e-6, "{degrees}");
        assert!(field(::exif::Tag::Make).unwrap().contains("PENTAX"), "the camera's tags stay");
        let behind = ExportSettings { strip_location: true, ..ExportSettings::default() };
        let block = carried_exif(&behind, Some(&path), Some((35.0, 135.0)), None).expect("a block");
        let exif = ::exif::Reader::new().read_raw(block[10..].to_vec()).unwrap();
        assert!(exif.get_field(::exif::Tag::GPSLatitude, ::exif::In::PRIMARY).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_time_set_by_hand_is_the_exports() {
        let dir = std::env::temp_dir().join(format!("numa-exif-time-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = pentax_raw(&dir);
        let before = std::fs::read(&path).unwrap();
        let time = SetTime { seconds: 1_785_592_920, zone: Some("+09:00".into()) };
        let block = carried_exif(&ExportSettings::default(), Some(&path), None, Some(&time)).expect("a block");
        let exif = ::exif::Reader::new().read_raw(block[10..].to_vec()).unwrap();
        let field = |tag| exif.get_field(tag, ::exif::In::PRIMARY).map(|field| field.display_value().to_string());
        assert_eq!(field(::exif::Tag::DateTimeOriginal).as_deref(), Some("2026-08-01 14:02:00"));
        assert_eq!(field(::exif::Tag::OffsetTimeOriginal).as_deref(), Some("\"+09:00\""));
        assert!(field(::exif::Tag::Make).unwrap().contains("PENTAX"), "the camera's tags stay");
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn serials_stay_behind() {
        let dir = std::env::temp_dir().join(format!("numa-exif-serials-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = pentax_raw(&dir);
        let read = |settings: &ExportSettings| {
            let block = carried_exif(settings, Some(&path), None, None).expect("a block");
            ::exif::Reader::new().read_raw(block[10..].to_vec()).unwrap()
        };
        let kept = read(&ExportSettings::default());
        assert!(kept.get_field(::exif::Tag::BodySerialNumber, ::exif::In::PRIMARY).is_some());
        let gone = read(&ExportSettings { strip_serials: true, ..ExportSettings::default() });
        assert!(gone.get_field(::exif::Tag::BodySerialNumber, ::exif::In::PRIMARY).is_none());
        assert!(gone.get_field(::exif::Tag::LensSerialNumber, ::exif::In::PRIMARY).is_none());
        assert!(
            gone.get_field(::exif::Tag::PhotographicSensitivity, ::exif::In::PRIMARY).is_some(),
            "the rest travels"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_camera_jpeg_is_restamped() {
        use rawler::formats::tiff::{Rational, TiffAscii};
        let mut buffer = std::io::Cursor::new(Vec::new());
        let mut tiff = TiffWriter::new(&mut buffer).unwrap();
        let mut exif = tiff.new_directory();
        exif.add_untyped_tag(0xA431u16, Value::Ascii(TiffAscii::new("1234567")));
        let exif_offset = exif.build(&mut tiff).unwrap();
        let mut gps = tiff.new_directory();
        gps.add_untyped_tag(0x0001u16, Value::Ascii(TiffAscii::new("N")));
        gps.add_untyped_tag(0x0002u16, Value::Rational(vec![Rational::new(35, 1); 3]));
        let gps_offset = gps.build(&mut tiff).unwrap();
        let mut root = tiff.new_directory();
        root.add_untyped_tag(0x010Fu16, Value::Ascii(TiffAscii::new("FUJIFILM")));
        root.add_untyped_tag(ORIENTATION, Value::Short(vec![6]));
        root.add_untyped_tag(EXIF_IFD, Value::Long(vec![exif_offset]));
        root.add_untyped_tag(GPS_IFD, Value::Long(vec![gps_offset]));
        tiff.build(root).unwrap();
        let tiff = buffer.into_inner();
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        jpeg.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
        jpeg.extend_from_slice(b"Exif\0\0");
        jpeg.extend_from_slice(&tiff);
        let scan = [0xFF, 0xDA, 0x00, 0x02, 1, 2, 3, 0xFF, 0xD9];
        jpeg.extend_from_slice(&scan);

        let home = ExportSettings { strip_location: true, strip_serials: true, ..ExportSettings::default() };
        let out = restamped(&jpeg, &home, None).expect("a JPEG");
        assert!(out.ends_with(&scan), "the pixels stay as they were");
        let found = out.windows(6).position(|bytes| bytes == b"Exif\0\0").expect("EXIF");
        let read = ::exif::Reader::new().read_raw(out[found + 6..].to_vec()).unwrap();
        let field = |tag| read.get_field(tag, ::exif::In::PRIMARY);
        assert!(field(::exif::Tag::GPSLatitude).is_none() && field(::exif::Tag::BodySerialNumber).is_none());
        assert_eq!(
            field(::exif::Tag::Orientation).and_then(|field| field.value.get_uint(0)),
            Some(6),
            "the camera's turn stays"
        );
        assert!(String::from_utf8_lossy(&out).contains("DMI-PROHIBITED-AIMLTRAINING"));
    }

    #[test]
    fn exif_is_spliced_in_after_the_start_marker() {
        let jpeg = vec![0xFF, 0xD8, 0xFF, 0xDB, 0x00, 0x02];
        let exif = vec![0xFF, 0xE1, 0x00, 0x08, b'E', b'x', b'i', b'f', 0, 0];
        let out = with_exif(jpeg.clone(), &exif);

        assert_eq!(&out[..2], &[0xFF, 0xD8], "the start marker has to stay first");
        assert_eq!(&out[2..12], &exif[..]);
        assert_eq!(&out[12..], &jpeg[2..]);

        assert_eq!(with_exif(vec![1, 2, 3], &exif), vec![1, 2, 3]);
    }

    #[test]
    fn the_copied_orientation_is_reset_and_the_thumbnail_cut_loose() {

        let mut exif: Vec<u8> = vec![0xFF, 0xE1, 0x00, 0x00];
        exif.extend_from_slice(b"Exif\0\0");
        exif.extend_from_slice(b"MM");
        exif.extend_from_slice(&[0x00, 0x2A]);
        exif.extend_from_slice(&8u32.to_be_bytes());
        exif.extend_from_slice(&1u16.to_be_bytes());
        exif.extend_from_slice(&0x0112u16.to_be_bytes());
        exif.extend_from_slice(&3u16.to_be_bytes());
        exif.extend_from_slice(&1u32.to_be_bytes());
        exif.extend_from_slice(&[0x00, 0x06, 0x00, 0x00]);
        exif.extend_from_slice(&64u32.to_be_bytes());

        let orientation = 10 + 8 + 2 + 8;
        let next = orientation + 4;
        assert_eq!(exif[orientation..orientation + 2], [0x00, 0x06]);

        tidy_exif(&mut exif);
        assert_eq!(exif[orientation..orientation + 2], [0x00, 0x01], "still rotated");
        assert_eq!(exif[next..next + 4], [0, 0, 0, 0], "the thumbnail is still pointed at");
    }

    #[test]
    fn a_tiff_is_sixteen_bits_tagged_and_carries_the_camera() {
        use rawler::formats::tiff::IFD;

        let dir = std::env::temp_dir().join(format!("numa-tiff-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let raw = pentax_raw(&dir);

        let frame =
            Frame::<u16>::from_fn(7, 150, |x, y| image::Rgb([x as u16 * 9000, y as u16 * 200, 65535 - x as u16]));
        let settings = ExportSettings {
            format: Format::Tiff,
            space: numa_core::space::ColourSpace::DisplayP3,
            ..Default::default()
        };
        let out = dir.join("out.tif");
        write(&Developed::Sixteen(frame.clone()), &out, &settings, Some(&raw), &Description::default()).unwrap();

        let mut file = std::io::BufReader::new(std::fs::File::open(&out).unwrap());
        let read = IFD::new_root_with_correction(&mut file, 0, 0, 0, 10, &[EXIF_IFD]).unwrap();
        let value = |tag: u16| read.get_entry_recursive(tag).map(|entry| entry.value.clone());
        let longs = |tag: u16| match value(tag) {
            Some(Value::Long(values)) => values,
            Some(Value::Short(values)) => values.into_iter().map(u32::from).collect(),
            other => panic!("tag {tag:#06x}: {other:?}"),
        };
        assert_eq!(longs(0x0100), [7]);
        assert_eq!(longs(0x0101), [150]);
        assert_eq!(longs(0x0102), [16, 16, 16], "not sixteen bits a channel");
        assert_eq!(longs(0x0112), [1], "the rotation is in the pixels, not the tag");
        match value(0x8773) {
            Some(Value::Undefined(icc)) => assert_eq!(icc, crate::icc::profile(settings.space), "not tagged with P3"),
            other => panic!("no ICC profile: {other:?}"),
        }
        assert!(format!("{:?}", value(0x010F)).contains("PENTAX"), "the make did not travel");
        assert_eq!(longs(0x8827), [200], "the Exif directory did not travel");
        assert!(value(0x927C).is_none(), "the MakerNote travelled and its offsets did not");

        let bytes = std::fs::read(&out).unwrap();
        let little = &bytes[..2] == b"II";
        let mut samples: Vec<u16> = Vec::new();
        for (at, count) in longs(0x0111).into_iter().zip(longs(0x0117)) {
            let strip = &bytes[at as usize..(at + count) as usize];
            let mut plain = Vec::new();
            std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(strip), &mut plain).unwrap();
            samples.extend(plain.as_chunks::<2>().0.iter().map(|pair| match little {
                true => u16::from_le_bytes([pair[0], pair[1]]),
                false => u16::from_be_bytes([pair[0], pair[1]]),
            }));
        }
        assert_eq!(longs(0x0111).len(), 3, "150 rows are three strips of 64");
        assert_eq!(longs(0x013D), [2], "the differences are written without saying so");

        for line in samples.chunks_mut(7 * 3) {
            for at in 3..line.len() {
                line[at] = line[at].wrapping_add(line[at - 3]);
            }
        }
        assert_eq!(samples, frame.into_raw(), "the pixels read back are not the frame's");

        let bare = dir.join("bare.tif");
        write(
            &Developed::Sixteen(Frame::<u16>::new(2, 2)),
            &bare,
            &ExportSettings { metadata: false, ..settings },
            Some(&raw),
            &Description::default(),
        )
        .unwrap();
        let mut file = std::io::BufReader::new(std::fs::File::open(&bare).unwrap());
        let read = IFD::new_root_with_correction(&mut file, 0, 0, 0, 10, &[EXIF_IFD]).unwrap();
        assert!(read.get_entry_recursive(0x010Fu16).is_none(), "metadata off, and the make went anyway");

        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod watermark_tests {
    use super::*;

    fn set(text: &str, size: f64) -> Option<(Vec<u8>, i64, i64)> {
        let (width, height) = ((size * text.len() as f64 * 0.6) as i64, size as i64);
        Some(([255u8, 255, 255, 180].repeat((width * height) as usize), width, height))
    }

    #[test]
    fn the_mark_goes_in_its_corner() {
        let blank = || Developed::Eight(image::RgbImage::from_pixel(400, 300, image::Rgb([20, 20, 20])));
        let mark = Watermark { on: true, text: "© Numa".into(), corner: Corner::BottomRight, size: 60 };
        let mut frame = blank();
        stamp(&mut frame, &mark, "", set);
        let Developed::Eight(image) = frame else { unreachable!() };
        let lit = |x0: u32, y0: u32| {
            (x0..x0 + 200)
                .flat_map(|x| (y0..y0 + 150).map(move |y| (x, y)))
                .filter(|&(x, y)| image.get_pixel(x, y)[0] > 60)
                .count()
        };
        assert!(lit(200, 150) > 100, "no text in the bottom right");
        assert_eq!(lit(0, 0), 0, "text outside its corner");

        let mut untouched = blank();
        stamp(&mut untouched, &Watermark { text: String::new(), ..mark }, "", set);
        let Developed::Eight(image) = untouched else { unreachable!() };
        assert!(image.pixels().all(|pixel| pixel[0] == 20));
    }
}

#[cfg(test)]
mod print_tests {
    use super::*;
    use crate::print::{Paper, PrintSize, Strength};
    use rawler::formats::tiff::Rational;

    fn print(paper: Paper, strength: Strength, ppi: u16) -> ExportSettings {

        let size = PrintSize { paper, strength, ..PrintSize::of(crate::print::papers(false)[4], ppi) };
        ExportSettings { size: Size::Print(size), ..Default::default() }
    }

    fn edge() -> Frame<u16> {
        Frame::<u16>::from_fn(64, 8, |x, _| if x < 32 { image::Rgb([16000; 3]) } else { image::Rgb([40000; 3]) })
    }

    fn sharpened(settings: &ExportSettings) -> Frame<u16> {
        let mut frame = edge();
        sharpen_for_print(&mut frame, settings);
        frame
    }

    fn overshoot(frame: &Frame<u16>) -> i32 {
        (32..64).map(|x| frame.get_pixel(x, 4)[0] as i32).max().unwrap() - 40000
    }

    fn halo(frame: &Frame<u16>) -> usize {
        let plain = edge();
        (0..64).filter(|&x| (frame.get_pixel(x, 4)[0] as i32 - plain.get_pixel(x, 4)[0] as i32).abs() > 64).count()
    }

    #[test]
    fn each_paper_and_strength_sharpens_in_order() {
        assert_eq!(sharpened(&print(Paper::None, Strength::High, 300)), edge(), "None sharpened");
        for paper in [Paper::Matte, Paper::Glossy] {
            let amounts: Vec<i32> =
                Strength::ALL.iter().map(|&strength| overshoot(&sharpened(&print(paper, strength, 300)))).collect();
            assert!(amounts[0] > 0, "{paper:?} Low did nothing: {amounts:?}");
            assert!(amounts[0] < amounts[1] && amounts[1] < amounts[2], "{paper:?}: {amounts:?}");
        }
        for strength in Strength::ALL {
            let (matte, glossy) = (
                overshoot(&sharpened(&print(Paper::Matte, strength, 300))),
                overshoot(&sharpened(&print(Paper::Glossy, strength, 300))),
            );
            assert!(matte > glossy, "{strength:?}: matte {matte}, glossy {glossy}");
        }
        let mut flat = Frame::<u16>::from_pixel(64, 8, image::Rgb([30000; 3]));
        sharpen_for_print(&mut flat, &print(Paper::Matte, Strength::High, 300));
        assert!(flat.pixels().all(|p| (p[0] as i32 - 30000).abs() <= 2), "a flat field changed");
    }

    #[test]
    fn the_radius_follows_the_ppi() {
        let (low, high) = (
            halo(&sharpened(&print(Paper::Glossy, Strength::Standard, 240))),
            halo(&sharpened(&print(Paper::Glossy, Strength::Standard, 360))),
        );
        assert!(high > low, "240 ppi: {low} columns, 360 ppi: {high}");
    }

    #[test]
    fn a_print_is_sharpened_once() {
        let full = RgbImage::from_fn(400, 80, |x, _| if x < 200 { image::Rgb([20; 3]) } else { image::Rgb([220; 3]) });

        let small = PrintSize::of(crate::print::papers(false)[0], 240);
        let big = image::imageops::resize(&full, 2000, 400, image::imageops::FilterType::Nearest);
        let plain =
            fit(big.clone(), &ExportSettings { size: Size::Print(small), sharpen: false, ..Default::default() });
        let asked = fit(big, &ExportSettings { size: Size::Print(small), sharpen: true, ..Default::default() });
        assert_eq!(plain, asked, "the resize sharpening ran on a print");
    }

    fn ppi_of(value: Option<Value>) -> Option<u32> {
        match value? {
            Value::Rational(values) => values.first().map(|r: &Rational| r.n / r.d.max(1)),
            _ => None,
        }
    }

    #[test]
    fn the_ppi_goes_into_the_file() {
        let dir = std::env::temp_dir().join(format!("numa-print-ppi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let raw = super::tests::pentax_raw(&dir);
        let settings = print(Paper::None, Strength::Standard, 360);

        let jpeg = dir.join("print.jpg");
        write(&Developed::Eight(RgbImage::new(8, 8)), &jpeg, &settings, Some(&raw), &Description::default()).unwrap();
        let bytes = std::fs::read(&jpeg).unwrap();
        let jfif = bytes.windows(5).position(|w| w == b"JFIF\0").expect("a JFIF segment");
        assert_eq!(bytes[jfif + 7], 1, "density in dots per inch");
        assert_eq!(u16::from_be_bytes([bytes[jfif + 8], bytes[jfif + 9]]), 360);
        let exif = bytes.windows(6).position(|w| w == b"Exif\0\0").expect("an Exif block") + 6;
        let mut reader = std::io::Cursor::new(bytes[exif..].to_vec());
        let read = IFD::new_root_with_correction(&mut reader, 0, 0, 0, 10, &[EXIF_IFD]).unwrap();
        assert_eq!(ppi_of(read.get_entry(0x011Au16).map(|e| e.value.clone())), Some(360), "Exif XResolution");
        assert_eq!(ppi_of(read.get_entry(0x011Bu16).map(|e| e.value.clone())), Some(360), "Exif YResolution");
        assert!(
            format!("{:?}", read.get_entry_recursive(0x010Fu16).map(|e| e.value.clone())).contains("PENTAX"),
            "the camera's data went"
        );

        let plain = dir.join("plain.jpg");
        write(
            &Developed::Eight(RgbImage::new(8, 8)),
            &plain,
            &ExportSettings::default(),
            Some(&raw),
            &Description::default(),
        )
        .unwrap();
        let bytes = std::fs::read(&plain).unwrap();
        let jfif = bytes.windows(5).position(|w| w == b"JFIF\0").unwrap();
        assert_eq!(bytes[jfif + 7], 0, "a screen's export says no density");

        let tiff = dir.join("print.tif");
        write(
            &Developed::Sixteen(Frame::<u16>::new(4, 4)),
            &tiff,
            &ExportSettings { format: Format::Tiff, ..settings },
            Some(&raw),
            &Description::default(),
        )
        .unwrap();
        let mut file = std::io::BufReader::new(std::fs::File::open(&tiff).unwrap());
        let read = IFD::new_root_with_correction(&mut file, 0, 0, 0, 10, &[EXIF_IFD]).unwrap();
        assert_eq!(ppi_of(read.get_entry(0x011Au16).map(|e| e.value.clone())), Some(360));
        assert!(
            matches!(read.get_entry(0x0128u16).map(|e| e.value.clone()), Some(Value::Short(unit)) if unit == [2]),
            "inches"
        );

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
