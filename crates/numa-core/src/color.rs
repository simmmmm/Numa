use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WhiteBalance {
    pub temperature: f32,
    pub tint: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraProfile {

    pub as_shot: [f32; 3],

    pub xyz_to_cam: [[f32; 3]; 3],

    pub cam_to_srgb: [[f32; 3]; 3],

    pub second: Option<SecondCalibration>,

    pub calibration: Option<Calibration>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Calibration {

    pub camera: [[[f32; 3]; 3]; 2],

    pub forward: Option<[[[f32; 3]; 3]; 2]>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SecondCalibration {

    pub xyz_to_cam: [[f32; 3]; 3],

    pub kelvin: [f32; 2],
}

const SRGB_TO_XYZ_D65: [[f32; 3]; 3] =
    [[0.4124564, 0.3575761, 0.1804375], [0.2126729, 0.7151522, 0.0721750], [0.0193339, 0.1191920, 0.9503041]];

pub const MIN_KELVIN: f32 = 2000.0;
pub const MAX_KELVIN: f32 = 25000.0;
pub const MAX_TINT: f32 = 150.0;

const TINT_SCALE: f32 = 0.05 / MAX_TINT;

impl CameraProfile {

    pub fn multipliers(&self, balance: WhiteBalance) -> [f32; 3] {
        let (x, y) = white_point_xy(balance);

        let xyz = [x / y, 1.0, (1.0 - x - y) / y];
        let camera = multiply_vector(&self.xyz_to_cam_at(balance.temperature), xyz);

        let green = camera[1];
        let safe = |value: f32| {
            if value.abs() < 1e-6 {
                1.0
            } else {
                green / value
            }
        };
        normalise_green([safe(camera[0]), 1.0, safe(camera[2])])
    }

    pub fn as_shot_white_balance(&self) -> WhiteBalance {
        self.white_balance_for(self.as_shot)
    }

    pub fn neutral_balance(&self, srgb: [f32; 3]) -> Option<WhiteBalance> {
        if self.calibration.is_some_and(|calibration| calibration.forward.is_some()) {
            return self.neutral_of_camera(multiply_vector(&invert(&self.transform(None))?, srgb));
        }
        let kelvin = self.second.map_or(0.0, |_| self.as_shot_white_balance().temperature);
        let balanced = multiply_vector(&invert(&self.cam_to_srgb_at(kelvin))?, srgb);
        if balanced.iter().any(|value| *value <= 1e-6) {
            return None;
        }
        let shot = normalise_green(self.as_shot);
        Some(self.white_balance_for([shot[0] / balanced[0], shot[1] / balanced[1], shot[2] / balanced[2]]))
    }

    pub fn neutral_of_camera(&self, camera: [f32; 3]) -> Option<WhiteBalance> {
        if camera.iter().any(|value| *value <= 1e-6) {
            return None;
        }
        Some(self.white_balance_for([camera[1] / camera[0], 1.0, camera[1] / camera[2]]))
    }

    fn white_balance_for(&self, multipliers: [f32; 3]) -> WhiteBalance {
        let target = normalise_green(multipliers);
        let error = |balance: WhiteBalance| {
            let m = self.multipliers(balance);
            (m[0] - target[0]).powi(2) + (m[2] - target[2]).powi(2)
        };

        const STEPS: usize = 32;
        let mut kelvin = (MIN_KELVIN, MAX_KELVIN);
        let mut tint = (-MAX_TINT, MAX_TINT);
        let mut best = (f32::MAX, WhiteBalance { temperature: 5500.0, tint: 0.0 });

        for _ in 0..4 {
            for i in 0..=STEPS {
                let temperature = kelvin.0 + (kelvin.1 - kelvin.0) * i as f32 / STEPS as f32;
                for j in 0..=STEPS {
                    let candidate =
                        WhiteBalance { temperature, tint: tint.0 + (tint.1 - tint.0) * j as f32 / STEPS as f32 };
                    let score = error(candidate);
                    if score < best.0 {
                        best = (score, candidate);
                    }
                }
            }

            let kelvin_window = (kelvin.1 - kelvin.0) / STEPS as f32 * 2.0;
            let tint_window = (tint.1 - tint.0) / STEPS as f32 * 2.0;
            kelvin = (
                (best.1.temperature - kelvin_window).max(MIN_KELVIN),
                (best.1.temperature + kelvin_window).min(MAX_KELVIN),
            );
            tint = ((best.1.tint - tint_window).max(-MAX_TINT), (best.1.tint + tint_window).min(MAX_TINT));
        }

        best.1
    }

    pub fn transform(&self, balance: Option<WhiteBalance>) -> [[f32; 3]; 3] {
        let multipliers = match balance {
            Some(balance) => self.multipliers(balance),
            None => normalise_green(self.as_shot),
        };
        let kelvin = match (self.second, balance) {
            (None, _) => 0.0,
            (Some(_), Some(balance)) => balance.temperature,
            (Some(_), None) => self.as_shot_white_balance().temperature,
        };

        if let Some(forward) = self.forward_to_srgb(kelvin, multipliers) {
            return forward;
        }
        let mut matrix = self.cam_to_srgb_at(kelvin);
        for row in matrix.iter_mut() {
            for (column, value) in row.iter_mut().enumerate() {
                *value *= multipliers[column];
            }
        }
        matrix
    }
}

impl CameraProfile {

    fn second_weight(&self, kelvin: f32) -> f32 {
        self.second.map_or(0.0, |second| crate::profile::mired_mix(second.kelvin[0], second.kelvin[1], kelvin))
    }

    pub fn xyz_to_cam_at(&self, kelvin: f32) -> [[f32; 3]; 3] {
        let weight = self.second_weight(kelvin);
        let matrix = match self.second {
            Some(second) if weight > 0.0 => {
                crate::profile::mix_matrix(Some(self.xyz_to_cam), Some(second.xyz_to_cam), weight)
                    .unwrap_or(self.xyz_to_cam)
            }
            _ => self.xyz_to_cam,
        };
        match self.calibration {
            Some(calibration) => crate::profile::multiply_matrix(&mix(calibration.camera, weight), &matrix),
            None => matrix,
        }
    }

    fn forward_to_srgb(&self, kelvin: f32, multipliers: [f32; 3]) -> Option<[[f32; 3]; 3]> {
        let calibration = self.calibration?;
        let weight = self.second_weight(kelvin);
        let to_reference = invert(&mix(calibration.camera, weight))?;
        let neutral = multiply_vector(&to_reference, multipliers.map(|value| 1.0 / value));
        if neutral.iter().any(|value| !(*value > 1e-6)) {
            return None;
        }
        let balance = [[1.0 / neutral[0], 0.0, 0.0], [0.0, 1.0 / neutral[1], 0.0], [0.0, 0.0, 1.0 / neutral[2]]];
        use crate::profile::multiply_matrix;
        let to_xyz = multiply_matrix(&multiply_matrix(&mix(calibration.forward?, weight), &balance), &to_reference);
        Some(multiply_matrix(&crate::profile::XYZ_D50_TO_SRGB, &to_xyz))
    }

    pub fn cam_to_srgb_at(&self, kelvin: f32) -> [[f32; 3]; 3] {
        if self.second_weight(kelvin) <= 0.0 {
            return self.cam_to_srgb;
        }
        let mut rgb_to_cam = crate::profile::multiply_matrix(&self.xyz_to_cam_at(kelvin), &SRGB_TO_XYZ_D65);
        for row in rgb_to_cam.iter_mut() {
            let sum: f32 = row.iter().sum();
            if sum != 0.0 {
                row.iter_mut().for_each(|value| *value /= sum);
            }
        }
        invert(&rgb_to_cam).unwrap_or(self.cam_to_srgb)
    }
}

fn mix(pair: [[[f32; 3]; 3]; 2], weight: f32) -> [[f32; 3]; 3] {
    match weight > 0.0 {
        true => crate::profile::mix_matrix(Some(pair[0]), Some(pair[1]), weight).unwrap_or(pair[0]),
        false => pair[0],
    }
}

fn normalise_green(coefficients: [f32; 3]) -> [f32; 3] {
    let green = if coefficients[1].abs() < 1e-6 { 1.0 } else { coefficients[1] };
    [coefficients[0] / green, 1.0, coefficients[2] / green]
}

pub fn invert(m: &[[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    let cofactor = |r0: usize, r1: usize, c0: usize, c1: usize| m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0];
    let det = m[0][0] * cofactor(1, 2, 1, 2) - m[0][1] * cofactor(1, 2, 0, 2) + m[0][2] * cofactor(1, 2, 0, 1);
    if det.abs() < 1e-9 {
        return None;
    }
    Some([
        [cofactor(1, 2, 1, 2) / det, -cofactor(0, 2, 1, 2) / det, cofactor(0, 1, 1, 2) / det],
        [-cofactor(1, 2, 0, 2) / det, cofactor(0, 2, 0, 2) / det, -cofactor(0, 1, 0, 2) / det],
        [cofactor(1, 2, 0, 1) / det, -cofactor(0, 2, 0, 1) / det, cofactor(0, 1, 0, 1) / det],
    ])
}

fn multiply_vector(matrix: &[[f32; 3]; 3], vector: [f32; 3]) -> [f32; 3] {
    let mut out = [0.0; 3];
    for (index, row) in matrix.iter().enumerate() {
        out[index] = row[0] * vector[0] + row[1] * vector[1] + row[2] * vector[2];
    }
    out
}

pub fn relative_gains(from: WhiteBalance, to: WhiteBalance, from_xyz: crate::profile::Matrix3) -> [f32; 3] {
    let rgb = |balance: WhiteBalance| {
        let (x, y) = white_point_xy(balance);
        multiply_vector(&from_xyz, [x / y, 1.0, (1.0 - x - y) / y])
    };
    let (before, after) = (rgb(from), rgb(to));
    let ratio = |index: usize| match after[index].abs() < 1e-6 {
        true => 1.0,
        false => before[index] / after[index],
    };
    let gains = [ratio(0), ratio(1), ratio(2)];
    match gains[1].abs() < 1e-6 {
        true => gains,
        false => [gains[0] / gains[1], 1.0, gains[2] / gains[1]],
    }
}

fn white_point_xy(balance: WhiteBalance) -> (f32, f32) {
    let kelvin = balance.temperature.clamp(MIN_KELVIN, MAX_KELVIN);
    let (x, y) = planckian_xy(kelvin);

    if balance.tint == 0.0 {
        return (x, y);
    }

    let (u, v) = xy_to_uv(x, y);

    let step = if kelvin + 100.0 <= MAX_KELVIN { 100.0 } else { -100.0 };
    let (u2, v2) = {
        let (nx, ny) = planckian_xy(kelvin + step);
        xy_to_uv(nx, ny)
    };

    let (du, dv) = ((u2 - u) * step.signum(), (v2 - v) * step.signum());
    let length = (du * du + dv * dv).sqrt().max(1e-9);

    let (nu, nv) = (-dv / length, du / length);

    let offset = balance.tint.clamp(-MAX_TINT, MAX_TINT) * TINT_SCALE;
    uv_to_xy(u + nu * offset, v + nv * offset)
}

fn planckian_xy(kelvin: f32) -> (f32, f32) {
    let t = kelvin as f64;
    let (t1, t2, t3) = (1.0e3 / t, 1.0e6 / (t * t), 1.0e9 / (t * t * t));

    let x = if t <= 4000.0 {
        -0.266_123_9 * t3 - 0.234_358_9 * t2 + 0.877_695_6 * t1 + 0.179_910
    } else {
        -3.025_846_9 * t3 + 2.107_037_9 * t2 + 0.222_634_7 * t1 + 0.240_390
    };

    let y = if t <= 2222.0 {
        -1.106_381_4 * x * x * x - 1.348_110_2 * x * x + 2.185_558_32 * x - 0.202_196_83
    } else if t <= 4000.0 {
        -0.954_947_6 * x * x * x - 1.374_185_93 * x * x + 2.091_370_15 * x - 0.167_488_67
    } else {
        3.081_758_0 * x * x * x - 5.873_386_7 * x * x + 3.751_129_97 * x - 0.370_014_83
    };

    (x as f32, y as f32)
}

fn xy_to_uv(x: f32, y: f32) -> (f32, f32) {
    let denominator = (-2.0 * x + 12.0 * y + 3.0).max(1e-9);
    (4.0 * x / denominator, 6.0 * y / denominator)
}

fn uv_to_xy(u: f32, v: f32) -> (f32, f32) {
    let denominator = (2.0 * u - 8.0 * v + 4.0).max(1e-9);
    (3.0 * u / denominator, 2.0 * v / denominator)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tint_still_moves_the_white_point_at_the_kelvin_ceiling() {
        let plain = white_point_xy(WhiteBalance { temperature: MAX_KELVIN, tint: 0.0 });
        let tinted = white_point_xy(WhiteBalance { temperature: MAX_KELVIN, tint: 50.0 });
        let moved = ((tinted.0 - plain.0).powi(2) + (tinted.1 - plain.1).powi(2)).sqrt();
        assert!(moved > 1e-4, "tint moved the white point by {moved}");

        let below = white_point_xy(WhiteBalance { temperature: MAX_KELVIN - 100.0, tint: 0.0 });
        let below_tinted = white_point_xy(WhiteBalance { temperature: MAX_KELVIN - 100.0, tint: 50.0 });
        let dot = (tinted.0 - plain.0) * (below_tinted.0 - below.0) + (tinted.1 - plain.1) * (below_tinted.1 - below.1);
        assert!(dot > 0.0, "tint flipped direction at the ceiling");
    }

    fn profile() -> CameraProfile {
        let xyz_to_cam = [[0.6058, -0.1889, -0.0645], [-0.4797, 1.2681, 0.2447], [-0.0665, 0.0873, 0.6779]];
        CameraProfile {
            as_shot: [1.85, 1.0, 1.52],
            xyz_to_cam,
            cam_to_srgb: [[1.6, -0.5, -0.1], [-0.2, 1.5, -0.3], [0.0, -0.4, 1.4]],
            second: None,
            calibration: None,
        }
    }

    #[test]
    fn a_neutral_under_known_light_gives_that_light_back() {
        let profile = profile();
        for light in [WhiteBalance { temperature: 3200.0, tint: 0.0 }, WhiteBalance { temperature: 7500.0, tint: 20.0 }]
        {

            let gains = profile.multipliers(light);
            let raw = gains.map(|gain| 0.2 / gain);
            let shown = multiply_vector(&profile.transform(None), raw);
            let found = profile.neutral_balance(shown).expect("a measurable grey");
            assert!(
                (found.temperature - light.temperature).abs() < light.temperature * 0.02,
                "{found:?} for {light:?}"
            );
            assert!((found.tint - light.tint).abs() < 3.0, "{found:?} for {light:?}");
        }
        assert!(profile.neutral_balance([0.0, 0.0, 0.0]).is_none(), "black measures nothing");
    }

    #[test]
    fn warmer_light_needs_less_red() {
        let profile = profile();
        let warm = profile.multipliers(WhiteBalance { temperature: 2800.0, tint: 0.0 });
        let cool = profile.multipliers(WhiteBalance { temperature: 9000.0, tint: 0.0 });

        assert!(warm[0] < cool[0], "red multiplier: warm {} cool {}", warm[0], cool[0]);
        assert!(warm[2] > cool[2], "blue multiplier: warm {} cool {}", warm[2], cool[2]);

        assert_eq!(warm[1], 1.0);
        assert_eq!(cool[1], 1.0);
    }

    #[test]
    fn a_mask_shift_turns_the_way_the_panel_does() {
        let profile = profile();
        let matrix = crate::space::ColourSpace::Srgb.from_xyz();
        let from = WhiteBalance { temperature: 5500.0, tint: 0.0 };
        let (warmer, cooler) = (800.0, -800.0);
        for (kelvin, tint) in [(warmer, 0.0), (cooler, 0.0), (0.0, 20.0), (0.0, -20.0)] {
            let to = WhiteBalance { temperature: from.temperature + kelvin, tint };
            let (before, after) = (profile.multipliers(from), profile.multipliers(to));
            let panel = [after[0] / before[0], 1.0, after[2] / before[2]];
            let mask = relative_gains(from, to, matrix);
            match kelvin != 0.0 {
                true => {
                    assert_eq!(panel[0] > panel[2], mask[0] > mask[2], "{kelvin} K: panel {panel:?}, mask {mask:?}")
                }
                false => assert_eq!(
                    panel[0] + panel[2] > 2.0,
                    mask[0] + mask[2] > 2.0,
                    "tint {tint}: panel {panel:?}, mask {mask:?}"
                ),
            }
        }
    }

    #[test]
    fn as_shot_round_trips() {
        let profile = profile();
        let balance = profile.as_shot_white_balance();

        assert!(
            (MIN_KELVIN..=MAX_KELVIN).contains(&balance.temperature),
            "temperature {} is outside the valid range",
            balance.temperature
        );

        let recovered = profile.multipliers(balance);
        let target = normalise_green(profile.as_shot);
        for channel in 0..3 {
            assert!(
                (recovered[channel] - target[channel]).abs() < 0.05,
                "channel {channel}: recovered {:?} vs as shot {:?}",
                recovered,
                target
            );
        }
    }

    #[test]
    fn tint_moves_green_against_the_others() {
        let profile = profile();
        let neutral = profile.multipliers(WhiteBalance { temperature: 5500.0, tint: 0.0 });
        let green = profile.multipliers(WhiteBalance { temperature: 5500.0, tint: -100.0 });
        let magenta = profile.multipliers(WhiteBalance { temperature: 5500.0, tint: 100.0 });

        assert!(green != neutral && magenta != neutral);
        let red_shift = (magenta[0] - neutral[0]).signum();
        let blue_shift = (magenta[2] - neutral[2]).signum();
        assert_eq!(red_shift, blue_shift, "tint must push red and blue together");
    }

    #[test]
    fn transform_without_a_balance_is_the_as_shot_transform() {
        let profile = profile();
        let as_shot = profile.transform(None);
        let explicit = profile.transform(Some(profile.as_shot_white_balance()));

        for row in 0..3 {
            for column in 0..3 {
                let (a, b) = (as_shot[row][column], explicit[row][column]);
                assert!((a - b).abs() <= 0.02 * a.abs().max(1.0), "as shot {as_shot:?} vs recovered {explicit:?}");
            }
        }
    }

    #[test]
    fn locus_stays_in_the_visible_range() {
        for kelvin in [MIN_KELVIN, 2800.0, 4000.0, 5500.0, 6500.0, 12000.0, MAX_KELVIN] {
            let (x, y) = planckian_xy(kelvin);
            assert!((0.2..0.6).contains(&x), "{kelvin}K gave x = {x}");
            assert!((0.2..0.45).contains(&y), "{kelvin}K gave y = {y}");

            let (u, v) = xy_to_uv(x, y);
            let (rx, ry) = uv_to_xy(u, v);
            assert!((rx - x).abs() < 1e-4 && (ry - y).abs() < 1e-4);
        }
    }

    fn dual() -> CameraProfile {
        let a = [
            [0.8950195, -0.3205566, 0.0493164],
            [-0.5830078, 1.6098633, -0.0021973],
            [-0.0837402, 0.2768555, 0.7937012],
        ];
        let d65 = [
            [0.8059082, -0.2783203, -0.0605469],
            [-0.5290527, 1.4416504, 0.0551758],
            [-0.0935059, 0.3002930, 0.6367188],
        ];
        let single = CameraProfile {
            as_shot: [1.0; 3],
            xyz_to_cam: d65,
            cam_to_srgb: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            second: None,
            calibration: None,
        };
        let mut profile =
            CameraProfile { second: Some(SecondCalibration { xyz_to_cam: a, kelvin: [6504.0, 2856.0] }), ..single };

        profile.cam_to_srgb = {
            let mut p = profile;
            p.second = Some(SecondCalibration { xyz_to_cam: d65, kelvin: [6504.0, 2856.0] });
            p.cam_to_srgb_at(2856.0)
        };
        profile
    }

    fn off_grey(rgb: [f32; 3]) -> f32 {
        let xyz = multiply_vector(&SRGB_TO_XYZ_D65, rgb);
        let f = |t: f32| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
        let (fx, fy, fz) = (f(xyz[0] / 0.95047), f(xyz[1]), f(xyz[2] / 1.08883));
        (500.0 * (fx - fy)).hypot(200.0 * (fy - fz))
    }

    #[test]
    fn a_grey_under_tungsten_is_grey_at_tungsten() {
        let dual = dual();
        let single = CameraProfile { second: None, ..dual };
        for kelvin in [2856.0, 4000.0, 6504.0] {
            let light = WhiteBalance { temperature: kelvin, tint: 0.0 };
            let (x, y) = white_point_xy(light);
            let camera = multiply_vector(&dual.xyz_to_cam_at(kelvin), [x / y * 0.18, 0.18, (1.0 - x - y) / y * 0.18]);
            let shown = |profile: &CameraProfile| off_grey(multiply_vector(&profile.transform(Some(light)), camera));
            let (before, after) = (shown(&single), shown(&dual));
            println!("{kelvin} K: grey is ΔE {before:.2} off with one matrix, {after:.2} with both");
            assert!(after < 0.05, "{kelvin}: {after}");
            if kelvin < 6000.0 {
                assert!(before > after, "{kelvin}: {before} against {after}");
            }
        }

        let light = WhiteBalance { temperature: 2856.0, tint: 0.0 };
        let shot = CameraProfile { as_shot: dual.multipliers(light), ..dual };
        let found = shot.as_shot_white_balance();
        let alone = CameraProfile { second: None, ..shot }.as_shot_white_balance();
        println!(
            "as shot under A: {:.0} K with both matrices, {:.0} K with D65 alone",
            found.temperature, alone.temperature
        );
        assert!((found.temperature - 2856.0).abs() < 40.0, "{found:?}");
    }

    #[test]
    fn one_matrix_is_untouched() {
        let dual = dual();
        assert_eq!(dual.cam_to_srgb_at(6504.0), dual.cam_to_srgb);
        assert_eq!(dual.cam_to_srgb_at(9000.0), dual.cam_to_srgb);
        let single = CameraProfile { second: None, ..dual };
        assert_eq!(single.cam_to_srgb_at(2856.0), single.cam_to_srgb);
        assert_eq!(single.xyz_to_cam_at(2856.0), single.xyz_to_cam);
    }

    #[test]
    fn camera_calibration_blends_apart_from_the_matrix() {
        let cm_a = [[1.1356, -0.7859, -0.1995], [-0.4186, 0.8515, -0.003], [0.0622, -0.1463, 1.3165]];
        let cm_d65 = [[2.7546, -1.3066, -0.4238], [-0.824, 1.5947, 0.0354], [0.0473, -0.1734, 0.8987]];
        let diagonal = |r: f32, b: f32| [[r, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, b]];
        let (cc_a, cc_d65) = (diagonal(0.8594, 0.3408), diagonal(0.6162, 0.5703));
        let profile = CameraProfile {
            as_shot: [1.556, 1.0, 1.789],
            xyz_to_cam: cm_d65,
            cam_to_srgb: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            second: Some(SecondCalibration { xyz_to_cam: cm_a, kelvin: [6504.0, 2856.0] }),
            calibration: Some(Calibration { camera: [cc_d65, cc_a], forward: None }),
        };
        let kelvin = 4000.0;
        let weight = crate::profile::mired_mix(6504.0, 2856.0, kelvin);
        let blend = |a: [[f32; 3]; 3], b: [[f32; 3]; 3]| crate::profile::mix_matrix(Some(a), Some(b), weight).unwrap();
        let want = crate::profile::multiply_matrix(&blend(cc_d65, cc_a), &blend(cm_d65, cm_a));
        let folded =
            blend(crate::profile::multiply_matrix(&cc_d65, &cm_d65), crate::profile::multiply_matrix(&cc_a, &cm_a));
        let got = profile.xyz_to_cam_at(kelvin);
        for row in 0..3 {
            for column in 0..3 {
                assert!((got[row][column] - want[row][column]).abs() < 1e-6, "{got:?} against {want:?}");
            }
        }

        assert!((got[0][0] - folded[0][0]).abs() > 0.01, "{} against {}", got[0][0], folded[0][0]);

        let d65 = profile.xyz_to_cam_at(6504.0);
        assert_eq!(d65, crate::profile::multiply_matrix(&cc_d65, &cm_d65));
    }

    #[test]
    fn analog_balance_moves_the_multipliers() {
        let plain = CameraProfile {
            as_shot: [1.0; 3],
            xyz_to_cam: [[0.6058, -0.1889, -0.0645], [-0.4797, 1.2681, 0.2447], [-0.0665, 0.0873, 0.6779]],
            cam_to_srgb: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            second: None,
            calibration: None,
        };
        let balanced = CameraProfile {
            calibration: Some(Calibration {
                camera: [[[2.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]; 2],
                forward: None,
            }),
            ..plain
        };
        let light = WhiteBalance { temperature: 5000.0, tint: 0.0 };
        let (before, after) = (plain.multipliers(light), balanced.multipliers(light));
        assert!(
            (after[0] * 2.0 - before[0]).abs() < 1e-5 && (after[2] - before[2]).abs() < 1e-6,
            "{before:?} {after:?}"
        );
    }

    #[test]
    fn forward_matrix_maps_the_neutral_to_white() {
        let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let forward = crate::profile::SRGB_TO_XYZ_D50;
        let plain = CameraProfile {
            as_shot: [1.8, 1.0, 1.4],
            xyz_to_cam: [[0.6058, -0.1889, -0.0645], [-0.4797, 1.2681, 0.2447], [-0.0665, 0.0873, 0.6779]],
            cam_to_srgb: identity,
            second: None,
            calibration: Some(Calibration { camera: [identity; 2], forward: Some([forward; 2]) }),
        };
        let matrix = plain.transform(None);
        let want = [1.8, 1.0, 1.4];
        for row in 0..3 {
            for column in 0..3 {
                let expected = if row == column { want[row] } else { 0.0 };
                assert!((matrix[row][column] - expected).abs() < 2e-4, "{matrix:?}");
            }
        }

        let mixing = [[0.9, 0.08, 0.02], [0.05, 1.0, -0.05], [0.0, 0.1, 0.8]];
        let mixed = CameraProfile {
            calibration: Some(Calibration { camera: [mixing; 2], forward: Some([forward; 2]) }),
            ..plain
        };
        let matrix = mixed.transform(None);
        let neutral = [1.0 / 1.8, 1.0, 1.0 / 1.4];
        let white = multiply_vector(&matrix, neutral);
        assert!(white.iter().all(|value| (value - 1.0).abs() < 1e-3), "{white:?}");

        let reference = multiply_vector(&invert(&mixing).unwrap(), neutral);
        let red = multiply_vector(&mixing, [reference[0] * 2.0, reference[1], reference[2]]);
        let shown = multiply_vector(&matrix, red);
        assert!(
            (shown[0] - 2.0).abs() < 2e-3 && (shown[1] - 1.0).abs() < 2e-3 && (shown[2] - 1.0).abs() < 2e-3,
            "{shown:?}"
        );

        let found = mixed.neutral_balance(white).unwrap();
        assert!((found.temperature - mixed.as_shot_white_balance().temperature).abs() < 30.0, "{found:?}");
    }
}
