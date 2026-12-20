use std::io::Cursor;
use std::path::Path;

use image::{DynamicImage, RgbImage};
use numa_core::image::LinearImage;
use rawler::cfa::CFALayout;
use rawler::decoders::{Orientation, RawDecodeParams, WellKnownIFD};
use rawler::dng::writer::DngWriter;
use rawler::dng::{CompressionParams, CropMode, DngCompression, DngPhotometricConversion, DNG_VERSION_V1_4};
use rawler::rawimage::RawPhotometricInterpretation;
use rawler::rawsource::RawSource;

pub fn write(source: &Path, path: &Path, preview: &RgbImage, xmp: &str) -> Result<(), String> {
    let fail = |err: String| format!("{}: {}", path.display(), err);
    if !crate::raw::is_raw(source) {
        return Err(fail("a DNG is made from a raw file".to_string()));
    }
    let rawfile = RawSource::new(source).map_err(|err| fail(err.to_string()))?;
    let decoder = rawler::get_decoder(&rawfile).map_err(say(path))?;
    let params = RawDecodeParams { image_index: 0, ..Default::default() };
    let rawimage = decoder
        .raw_image(&rawfile, &params, false)
        .map_err(|err| fail(crate::raw::high_efficiency::explained(source, err)))?;

    if matches!(&rawimage.photometric, RawPhotometricInterpretation::Cfa(config) if config.layout != CFALayout::Rectangular)
    {
        return Err(fail("this camera's sensor layout cannot go into a DNG".to_string()));
    }
    let metadata = decoder.raw_metadata(&rawfile, &params).map_err(say(path))?;

    let mut out = Cursor::new(Vec::new());
    let mut dng = DngWriter::new(&mut out, DNG_VERSION_V1_4).map_err(say(path))?;
    let mut raw = dng.subframe(0);
    raw.raw_image(
        &rawimage,
        CropMode::Best,
        DngCompression::Lossless,
        DngPhotometricConversion::Original,
        &CompressionParams::default(),
    )
    .map_err(say(path))?;
    if let Some(tags) = decoder.ifd(&rawfile, &params, WellKnownIFD::VirtualDngRawTags).map_err(say(path))? {
        raw.ifd_mut().copy(tags.value_iter());
    }
    raw.finalize().map_err(say(path))?;

    let preview =
        DynamicImage::ImageRgb8(as_the_sensor_lay(preview, rawimage.orientation.unwrap_or(Orientation::Normal)));
    let mut frame = dng.subframe(1);
    frame.preview(&preview, 0.85, None).map_err(say(path))?;
    frame.finalize().map_err(say(path))?;
    dng.thumbnail(&preview, None).map_err(say(path))?;

    dng.load_base_tags(&rawimage).map_err(say(path))?;
    dng.load_metadata(&metadata).map_err(say(path))?;
    if let Some(orientation) = rawimage.orientation {
        dng.root_ifd_mut().add_tag(rawler::tags::ExifTag::Orientation, orientation.to_u16());
    }
    if let Some(tags) = decoder.ifd(&rawfile, &params, WellKnownIFD::VirtualDngRootTags).map_err(say(path))? {
        dng.root_ifd_mut().copy(tags.value_iter());
    }
    dng.xpacket(xmp.as_bytes()).map_err(say(path))?;
    dng.root_ifd_mut().add_tag(rawler::tags::TiffCommonTag::Software, "Numa");
    dng.close().map_err(say(path))?;

    std::fs::write(path, out.into_inner()).map_err(|err| fail(err.to_string()))
}

