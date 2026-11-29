//! port of utils/orientation.ts
use crate::enums::Orientation;
use std::f64::consts::PI;

// port of utils/orientation.ts:OrientationVector
pub fn orientation_vector(o: Orientation) -> (i32, i32) {
    match o {
        Orientation::UP => (0, 1),
        Orientation::UPRIGHT => (1, 1),
        Orientation::RIGHT => (1, 0),
        Orientation::DOWNRIGHT => (1, -1),
        Orientation::DOWN => (0, -1),
        Orientation::DOWNLEFT => (-1, -1),
        Orientation::LEFT => (-1, 0),
        Orientation::UPLEFT => (-1, 1),
    }
}

// port of utils/orientation.ts:OrientationAngle
pub fn orientation_angle(o: Orientation) -> f64 {
    match o {
        Orientation::UP => PI / 2.0,
        Orientation::UPRIGHT => PI / 4.0,
        Orientation::RIGHT => 0.0,
        Orientation::DOWNRIGHT => -PI / 4.0,
        Orientation::DOWN => -PI / 2.0,
        Orientation::DOWNLEFT => (-3.0 * PI) / 4.0,
        Orientation::LEFT => PI,
        Orientation::UPLEFT => (3.0 * PI) / 4.0,
    }
}

/// upstream `OrientationArray`
pub const ORIENTATION_ARRAY: [Orientation; 8] = [
    Orientation::DOWN,
    Orientation::DOWNRIGHT,
    Orientation::RIGHT,
    Orientation::UPRIGHT,
    Orientation::UP,
    Orientation::UPLEFT,
    Orientation::LEFT,
    Orientation::DOWNLEFT,
];

pub fn orientation_array_index(o: Orientation) -> usize {
    ORIENTATION_ARRAY.iter().position(|x| *x == o).unwrap()
}

// port of utils/orientation.ts:getOrientation
pub fn get_orientation(x1: f64, y1: f64, x2: f64, y2: f64) -> Orientation {
    let angle = crate::js::atan2(y2 - y1, x2 - x1);
    get_orientation_from_angle(angle)
}

// port of utils/orientation.ts:getOrientationFromAngle
pub fn get_orientation_from_angle(mut angle: f64) -> Orientation {
    if angle < 0.0 {
        angle += 2.0 * PI;
    }
    let quarter_pi = PI / 4.0;
    if angle < quarter_pi {
        Orientation::RIGHT
    } else if angle < 2.0 * quarter_pi {
        Orientation::DOWNRIGHT
    } else if angle < 3.0 * quarter_pi {
        Orientation::DOWN
    } else if angle < 4.0 * quarter_pi {
        Orientation::DOWNLEFT
    } else if angle < 5.0 * quarter_pi {
        Orientation::LEFT
    } else if angle < 6.0 * quarter_pi {
        Orientation::UPLEFT
    } else if angle < 7.0 * quarter_pi {
        Orientation::UP
    } else if angle < 8.0 * quarter_pi {
        Orientation::UPRIGHT
    } else {
        Orientation::RIGHT
    }
}

/// upstream `OrientationKnockback[o]`
pub fn orientation_knockback(o: Orientation) -> &'static [Orientation] {
    crate::enums::ORIENTATION_KNOCKBACK.iter().find(|(k, _)| *k == o).map(|(_, v)| *v).unwrap_or(&[])
}
