//! Bit-exact port of the matter-js 0.20.0 subset the town mini-game reaches (see
//! game-parity-survey.json `dependencies`): Common (extend/clone/nextId/clamp; the seeded
//! `Common.random` only feeds render colors but advances process-global state), Vector,
//! Vertices, Bounds, Axes, Body (create/set/setPosition/setVelocity/update/updateVelocities),
//! Bodies.circle/rectangle/polygon, Composite (add/remove/allBodies/allConstraints),
//! Constraint (create/preSolveAll/solveAll/solve/postSolveAll), Detector (collisions,
//! canCollide, sort by bounds.min.x), Collision (collides, SAT overlap, supports), Pair/Pairs,
//! Contact, Resolver (pre/solve/post position and velocity), Sleeping.set, Engine.update.
//! Owner: batch `matter`. One Rust file per matter module; JS numbers are f64 with `crate::js`
//! helpers (Math.sqrt/atan2/cos/sin through js::*). Process-global counters (`Common._nextId`,
//! `Common._seed`) are fields of `Engine` initialised from the game config (GAME.md §5).
pub mod body;
pub mod collision;
pub mod common;
pub mod constraint;
pub mod detector;
pub mod engine;
pub mod resolver;
pub mod vector;

pub use engine::Engine;

/// Index of a body in `Engine::bodies` (stable; removed bodies are tombstoned)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BodyId(pub u32);

/// Index of a constraint in `Engine::constraints`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ConstraintId(pub u32);

/// Index of a pair in `Engine::pairs`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PairId(pub u32);

#[cfg(test)]
fn reference_fixture<T: serde::de::DeserializeOwned>(name: &str) -> T {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("game-parity/matter");
    let root = std::env::var_os("PAC_MATTER_FIXTURES").map(std::path::PathBuf::from).unwrap_or_else(|| {
        // Both body fixtures have identical bits. Engine rotation accumulates target-specific V8 rounding.
        if name == "engine.json" && cfg!(target_arch = "x86_64") { fixtures.join("linux-x64") } else { fixtures }
    });
    serde_json::from_reader(std::fs::File::open(root.join(name)).unwrap()).unwrap()
}
