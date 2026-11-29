//! port of matter-js Engine (create, update) + Composite + Sleeping. Owner: batch `matter`.

use crate::game::mini_game::matter::body::Body;
use crate::game::mini_game::matter::constraint::Constraint;
use crate::game::mini_game::matter::detector::Pair;
use crate::game::mini_game::matter::{BodyId, ConstraintId, PairId};

/// Engine + its world Composite + Detector + Pairs, and the process-global Common state.
#[derive(Clone, Debug, Default)]
pub struct Engine {
    /// world composite `bodies`, in Composite order (`removed` ones are skipped)
    pub bodies: Vec<Body>,
    /// world composite `constraints`
    pub constraints: Vec<Constraint>,
    /// `pairs.table` / `pairs.list`
    pub pairs: Vec<Pair>,
    pub detector_bodies: Vec<BodyId>,
    pub world_modified: bool,
    pub gravity_x: f64,
    pub gravity_y: f64,
    pub gravity_scale: f64,
    pub position_iterations: f64,
    pub velocity_iterations: f64,
    pub constraint_iterations: f64,
    pub timing_timestamp: f64,
    pub timing_time_scale: f64,
    pub timing_last_delta: f64,
    pub timing_last_elapsed: f64,
    /// `Common._nextId` (process-global upstream)
    pub common_next_id: f64,
    /// `Common._seed` (process-global upstream)
    pub common_seed: f64,
    /// matter features reached but not ported (copied into the game's unsupported list)
    pub unsupported_features: Vec<String>,
}

impl Engine {
    pub fn unsupported(&mut self, feature: &str) {
        if !self.unsupported_features.iter().any(|f| f == feature) {
            self.unsupported_features.push(feature.to_string());
        }
    }
}

/// The `Events.on(engine, ..)` handlers, called at the upstream trigger points of Engine.update.
pub trait EngineEvents {
    fn before_update(&mut self, engine: &mut Engine) {}
    fn collision_start(&mut self, engine: &mut Engine, pairs: &[PairId]) {}
    fn collision_active(&mut self, engine: &mut Engine, pairs: &[PairId]) {}
    fn collision_end(&mut self, engine: &mut Engine, pairs: &[PairId]) {}
    fn after_update(&mut self, engine: &mut Engine) {}
}

// port of Engine.create({ gravity: { x: 0, y: 0 } })
pub fn create(gravity_x: f64, gravity_y: f64, common_next_id: f64, common_seed: f64) -> Engine {
    let mut e = Engine::default();
    e.gravity_x = gravity_x;
    e.gravity_y = gravity_y;
    e.common_next_id = common_next_id;
    e.common_seed = common_seed;
    super::common::next_id(&mut e); // Composite.create({label: "World"})
    e.position_iterations = 6.0;
    e.velocity_iterations = 4.0;
    e.constraint_iterations = 2.0;
    e.gravity_scale = 0.001;
    e.timing_time_scale = 1.0;
    e
}

// port of Engine.update(engine, delta) with its Events.trigger points
pub fn update(engine: &mut Engine, delta: f64, events: &mut dyn EngineEvents) {
    use super::{body, constraint, detector, resolver};
    let timestamp = engine.timing_timestamp;
    let delta = delta * engine.timing_time_scale;
    engine.timing_timestamp += delta;
    engine.timing_last_delta = delta;
    events.before_update(engine);
    let bodies: Vec<_> = engine
        .bodies
        .iter()
        .enumerate()
        .filter(|(_, b)| !b.removed)
        .map(|(i, _)| BodyId(i as u32))
        .collect();
    for &id in &bodies {
        let b = &mut engine.bodies[id.0 as usize];
        if b.is_static || b.is_sleeping {
            continue;
        }
        if (engine.gravity_x != 0.0 || engine.gravity_y != 0.0) && engine.gravity_scale != 0.0 {
            b.force.x += b.mass * engine.gravity_x * engine.gravity_scale;
            b.force.y += b.mass * engine.gravity_y * engine.gravity_scale;
        }
        if delta > 0.0 {
            body::update(engine, id, delta);
        }
    }
    let constraints = |engine: &mut Engine| {
        constraint::pre_solve_all(engine, &bodies);
        for _ in 0..engine.constraint_iterations as usize {
            constraint::solve_all(engine, delta);
        }
        constraint::post_solve_all(engine, &bodies);
    };
    // The upstream second pass uses allConstraints captured before collisionStart; a newly
    // acquired carousel item therefore starts pulling its avatar on the next tick.
    let constraint_count = engine.constraints.len();
    constraints(engine);
    let collisions = detector::collisions(engine);
    let (start, active, end) = detector::pairs_update(engine, collisions, timestamp);
    if !start.is_empty() {
        events.collision_start(engine, &start);
    }
    let pairs: Vec<_> = engine
        .pairs
        .iter()
        .enumerate()
        .filter(|(_, p)| p.is_active)
        .map(|(i, _)| PairId(i as u32))
        .collect();
    let damp = (20.0 / engine.position_iterations).clamp(0.0, 1.0);
    resolver::pre_solve_position(engine, &pairs);
    for _ in 0..engine.position_iterations as usize {
        resolver::solve_position(engine, &pairs, delta, damp);
    }
    resolver::post_solve_position(engine, &bodies);
    let new_constraints = engine.constraints.split_off(constraint_count);
    constraints(engine);
    engine.constraints.extend(new_constraints);
    resolver::pre_solve_velocity(engine, &pairs);
    for _ in 0..engine.velocity_iterations as usize {
        resolver::solve_velocity(engine, &pairs, delta);
    }
    for &id in &bodies {
        body::update_velocities(engine, id);
    }
    if !active.is_empty() {
        events.collision_active(engine, &active);
    }
    if !end.is_empty() {
        events.collision_end(engine, &end);
    }
    for id in bodies {
        let b = &mut engine.bodies[id.0 as usize];
        b.force = Default::default();
        b.torque = 0.0;
    }
    events.after_update(engine);
}

