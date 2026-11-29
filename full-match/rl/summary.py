"""Finished charts for an experiment, logged as one summary run so nobody has to arrange a workspace.

  cd full-match && ../.venv-rl/bin/python -m rl.summary headroom-dose          # one experiment
  cd full-match && ../.venv-rl/bin/python -m rl.summary --all                  # every experiment plus the project leaderboard
  cd full-match && ../.venv-rl/bin/python -m rl.summary headroom-dose --preview DIR   # write PNGs only, log nothing

Each summary has a ranked leaderboard with intervals and the parity line, a dose-response chart when the arms are
doses of one thing, stage-by-stage curves with the policy and Craft on the same axes, a table view, and the verdict.
"""
if __name__ == "__main__":
    from native_fleet import dispatch_research
    dispatch_research("summary")

import argparse
from pathlib import Path
import re

import pandas as pd
import plotly.graph_objects as go
from plotly.subplots import make_subplots
import wandb

from . import stats, store, track

SURFACE, INK, MUTED, GRID = "#fcfcfb", "#0b0b0b", "#52514e", "#e6e5e0"
# Validated categorical order (dataviz reference palette). Hue follows the arm, never its rank.
SERIES = ["#2a78d6", "#eb6834", "#1baf7a", "#eda100", "#e87ba4", "#008300", "#6250d6", "#e34948"]
NEUTRAL = "#8a8983"
METRICS = [("gold", "Gold held"), ("level", "Level"), ("life", "Health"), ("stars", "Stars on the field"),
           ("completedItems", "Completed items"), ("win", "Round win rate against Craft")]
REFERENCES = ("craft", "anchor-unmasked", "A")
# What each experiment tested and what was concluded. Shown at the top of its summary.
NOTES = {
    "headroom-dose": ("How much is a marginal resource worth to Craft, and how far below Craft is the Wave 122 learner?",
                      "The first extra gold a round is worth 13 points of placement, with diminishing returns after: 73% at +2 and "
                      "85% at +4. Forced XP is worth the same as free gold, free rerolls less. Wave 122 scores 4.9% on fresh seeds. The plain Craft arm is exactly 50%, as it must be."),
    "leave-one-out": ("With Craft making every other decision, how much does handing one decision set to Wave 122 cost?",
                      "Buys and sells cost 26 points, rerolls 22, draft and carousel choices 17, items 7. Rerolls leave early rounds "
                      "untouched and fail late, through gold."),
    "control-swap": ("With Craft's lineup in every arm, does giving Wave 122 Craft's level curve or Craft's buys and sells close the gap?",
                     "Craft's roster adds about 12 points of early round wins. The level curve adds nothing. No arm improves placement, "
                     "because the learner still spends its gold to zero."),
    "decoder-ablation": ("Does removing repositioning from Wave 122's menu, or fixing its formation, improve early rounds?",
                         "No. The filter moved the action budget into bench swaps instead of freeing it. All four arms are within noise."),
    "oracles-512": ("First headroom test of unfair per-round advantages for Craft.", "Superseded by headroom-dose and oracles-1536."),
    "oracles-1536": ("Does the fast pipeline reproduce the headroom results, and does deeper lineup search help Craft?",
                     "Scores match the earlier run. Lineup search is worth about 1.3 points and is the slowest arm by far."),
    "value-search-f1d382a6e9": ("Does one-step search over bank, level or roll with the fitted value model beat Craft?",
                                "No: 48.8%, slightly below parity. Predicted gains were smaller than the model's error."),
    "verify-001": ("End-to-end check of the tracked collect, fit, evaluate loop.", "Plumbing works. Result is parity, as expected."),
}


def styled(figure, title, height):
    figure.update_layout(
        title={"text": title, "x": 0, "xanchor": "left", "font": {"size": 16, "color": INK}}, height=height,
        paper_bgcolor=SURFACE, plot_bgcolor=SURFACE, font={"family": "Inter, Helvetica, Arial, sans-serif", "size": 12, "color": MUTED},
        margin={"l": 8, "r": 24, "t": 64, "b": 8}, hoverlabel={"bgcolor": "white", "font": {"color": INK}},
        legend={"orientation": "h", "y": -0.14, "x": 0, "font": {"color": INK}})
    figure.update_xaxes(gridcolor=GRID, zeroline=False, linecolor=GRID, automargin=True)
    figure.update_yaxes(gridcolor=GRID, zeroline=False, linecolor=GRID, automargin=True)
    return figure


