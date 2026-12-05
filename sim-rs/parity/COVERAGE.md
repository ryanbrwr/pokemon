# Parity corpus coverage

`gen-coverage.ts` measures which upstream combat features fire in `data/cases.jsonl` (runtime probes in
`coverage-probe.ts`; upstream is not modified) and writes `data/coverage-cases.jsonl`, a supplementary corpus
of fights selected because a probe showed the targeted feature firing in them. Target: 5 cases per ability, 3 per other feature.

Baseline: 2639 cases of cases.jsonl. Supplement: 1005 cases (ability 426, item 114, playeritem 87, tier 32, rule 60, pve 33, generic 19, passive 24, dish 100, pstate 50, combo 60), chosen from 2980 candidates.
Oracle: 1005 traces in 19s, 0 errors, 0 outcome mismatches vs the probe run.

| category | features | covered before | covered after | at target before | at target after |
|---|---|---|---|---|---|
| ability | 611 | 551 | 611 | 548 | 611 |
| abilityRed | 611 | 551 | 611 | 539 | 611 |
| tm | 12 | 0 | 12 | 0 | 12 |
| item | 220 | 195 | 219 | 188 | 219 |
| itemEffect | 50 | 50 | 50 | 49 | 50 |
| itemEffectPart | 79 | 69 | 79 | 65 | 79 |
| playerItem | 29 | 0 | 29 | 0 | 29 |
| tier | 224 | 216 | 224 | 209 | 224 |
| applyEffect | 117 | 117 | 117 | 116 | 117 |
| effectClass | 22 | 22 | 22 | 21 | 22 |
| effectInstance | 8 | 6 | 7 | 6 | 7 |
| status | 24 | 24 | 24 | 24 | 24 |
| passive | 204 | 200 | 204 | 200 | 204 |
| passiveEffect | 73 | 73 | 73 | 71 | 73 |
| passiveEffectPart | 83 | 79 | 83 | 77 | 83 |
| dish | 47 | 0 | 47 | 0 | 47 |
| dishEffect | 41 | 0 | 41 | 0 | 41 |
| dishEffectPart | 45 | 0 | 45 | 0 | 45 |
| weather | 13 | 13 | 13 | 13 | 13 |
| rule | 20 | 0 | 20 | 0 | 20 |
| pve | 11 | 0 | 11 | 0 | 11 |
| mode | 4 | 2 | 4 | 2 | 4 |
| playerState | 17 | 0 | 17 | 0 | 17 |

Feature keys: `ability` cast; `tm` TM ability cast by a Human holding the TM; `item` held by a unit alive at 3 s;
`itemEffect`/`passiveEffect`/`dishEffect` an effect from that registry applied; `playerItem` in `side.items` during a fight >= 3 s;
`tier` synergy tier active for that team; `applyEffect` Simulation.applyEffect branch; `effectClass`/`effectInstance` effect apply();
`status` Status.trigger* call; `passive` on a unit alive at 3 s; `dish` consumed at fight start.

## Uncovered

**item** (1)

- `item:WONDER_BOX`: replaced by two random craftable items when the fight starts (applyItemsEffects), so it is never held during a fight; the swap itself runs in every WONDER_BOX case

**effectInstance** (1)

- `effectInstance:fightingTrainingEffect`: 0 targeted candidates did not trigger it

## Below target

(none)

## Reproduce

```
tsx --tsconfig tsconfig.full.json sim-rs/parity/gen-coverage.ts            # add --rebaseline after cases.jsonl changes
tsx --tsconfig tsconfig.full.json sim-rs/parity/oracle.ts sim-rs/parity/data/coverage-cases.jsonl sim-rs/parity/data/coverage.traces.jsonl
tsx --tsconfig tsconfig.full.json sim-rs/parity/gen-coverage.ts --finalize --oracle-seconds=<s>
```

Registry entries whose effects only run outside fights (shop/pick phase) are excluded from the universe; see `nonCombatExcluded` in `data/coverage-report.json`.
