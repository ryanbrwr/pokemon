//! port of matter-js Body + Bodies + Vertices + Bounds + Axes + Sleeping.set. Owner: batch `matter`.

use crate::game::mini_game::matter::vector::Vector;
use crate::game::mini_game::matter::{BodyId, Engine};

#[derive(Clone, Debug, Default)]
pub struct CollisionFilter {
    pub category: f64,
    pub mask: f64,
    pub group: f64,
}

/// matter Body (fields the subset reads/writes)
#[derive(Clone, Debug, Default)]
pub struct Body {
    pub id: f64,
    pub label: String,
    pub removed: bool,
    pub is_static: bool,
    pub is_sensor: bool,
    pub is_sleeping: bool,
    pub position: Vector,
    pub position_prev: Vector,
    pub velocity: Vector,
    pub angle: f64,
    pub angle_prev: f64,
    pub angular_velocity: f64,
    pub force: Vector,
    pub torque: f64,
    pub speed: f64,
    pub angular_speed: f64,
    pub motion: f64,
    pub vertices: Vec<Vector>,
    pub axes: Vec<Vector>,
    pub bounds_min: Vector,
    pub bounds_max: Vector,
    pub mass: f64,
    pub inverse_mass: f64,
    pub inertia: f64,
    pub inverse_inertia: f64,
    pub density: f64,
    pub restitution: f64,
    pub friction: f64,
    pub friction_static: f64,
    pub friction_air: f64,
    pub slop: f64,
    pub time_scale: f64,
    pub delta_time: f64,
    pub circle_radius: f64,
    pub collision_filter: CollisionFilter,
    pub position_impulse: Vector,
    pub constraint_impulse: Vector,
    pub constraint_impulse_angle: f64,
    pub total_contacts: f64,
}

/// `Bodies.*` options the mini-game passes
#[derive(Clone, Debug, Default)]
pub struct BodyOptions {
    pub is_static: bool,
    pub restitution: Option<f64>,
    pub is_sensor: bool,
    pub label: Option<String>,
    pub collision_filter_mask: Option<f64>,
}

use super::{common, engine, vector};
const BASE_DELTA: f64 = 1000.0 / 60.0;

// port of Bodies.circle / Bodies.polygon
pub fn circle(engine: &mut Engine, x: f64, y: f64, radius: f64, options: BodyOptions) -> BodyId {
    let mut sides = radius.clamp(10.0, 25.0).ceil() as usize;
    sides += sides % 2;
    let theta = 2.0 * std::f64::consts::PI / sides as f64;
    let vertices = (0..sides)
        .map(|i| {
            let angle = theta * 0.5 + i as f64 * theta;
            // Bodies.polygon formats each coordinate with toFixed(3), then parses the path.
            let fixed = |n| {
                ryu_js::Buffer::new()
                    .format_to_fixed(n, 3)
                    .parse()
                    .unwrap_or(0.0)
            };
            Vector {
                x: fixed(crate::js::cos(angle) * radius),
                y: fixed(crate::js::sin(angle) * radius),
            }
        })
        .collect();
    create(
        engine,
        Vector { x, y },
        vertices,
        radius,
        "Circle Body",
        options,
    )
}

// port of Bodies.rectangle
pub fn rectangle(
    engine: &mut Engine,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    options: BodyOptions,
) -> BodyId {
    let vertices = vec![
        Vector::default(),
        Vector { x: width, y: 0.0 },
        Vector {
            x: width,
            y: height,
        },
        Vector { x: 0.0, y: height },
    ];
    create(
        engine,
        Vector { x, y },
        vertices,
        0.0,
        "Rectangle Body",
        options,
    )
}

