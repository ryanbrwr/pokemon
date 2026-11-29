mod board;
mod board_data;
mod board_net;
mod common;
mod value;
fn main() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("board") => board::run(&args[1..]),
        Some("board-export") => board_data::export(&args[1..]),
        Some("value") => value::run(&args[1..]),
        _ => anyhow::bail!("expected a pac-fit subcommand"),
    }
}
