//! port of matter-js Constraint. Owner: batch `matter`.

use crate::game::mini_game::matter::vector::Vector;
use crate::game::mini_game::matter::{BodyId, ConstraintId, Engine};

#[derive(Clone, Debug, Default)]
pub struct Constraint {
    pub id: f64,
    pub removed: bool,
    pub body_a: Option<BodyId>,
    pub body_b: Option<BodyId>,
    pub point_a: Vector,
    pub point_b: Vector,
    pub length: f64,
    pub stiffness: f64,
    pub damping: f64,
    pub angular_stiffness: f64,
    pub angle_a: f64,
    pub angle_b: f64,
}

use super::{body, common, engine, vector};

// port of Constraint.create
pub fn create(
    engine: &mut Engine,
    body_a: Option<BodyId>,
    body_b: Option<BodyId>,
    length: Option<f64>,
    stiffness: Option<f64>,
) -> ConstraintId {
    let pose = |id: Option<BodyId>| {
        id.map(|i| {
            let b = &engine.bodies[i.0 as usize];
            (b.position, b.angle)
        })
        .unwrap_or_default()
    };
    let (a, angle_a) = pose(body_a);
    let (b, angle_b) = pose(body_b);
    let length = length.unwrap_or_else(|| vector::magnitude(vector::sub(a, b)));
    let id = common::next_id(engine);
    engine::add_constraint(
        engine,
        Constraint {
            id,
            body_a,
            body_b,
            length,
            angle_a,
            angle_b,
            stiffness: stiffness.filter(|s| *s != 0.0).unwrap_or(if length > 0.0 {
                1.0
            } else {
                0.7
            }),
            ..Default::default()
        },
    )
}

// port of Constraint.preSolveAll
pub fn pre_solve_all(engine: &mut Engine, bodies: &[BodyId]) {
    for &id in bodies {
        let b = &mut engine.bodies[id.0 as usize];
        if b.is_static { continue; }
        if b.constraint_impulse == Vector::default() && b.constraint_impulse_angle == 0.0 {
            continue;
        }
        b.position = vector::add(b.position, b.constraint_impulse);
        b.angle += b.constraint_impulse_angle;
    }
}

// port of Constraint.solveAll / Constraint.solve (town uses body-centred anchors with no damping)
pub fn solve_all(engine: &mut Engine, dt: f64) {
    let scale = (dt / (1000.0 / 60.0)).clamp(0.0, 1.0);
    for fixed in [true, false] {
        for c in engine.constraints.iter_mut().filter(|c| !c.removed) {
            let is_fixed =
                |id: Option<BodyId>| id.is_none_or(|id| engine.bodies[id.0 as usize].is_static);
            if fixed != (is_fixed(c.body_a) || is_fixed(c.body_b)) {
                continue;
            }
            let mut points = [c.point_a, c.point_b];
            let mut mass = 0.0;
            let mut inertia = 0.0;
            let mut velocities = [Vector::default(); 2];
            for (i, id) in [c.body_a, c.body_b].into_iter().enumerate() {
                if let Some(id) = id {
                    let b = &engine.bodies[id.0 as usize];
                    let (point, angle) = if i == 0 {
                        (&mut c.point_a, &mut c.angle_a)
                    } else {
                        (&mut c.point_b, &mut c.angle_b)
                    };
                    if !b.is_static {
                        *point = vector::rotate(*point, b.angle - *angle);
                        *angle = b.angle;
                    }
                    points[i] = vector::add(b.position, *point);
                    mass += b.inverse_mass;
                    inertia += b.inverse_inertia;
                    velocities[i] = vector::sub(b.position, b.position_prev);
                }
            }
            let delta = vector::sub(points[0], points[1]);
            let current = vector::magnitude(delta).max(0.000001);
            let difference = (current - c.length) / current;
            let stiffness = if c.stiffness >= 1.0 || c.length == 0.0 {
                c.stiffness * scale
            } else {
                c.stiffness * scale * scale
            };
            let force = vector::mult(delta, difference * stiffness);
            let normal = vector::div(delta, current);
            let normal_velocity = vector::dot(normal, vector::sub(velocities[1], velocities[0]));
            for (id, point, sign) in [(c.body_a, c.point_a, -1.0), (c.body_b, c.point_b, 1.0)] {
                let Some(id) = id else { continue };
                let b = &mut engine.bodies[id.0 as usize];
                if b.is_static {
                    continue;
                }
                let share = b.inverse_mass / mass;
                let impulse = vector::mult(force, share * sign);
                b.constraint_impulse = vector::add(b.constraint_impulse, impulse);
                b.position = vector::add(b.position, impulse);
                if c.damping > 0.0 {
                    b.position_prev.x +=
                        sign * (c.damping * scale) * normal.x * normal_velocity * share;
                    b.position_prev.y +=
                        sign * (c.damping * scale) * normal.y * normal_velocity * share;
                }
                let torque = (vector::cross(point, force) / (mass + inertia))
                    * b.inverse_inertia
                    * (1.0 - c.angular_stiffness);
                b.constraint_impulse_angle += sign * torque;
                b.angle += sign * torque;
            }
        }
    }
}

// port of Constraint.postSolveAll
pub fn post_solve_all(engine: &mut Engine, bodies: &[BodyId]) {
    for &id in bodies {
        let b = &mut engine.bodies[id.0 as usize];
        if b.is_static { continue; }
        if b.constraint_impulse == Vector::default() && b.constraint_impulse_angle == 0.0 {
            continue;
        }
        b.is_sleeping = false;
        for v in &mut b.vertices {
            *v = vector::add(*v, b.constraint_impulse);
            if b.constraint_impulse_angle != 0.0 {
                *v = vector::add(
                    b.position,
                    vector::rotate(vector::sub(*v, b.position), b.constraint_impulse_angle),
                );
            }
        }
        if b.constraint_impulse_angle != 0.0 {
            for axis in &mut b.axes {
                *axis = vector::rotate(*axis, b.constraint_impulse_angle);
            }
        }
        body::update_bounds(b);
        b.constraint_impulse = vector::mult(b.constraint_impulse, 0.4);
        b.constraint_impulse_angle *= 0.4;
    }
}
