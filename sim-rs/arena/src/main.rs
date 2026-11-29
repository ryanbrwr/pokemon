mod archived;
mod dashboard;
mod craft_campaign;
mod control;
mod board_campaigns;
mod ladder_campaign;
mod experiment;
mod history;
mod preparation;
mod research_loop;
mod research_campaign;
mod greedy;
mod stage_campaign;
mod status;
mod summary;
mod tracker;
use pac_fleet::{boat::Config, process::Result};
fn run() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let cmd = args.first().map(String::as_str).unwrap_or("--help");
    let cfg = Config::load()?;
    match cmd {
        "status" => status::run(&cfg, &args[1..]),
        "benchmark-dashboard" => dashboard::run(&cfg, &args[1..]),
        "arena" | "supports-arena" => experiment::arena(&cfg, &args[1..], cmd == "supports-arena"),
        "loop" | "supports-loop" => research_loop::run(&cfg, &args[1..], cmd == "supports-loop"),
        "craft-sweep"|"craft-scoreboard"|"craft-confirm-v3"|"craft-confirm-v4"|"craft-confirm-v5"=>craft_campaign::run(&cfg,cmd,&args[1..]),
        name if name.starts_with("stage-") => stage_campaign::run(&cfg, &name[6..], &args[1..]),
        "early-greedy" => greedy::run(&cfg, &args[1..]),
        "research-campaign" => research_campaign::run(&cfg, &args[1..]),
        "ladder" => ladder_campaign::run(&cfg,&args[1..]),
        "item-effects" | "item-effects-v5" | "unit-effects" | "unit-effects-v5" | "item-study" | "board-profile" | "gap" | "vertical" | "final-brackets" => board_campaigns::run(&cfg,cmd,&args[1..]),
        "board-fit" => research_loop::board(&cfg, &args[1..]),
        "summary" => summary::run(&cfg, &args[1..]),
        "control-swap" | "supports-control-swap" => {
            control::run(&cfg, &args[1..], cmd.starts_with("supports-"))
        }
        "backfill" => archived::backfill(&cfg, &args[1..]),
        "golden" => archived::golden(&cfg, &args[1..]),
        "fit-shard" => research_loop::shard(&args[1..]),
        "prep-ablation" | "supports-prep-ablation" => {
            preparation::ablate(&cfg, &args[1..], cmd.starts_with("supports-"))
        }
        "craft-corpus" | "supports-craft-corpus" => {
            preparation::corpus(&cfg, &args[1..], cmd.starts_with("supports-"))
        }
        "collect-value" => research_loop::value_shards(&cfg, &args[1..], true),
        "evaluate-value" => research_loop::value_shards(&cfg, &args[1..], false),
        "fit-value" => research_loop::fit_value(&cfg, &args[1..]),
        "--help" => {
            println!(
                "pac-arena arena --name NAME --arm LABEL=SPEC | loop --name NAME | board-fit EXPERIMENT | status EXPERIMENT"
            );
            Ok(())
        }
        _ => Err(format!("unknown research command {cmd}")),
    }
}
fn main() {
    if let Err(e) = run() {
        eprintln!("pac-arena: {e}");
        std::process::exit(
            if std::env::args()
                .nth(1)
                .is_some_and(|op| op.starts_with("supports-"))
            {
                2
            } else {
                1
            },
        )
    }
}
