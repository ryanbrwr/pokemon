//! External Wave option residuals for the historical checkpoint evaluation CLI.
use crate::training::{KINDS, Learner};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
#[derive(Default)]
pub struct Settings {
    pub mode: Option<String>,
    pub early: Option<String>,
    pub late: Option<String>,
}
pub struct Residual {
    pub target_only: bool,
    early: Option<Learner>,
    late: Option<Learner>,
    pub document: Value,
}
impl Settings {
    pub fn argument(&mut self, k: &str, v: &str) -> bool {
        match k {
            "--rl-eval-option-residual-mode" => self.mode = Some(v.into()),
            "--rl-eval-option-residual-early" => self.early = Some(v.into()),
            "--rl-eval-option-residual-late" => self.late = Some(v.into()),
            _ => return false,
        }
        true
    }
    pub fn enabled(&self) -> bool {
        self.mode.is_some() || self.early.is_some() || self.late.is_some()
    }
    pub fn verify(&self) -> Result<(), String> {
        if !self.enabled()
            || matches!(self.mode.as_deref(), Some("target" | "joint"))
                && (self.early.is_some() || self.late.is_some())
        {
            Ok(())
        } else {
            Err("external residual requires a mode and fitted head".into())
        }
    }
    pub fn load(&self, base: &Path, model: &Learner) -> Result<Option<Residual>, String> {
        if !self.enabled() {
            return Ok(None);
        }
        let read = |p: &Path| fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
        let hash = format!("{:x}", Sha256::digest(read(base)?));
        let mut document = json!({"mode":self.mode});
        let mut head = |path: &Option<String>,
                        split: &str,
                        stages: [u32; 2]|
         -> Result<Option<Learner>, String> {
            let Some(p) = path else { return Ok(None) };
            let bytes = read(p.as_ref())?;
            let v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if v["schemaVersion"] != 1
                || v["kindOrder"] != json!(KINDS)
                || v["fitStageRange"] != json!(stages)
                || v["requiredBase"]["sha256"] != hash
            {
                return Err(format!(
                    "invalid external {split} residual schema, fit range, or base checkpoint hash"
                ));
            }
            let residual = model.with_external_residual(&v["parameters"])?;
            document[split] =
                json!({"path":p,"hash":format!("{:x}",Sha256::digest(bytes)),"stages":stages});
            Ok(Some(residual))
        };
        let early = head(&self.early, "early", [1, 13])?;
        let late = head(&self.late, "late", [14, 26])?;
        Ok(Some(Residual {
            target_only: self.mode.as_deref() == Some("target"),
            early,
            late,
            document,
        }))
    }
}
impl Residual {
    pub fn at(&self, stage: u32) -> Option<&Learner> {
        match stage {
            1..=13 => self.early.as_ref(),
            14..=26 => self.late.as_ref(),
            _ => None,
        }
    }
}
