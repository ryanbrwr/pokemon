//! port of matter-js Resolver.
use super::{
    BodyId, Engine, PairId,
    body::{self, Body},
    vector::{self, Vector},
};

// port of Resolver.preSolvePosition
pub fn pre_solve_position(engine: &mut Engine, pairs: &[PairId]) {
    for id in pairs {
        let p = &engine.pairs[id.0 as usize];
        for body in [p.body_a, p.body_b].into_iter().flatten() {
            engine.bodies[body.0 as usize].total_contacts += p.collision.support_count as f64;
        }
    }
}

// port of Resolver.solvePosition
pub fn solve_position(engine: &mut Engine, pairs: &[PairId], delta: f64, damping: f64) {
    let damp = 0.9 * if damping == 0.0 { 1.0 } else { damping };
    let slop_scale = (delta / (1000.0 / 60.0)).clamp(0.0, 1.0);
    for id in pairs {
        let p = &mut engine.pairs[id.0 as usize];
        if p.is_sensor {
            continue;
        }
        let (Some(a), Some(b)) = (p.body_a, p.body_b) else {
            continue;
        };
        let diff = vector::sub(
            engine.bodies[b.0 as usize].position_impulse,
            engine.bodies[a.0 as usize].position_impulse,
        );
        p.separation =
            p.collision.depth + p.collision.normal.x * diff.x + p.collision.normal.y * diff.y;
    }
    for id in pairs {
        let p = &engine.pairs[id.0 as usize];
        if p.is_sensor {
            continue;
        }
        let (Some(a), Some(b)) = (p.body_a, p.body_b) else {
            continue;
        };
        let mut impulse = p.separation - p.slop * slop_scale;
        if engine.bodies[a.0 as usize].is_static || engine.bodies[b.0 as usize].is_static {
            impulse *= 2.0;
        }
        for (id, sign) in [(a, 1.0), (b, -1.0)] {
            let b = &mut engine.bodies[id.0 as usize];
            if b.is_static || b.is_sleeping {
                continue;
            }
            let share = damp / b.total_contacts;
            b.position_impulse.x += sign * p.collision.normal.x * impulse * share;
            b.position_impulse.y += sign * p.collision.normal.y * impulse * share;
        }
    }
}

// port of Resolver.postSolvePosition
pub fn post_solve_position(engine: &mut Engine, bodies: &[BodyId]) {
    for &id in bodies {
        let b = &mut engine.bodies[id.0 as usize];
        b.total_contacts = 0.0;
        let impulse = b.position_impulse;
        if impulse.x == 0.0 && impulse.y == 0.0 {
            continue;
        }
        for v in &mut b.vertices {
            *v = vector::add(*v, impulse);
        }
        body::update_bounds(b);
        b.position = vector::add(b.position, impulse);
        b.position_prev = vector::add(b.position_prev, impulse);
        b.position_impulse = if vector::dot(impulse, b.velocity) < 0.0 {
            Vector::default()
        } else {
            vector::mult(impulse, 0.8)
        };
    }
}

// port of Resolver.preSolveVelocity / solveVelocity (per-body impulse)
fn apply(b: &mut Body, sign: f64, vertex: Vector, impulse: Vector) {
    if b.is_static || b.is_sleeping {
        return;
    }
    let offset = vector::sub(vertex, b.position);
    b.position_prev.x += sign * impulse.x * b.inverse_mass;
    b.position_prev.y += sign * impulse.y * b.inverse_mass;
    b.angle_prev += sign * vector::cross(offset, impulse) * b.inverse_inertia;
}

// port of Resolver.preSolveVelocity
pub fn pre_solve_velocity(engine: &mut Engine, pairs: &[PairId]) {
    for id in pairs {
        let p = &engine.pairs[id.0 as usize];
        if p.is_sensor {
            continue;
        }
        let (Some(a), Some(b)) = (p.body_a, p.body_b) else {
            continue;
        };
        for c in &p.contacts[..p.collision.support_count] {
            if c.normal_impulse == 0.0 && c.tangent_impulse == 0.0 {
                continue;
            }
            let Some((body, index)) = c.vertex else {
                continue;
            };
            let vertex = engine.bodies[body.0 as usize].vertices[index];
            let impulse = vector::add(
                vector::mult(p.collision.normal, c.normal_impulse),
                vector::mult(p.collision.tangent, c.tangent_impulse),
            );
            apply(&mut engine.bodies[a.0 as usize], 1.0, vertex, impulse);
            apply(&mut engine.bodies[b.0 as usize], -1.0, vertex, impulse);
        }
    }
}

// port of Resolver.solveVelocity
pub fn solve_velocity(engine: &mut Engine, pairs: &[PairId], delta: f64) {
    let scale = delta / (1000.0 / 60.0);
    let cubed = scale * scale * scale;
    for id in pairs {
        let p = &mut engine.pairs[id.0 as usize];
        if p.is_sensor {
            continue;
        }
        let (Some(ai), Some(bi)) = (p.body_a, p.body_b) else {
            continue;
        };
        let a = &engine.bodies[ai.0 as usize];
        let b = &engine.bodies[bi.0 as usize];
        let (pa, pb) = (a.position, b.position);
        let (va, vb) = (
            vector::sub(pa, a.position_prev),
            vector::sub(pb, b.position_prev),
        );
        let (wa, wb) = (a.angle - a.angle_prev, b.angle - b.angle_prev);
        let (ia, ib) = (a.inverse_inertia, b.inverse_inertia);
        let n = p.collision.normal;
        let t = p.collision.tangent;
        let count = p.collision.support_count;
        let share = 1.0 / count as f64;
        let friction = p.friction * p.friction_static * (5.0 * scale);
        for c in &mut p.contacts[..count] {
            let Some((body, index)) = c.vertex else {
                continue;
            };
            let vertex = engine.bodies[body.0 as usize].vertices[index];
            let oa = vector::sub(vertex, pa);
            let ob = vector::sub(vertex, pb);
            let relative = Vector {
                x: (va.x - oa.y * wa) - (vb.x - ob.y * wb),
                y: (va.y + oa.x * wa) - (vb.y + ob.x * wb),
            };
            let vn = vector::dot(n, relative);
            let vt = vector::dot(t, relative);
            let limit = (p.separation + vn).clamp(0.0, 1.0) * friction;
            let (mut it, max) = if vt < -limit || vt > limit {
                let max = vt.abs();
                (
                    (p.friction * (if vt > 0.0 { 1.0 } else { -1.0 }) * cubed).clamp(-max, max),
                    max,
                )
            } else {
                (vt, f64::MAX)
            };
            let ac = vector::cross(oa, n);
            let bc = vector::cross(ob, n);
            let coefficient = share / (p.inverse_mass + ia * ac * ac + ib * bc * bc);
            let mut normal = (1.0 + p.restitution) * vn * coefficient;
            it *= coefficient;
            if vn < -2.0 * scale {
                c.normal_impulse = 0.0;
            } else {
                let old = c.normal_impulse;
                c.normal_impulse = (old + normal).min(0.0);
                normal = c.normal_impulse - old;
            }
            if vt.abs() > 6.0_f64.sqrt() {
                c.tangent_impulse = 0.0;
            } else {
                let old = c.tangent_impulse;
                c.tangent_impulse = (old + it).clamp(-max, max);
                it = c.tangent_impulse - old;
            }
            let impulse = vector::add(vector::mult(n, normal), vector::mult(t, it));
            apply(&mut engine.bodies[ai.0 as usize], 1.0, vertex, impulse);
            apply(&mut engine.bodies[bi.0 as usize], -1.0, vertex, impulse);
        }
    }
}