// port of Composite.add(world, body) / Composite.remove(world, body)
pub fn add_body(engine: &mut Engine, body: Body) -> BodyId {
    engine.world_modified = true;
    engine.bodies.push(body);
    BodyId(engine.bodies.len() as u32 - 1)
}
pub fn remove_body(engine: &mut Engine, body: BodyId) {
    if let Some(b) = engine.bodies.get_mut(body.0 as usize) {
        b.removed = true;
        engine.world_modified = true;
    }
}
pub fn add_constraint(engine: &mut Engine, constraint: Constraint) -> ConstraintId {
    engine.world_modified = true;
    engine.constraints.push(constraint);
    ConstraintId(engine.constraints.len() as u32 - 1)
}
pub fn remove_constraint(engine: &mut Engine, constraint: ConstraintId) {
    if let Some(c) = engine.constraints.get_mut(constraint.0 as usize) {
        c.removed = true;
        engine.world_modified = true;
    }
}

#[cfg(test)]
mod parity {
    use super::*;
    use crate::game::mini_game::matter::{body, constraint, vector::Vector};
    use serde::Deserialize;
    #[derive(Deserialize)]
    struct Frame {
        events: Vec<(String, String)>,
        rows: Vec<Vec<String>>,
    }
    #[derive(Deserialize)]
    struct Case {
        mode: String,
        frames: Vec<Frame>,
    }
    struct Events {
        events: Vec<(String, String)>,
        capture: bool,
        remove_on_contact: bool,
    }
    impl Events {
        fn record(&mut self, e: &Engine, name: &str, pairs: &[PairId]) {
            for p in pairs {
                self.events
                    .push((name.into(), e.pairs[p.0 as usize].id.clone()));
            }
        }
    }
    impl EngineEvents for Events {
        fn collision_start(&mut self, e: &mut Engine, p: &[PairId]) {
            self.record(e, "collisionStart", p);
            if self.remove_on_contact {
                self.remove_on_contact = false;
                remove_body(e, BodyId(2));
            }
            if self.capture {
                self.capture = false;
                constraint::create(e, Some(BodyId(1)), Some(BodyId(2)), None, None);
                e.bodies[1].collision_filter.mask = 0.0;
                e.bodies[2].collision_filter.mask = 0.0;
            }
        }
        fn collision_active(&mut self, e: &mut Engine, p: &[PairId]) {
            self.record(e, "collisionActive", p);
        }
        fn collision_end(&mut self, e: &mut Engine, p: &[PairId]) {
            self.record(e, "collisionEnd", p);
        }
    }
    #[test]
    fn seeded_matter_updates_match_every_body_and_event() {
        let cases: Vec<Case> = super::super::reference_fixture("engine.json");
        for case in cases {
            let mut e = create(0.0, 0.0, 17.0, 32.0);
            body::rectangle(
                &mut e,
                -10.0,
                0.0,
                10.0,
                200.0,
                body::BodyOptions {
                    is_static: true,
                    ..Default::default()
                },
            );
            body::circle(&mut e, 20.0, 0.0, 20.0, Default::default());
            body::circle(
                &mut e,
                55.0,
                2.0,
                25.0,
                body::BodyOptions {
                    restitution: Some(0.3),
                    ..Default::default()
                },
            );
            body::circle(
                &mut e,
                110.0,
                3.0,
                30.0,
                body::BodyOptions {
                    is_sensor: true,
                    ..Default::default()
                },
            );
            if case.mode == "constraint" {
                constraint::create(&mut e, Some(BodyId(1)), Some(BodyId(2)), Some(14.0), None);
            }
            let mut events = Events {
                events: vec![],
                capture: case.mode == "capture",
                remove_on_contact: case.mode == "remove-on-contact",
            };
            for (i, frame) in case.frames.into_iter().enumerate() {
                if i % 7 == 0 {
                    body::set_velocity(
                        &mut e,
                        BodyId(1),
                        Vector {
                            x: if i % 3 == 0 { -2.0 } else { 1.9 },
                            y: 0.131,
                        },
                    );
                }
                if i == 40 {
                    body::set_position(&mut e, BodyId(2), Vector { x: 114.1, y: 4.12 }, false);
                }
                if i == 76 {
                    remove_body(&mut e, BodyId(3));
                }
                events.events.clear();
                update(&mut e, [16.0, 10.0, 25.0][i % 3], &mut events);
                assert_eq!(events.events, frame.events, "{} tick {i}", case.mode);
                for (j, b) in e.bodies.iter().enumerate() {
                    let mut row = vec![
                        b.position.x,
                        b.position.y,
                        b.velocity.x,
                        b.velocity.y,
                        b.angle,
                        b.angular_velocity,
                        b.position_prev.x,
                        b.position_prev.y,
                        b.angle_prev,
                        b.constraint_impulse.x,
                        b.constraint_impulse.y,
                        b.position_impulse.x,
                        b.position_impulse.y,
                    ];
                    for v in b.axes.iter().chain(&b.vertices) {
                        row.extend([v.x, v.y]);
                    }
                    for (k, n) in row.iter().enumerate() {
                        assert_eq!(
                            format!("{:016x}", n.to_bits()),
                            frame.rows[j][k],
                            "{} tick {i} body {j} field {k}",
                            case.mode
                        );
                    }
                }
            }
        }
    }
}
