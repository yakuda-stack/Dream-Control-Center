pub fn percent_at(curve: &[(f32, u8)], temp: f32) -> u8 {
    let (Some(first), Some(last)) = (curve.first(), curve.last()) else {
        return 100;
    };
    if temp <= first.0 {
        return first.1;
    }
    if temp >= last.0 {
        return last.1;
    }
    for pair in curve.windows(2) {
        let (from_temp, from_percent) = pair[0];
        let (to_temp, to_percent) = pair[1];
        if temp <= to_temp {
            let fraction = (temp - from_temp) / (to_temp - from_temp);
            let value = from_percent as f32 + (to_percent as f32 - from_percent as f32) * fraction;
            return value.round() as u8;
        }
    }
    last.1
}

#[cfg(test)]
mod tests {
    use super::*;

    const CURVE: [(f32, u8); 4] = [(30.0, 20), (50.0, 40), (70.0, 80), (85.0, 100)];

    #[test]
    fn clamps_below_and_above_the_curve() {
        assert_eq!(percent_at(&CURVE, 10.0), 20);
        assert_eq!(percent_at(&CURVE, 95.0), 100);
    }

    #[test]
    fn interpolates_between_points() {
        assert_eq!(percent_at(&CURVE, 40.0), 30);
        assert_eq!(percent_at(&CURVE, 60.0), 60);
    }

    #[test]
    fn hits_points_exactly() {
        assert_eq!(percent_at(&CURVE, 70.0), 80);
    }

    #[test]
    fn empty_curve_runs_full_speed() {
        assert_eq!(percent_at(&[], 40.0), 100);
    }
}
