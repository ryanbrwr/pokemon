//! port of matter-js Collision (SAT: collides, _overlapAxes, _findSupports) + Contact. Owner: batch `matter`.

use crate::game::mini_game::matter::vector::Vector;
use crate::game::mini_game::matter::{BodyId, Engine};

#[derive(Clone, Debug, Default)]
pub struct Collision {
    pub collided: bool,
    pub body_a: Option<BodyId>,
    pub body_b: Option<BodyId>,
    pub parent_a: Option<BodyId>,
    pub parent_b: Option<BodyId>,
    pub depth: f64,
    pub normal: Vector,
    pub tangent: Vector,
    pub penetration: Vector,
    pub supports: Vec<Vector>,
    pub vertices: Vec<(BodyId, usize)>,
    pub support_count: usize,
}

use super::{body::Body, vector};

// port of Collision._overlapAxes
fn overlap(a: &Body, b: &Body) -> (f64, Vector) {
    let mut min = (f64::MAX, Vector::default());
    for &axis in &a.axes {
        let project = |v: &[Vector]| {
            let first = vector::dot(v[0], axis);
            v[1..]
                .iter()
                .fold((first, first), |(mut low, mut high), &p| {
                    let d = vector::dot(p, axis);
                    if d > high {
                        high = d;
                    } else if d < low {
                        low = d;
                    }
                    (low, high)
                })
        };
        let (amin, amax) = project(&a.vertices);
        let (bmin, bmax) = project(&b.vertices);
        let ab = amax - bmin;
        let ba = bmax - amin;
        let depth = if ab < ba { ab } else { ba };
        if depth < min.0 {
            min = (depth, axis);
            if depth <= 0.0 {
                break;
            }
        }
    }
    min
}

// port of Collision._findSupports
fn find_supports(a: &Body, b: &Body, normal: Vector, direction: f64) -> [usize; 2] {
    let n = vector::mult(normal, direction);
    let distance = |i| vector::dot(n, vector::sub(a.position, b.vertices[i]));
    let best = (1..b.vertices.len()).fold(0, |best, i| {
        if distance(i) < distance(best) {
            i
        } else {
            best
        }
    });
    let prev = (best + b.vertices.len() - 1) % b.vertices.len();
    let next = (best + 1) % b.vertices.len();
    [
        best,
        if distance(next) < distance(prev) {
            next
        } else {
            prev
        },
    ]
}

// port of Vertices.contains
fn contains(vertices: &[Vector], p: Vector) -> bool {
    let mut prev = vertices[vertices.len() - 1];
    for &next in vertices {
        if (p.x - prev.x) * (next.y - prev.y) + (p.y - prev.y) * (prev.x - next.x) > 0.0 {
            return false;
        }
        prev = next;
    }
    true
}

// port of Collision.collides
pub fn collides(engine: &mut Engine, first: BodyId, second: BodyId) -> Option<Collision> {
    let bodies = &engine.bodies;
    let first_body = &bodies[first.0 as usize];
    let second_body = &bodies[second.0 as usize];
    let ab = overlap(first_body, second_body);
    if ab.0 <= 0.0 {
        return None;
    }
    let ba = overlap(second_body, first_body);
    if ba.0 <= 0.0 {
        return None;
    }
    let (ai, bi) = if first_body.id < second_body.id {
        (first, second)
    } else {
        (second, first)
    };
    let a = &bodies[ai.0 as usize];
    let b = &bodies[bi.0 as usize];
    let (depth, mut n) = if ab.0 < ba.0 { ab } else { ba };
    if vector::dot(n, vector::sub(b.position, a.position)) >= 0.0 {
        n = vector::mult(n, -1.0);
    }
    let sb = find_supports(a, b, n, 1.0);
    let mut vertices = Vec::new();
    let mut fallback = (bi, sb[0]);
    for i in sb {
        if contains(&a.vertices, b.vertices[i]) {
            vertices.push((bi, i));
        }
    }
    if vertices.len() < 2 {
        let sa = find_supports(b, a, n, -1.0);
        // _findSupports reuses one array, so the second call also changes supportsB[0].
        fallback = (ai, sa[0]);
        for i in sa {
            if vertices.len() < 2 && contains(&b.vertices, a.vertices[i]) {
                vertices.push((ai, i));
            }
        }
    }
    if vertices.is_empty() {
        vertices.push(fallback);
    }
    let supports = vertices
        .iter()
        .map(|(id, i)| bodies[id.0 as usize].vertices[*i])
        .collect();
    Some(Collision {
        collided: true,
        body_a: Some(ai),
        body_b: Some(bi),
        parent_a: Some(ai),
        parent_b: Some(bi),
        depth,
        normal: n,
        tangent: Vector { x: -n.y, y: n.x },
        penetration: vector::mult(n, depth),
        support_count: vertices.len(),
        supports,
        vertices,
    })
}
