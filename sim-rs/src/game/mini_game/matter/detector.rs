//! port of matter-js Detector (broadphase sorted by bounds.min.x) + Pair/Pairs. Owner: batch `matter`.

use crate::game::mini_game::matter::{BodyId, Engine, PairId};

#[derive(Clone, Debug, Default)]
pub struct Contact {
    pub vertex: Option<(BodyId, usize)>,
    pub normal_impulse: f64,
    pub tangent_impulse: f64,
}
#[derive(Clone, Debug, Default)]
pub struct Pair {
    /// `Pair.id(bodyA, bodyB)` ("A" + min id + "B" + max id)
    pub id: String,
    pub body_a: Option<BodyId>,
    pub body_b: Option<BodyId>,
    pub is_active: bool,
    pub is_sensor: bool,
    pub separation: f64,
    pub contacts: [Contact; 2],
    pub time_created: f64,
    pub time_updated: f64,
    pub inverse_mass: f64,
    pub friction: f64,
    pub friction_static: f64,
    pub restitution: f64,
    pub slop: f64,
    /// Collision record (normal, tangent, depth, penetration, supports) as computed by Collision.collides
    pub collision: crate::game::mini_game::matter::collision::Collision,
}

// port of Detector.collisions(detector) -> collisions in broadphase order
pub fn collisions(
    engine: &mut Engine,
) -> Vec<crate::game::mini_game::matter::collision::Collision> {
    if engine.world_modified {
        engine.detector_bodies = engine
            .bodies
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.removed)
            .map(|(i, _)| BodyId(i as u32))
            .collect();
        engine.world_modified = false;
    }
    engine.detector_bodies.sort_by(|a, b| {
        engine.bodies[a.0 as usize]
            .bounds_min
            .x
            .partial_cmp(&engine.bodies[b.0 as usize].bounds_min.x)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut collisions = Vec::new();
    for i in 0..engine.detector_bodies.len() {
        let ai = engine.detector_bodies[i];
        for j in i + 1..engine.detector_bodies.len() {
            let bi = engine.detector_bodies[j];
            let a = &engine.bodies[ai.0 as usize];
            let b = &engine.bodies[bi.0 as usize];
            if b.bounds_min.x > a.bounds_max.x {
                break;
            }
            if a.bounds_max.y < b.bounds_min.y
                || a.bounds_min.y > b.bounds_max.y
                || ((a.is_static || a.is_sleeping) && (b.is_static || b.is_sleeping))
                || !can_collide(&a.collision_filter, &b.collision_filter)
            {
                continue;
            }
            if let Some(c) = super::collision::collides(engine, ai, bi) {
                collisions.push(c);
            }
        }
    }
    collisions
}

// port of Detector.canCollide(filterA, filterB)
pub fn can_collide(
    a: &crate::game::mini_game::matter::body::CollisionFilter,
    b: &crate::game::mini_game::matter::body::CollisionFilter,
) -> bool {
    if a.group == b.group && a.group != 0.0 {
        return a.group > 0.0;
    }
    ((a.mask as i64 & b.category as i64) != 0) && ((b.mask as i64 & a.category as i64) != 0)
}

// port of Pairs.update(pairs, collisions, timestamp) -> (collisionStart, collisionActive, collisionEnd)
pub fn pairs_update(
    engine: &mut Engine,
    collisions: Vec<crate::game::mini_game::matter::collision::Collision>,
    timestamp: f64,
) -> (Vec<PairId>, Vec<PairId>, Vec<PairId>) {
    let mut start = Vec::new();
    let mut active = Vec::new();
    let mut end = Vec::new();
    for c in collisions {
        let (Some(ai), Some(bi)) = (c.body_a, c.body_b) else {
            continue;
        };
        let a = &engine.bodies[ai.0 as usize];
        let b = &engine.bodies[bi.0 as usize];
        let existing = engine
            .pairs
            .iter()
            .position(|p| p.is_active && p.body_a == Some(ai) && p.body_b == Some(bi));
        let index = if let Some(i) = existing {
            active.push(PairId(i as u32));
            i
        } else {
            let i = engine.pairs.len();
            engine.pairs.push(Pair {
                id: format!("{}:{}", base36(a.id), base36(b.id)),
                body_a: Some(ai),
                body_b: Some(bi),
                is_sensor: a.is_sensor || b.is_sensor,
                time_created: timestamp,
                ..Default::default()
            });
            start.push(PairId(i as u32));
            i
        };
        let p = &mut engine.pairs[index];
        p.is_active = true;
        p.time_updated = timestamp;
        p.separation = c.depth;
        p.inverse_mass = a.inverse_mass + b.inverse_mass;
        p.friction = a.friction.min(b.friction);
        p.friction_static = a.friction_static.max(b.friction_static);
        p.restitution = a.restitution.max(b.restitution);
        p.slop = a.slop.max(b.slop);
        let first = c.vertices.first().copied();
        // Upstream reuses the second support slot when supportCount drops to one.
        let second = c.vertices.get(1).copied().or_else(|| {
            if existing.is_some() {
                p.contacts[1].vertex
            } else {
                None
            }
        });
        if p.contacts[1].vertex == first || p.contacts[0].vertex == second {
            p.contacts.swap(0, 1);
        }
        p.contacts[0].vertex = first;
        p.contacts[1].vertex = second;
        p.collision = c;
    }
    for (i, p) in engine.pairs.iter_mut().enumerate() {
        if p.is_active && p.time_updated < timestamp {
            p.is_active = false;
            end.push(PairId(i as u32));
        }
    }
    (start, active, end)
}

// port of Pair.id (numeric id.toString(36))
fn base36(id: f64) -> String {
    let mut n = id as u64;
    let mut chars = Vec::new();
    loop {
        chars.push(char::from_digit((n % 36) as u32, 36).unwrap());
        n /= 36;
        if n == 0 {
            break;
        }
    }
    chars.into_iter().rev().collect()
}