def leaderboard(experiment):
    """One row per arm: placement score with its interval, and the paired difference from the reference arm."""
    games = store.query(f"select arm, seed, avg(score) as score, avg(mean_place) as place, count(*) as games "
                        f"from games where experiment = '{experiment}' group by all")
    if games.empty:
        return pd.DataFrame()
    reference = next((arm for arm in REFERENCES if arm in set(games["arm"])), None)
    base = games[games["arm"] == reference].set_index("seed")["score"].to_dict() if reference else {}
    rows = []
    for arm, group in games.groupby("arm"):
        score = stats.interval(group["score"])
        row = {"arm": arm, "games": int(group["games"].sum()), "score": score["mean"], "low": score["low"], "high": score["high"],
               "mean_place": float(group["place"].mean())}
        scores = group.set_index("seed")["score"].to_dict()
        if reference and arm != reference and set(scores) == set(base):
            change = stats.paired_interval(scores, base)
            row.update({"vs_reference": change["mean"], "vs_low": change["low"], "vs_high": change["high"]})
        rows.append(row)
    table = pd.DataFrame(rows).sort_values("score", ascending=False).reset_index(drop=True)
    table.attrs["reference"] = reference
    return table


def leaderboard_figure(table, title, label="arm"):
    ordered = table.iloc[::-1]
    figure = go.Figure(go.Scatter(
        x=ordered["score"], y=ordered[label], mode="markers", marker={"size": 11, "color": SERIES[0]}, showlegend=False,
        error_x={"type": "data", "symmetric": False, "array": ordered["high"] - ordered["score"],
                 "arrayminus": ordered["score"] - ordered["low"], "color": SERIES[0], "thickness": 2, "width": 5},
        customdata=ordered[["low", "high", "games"]],
        hovertemplate="%{y}<br>%{x:.1%} (95% interval %{customdata[0]:.1%} to %{customdata[1]:.1%})<br>%{customdata[2]} games<extra></extra>"))
    # Value labels sit clear of the interval caps.
    figure.add_trace(go.Scatter(x=ordered["high"], y=ordered[label], mode="text", text=[f"  {value:.1%}" for value in ordered["score"]],
                                textposition="middle right", textfont={"color": INK, "size": 12}, cliponaxis=False, hoverinfo="skip",
                                showlegend=False))
    figure.add_vline(x=.5, line={"color": NEUTRAL, "width": 1.5, "dash": "dash"}, annotation_text="parity with Craft",
                     annotation_position="top", annotation_font={"color": MUTED, "size": 11})
    low, high = min(.45, table["low"].min() - .03), max(.55, table["high"].max() + .09)
    figure.update_xaxes(range=[max(0, low), min(1.02, high)], tickformat=".0%", title="Share of placement matchups won against Craft seats")
    figure.update_yaxes(tickfont={"color": INK, "size": 12}, showgrid=False)
    return styled(figure, title, max(260, 120 + 34 * len(table)))


def dose_figure(table, experiment):
    """When several arms are doses of one grant (gold1, gold2, gold4), show score against the dose."""
    doses = {}
    for _, row in table.iterrows():
        match = re.fullmatch(r"([a-z]+)(\d+)", row["arm"])
        if match:
            doses.setdefault(match[1], []).append((int(match[2]), row))
    name, points = max(doses.items(), key=lambda item: len(item[1]), default=(None, []))
    if len(points) < 3:
        return None
    reference = table[table["arm"] == table.attrs.get("reference")]
    if not reference.empty:
        points.append((0, reference.iloc[0]))
    points.sort(key=lambda point: point[0])
    figure = go.Figure(go.Scatter(
        x=[dose for dose, _ in points], y=[row["score"] for _, row in points], mode="lines+markers+text",
        line={"color": SERIES[0], "width": 2}, marker={"size": 9, "color": SERIES[0]},
        error_y={"type": "data", "symmetric": False, "array": [row["high"] - row["score"] for _, row in points],
                 "arrayminus": [row["score"] - row["low"] for _, row in points], "color": SERIES[0], "thickness": 2, "width": 5},
        text=[f"{row['score']:.1%}" for _, row in points], textposition="top left", textfont={"color": INK},
        hovertemplate=f"+%{{x}} {name} a round<br>%{{y:.1%}}<extra></extra>"))
    figure.add_hline(y=.5, line={"color": NEUTRAL, "width": 1.5, "dash": "dash"}, annotation_text="parity with Craft",
                     annotation_position="bottom right", annotation_font={"color": MUTED, "size": 11})
    figure.update_xaxes(title=f"Extra {name} granted to Craft each round", tickvals=[dose for dose, _ in points])
    figure.update_yaxes(title="Placement score against Craft", tickformat=".0%")
    return styled(figure, f"{experiment}: what an extra {name} per round is worth", 380)


