//! port of utils/distance.ts

// port of utils/distance.ts:distanceC (Chebyshev)
#[inline]
pub fn distance_c(x0: i32, y0: i32, x1: i32, y1: i32) -> i32 {
    (y0 - y1).abs().max((x0 - x1).abs())
}

// port of utils/distance.ts:distanceM (Manhattan)
#[inline]
pub fn distance_m(x0: i32, y0: i32, x1: i32, y1: i32) -> i32 {
    (x1 - x0).abs() + (y1 - y0).abs()
}

// port of utils/distance.ts:distanceE (Euclidean)
#[inline]
pub fn distance_e(x0: i32, y0: i32, x1: i32, y1: i32) -> f64 {
    let dx = (x1 - x0) as f64;
    let dy = (y1 - y0) as f64;
    (dx * dx + dy * dy).sqrt()
}
