//! Standalone Rust self-play worker for headless policy evaluation and training.
pub mod actions;
pub mod batch_env;
pub mod entity_net;
pub mod human_meta;
pub mod holdout_guard;
pub mod ghost;
pub mod resources;
pub mod gpu_client;
pub mod observation;
pub mod rich_observation;
pub mod schedule;
pub mod lobby;
pub mod features;
pub mod validation;
pub mod annotations;
pub mod actors;
mod audit;
pub mod trainer;
pub mod evaluation;
pub mod daemon;
mod history;
pub mod value;
pub mod spending;
pub mod rollout_search;
pub mod decision_search;
pub mod expert;
pub mod metrics;
mod stage;
pub mod league;
pub(crate) mod anchors;
mod decision_audit;
pub(crate) mod gold;
mod studies;
pub mod interventions;

pub mod control;
pub(crate) mod craft_capture;

pub mod foundation;

pub mod residual;
pub mod bench;

pub mod finish_sweep;
pub mod final_boards;
pub mod calibration_capture;