// port of Body.create, Body.setVertices, Vertices.centre/area/inertia and Axes.fromVertices.
fn create(
    engine: &mut Engine,
    position: Vector,
    mut vertices: Vec<Vector>,
    radius: f64,
    label: &str,
    options: BodyOptions,
) -> BodyId {
    let id = common::next_id(engine);
    let mut area = 0.0;
    let mut centre = Vector::default();
    let mut axes = Vec::new();
    let mut gradients = Vec::new();
    for i in 0..vertices.len() {
        let previous = vertices[(i + vertices.len() - 1) % vertices.len()];
        let a = vertices[i];
        let b = vertices[(i + 1) % vertices.len()];
        area += (previous.x - a.x) * (previous.y + a.y);
        centre = vector::add(centre, vector::mult(vector::add(a, b), vector::cross(a, b)));
        let normal = vector::normalise(Vector {
            x: b.y - a.y,
            y: a.x - b.x,
        });
        let gradient = if normal.y == 0.0 {
            f64::INFINITY
        } else {
            normal.x / normal.y
        };
        let key = ryu_js::Buffer::new()
            .format_to_fixed(gradient, 3)
            .to_owned();
        if let Some(index) = gradients.iter().position(|x| *x == key) {
            axes[index] = normal;
        } else {
            gradients.push(key);
            axes.push(normal);
        }
    }
    area /= 2.0;
    centre = vector::div(centre, 6.0 * area);
    for vertex in &mut vertices {
        *vertex = vector::sub(*vertex, centre);
    }
    let mass = 0.001 * area.abs();
    let mut numerator = 0.0;
    let mut denominator = 0.0;
    for i in 0..vertices.len() {
        let a = vertices[i];
        let b = vertices[(i + 1) % vertices.len()];
        let cross = vector::cross(b, a).abs();
        numerator += cross * (vector::dot(b, b) + vector::dot(b, a) + vector::dot(a, a));
        denominator += cross;
    }
    let inertia = 4.0 * ((mass / 6.0) * (numerator / denominator));
    for vertex in &mut vertices {
        *vertex = vector::add(*vertex, position);
    }
    let mut body = Body {
        id,
        label: options.label.unwrap_or_else(|| label.to_string()),
        is_static: options.is_static,
        is_sensor: options.is_sensor,
        position,
        position_prev: position,
        vertices,
        axes,
        mass,
        inverse_mass: 1.0 / mass,
        inertia,
        inverse_inertia: 1.0 / inertia,
        density: mass / area.abs(),
        restitution: options.restitution.unwrap_or(0.0),
        friction: 0.1,
        friction_static: 0.5,
        friction_air: 0.01,
        slop: 0.05,
        time_scale: 1.0,
        delta_time: BASE_DELTA,
        circle_radius: radius,
        collision_filter: CollisionFilter {
            category: 1.0,
            mask: options.collision_filter_mask.unwrap_or(4294967295.0),
            group: 0.0,
        },
        ..Default::default()
    };
    if body.is_static {
        body.mass = f64::INFINITY;
        body.inertia = f64::INFINITY;
        body.density = f64::INFINITY;
        body.inverse_mass = 0.0;
        body.inverse_inertia = 0.0;
        body.restitution = 0.0;
        body.friction = 1.0;
    } else {
        common::random(engine, 0.0, 1.0); // Common.choose(defaultFillStyle)
    }
    update_bounds(&mut body);
    engine::add_body(engine, body)
}

// port of Bounds.update
pub(super) fn update_bounds(body: &mut Body) {
    body.bounds_min = Vector {
        x: f64::INFINITY,
        y: f64::INFINITY,
    };
    body.bounds_max = Vector {
        x: f64::NEG_INFINITY,
        y: f64::NEG_INFINITY,
    };
    for v in &body.vertices {
        body.bounds_min.x = body.bounds_min.x.min(v.x);
        body.bounds_min.y = body.bounds_min.y.min(v.y);
        body.bounds_max.x = body.bounds_max.x.max(v.x);
        body.bounds_max.y = body.bounds_max.y.max(v.y);
    }
    if body.velocity.x > 0.0 {
        body.bounds_max.x += body.velocity.x;
    } else {
        body.bounds_min.x += body.velocity.x;
    }
    if body.velocity.y > 0.0 {
        body.bounds_max.y += body.velocity.y;
    } else {
        body.bounds_min.y += body.velocity.y;
    }
}

// port of Body.setPosition
pub fn set_position(engine: &mut Engine, id: BodyId, position: Vector, update_velocity: bool) {
    let body = &mut engine.bodies[id.0 as usize];
    let delta = vector::sub(position, body.position);
    if update_velocity {
        body.position_prev = body.position;
        body.velocity = delta;
        body.speed = vector::magnitude(delta);
    } else {
        body.position_prev = vector::add(body.position_prev, delta);
    }
    body.position = vector::add(body.position, delta);
    for v in &mut body.vertices {
        *v = vector::add(*v, delta);
    }
    update_bounds(body);
}

// port of Body.setVelocity
pub fn set_velocity(engine: &mut Engine, id: BodyId, velocity: Vector) {
    let b = &mut engine.bodies[id.0 as usize];
    let scale = b.delta_time / BASE_DELTA;
    b.position_prev = vector::sub(b.position, vector::mult(velocity, scale));
    b.velocity = vector::div(vector::sub(b.position, b.position_prev), scale);
    b.speed = vector::magnitude(b.velocity);
}

