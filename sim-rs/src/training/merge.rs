//! Port of full-match/merge-gradients.ts, retaining the seed order and optimizer scopes.
use super::*;
use serde_json::{Value, json};
use std::path::Path;
fn read(path: &str) -> Result<Value, String> {
    serde_json::from_slice(&std::fs::read(path).map_err(|e| format!("{path}: {e}"))?)
        .map_err(|e| format!("{path}: {e}"))
}
fn cohort(s: &Value) -> Vec<Value> {
    let mut c = Vec::new();
    for k in [
        "trace",
        "balancePhases",
        "foundation",
        "policy",
        "strategyWeight",
        "scriptedOpponentHash",
        // Ownership-group training (`--rl-own`): shards must own the same decision groups.
        "own",
    ] {
        c.push(s[k].clone());
    }
    for k in [
        "terminalCritic",
        "stopCriticEncoder",
        "balancePreparationStates",
        "strategyOnly",
        "lineupPolicy",
        "lineupSelector",
        "sparringBestWithinKind",
        "spendingMacros",
        "draftPolicy",
        "fullActions",
        "roundFeedbackCraftOnly",
        "trainRankedTargets",
        "advantageExponential",
        "stage20TownEconomyOnly",
        "earlyMarketOnly",
        "frozenPlacementCredit",
        "craftPlacementCredit",
        "craftFormation",
    ] {
        c.push(s.get(k).cloned().unwrap_or(json!(false)));
    }
    for (k, d) in [
        ("decisionTrace", 1.),
        ("earlyTerminalThrough", 0.),
        ("strategyStage", 0.),
        ("lineupBias", 0.7),
        ("scriptedSeats", 2.),
        ("learnerSeats", 4.),
        ("scriptedParticipation", 1.),
        ("lateLearnersFromStage", 0.),
        ("lateLearnersThroughStage", 0.),
        ("targetTemperature", 1.),
        ("greedyTargetMix", 0.),
        ("roundFeedback", 0.),
        ("prepReversalPenalty", 0.),
        ("searchTargetWeight", 0.),
        ("craftLabelWeight", 0.),
        ("craftPrior", 0.),
        ("searchCriticWeight", 0.),
        ("testRerollReward", 0.),
        ("normalizeAdvantage", 0.),
        ("hpReward", 0.),
        ("actorWeight", 1.),
    ] {
        c.push(json!(s.get(k).and_then(Value::as_f64).unwrap_or(d)))
    }
    c
}
fn scale(v: &mut Value, f: f64) -> Result<(), String> {
    if let Some(a) = v.as_array_mut() {
        for x in a {
            scale(x, f)?
        }
        return Ok(());
    }
    if let Some(map) = v.as_object_mut() {
        for x in map.values_mut() {
            scale(x, f)?
        }
        return Ok(());
    }
    *v = json!(v.as_f64().ok_or("expected gradient number")? * f);
    if v.is_null() {
        return Err("nonfinite scaled gradient".into());
    }
    Ok(())
}
/// One Adam step on a gradient tree: returns the step direction (bias-corrected m / (sqrt(v) + eps)) and the
/// new moments. Leaves that are not numbers (shape flags) pass through; absent moments start at zero.
fn adam(g: &Value, m: &Value, v: &Value, weight: f64, t: i32) -> (Value, Value, Value) {
    const B1: f64 = 0.9;
    const B2: f64 = 0.999;
    if let Some(x) = g.as_f64() {
        let x = x / weight;
        let m = B1 * m.as_f64().unwrap_or(0.) + (1. - B1) * x;
        let v = B2 * v.as_f64().unwrap_or(0.) + (1. - B2) * x * x;
        let direction = m / (1. - B1.powi(t)) / ((v / (1. - B2.powi(t))).sqrt() + 1e-8);
        return (json!(direction), json!(m), json!(v));
    }
    if let Some(rows) = g.as_array() {
        let mut out = (vec![], vec![], vec![]);
        for (i, x) in rows.iter().enumerate() {
            let (d, a, b) = adam(x, m.get(i).unwrap_or(&Value::Null), v.get(i).unwrap_or(&Value::Null), weight, t);
            out.0.push(d);
            out.1.push(a);
            out.2.push(b);
        }
        return (Value::Array(out.0), Value::Array(out.1), Value::Array(out.2));
    }
    if let Some(map) = g.as_object() {
        let mut out = (serde_json::Map::new(), serde_json::Map::new(), serde_json::Map::new());
        for (k, x) in map {
            let (d, a, b) = adam(x, m.get(k).unwrap_or(&Value::Null), v.get(k).unwrap_or(&Value::Null), weight, t);
            out.0.insert(k.clone(), d);
            out.1.insert(k.clone(), a);
            out.2.insert(k.clone(), b);
        }
        return (Value::Object(out.0), Value::Object(out.1), Value::Object(out.2));
    }
    (g.clone(), g.clone(), g.clone())
}
pub fn merge_cli(args: &[String]) -> Result<Value, String> {
    let mut positional = vec![];
    // `--adam=STATE.json`: RATE is an Adam learning rate on the mean gradient, with the moments kept in
    // STATE across updates (created when absent). Plain SGD on the cloned network is stiff: a rate that
    // moves the imitation loss at all overshoots within two updates.
    let mut adam_state = None;
    let mut actor = 1.;
    let mut kind = None;
    let mut schedule = None;
    let (mut late, mut both, mut town, mut market) = (false, false, false, false);
    for arg in args {
        if let Some(s) = arg.strip_prefix("--actor-scale=") {
            actor = s.parse::<f64>().map_err(|e| e.to_string())?
        } else if let Some(s) = arg.strip_prefix("--kind-actor-scale=") {
            kind = Some(s.parse::<f64>().map_err(|e| e.to_string())?)
        } else if let Some(s) = arg.strip_prefix("--adam=") {
            adam_state = Some(s.to_string())
        } else if let Some(s) = arg.strip_prefix("--sparring-schedule=") {
            schedule = Some(read(s)?)
        } else {
            match arg.as_str() {
                "--late-option-readout-only" => late = true,
                "--both-option-readouts-only" => both = true,
                "--stage20-town-economy-only" => town = true,
                "--early-market-only" => market = true,
                s if s.starts_with("--") => return Err(format!("unknown merge option {s}")),
                _ => positional.push(arg.as_str()),
            }
        }
    }
    if positional.len() < 5 {
        return Err("expected BASE OUTPUT RATE and at least two shards".into());
    }
    let rate: f64 = positional[2]
        .parse()
        .map_err(|_| "invalid optimizer rate")?;
    let ks = kind.unwrap_or(actor);
    if !rate.is_finite()
        || rate <= 0.
        || rate > 5000.
        || [actor, ks]
            .iter()
            .any(|v| !v.is_finite() || *v <= 0. || *v > 512.)
    {
        return Err("invalid optimizer scale".into());
    }
    let model = Learner::load(Path::new(positional[0]))?;
    let doc = &model.document;
    if kind.is_some() && !model.factorized_actions
        || [late, both, town, market].iter().filter(|x| **x).count() > 1
        || (late || both)
            && (doc.get("optionReadout").is_none() || model.move_visit_readout.is_some())
        || both && !model.factorized_actions
        || town && model.stage20_town_economy.is_none()
        || market && model.early_market.is_none()
    {
        return Err("invalid optimizer scope for checkpoint".into());
    }
    let digest = checkpoint_digest(doc)?;
    let mut shards = positional[3..]
        .iter()
        .map(|p| read(p))
        .collect::<Result<Vec<_>, _>>()?;
    shards.sort_by_key(|s| s["seed"].as_i64().unwrap_or(i64::MIN));
    if let Some(s) = &schedule
        && s.as_object().is_none_or(|m| m.len() != shards.len())
    {
        return Err("sparring schedule has incorrect length".into());
    }
    let mut gradient = empty_gradient(&model)?;
    let first = cohort(&shards[0]);
    let mut end = None;
    let mut total_games = 0u64;
    let mut weight = 0.;
    for s in &shards {
        let seed = s["seed"]
            .as_i64()
            .filter(|v| v.unsigned_abs() <= 9_007_199_254_740_991)
            .ok_or("invalid shard seed")?;
        let games = s["games"]
            .as_u64()
            .filter(|v| *v > 0 && *v <= 9_007_199_254_740_991)
            .ok_or("invalid game count")?;
        let w = s["weight"]
            .as_f64()
            .filter(|v| *v >= 0. && (town || market || *v > 0.))
            .ok_or("invalid shard weight")?;
        let yes = |k: &str| s[k].as_bool() == Some(true);
        let num = |k: &str, default: f64| s[k].as_f64().unwrap_or(default);
        let mix = num("greedyTargetMix", 0.);
        let trace = num("trace", -1.);
        let dt = num("decisionTrace", 1.);
        let rf = num("roundFeedback", 0.);
        if cohort(s) != first
            || s["baseHash"] != digest
            || s["baseUpdates"] != doc["updates"]
            || end.is_some_and(|n| seed < n)
            || !(1..=7).contains(&(num("learnerSeats", 4.) as i64))
        {
            return Err("inconsistent checkpoint, rollout settings or shard ranges".into());
        }
        if let Some(sched) = &schedule {
            let filename = sched[seed.to_string()]
                .as_str()
                .ok_or("missing scheduled opponent")?;
            if s["sparringHash"]
                != checkpoint_digest(&Learner::load(Path::new(filename))?.document)?
            {
                return Err("unexpected scheduled opponent".into());
            }
        } else if s["sparringHash"] != shards[0]["sparringHash"] {
            return Err("sparring opponents differ".into());
        }
        let fixed_seats = matches!(s["scriptedSeats"].as_u64(), Some(3 | 4))
            && s["scriptedOpponentHash"]
                .as_str()
                .is_some_and(|x| !x.is_empty())
            && num("scriptedParticipation", 1.) == 1.;
        if yes("craftPlacementCredit") && (!both || !yes("bothOptionReadoutsOnly") || !fixed_seats)
            || yes("bothOptionReadoutsOnly") && !both
            || both
                && (!yes("fullActions")
                    || !(0. ..=1.).contains(&trace)
                    || trace != 1.
                        && (!yes("terminalCritic") || rf != 0. || yes("craftPlacementCredit"))
                    || dt != 1.
                    || yes("frozenPlacementCredit")
                    || rf != 0. && (!yes("roundFeedbackCraftOnly") || !fixed_seats))
        {
            return Err("invalid readout gradient cohort".into());
        }
        if late && !yes("terminalCritic") && (trace != 1. || dt != 1. || rf != 0.) {
            return Err("invalid late-readout gradient cohort".into());
        }
        let revisit = model.move_visit_readout.is_some();
        if yes("stage20TownEconomyOnly") != town
            || yes("earlyMarketOnly") != market
            || (market || town || revisit)
                && (!yes("fullActions") || trace != 1. || dt != 1. || rf != 0.)
            || (market || town)
                && (yes("terminalCritic")
                    || yes("stopCriticEncoder")
                    || num("earlyTerminalThrough", 0.) != 0.
                    || yes("balancePreparationStates")
                    || yes("advantageExponential"))
            || (market || revisit)
                && (yes("frozenPlacementCredit")
                    || yes("trainRankedTargets")
                    || num("prepReversalPenalty", 0.) != 0.
                    || !(0. ..1.).contains(&mix)
                    || mix > 0. && num("targetTemperature", 1.) != 1.)
            || town && (mix != 0. || num("targetTemperature", 1.) != 1.)
        {
            return Err("incompatible specialized gradient cohort".into());
        }
        add_gradient(&mut gradient, &s["gradient"])?;
        weight += w;
        total_games = total_games
            .checked_add(games)
            .ok_or("game count overflow")?;
        end = Some(seed.checked_add(games as i64).ok_or("seed overflow")?);
    }
    let context = model.context_width();
    for row in gradient["actor"].as_array_mut().unwrap() {
        for (i, v) in row.as_array_mut().unwrap().iter_mut().enumerate() {
            scale(v, if i < context { ks } else { actor })?
        }
    }
    for (key, factor) in [
        ("identity", actor),
        ("kindOptions", ks),
        ("moveIntents", actor),
        ("lateBoardEffects", actor),
        ("moveVisitReadout", actor),
    ] {
        if let Some(v) = gradient.get_mut(key) {
            scale(v, factor)?
        }
    }
    for (key, groups) in [
        ("optionReadout", ["early", "late"]),
        ("earlyMarket", ["buy", "remove"]),
    ] {
        if let Some(v) = gradient.get_mut(key) {
            if key == "earlyMarket" && !market {
                continue;
            }
            for g in groups {
                scale(&mut v[g]["kind"], ks)?;
                scale(&mut v[g]["target"], actor)?
            }
        }
    }
    let mut divisor = if town || market { weight.max(1.) } else { weight };
    if let Some(path) = &adam_state {
        if town || market || late || both {
            return Err("--adam does not combine with a specialized optimizer scope".into());
        }
        let state = if Path::new(path).is_file() { read(path)? } else { json!({"t":0}) };
        let t = state["t"].as_i64().unwrap_or(0) as i32 + 1;
        let (direction, m, v) = adam(&gradient, &state["m"], &state["v"], divisor, t);
        let mut bytes = js_json(&json!({"t":t,"m":m,"v":v}), false)?;
        bytes.push(b'\n');
        std::fs::write(path, bytes).map_err(|e| format!("{path}: {e}"))?;
        gradient = direction;
        divisor = 1.;
    }
    let mut next = apply_gradient(
        &model,
        &gradient,
        rate / divisor,
        if town { ks } else { 1. },
        town,
        market,
    )?;
    if late || both {
        let mut frozen = doc.clone();
        for key in ["updates", "critic"] {
            frozen[key] = next[key].take()
        }
        frozen["optionReadout"]["late"] = next["optionReadout"]["late"].take();
        if both {
            frozen["optionReadout"]["early"] = next["optionReadout"]["early"].take()
        }
        next = frozen;
    }
    let s = &shards[0];
    let mut report = json!({"update":next["updates"],"baseHash":digest,"games":total_games,"shards":shards.len(),"effectiveDecisions":crate::js::round(weight),"rate":rate,"actorScale":actor});
    if let Some(v) = kind {
        report["kindActorScale"] = json!(v)
    }
    if s["learnerSeats"].is_u64() {
        report["learnerSeats"] = s["learnerSeats"].clone()
    }
    for key in ["optionReadout", "moveVisitReadout"] {
        if doc.get(key).is_some() {
            report[key] = json!(true)
        }
    }
    if (model.move_visit_readout.is_some() || market)
        && s["greedyTargetMix"].as_f64().unwrap_or(0.) != 0.
    {
        report["greedyTargetMix"] = s["greedyTargetMix"].clone()
    }
    for (key, on) in [
        ("lateOptionReadoutOnly", late),
        ("bothOptionReadoutsOnly", both),
    ] {
        if on {
            report[key] = json!(true)
        }
    }
    if both && s["trace"].as_f64() != Some(1.) {
        report["placementTrace"] = s["trace"].clone();
        report["terminalCritic"] = json!(true)
    }
    for (key, on) in [
        ("craftPlacementCredit", s["craftPlacementCredit"] == true),
        ("stage20TownEconomyOnly", town),
        ("earlyMarketOnly", market),
    ] {
        if on {
            report[key] = json!(true)
        }
    }
    if s["craftPrior"].as_f64().is_some_and(|w| w > 0.) {
        report["craftPrior"] = s["craftPrior"].clone()
    }
    if s["craftLabelWeight"].as_f64().is_some_and(|w| w > 0.) {
        report["craftLabelWeight"] = s["craftLabelWeight"].clone()
    }
    if s["own"].is_string() {
        report["own"] = s["own"].clone()
    }
    if adam_state.is_some() {
        report["adam"] = json!(true)
    }
    if s["searchTargetWeight"].as_f64().is_some_and(|w| w > 0.) {
        report["searchTargetWeight"] = s["searchTargetWeight"].clone()
    }
    report["checkpointHash"] = json!(checkpoint_digest(&next)?);
    write_checkpoint(Path::new(positional[1]), &next)?;
    Ok(report)
}
