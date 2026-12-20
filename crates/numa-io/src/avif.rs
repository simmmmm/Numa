use libavif_sys as avif;
use numa_core::space::ColourSpace;

pub fn space_for(asked: ColourSpace) -> ColourSpace {
    match asked {
        ColourSpace::Srgb => ColourSpace::Srgb,
        _ => ColourSpace::DisplayP3,
    }
}

const SPEED: i32 = 6;

pub fn encode(
    pixels: &[u16],
    width: u32,
    height: u32,
    space: ColourSpace,
    quality: u8,
    exif: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    assert_eq!(pixels.len(), width as usize * height as usize * 3, "three channels a pixel");
    let failed = |what: &str, result: avif::avifResult| -> Result<(), String> {
        match result {
            avif::AVIF_RESULT_OK => Ok(()),
            code => Err(format!(
                "AVIF {what}: {}",
                unsafe { std::ffi::CStr::from_ptr(avif::avifResultToString(code)) }.to_string_lossy()
            )),
        }
    };

    unsafe {
        let image = avif::avifImageCreate(width, height, 10, avif::AVIF_PIXEL_FORMAT_YUV444);
        if image.is_null() {
            return Err("AVIF: no memory for the frame".into());
        }
        let encoder = avif::avifEncoderCreate();
        if encoder.is_null() {
            avif::avifImageDestroy(image);
            return Err("AVIF: no encoder".into());
        }
        let written = (|| {
            (*image).colorPrimaries = match space_for(space) {
                ColourSpace::DisplayP3 => avif::AVIF_COLOR_PRIMARIES_SMPTE432 as _,
                _ => avif::AVIF_COLOR_PRIMARIES_BT709 as _,
            };
            (*image).transferCharacteristics = avif::AVIF_TRANSFER_CHARACTERISTICS_SRGB as _;
            (*image).matrixCoefficients = avif::AVIF_MATRIX_COEFFICIENTS_BT709 as _;
            (*image).yuvRange = avif::AVIF_RANGE_FULL;
            let mut rgb: avif::avifRGBImage = std::mem::zeroed();
            avif::avifRGBImageSetDefaults(&mut rgb, image);
            rgb.depth = 16;
            rgb.format = avif::AVIF_RGB_FORMAT_RGB;
            rgb.pixels = pixels.as_ptr() as *mut u8;
            rgb.rowBytes = width * 6;
            failed("colour", avif::avifImageRGBToYUV(image, &rgb))?;
            if let Some(exif) = exif {
                failed("EXIF", avif::avifImageSetMetadataExif(image, exif.as_ptr(), exif.len()))?;
            }

            let quantizer = (i32::from(quantizer(quality as f32)) + 2) / 4;
            (*encoder).codecChoice = avif::AVIF_CODEC_CHOICE_AOM;
            (*encoder).maxThreads = rayon::current_num_threads() as i32;
            (*encoder).speed = SPEED;
            (*encoder).minQuantizer = quantizer.min(63);
            (*encoder).maxQuantizer = quantizer.min(63);
            (*encoder).autoTiling = avif::AVIF_TRUE as _;
            let mut output: avif::avifRWData = std::mem::zeroed();
            failed("encode", avif::avifEncoderWrite(encoder, image, &mut output))?;
            let file = std::slice::from_raw_parts(output.data, output.size).to_vec();
            avif::avifRWDataFree(&mut output);
            Ok(file)
        })();
        avif::avifEncoderDestroy(encoder);
        avif::avifImageDestroy(image);
        written
    }
}

fn quantizer(quality: f32) -> u8 {
    let q = quality.clamp(1.0, 100.0) / 100.0;
    let x = if q >= 0.82 {
        (1.0 - q) * 2.6
    } else if q > 0.25 {
        q.mul_add(-0.5, 1.0 - 0.125)
    } else {
        1.0 - q
    };
    (x * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_an_avif_in_its_own_primaries() {
        let (width, height) = (64u32, 48u32);
        let pixels: Vec<u16> = (0..width * height * 3).map(|i| ((i * 97) % 65536) as u16).collect();
        let file = encode(&pixels, width, height, ColourSpace::DisplayP3, 80, None).unwrap();
        assert_eq!(&file[4..12], b"ftypavif");
        let colr = file.windows(8).position(|window| window == b"colrnclx").expect("a colour box");

        assert_eq!(&file[colr + 8..colr + 14], &[0, 12, 0, 13, 0, 1]);
        let srgb = encode(&pixels, width, height, ColourSpace::AdobeRgb, 80, None).unwrap();
        let colr = srgb.windows(8).position(|window| window == b"colrnclx").unwrap();
        assert_eq!(&srgb[colr + 8..colr + 10], &[0, 12], "Adobe RGB has no code; it is written as P3");
    }
}
