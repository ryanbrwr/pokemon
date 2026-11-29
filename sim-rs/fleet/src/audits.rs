use super::process::Result;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Audits {
    fields: Value,
    critic: BTreeMap<u64, Vec<Value>>,
}
fn total(target: &mut Value, from: &Value) -> Result<()> {
    match from {
        Value::Object(map) => {
            if target.is_null() {
                *target = json!({});
            }
            for (k, v) in map {
                total(&mut target[k], v)?;
            }
        }
        Value::Array(items) => {
            if target.is_null() {
                *target = json!([]);
            }
            target
                .as_array_mut()
                .ok_or("invalid audit details")?
                .extend(items.clone());
        }
        Value::Number(n) => {
            let x = n
                .as_u64()
                .ok_or("audit count must be a nonnegative integer")?;
            *target = (target.as_u64().unwrap_or(0) + x).into();
        }
        _ => return Err("invalid audit counter".into()),
    }
    Ok(())
}
impl Audits {
    pub fn add(&mut self, key: u64, two: &[Value], flags: &[String]) -> Result<()> {
        let enabled = |opt: &str| flags.iter().any(|f| f == opt);
        for (arg, field, out) in [
            (
                "--capture-board-audit",
                "preFightBoards",
                "preFightBoardsByPair",
            ),
            (
                "--rl-eval-start-stage",
                "prefixHashes",
                "prefixHashesByPair",
            ),
        ] {
            if flags
                .iter()
                .any(|f| f == arg || f.starts_with(&format!("{arg}=")))
            {
                self.fields[out][key.to_string()] = json!([two[0][field], two[1][field]]);
            }
        }
        for game in two {
            for (arg, field, out) in [
                ("--capture-action-audit", "actionAudit", "actionAudit"),
                ("--capture-craft-parity", "craftParity", "craftParity"),
                (
                    "--capture-prep-state-visits",
                    "prepStateVisits",
                    "prepStateVisits",
                ),
                (
                    "--rl-foundation-lineup",
                    "lineupDecisions",
                    "lineupDecisions",
                ),
            ] {
                if enabled(arg) {
                    let v = game.get(field).ok_or_else(|| format!("missing {field}"))?;
                    if field == "lineupDecisions"
                        && v["accepted"].as_u64().unwrap_or(u64::MAX)
                            > v["proposed"].as_u64().unwrap_or(0)
                    {
                        return Err("invalid lineup decisions".into());
                    }
                    if field == "prepStateVisits" {
                        for row in v
                            .as_object()
                            .ok_or("missing preparation revisit counts")?
                            .values()
                        {
                            if row["unchanged"].as_u64().unwrap_or(0)
                                + row["revisits"].as_u64().unwrap_or(0)
                                > row["moves"].as_u64().unwrap_or(0)
                            {
                                return Err("invalid preparation revisit counts".into());
                            }
                        }
                    }
                    total(&mut self.fields[out], v)?;
                }
            }
            if enabled("--capture-prep-reversals") {
                let rev = &game["nativeRL"]["prepReversals"];
                for kind in ["move", "lock"] {
                    let selected = rev[format!("{kind}Selected")]
                        .as_u64()
                        .ok_or("invalid reversal count")?;
                    let offered = rev[format!("{kind}Offered")]
                        .as_u64()
                        .ok_or("invalid reversal count")?;
                    if selected > offered {
                        return Err("invalid reversal count".into());
                    }
                }
                total(&mut self.fields["prepReversals"], rev)?;
            }
            if enabled("--capture-critic") || enabled("--capture-critic-features") {
                let rows = game["criticForecasts"]
                    .as_array()
                    .ok_or("missing critic forecasts")?;
                self.critic.entry(key).or_default().extend(rows.clone());
            }
        }
        Ok(())
    }
    pub fn write(self, report: &mut Value, details: bool) -> Result<()> {
        if let Some(fields) = self.fields.as_object() {
            for (k, v) in fields {
                report[k] = v.clone();
            }
        }
        if self.critic.is_empty() {
            return Ok(());
        }
        let mut stages: BTreeMap<u64, Vec<(u64, f64, f64)>> = BTreeMap::new();
        for (&key, rows) in &self.critic {
            for v in rows {
                stages
                    .entry(v["stage"].as_u64().ok_or("invalid forecast stage")?)
                    .or_default()
                    .push((
                        key,
                        v["expectedPlace"]
                            .as_f64()
                            .ok_or("missing expected placement")?,
                        v["place"].as_f64().ok_or("missing actual placement")?,
                    ));
            }
        }
        for (stage, rows) in stages {
            let n = rows.len() as f64;
            let pred = rows.iter().map(|r| r.1).sum::<f64>() / n;
            let actual = rows.iter().map(|r| r.2).sum::<f64>() / n;
            let va = rows.iter().map(|r| (r.1 - pred).powi(2)).sum::<f64>();
            let vb = rows.iter().map(|r| (r.2 - actual).powi(2)).sum::<f64>();
            let corr = rows
                .iter()
                .map(|r| (r.1 - pred) * (r.2 - actual))
                .sum::<f64>();
            let mut errors = vec![];
            let total = rows.iter().map(|r| r.2).sum::<f64>();
            for key in self.critic.keys() {
                let held = rows.iter().filter(|r| r.0 == *key).collect::<Vec<_>>();
                if held.len() < rows.len() {
                    let mean =
                        (total - held.iter().map(|r| r.2).sum::<f64>()) / (n - held.len() as f64);
                    errors.extend(held.iter().map(|r| (mean - r.2).powi(2)));
                }
            }
            report["criticByStage"][stage.to_string()] = json!({"observations":rows.len(),"predictedPlace":pred,"meanPlace":actual,"rmse":(rows.iter().map(|r|(r.1-r.2).powi(2)).sum::<f64>()/n).sqrt(),"stageOnlyRmse":(!errors.is_empty()).then(||(errors.iter().sum::<f64>()/errors.len()as f64).sqrt()),"correlation":(va*vb!=0.).then(||corr/(va*vb).sqrt())});
        }
        if details {
            report["criticForecastsByPair"] = json!(self.critic);
        }
        Ok(())
    }
}
