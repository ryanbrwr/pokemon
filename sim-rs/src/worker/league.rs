//! Native evolutionary policy league and mirrored finalist selection.
use super::{
    lobby,
    schedule::{MatchResult, retained_parallel, shuffle, validation_report, validation_seats},
    validation::{config, entrant},
};
use crate::{
    js::Rng,
    policy::{POLICY_BOUNDS, Policy},
    training::write_checkpoint,
};
use serde_json::{Value, json};
use std::path::Path;

fn specialist(parent: &Value, id: &str, patch: Value) -> Value {
    let mut policy = parent["policy"].clone();
    policy
        .as_object_mut()
        .unwrap()
        .extend(patch.as_object().unwrap().clone());
    json!({"id":id,"policy":policy})
}
fn offspring(parent: &Value, donor: Option<&Value>, id: &str, rng: &mut Rng) -> Value {
    let mut child = specialist(parent, id, json!({}));
    let policy = &mut child["policy"];
    if let Some(donor) = donor
        && rng.next() < 0.65
    {
        let mut differing: Vec<_> = POLICY_BOUNDS
            .iter()
            .map(|(k, _, _)| *k)
            .filter(|&k| policy[k] != donor["policy"][k])
            .collect();
        shuffle(&mut differing, rng);
        for key in differing.into_iter().take(2) {
            policy[key] = donor["policy"][key].clone();
        }
    }
    let mut keys = POLICY_BOUNDS.to_vec();
    shuffle(&mut keys, rng);
    let refined = donor.is_some();
    let count = if refined {
        1 + (rng.next() * 3.) as usize
    } else {
        4 + (rng.next() * 5.) as usize
    };
    for (key, low, high) in keys.into_iter().take(count) {
        let width = (((high - low) as f64
            * if refined {
                0.10
            } else {
                0.18 + rng.next() * 0.18
            })
        .round() as i64)
            .max(1);
        let old = policy[key].as_i64().unwrap();
        let add = if refined && old <= low {
            true
        } else if refined && old >= high {
            false
        } else {
            rng.next() >= 0.5
        };
        policy[key] = json!((old + if add { width } else { -width }).clamp(low, high));
    }
    child
}
fn initial(
    baseline: &Value,
    parent: Option<&Value>,
    rival: &Value,
    late: bool,
    frontier: bool,
    endgame: bool,
    refined: bool,
    rng: &mut Rng,
) -> Vec<Value> {
    let baseline_mutant = offspring(baseline, None, "g0-m0", rng);
    let mut population = vec![if refined {
        rival.clone()
    } else {
        baseline.clone()
    }];
    macro_rules! specialists {($base:expr, $(($id:literal,$settings:tt)),+ $(,)?)=>{ $(population.push(specialist($base,$id,json!($settings)));)+ }}
    if let Some(p) = parent {
        population.push(p.clone());
        if frontier {
            specialists!(p,("focus",{"verticalPlan":1,"traitRewardFit":1}),("market",{"marketDiscipline":1,"lateHorizon":2}),("roles",{"fittedLineup":1,"lateLineup":1,"draftRoles":1,"lateDraft":1}),("craft",{"combatCraft":1,"pveTactics":1,"traitRewardFit":1}),("focus-market",{"verticalPlan":1,"marketDiscipline":2,"lateReserve":9}),("focus-roles",{"verticalPlan":1,"roleLineup":1,"draftRoles":1,"lateDraft":1}));
        } else if late {
            specialists!(p,("bank",{"lateBank":2}),("market",{"lateMarket":2,"lateDraft":1}),("craft",{"lateCraft":1,"carryItems":3}),("draft-search",{"lateDraft":1,"searchDepth":2}),("bank-market",{"lateBank":1,"lateMarket":1,"lateDraft":1}),("craft-market",{"lateMarket":1,"lateCraft":2,"lateDraft":1}));
        } else if endgame {
            specialists!(p,("bank-xp",{"saveForNine":1,"levelNineStage":22,"xpReserve":5}),("bank-search",{"saveForNine":1,"lateReserve":25,"searchDepth":1}),("stabilize",{"healthToRollDown":47,"midRolls":12,"lateRolls":27,"pairValue":18}),("items-and-xp",{"saveForNine":1,"carryItems":5,"carouselPreference":2}),("roll-cheap",{"levelPace":1,"healthToRollDown":29,"pairValue":18,"lateRolls":27,"traitValue":13}));
            population.push(offspring(p, None, "g0-m0", rng));
        } else {
            specialists!(p,("carousel",{"carouselPreference":3}),("search",{"searchDepth":2}),("carousel-search",{"carouselPreference":4,"searchDepth":1}));
            for i in 0..3 {
                population.push(offspring(p, None, &format!("g0-m{i}"), rng));
            }
        }
    } else {
        specialists!(baseline,("tempo",{"freeSpendUntil":7,"earlyReserve":3,"levelPace":-1,"midRolls":9,"xpReserve":7}),("economy",{"healthyReserve":47,"earlyReserve":17,"lateReserve":29,"levelNineStage":22,"midRolls":3}),("reroll",{"levelPace":2,"healthToRollDown":46,"pairValue":15,"midRolls":12,"lateRolls":25}),("synergy",{"traitValue":14,"pairValue":11,"carryItems":3,"componentHoldUntil":4}),("carry",{"carryItems":6,"componentHoldUntil":3,"searchDepth":1,"pairValue":8}),("search",{"searchDepth":2}));
        population.push(baseline_mutant);
    }
    population
}
fn standings(entrants: &[Value], games: &[MatchResult], pressure: f64) -> Vec<Value> {
    let mut summary = entrants.to_vec();
    for row in &mut summary {
        let id = row["id"].as_str().unwrap();
        let places: Vec<usize> = games
            .iter()
            .flat_map(|g| {
                g.order
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| v.as_str() == id)
                    .map(|(i, _)| i + 1)
            })
            .collect();
        let mean = places.iter().sum::<usize>() as f64 / places.len() as f64;
        let anchor = games
            .iter()
            .flat_map(|g| {
                g.extras
                    .get("anchorScores")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
            })
            .filter(|r| r["policy"] == id)
            .map(|r| r["score"].as_f64().unwrap())
            .sum::<f64>()
            / places.len() as f64;
        row["matches"] = json!(places.len());
        row["meanPlace"] = json!(mean);
        row["fitness"] = json!(mean - pressure * anchor);
        if pressure > 0. {
            row["anchorFitness"] = json!(anchor);
        }
        row["wins"] = json!(places.iter().filter(|&&p| p == 1).count());
        row["topFour"] = json!(places.iter().filter(|&&p| p <= 4).count());
    }
    summary.sort_by(|a, b| {
        a["fitness"]
            .as_f64()
            .unwrap()
            .total_cmp(&b["fitness"].as_f64().unwrap())
            .then(b["wins"].as_i64().cmp(&a["wins"].as_i64()))
    });
    summary
}
pub fn run(args: &[String]) -> Result<Value, String> {
    let arg = |key: &str| {
        args.iter()
            .find_map(|a| a.strip_prefix(&format!("--{key}=")))
    };
    let has = |key: &str| args.iter().any(|a| a == key);
    let size = |key: &str, def: usize, max: usize| {
        arg(key)
            .map(str::parse)
            .transpose()
            .map_err(|_| format!("Invalid {key}"))
            .and_then(|v| {
                let n = v.unwrap_or(def);
                if (1..=max).contains(&n) {
                    Ok(n)
                } else {
                    Err(format!("Invalid {key}"))
                }
            })
    };
    let generations = size("generations", 3, 20)?;
    let games = size("games", 12, 200)?;
    let workers = size("workers", 8, 24)?;
    let validations = size("validation-games", 20, 200)?;
    if validations % 2 != 0 {
        return Err("Mirrored validation needs an even game count".into());
    }
    let seed: i64 = arg("seed")
        .unwrap_or("8200")
        .parse()
        .map_err(|_| "Invalid seed")?;
    if seed.unsigned_abs() > (1u64 << 53) - 1 {
        return Err("Invalid seed".into());
    }
    let out = Path::new(arg("output").unwrap_or(".full-build/self-play"));
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let baseline = json!({"id":"baseline","policy":Policy::default().to_value()});
    let parent = arg("parent")
        .map(|s| entrant(Path::new(s), "parent"))
        .transpose()?
        .map(|(_, row)| row);
    let rival = arg("opponent")
        .map(|s| entrant(Path::new(s), "incumbent"))
        .transpose()?
        .map(|(_, row)| row)
        .unwrap_or_else(|| baseline.clone());
    let late = has("--late");
    let frontier = has("--frontier");
    let refined = late && frontier && parent.is_some() && has("--refine");
    let mut controls = vec![if refined {
        rival.clone()
    } else {
        baseline.clone()
    }];
    if late && let Some(parent) = &parent {
        controls.push(parent.clone());
    }
    let mut rng = Rng::new(seed as i32);
    let mut states = vec![config()?; workers];
    let mut population = initial(
        &baseline,
        parent.as_ref(),
        &rival,
        late,
        frontier,
        has("--endgame"),
        refined,
        &mut rng,
    );
    let pressure: f64 = arg("anchor-pressure")
        .unwrap_or("0")
        .parse()
        .map_err(|_| "invalid anchor pressure")?;
    if !(0.0..=12.0).contains(&pressure) {
        return Err("invalid anchor pressure".into());
    }
    let mut captures = super::metrics::Options::default();
    for flag in args {
        captures.argument(flag);
    }
    let mut league = Vec::new();
    let mut elite = vec![];
    for generation in 0..generations {
        let policies = population
            .iter()
            .map(|r| Policy::from_value(&r["policy"]))
            .collect::<Result<Vec<_>, _>>()?;
        let results = retained_parallel(games, &mut states, |i, cfg| {
            let seed = seed + (generation * games + i) as i64;
            let mut seats: [usize; 8] = std::array::from_fn(|i| i);
            shuffle(&mut seats, &mut Rng::new(seed as i32 ^ 0x72d5));
            lobby::run(
                cfg,
                seed,
                seats.map(|j| (population[j]["id"].as_str().unwrap(), &policies[j])),
                &mut super::actors::Actors {
                    captures: super::metrics::Options {
                        anchor_training: pressure > 0.,
                        diagnostics: captures.diagnostics,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
        })?;
        let summary = standings(&population, &results, pressure);
        elite = summary
            .iter()
            .filter(|p| !controls.iter().any(|c| c["id"] == p["id"]))
            .take(3)
            .cloned()
            .collect();
        league.push(json!({"generation":generation,"summary":summary,"results":results}));
        write_checkpoint(&out.join("league.json"), &json!(league))?;
        if generation + 1 < generations {
            population = controls.clone();
            population.extend(elite.iter().cloned());
            for i in 0..8 - population.len() {
                let p = if !refined && !late && i == 3 {
                    &baseline
                } else {
                    &elite[i % elite.len()]
                };
                let donor = refined.then(|| &elite[(i + 1) % elite.len()]);
                population.push(offspring(
                    p,
                    donor,
                    &format!("g{}-m{i}", generation + 1),
                    &mut rng,
                ));
            }
        }
    }
    let rival_policy = Policy::from_value(&rival["policy"])?;
    let finalists = &elite[..2];
    let policies = finalists
        .iter()
        .map(|f| Policy::from_value(&f["policy"]))
        .collect::<Result<Vec<_>, _>>()?;
    let results = retained_parallel(validations * finalists.len(), &mut states, |index, cfg| {
        let candidate = index / validations;
        let (match_seed, group) = validation_seats(seed, index % validations);
        let seats = group.map(|selected| {
            if selected {
                (
                    finalists[candidate]["id"].as_str().unwrap(),
                    &policies[candidate],
                )
            } else {
                (rival["id"].as_str().unwrap(), &rival_policy)
            }
        });
        lobby::run(
            cfg,
            match_seed,
            seats,
            &mut super::actors::Actors {
                captures,
                ..Default::default()
            },
        )
    })?;
    let mut trials = finalists
        .iter()
        .zip(results.chunks_exact(validations))
        .map(|(finalist, games)| {
            validation_report(finalist, &rival, games)
                .map(|mut report| report["validation"][0].take())
        })
        .collect::<Result<Vec<_>, _>>()?;
    trials.sort_by(|a, b| {
        b["pairScore"]
            .as_f64()
            .unwrap()
            .total_cmp(&a["pairScore"].as_f64().unwrap())
    });
    let best = &trials[0]["contender"];
    let promoted = trials[0]["pairScore"].as_f64().unwrap() >= 0.55;
    let champion = if promoted { best } else { &rival };
    let report = json!({"promoted":promoted,"champion":champion,"validation":trials});
    write_checkpoint(&out.join("validation.json"), &report)?;
    write_checkpoint(&out.join("champion.json"), &champion["policy"])?;
    write_checkpoint(&out.join("challenger.json"), &best["policy"])?;
    Ok(report)
}
