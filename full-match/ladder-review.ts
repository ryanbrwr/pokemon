import { readReplayTrailer } from "../.upstream/app/public/src/game/replay-format"
import { publicRating } from "./rating"
import { readScenarios, type Decision } from "../replays"

export async function reviewLadder(bytes: Uint8Array) {
  const decisions: Decision[] = []
  const scenarios = await readScenarios(bytes, "ladder", "", decisions)
  if (!scenarios.length) throw new Error("Choose a .colreplay with completed PvP fights.")
  const summary = readReplayTrailer(bytes)
  const last = scenarios.at(-1)!
  const rounds = scenarios.map(s => ({
    stage: s.stage, lost: Math.max(0, s.hp - (s.hpAfter ?? s.hp)),
    goldAtFightStart: s.gold, level: s.player.level
  }))
  const training = publicRating()
  const corrections = training.recent.flatMap(match => match.corrections ?? [])
  const watched = [
    { correction: "Reroll", action: "reroll", drill: "Before spending on rerolls, write down the copies you can hit and how much gold you need to buy them." },
    { correction: "XP purchase", action: "xp", drill: "Before buying XP, identify the unit that fills the next slot and check whether a shop upgrade would help sooner." },
    { correction: "Item placement", action: "equip", drill: "Before assigning a completed item, compare two legal holders and check which one can stay on your final board." }
  ] as const
  const habits = watched.map(entry => ({ ...entry, count: corrections.filter(correction => correction.action === entry.correction).length }))
    .sort((a, b) => b.count - a.count)
  const focus = habits[0]
  const biggest = [...rounds].filter(round => round.lost > 0)
    .sort((a, b) => b.lost - a.lost || a.stage - b.stage).slice(0, 3)
    .map(({ stage, lost, goldAtFightStart, level }) => ({ stage, lost, goldAtFightStart, level }))
  const signal = decisions.filter(action => action.type === focus.action && biggest.some(round => round.stage === action.stage))
  const rank = summary?.rank ?? null
  const carryover = focus.count
    ? `${focus.correction} drew ${focus.count} practice corrections. ${signal.length
      ? `The replay detected ${signal.length} related actions on your biggest loss stages. Their timing merits review.`
      : "The replay did not detect that action on your biggest loss stages."}`
    : "The recent practice games contain no recurring correction in roll, XP, or item timing."
  const pivotal = biggest[0]
  const nextDrill = focus.count ? focus.drill : pivotal
    ? `Recheck Stage ${pivotal.stage}. Compare the shop and your best benched unit before deciding what to spend.`
    : "Compare your last battle-start board with the opponent’s board. Identify one upgrade before your next game."
  return { rank, biggest, advice: {
    summary: `${rank ? `Finished ${rank}/8. ` : ""}The replay contains ${rounds.length} completed PvP rounds through Stage ${last.stage}.`,
    turningPoints: biggest.map(round => `Stage ${round.stage}. Lost ${round.lost} HP at level ${round.level ?? "unknown"}, with ${round.goldAtFightStart}g at fight start.`),
    carryover, nextDrill
  } }
}