// port of Body.update
pub fn update(engine: &mut Engine, id: BodyId, dt: f64) {
    let b = &mut engine.bodies[id.0 as usize];
    let delta = dt * b.time_scale;
    let correction = delta
        / if b.delta_time == 0.0 {
            delta
        } else {
            b.delta_time
        };
    let friction = 1.0 - b.friction_air * (delta / BASE_DELTA);
    let previous = vector::mult(vector::sub(b.position, b.position_prev), correction);
    let squared = delta * delta;
    b.velocity = vector::add(
        vector::mult(previous, friction),
        vector::mult(vector::div(b.force, b.mass), squared),
    );
    b.position_prev = b.position;
    b.position = vector::add(b.position, b.velocity);
    b.delta_time = delta;
    b.angular_velocity =
        (b.angle - b.angle_prev) * friction * correction + (b.torque / b.inertia) * squared;
    b.angle_prev = b.angle;
    b.angle += b.angular_velocity;
    for v in &mut b.vertices {
        *v = vector::add(*v, b.velocity);
        if b.angular_velocity != 0.0 {
            *v = vector::add(
                b.position,
                vector::rotate(vector::sub(*v, b.position), b.angular_velocity),
            );
        }
    }
    if b.angular_velocity != 0.0 {
        for axis in &mut b.axes {
            *axis = vector::rotate(*axis, b.angular_velocity);
        }
    }
    update_bounds(b);
}

// port of Body.updateVelocities
pub fn update_velocities(engine: &mut Engine, id: BodyId) {
    let b = &mut engine.bodies[id.0 as usize];
    let scale = BASE_DELTA / b.delta_time;
    b.velocity = vector::mult(vector::sub(b.position, b.position_prev), scale);
    b.speed = vector::magnitude(b.velocity);
    b.angular_velocity = (b.angle - b.angle_prev) * scale;
    b.angular_speed = b.angular_velocity.abs();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Case {
        radius: f64,
        frames: Vec<Vec<String>>,
        next: f64,
        seed: f64,
    }

    fn signature(b: &Body) -> Vec<String> {
        let mut values = vec![
            b.id,
            b.mass,
            b.inertia,
            b.inverse_mass,
            b.inverse_inertia,
            b.density,
            b.position.x,
            b.position.y,
            b.position_prev.x,
            b.position_prev.y,
            b.velocity.x,
            b.velocity.y,
            b.angle,
            b.angular_velocity,
            b.speed,
            b.bounds_min.x,
            b.bounds_min.y,
            b.bounds_max.x,
            b.bounds_max.y,
        ];
        for v in b.axes.iter().chain(&b.vertices) {
            values.extend([v.x, v.y]);
        }
        values
            .iter()
            .map(|x| format!("{:016x}", x.to_bits()))
            .collect()
    }
    #[test]
    fn town_body_geometry_matches_matter_bits() {
        let cases: Vec<Case> = super::super::reference_fixture("bodies.json");
        for case in cases {
            let mut e = engine::create(0.0, 0.0, 9.0, 3.0);
            let id = if case.radius == 0.0 {
                rectangle(
                    &mut e,
                    -50.0,
                    -70.0,
                    2000.0,
                    40.0,
                    BodyOptions {
                        is_static: true,
                        ..Default::default()
                    },
                )
            } else {
                circle(&mut e, 335.0, 235.0, case.radius, Default::default())
            };
            let mut frames = vec![signature(&e.bodies[id.0 as usize])];
            set_position(&mut e, id, Vector { x: 10.123, y: 5.31 }, false);
            frames.push(signature(&e.bodies[id.0 as usize]));
            set_velocity(&mut e, id, Vector { x: 2.33, y: -1.78 });
            frames.push(signature(&e.bodies[id.0 as usize]));
            if case.radius > 0.0 {
                for dt in [16.0, 1.0, 25.0, 16.0, 500.0 / 3.0] {
                    update(&mut e, id, dt);
                    update_velocities(&mut e, id);
                    frames.push(signature(&e.bodies[id.0 as usize]));
                }
            }
            assert_eq!(case.frames.len(), frames.len());
            for (frame, (actual, expected)) in frames.iter().zip(case.frames).enumerate() {
                assert_eq!(
                    actual.len(),
                    expected.len(),
                    "axes/vertices at radius {}",
                    case.radius
                );
                for (i, (a, b)) in actual.iter().zip(expected).enumerate() {
                    assert_eq!(*a, b, "radius {} frame {frame} field {i}", case.radius);
                }
            }
            assert_eq!((e.common_next_id, e.common_seed), (case.next, case.seed));
        }
    }
}
