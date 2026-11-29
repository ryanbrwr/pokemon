//! port of matter-js Vector. Owner: batch `matter`.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector {
    pub x: f64,
    pub y: f64,
}

// port of Vector.create / add / sub / mult / div / dot / cross / magnitude / normalise / rotate
pub fn create(x: f64, y: f64) -> Vector {
    Vector { x, y }
}
pub fn add(a: Vector, b: Vector) -> Vector {
    Vector { x: a.x + b.x, y: a.y + b.y }
}
pub fn sub(a: Vector, b: Vector) -> Vector {
    Vector { x: a.x - b.x, y: a.y - b.y }
}
pub fn mult(v: Vector, s: f64) -> Vector {
    Vector { x: v.x * s, y: v.y * s }
}
pub fn div(v: Vector, s: f64) -> Vector {
    Vector { x: v.x / s, y: v.y / s }
}
pub fn dot(a: Vector, b: Vector) -> f64 {
    a.x * b.x + a.y * b.y
}
pub fn cross(a: Vector, b: Vector) -> f64 {
    a.x * b.y - a.y * b.x
}
pub fn magnitude(v: Vector) -> f64 {
    crate::js::sqrt(v.x * v.x + v.y * v.y)
}
pub fn normalise(v: Vector) -> Vector {
    let m = magnitude(v);
    if m == 0.0 { Vector { x: 0.0, y: 0.0 } } else { Vector { x: v.x / m, y: v.y / m } }
}
pub fn rotate(v: Vector, angle: f64) -> Vector {
    let (c, s) = (crate::js::cos(angle), crate::js::sin(angle));
    Vector { x: v.x * c - v.y * s, y: v.x * s + v.y * c }
}