pub fn write_linear(
    frame: &Path,
    merged: &LinearImage,
    path: &Path,
    preview: &RgbImage,
    xmp: &str,
) -> Result<(), String> {
    let fail = |err: &str| format!("{}: {err}", path.display());
    let profile = merged.profile.as_ref().ok_or_else(|| fail("a linear DNG is made from raw frames in colour"))?;
    let rawfile = RawSource::new(frame).map_err(|err| fail(&err.to_string()))?;
    let decoder = rawler::get_decoder(&rawfile).map_err(say(path))?;
    let params = RawDecodeParams { image_index: 0, ..Default::default() };

    let mut rawimage = decoder.raw_image(&rawfile, &params, true).map_err(say(path))?;
    if rawimage.color_planes() != 3 {
        return Err(fail("this camera's colours cannot go into a linear DNG"));
    }
    let mut metadata = decoder.raw_metadata(&rawfile, &params).map_err(say(path))?;
    metadata.lens = None;
    metadata.exif.lens_make = None;
    metadata.exif.lens_model = None;
    metadata.exif.lens_spec = None;
    metadata.exif.orientation = None;

    metadata.unique_image_id = None;
    as_linear(&mut rawimage, merged, profile.as_shot);

    let written = (|| {
        let mut out = std::io::BufWriter::new(std::fs::File::create(path).map_err(|err| err.to_string())?);
        let mut dng = DngWriter::new(&mut out, DNG_VERSION_V1_4).map_err(say(path))?;
        let mut raw = dng.subframe(0);
        raw.raw_image(
            &rawimage,
            CropMode::None,
            DngCompression::Deflate,
            DngPhotometricConversion::Original,
            &CompressionParams::default(),
        )
        .map_err(say(path))?;
        raw.finalize().map_err(say(path))?;
        let preview = DynamicImage::ImageRgb8(preview.clone());
        let mut shown = dng.subframe(1);
        shown.preview(&preview, 0.85, None).map_err(say(path))?;
        shown.finalize().map_err(say(path))?;
        dng.thumbnail(&preview, None).map_err(say(path))?;
        dng.load_base_tags(&rawimage).map_err(say(path))?;
        dng.load_metadata(&metadata).map_err(say(path))?;
        dng.root_ifd_mut().add_tag(rawler::tags::ExifTag::Orientation, Orientation::Normal.to_u16());
        dng.xpacket(xmp.as_bytes()).map_err(say(path))?;
        dng.root_ifd_mut().add_tag(rawler::tags::TiffCommonTag::Software, "Numa");
        dng.close().map_err(say(path))?;
        std::io::Write::flush(&mut out).map_err(|err| err.to_string())
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(path);
    }
    written.map_err(|err| fail(&err))
}

fn as_linear(rawimage: &mut rawler::RawImage, merged: &LinearImage, as_shot: [f32; 3]) {
    use rawler::formats::tiff::SRational;
    use rawler::imgop::blacklevel::BlackLevel;
    use rawler::rawimage::{RawImageData, WhiteLevel};

    let brightest =
        merged.data.iter().fold(merged.clip.unwrap_or(0.0), |high, value| high.max(*value)).max(f32::MIN_POSITIVE);
    rawimage.data = RawImageData::Float(merged.data.iter().map(|value| (value / brightest).max(0.0)).collect());
    rawimage.width = merged.width as usize;
    rawimage.height = merged.height as usize;
    rawimage.cpp = 3;
    rawimage.bps = 16;
    rawimage.photometric = RawPhotometricInterpretation::LinearRaw;
    rawimage.whitelevel = WhiteLevel::new(vec![1; 3]);
    rawimage.blacklevel = BlackLevel::new(&[0_u32, 0, 0], 1, 1, 3);
    rawimage.wb_coeffs = [as_shot[0], as_shot[1], as_shot[2], f32::NAN];
    let lift = (brightest / crate::raw::BASELINE_EV.exp2()).log2();
    rawimage.baseline_exposure = Some(SRational::new_f32(lift, 10_000));
    rawimage.orientation = Some(Orientation::Normal);
    rawimage.scaled_from_integer = false;
    rawimage.long_integer = false;
    rawimage.active_area = None;
    rawimage.crop_area = None;
    rawimage.default_crop = None;
    rawimage.default_user_crop = None;
    rawimage.blackareas.clear();
    rawimage.linearization_table = None;
    rawimage.dng_opcodes_1 = None;
    rawimage.dng_opcodes_2 = None;
    rawimage.dng_opcodes_3 = None;
    rawimage.gain_table_map = None;
    rawimage.transparency_mask = None;
    rawimage.semantic_masks.clear();
    rawimage.dng_tags.clear();
}

fn say<E: std::fmt::Display>(path: &Path) -> impl Fn(E) -> String + '_ {
    move |err| format!("{}: {err}", path.display())
}

fn as_the_sensor_lay(image: &RgbImage, orientation: Orientation) -> RgbImage {
    use image::imageops::{flip_horizontal, flip_vertical, rotate180, rotate270, rotate90};
    match orientation {
        Orientation::HorizontalFlip => flip_horizontal(image),
        Orientation::Rotate180 => rotate180(image),
        Orientation::VerticalFlip => flip_vertical(image),

        Orientation::Transpose => rotate270(&flip_horizontal(image)),
        Orientation::Rotate90 => rotate270(image),
        Orientation::Transverse => rotate90(&flip_horizontal(image)),
        Orientation::Rotate270 => rotate90(image),
        Orientation::Normal => image.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_is_turned_back_to_the_sensor() {
        let upright = RgbImage::from_fn(3, 2, |x, y| image::Rgb([x as u8, y as u8, 0]));
        let laid = as_the_sensor_lay(&upright, Orientation::Rotate90);
        assert_eq!(laid.dimensions(), (2, 3));
        assert_eq!(image::imageops::rotate90(&laid), upright);
        assert_eq!(image::imageops::rotate270(&as_the_sensor_lay(&upright, Orientation::Rotate270)), upright);
        let transposed = as_the_sensor_lay(&upright, Orientation::Transpose);
        assert_eq!(transposed.get_pixel(1, 2), upright.get_pixel(2, 1), "a mirror across the diagonal");
    }
}
