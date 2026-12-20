pub const LIMIT: [f32; 3] = [1.147, 1.264, 1.312];

pub const THRESHOLD: [f32; 3] = [0.815, 0.803, 0.880];

pub const POWER: f32 = 1.2;

pub const SCALE: [f32; 3] = [0.327_301_88, 0.285_938_03, 0.146_821_46];

pub fn compress(rgb: [f32; 3]) -> [f32; 3] {
    let achromatic = rgb[0].max(rgb[1]).max(rgb[2]);
    if achromatic <= 0.0 {
        return rgb;
    }
    let mut out = rgb;
    for channel in 0..3 {
        let distance = (achromatic - rgb[channel]) / achromatic;
        let threshold = THRESHOLD[channel];
        if distance < threshold {
            continue;
        }
        let scale = SCALE[channel];
        let normalised = (distance - threshold) / scale;
        let compressed = threshold + scale * normalised / (1.0 + normalised.powf(POWER)).powf(1.0 / POWER);
        out[channel] = achromatic - compressed * achromatic;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_match_the_formula() {
        for channel in 0..3 {
            let (limit, threshold) = (LIMIT[channel] as f64, THRESHOLD[channel] as f64);
            let power = POWER as f64;
            let scale =
                (limit - threshold) / (((1.0 - threshold) / (limit - threshold)).powf(-power) - 1.0).powf(1.0 / power);
            assert!((scale - SCALE[channel] as f64).abs() < 1e-6, "channel {channel}: {scale}");
        }
    }

    #[test]
    fn inside_stays_to_the_bit() {
        for rgb in [
            [0.18, 0.18, 0.18],
            [0.9, 0.5, 0.2],
            [0.21, 0.6, 0.95],
            [1e-4, 2e-4, 1.2e-4],
            [0.0, 0.0, 0.0],
            [-0.1, -0.2, -0.05],
        ] {
            assert_eq!(compress(rgb).map(f32::to_bits), rgb.map(f32::to_bits), "{rgb:?}");
        }
    }

    #[test]
    fn the_edge_lands_on_zero_and_order_is_kept() {
        for channel in 0..3 {
            let mut rgb = [1.0; 3];
            rgb[channel] = 1.0 - LIMIT[channel];
            assert!(compress(rgb)[channel].abs() < 1e-5, "{channel}: {:?}", compress(rgb));
        }
        let mut previous = f32::MAX;
        for step in 0..=40 {
            let red = 0.3 - step as f32 * 0.01;
            let out = compress([red, 0.4, 1.0]);
            assert_eq!(out[2], 1.0);
            assert!(out[0] <= previous && out[0] >= red, "{red}: {out:?}");
            previous = out[0];
        }
    }
}
