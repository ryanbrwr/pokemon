# Parity corpus coverage

`gen-coverage.ts` measures which upstream combat features fire in `data/cases.jsonl` (runtime probes in
`coverage-probe.ts`; upstream is not modified) and writes `data/coverage-cases.jsonl`, a supplementary corpus
of fights selected because a probe showed the targeted feature firing in them. Target: 5 cases per ability, 3 per other feature.

Baseline: 4148 cases of cases.jsonl. Supplement: 856 cases (ability 200, item 193, playeritem 63, tier 52, rule 60, pve 33, generic 20, passive 28, dish 130, pstate 17, combo 60), chosen from 2870 candidates.
Oracle: 856 traces in 8.5s, 0 errors, 0 outcome mismatches vs the probe run.

| category | features | covered before | covered after | at target before | at target after |
|---|---|---|---|---|---|
| ability | 563 | 539 | 563 | 531 | 563 |
| abilityRed | 563 | 536 | 563 | 519 | 563 |
| tm | 12 | 1 | 12 | 1 | 12 |
| item | 195 | 139 | 194 | 136 | 194 |
| itemEffect | 45 | 45 | 45 | 45 | 45 |
| itemEffectPart | 70 | 63 | 70 | 57 | 70 |
| playerItem | 29 | 8 | 29 | 8 | 29 |
| tier | 218 | 208 | 218 | 195 | 218 |
| applyEffect | 117 | 114 | 117 | 112 | 117 |
| effectClass | 20 | 20 | 20 | 20 | 20 |
| effectInstance | 8 | 7 | 8 | 7 | 8 |
| status | 24 | 24 | 24 | 24 | 24 |
| passive | 198 | 194 | 198 | 194 | 198 |
| passiveEffect | 70 | 70 | 70 | 66 | 70 |
| passiveEffectPart | 80 | 76 | 80 | 72 | 80 |
| dish | 45 | 2 | 45 | 1 | 45 |
| dishEffect | 39 | 2 | 39 | 1 | 39 |
| dishEffectPart | 42 | 2 | 42 | 1 | 42 |
| weather | 13 | 13 | 13 | 13 | 13 |
| rule | 20 | 0 | 20 | 0 | 20 |
| pve | 11 | 9 | 11 | 9 | 11 |
| mode | 4 | 4 | 4 | 4 | 4 |
| playerState | 7 | 1 | 7 | 1 | 7 |

Feature keys: `ability` cast; `tm` TM ability cast by a Human holding the TM; `item` held by a unit alive at 3 s;
`itemEffect`/`passiveEffect`/`dishEffect` an effect from that registry applied; `playerItem` in `side.items` during a fight >= 3 s;
`tier` synergy tier active for that team; `applyEffect` Simulation.applyEffect branch; `effectClass`/`effectInstance` effect apply();
`status` Status.trigger* call; `passive` on a unit alive at 3 s; `dish` consumed at fight start.

## Uncovered

**item** (1)

- `item:WONDER_BOX`: replaced by two random craftable items when the fight starts (applyItemsEffects), so it is never held during a fight; the swap itself runs in every WONDER_BOX case

## Below target

(none)

## Reproduce

```
tsx --tsconfig tsconfig.full.json sim-rs/parity/gen-coverage.ts            # add --rebaseline after cases.jsonl changes
tsx --tsconfig tsconfig.full.json sim-rs/parity/oracle.ts sim-rs/parity/data/coverage-cases.jsonl sim-rs/parity/data/coverage.traces.jsonl
tsx --tsconfig tsconfig.full.json sim-rs/parity/gen-coverage.ts --finalize --oracle-seconds=<s>
```

Registry entries whose effects only run outside fights (shop/pick phase) are excluded from the universe; see `nonCombatExcluded` in `data/coverage-report.json`.