def stage_figure(experiment, arms):
    rows = store.query(f"select * from stages where experiment = '{experiment}' order by arm, stage") if (store.FOLDER / "stages").is_dir() else pd.DataFrame()
    if rows.empty or "policy_gold" not in rows:
        return None
    rows = rows[rows["arm"].isin(arms)]
    figure = make_subplots(rows=2, cols=3, subplot_titles=[title for _, title in METRICS], horizontal_spacing=.07, vertical_spacing=.16)
    color = {arm: SERIES[index % len(SERIES)] for index, arm in enumerate(sorted(arms))}
    for index, (metric, title) in enumerate(METRICS):
        cell = {"row": index // 3 + 1, "col": index % 3 + 1}
        column = "round_win_rate" if metric == "win" else f"policy_{metric}"
        for arm in sorted(arms):
            series = rows[(rows["arm"] == arm) & rows[column].notna()]
            if metric == "win":
                # Late stages with a handful of rounds are noise, not signal.
                series = series[series["rounds"] >= .1 * series["rounds"].max()]
            figure.add_trace(go.Scatter(x=series["stage"], y=series[column], mode="lines", name=arm, legendgroup=arm,
                                        showlegend=index == 0, line={"color": color[arm], "width": 2},
                                        hovertemplate=f"{arm}<br>stage %{{x}}: %{{y:.3g}}<extra></extra>"), **cell)
        if metric == "win":
            figure.add_hline(y=.5, line={"color": NEUTRAL, "width": 1.5, "dash": "dash"}, **cell)
            figure.update_yaxes(tickformat=".0%", **cell)
        elif f"craft_{metric}" in rows:
            craft = rows.groupby("stage")[f"craft_{metric}"].mean().dropna()
            figure.add_trace(go.Scatter(x=craft.index, y=craft.values, mode="lines", name="Craft seats in the same lobbies",
                                        legendgroup="craft", showlegend=index == 0, line={"color": NEUTRAL, "width": 2, "dash": "dash"},
                                        hovertemplate="Craft<br>stage %{x}: %{y:.3g}<extra></extra>"), **cell)
        figure.update_xaxes(title="Stage" if index >= 3 else None, **cell)
    figure.update_annotations(font={"size": 13, "color": INK})
    styled(figure, f"{experiment}: how each arm's game unfolds, stage by stage", 640)
    figure.update_layout(legend={"y": -0.12})
    return figure


def build(experiment):
    table = leaderboard(experiment)
    if table.empty:
        return None
    arms = list(table["arm"])
    shown = arms if len(arms) <= len(SERIES) else arms[:len(SERIES) - 1]
    return {"table": table, "leaderboard": leaderboard_figure(table, f"{experiment}: placement score against Craft, best first"),
            "dose": dose_figure(table, experiment), "stages": stage_figure(experiment, shown)}


def log(experiment):
    charts = build(experiment)
    if not charts:
        print(f"No stored games for {experiment}.")
        return
    question, verdict = NOTES.get(experiment, ("", ""))
    table = charts["table"]
    run = track.start(f"{experiment}/_summary", "summary", {"experiment": experiment, "question": question, "verdict": verdict,
                      "reference": table.attrs.get("reference")}, group=experiment, tags=["summary"])
    payload = {"1_leaderboard": wandb.Plotly(charts["leaderboard"]),
               "4_table": track.table(list(table.columns), table.round(4).where(table.notna(), None).values.tolist())}
    if charts["dose"]:
        payload["2_dose_response"] = wandb.Plotly(charts["dose"])
    if charts["stages"]:
        payload["3_by_stage"] = wandb.Plotly(charts["stages"])
    if question:
        payload["0_verdict"] = wandb.Html(f"<div style='font:15px/1.5 Inter,Arial,sans-serif;max-width:60em;padding:8px'>"
                                          f"<p><b>Question.</b> {question}</p><p><b>Verdict.</b> {verdict}</p></div>")
    run.log(payload)
    best = table.iloc[0]
    run.summary.update({"best_arm": best["arm"], "best_score": float(best["score"]), "arms": len(table)})
    run.finish()
    print(f"{experiment}: summary logged ({len(table)} arms).")


def report(experiment):
    """A written page in the tracker: the question, the verdict, then the summary charts."""
    import wandb_workspaces.reports.v2 as wr
    question, verdict = NOTES.get(experiment, ("", ""))
    charts = build(experiment)
    if not charts or not question:
        return None
    entity = wandb.Api().default_entity
    keys = ["1_leaderboard"] + (["2_dose_response"] if charts["dose"] else []) + (["3_by_stage"] if charts["stages"] else [])
    heights = {"1_leaderboard": 10, "2_dose_response": 10, "3_by_stage": 16}
    panels, top = [], 0
    for key in keys:
        panels.append(wr.MediaBrowser(media_keys=[key], layout=wr.Layout(x=0, y=top, w=24, h=heights[key])))
        top += heights[key]
    page = wr.Report(entity=entity, project=track.PROJECT, title=f"{experiment}: {question}"[:128],
                     description=f"{int(charts['table']['games'].sum())} games against Craft on shared mirrored seeds.",
                     blocks=[wr.H2("Question"), wr.P(question), wr.H2("Verdict"), wr.P(verdict),
                             wr.PanelGrid(runsets=[wr.Runset(entity=entity, project=track.PROJECT, name="Summary",
                                                             filters=f"Name == '{experiment}/_summary'")], panels=panels)])
    page.save()
    return page.url.replace("forge.coreweave.com/", "forge.coreweave.com/wandb/", 1) if "/wandb/" not in page.url else page.url


def project():
    """Every policy evaluated against Craft, on one ranked chart."""
    experiments = [name for name in store.query("select distinct experiment from games")["experiment"]]
    frames = []
    for experiment in experiments:
        table = leaderboard(experiment)
        table["policy"] = experiment + " · " + table["arm"]
        frames.append(table)
    everything = pd.concat(frames).sort_values("score", ascending=False).reset_index(drop=True)
    run = track.start("project/_leaderboard", "summary", {"experiments": experiments}, group="project", tags=["summary"])
    run.log({"1_all_policies": wandb.Plotly(leaderboard_figure(everything, "Every policy evaluated against Craft, best first", "policy")),
             "2_table": track.table(["policy", "games", "score", "low", "high", "mean_place"],
                                    everything[["policy", "games", "score", "low", "high", "mean_place"]].round(4).values.tolist())})
    run.finish()
    return everything


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("experiment", nargs="?")
    parser.add_argument("--all", action="store_true")
    parser.add_argument("--report", action="store_true", help="Also write a report page for the experiment.")
    parser.add_argument("--preview", type=Path, help="Write the charts as PNG files here and log nothing.")
    args = parser.parse_args()
    if args.preview:
        args.preview.mkdir(parents=True, exist_ok=True)
        charts = build(args.experiment)
        for name in ("leaderboard", "dose", "stages"):
            if charts and charts[name]:
                charts[name].write_image(str(args.preview / f"{args.experiment}-{name}.png"), width=1100, scale=1)
        return
    if args.all:
        for experiment in store.query("select distinct experiment from games order by 1")["experiment"]:
            log(experiment)
        project()
    elif args.experiment:
        log(args.experiment)
        if args.report:
            print("Report:", report(args.experiment))
    else:
        parser.error("Name an experiment or pass --all.")


if __name__ == "__main__":
    main()
