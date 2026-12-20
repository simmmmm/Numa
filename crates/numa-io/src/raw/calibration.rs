use numa_core::color::Calibration;
use rawler::camera_profile::CalibrationSlot;

type Matrix = [[f32; 3]; 3];

const IDENTITY: Matrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

pub(super) fn of(
    analog_balance: Option<&[f32]>,
    first: &CalibrationSlot<'_>,
    second: Option<&CalibrationSlot<'_>>,
) -> Option<Calibration> {
    let balance = analog_balance.filter(|balance| balance.len() == 3);
    let camera = |slot: &CalibrationSlot<'_>| {
        let mut matrix = slot.camera_calibration.and_then(|flat| three_by_three(flat)).unwrap_or(IDENTITY);
        if let Some(balance) = balance {
            for (row, gain) in matrix.iter_mut().zip(balance) {
                row.iter_mut().for_each(|value| *value *= gain);
            }
        }
        matrix
    };
    let second = second.unwrap_or(first);
    let camera = [camera(first), camera(second)];
    let forward = match (
        first.forward_matrix.and_then(|flat| three_by_three(flat)),
        second.forward_matrix.and_then(|flat| three_by_three(flat)),
    ) {
        (Some(a), Some(b)) => Some([a, b]),
        (Some(only), None) | (None, Some(only)) => Some([only, only]),
        (None, None) => None,
    };
    (forward.is_some() || camera != [IDENTITY; 2]).then_some(Calibration { camera, forward })
}

fn three_by_three(flat: &[f32]) -> Option<Matrix> {
    (flat.len() == 9 && flat.iter().all(|value| value.is_finite()))
        .then(|| std::array::from_fn(|row| std::array::from_fn(|column| flat[row * 3 + column])))
}

#[cfg(test)]
mod tests {
    use rawler::camera_profile::{CameraCalibration, CameraProfile};
    use rawler::imgop::xyz::Illuminant;

    fn profile(forward: Option<Vec<f32>>) -> CameraProfile {
        let mut profile = CameraProfile::default();
        profile.calibration_illuminant[0] = Some(Illuminant::D65);
        profile.color_matrix[0] = Some(vec![0.8, -0.2, -0.1, -0.5, 1.4, 0.1, -0.1, 0.3, 0.6]);
        profile.forward_matrix[0] = forward;
        profile
    }

    #[test]
    fn identity_tags_are_nothing() {
        let profile = profile(None);
        let identity = CameraCalibration {
            matrices: [Some(vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]), None, None],
            signature: None,
        };
        let slot = profile.calibration_slot(0, Some(&identity)).unwrap();
        assert_eq!(super::of(Some(&[1.0, 1.0, 1.0]), &slot, None), None);
        assert_eq!(super::of(None, &slot, None), None);
    }

    #[test]
    fn balance_calibration_and_forward_are_read() {
        let profile = profile(Some(vec![0.6, 0.2, 0.15, 0.25, 0.75, 0.0, 0.05, -0.3, 1.1]));
        let calibration = CameraCalibration {
            matrices: [Some(vec![0.9, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.1]), None, None],
            signature: None,
        };
        let slot = profile.calibration_slot(0, Some(&calibration)).unwrap();
        let read = super::of(Some(&[2.0, 1.0, 0.5]), &slot, None).unwrap();
        assert_eq!(read.camera[0], [[1.8, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.55]]);
        assert_eq!(read.camera[1], read.camera[0]);
        assert_eq!(read.forward.unwrap()[0][2], [0.05, -0.3, 1.1]);
        let bare = profile.calibration_slot(0, None).unwrap();
        assert!(super::of(None, &bare, None).unwrap().forward.is_some());
    }
}
