import { phasePolicyRandom, trackPolicySeed } from "./rust-game"
import { annotateEarlyMarket } from "./early-market"
import { LayoutHistory, type VisitTarget } from "./move-visit-history"
import { inTownEconomyScope, marketFeatures, type EconomicKind, type TownEconomyScope } from "./stage20-town-economy"
import { createWriteStream, readFileSync } from "node:fs"
import { Readable } from "node:stream"
import { pipeline } from "node:stream/promises"
import { createGzip } from "node:zlib"
import { WandererType } from "../.full-upstream/app/types/enum/Wanderer"
import { OnChangePositionEffect, OnSpotlightChangeEffect } from "../.full-upstream/app/core/effects/effect"
import { PassiveEffects } from "../.full-upstream/app/core/effects/passives"
import { Server, matchMaker } from "../.full-upstream/node_modules/colyseus"
import { WebSocketTransport } from "../.full-upstream/node_modules/@colyseus/ws-transport"
import { BattleResult, GamePhaseState, Rarity } from "../.full-upstream/app/types/enum/Game"
import { Ability } from "../.full-upstream/app/types/enum/Ability"
import { ItemComponents, SynergyGivenByItem } from "../.full-upstream/app/types/enum/Item"
import { getSellPrice } from "../.full-upstream/app/models/shop"
import { EvolutionRuleType } from "../.full-upstream/app/types/EvolutionRules"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import { PVEStages } from "../.full-upstream/app/models/pve-stages"
import { getMaxTeamSize } from "../.full-upstream/app/utils/board"
import { SynergyTiersThresholds } from "../.full-upstream/app/config"
import { activeRooms, TrainingRoom, townSteeringAction, type Action } from "./room"
import { fork, type ChildProcess } from "node:child_process"
import { createHash } from "node:crypto"
import { chmod, mkdir, readFile, rename, writeFile } from "node:fs/promises"
import { createServer } from "node:net"
import { join } from "node:path"
import { baselinePolicy, policyBounds, readPolicy, type Policy } from "./policy"
import { captureSide } from "../replays"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import { deployCraftLineup, playPrep, type Plan } from "./agent"
import type { LineupProposal, LineupSelector } from "./combat-lineup"
import { chooseSpending, intents, readSpendingBook, spendingState, type SpendingBook, type SpendingIntent } from "./spending-search"
import { greedyLineup, greedyPurchases, scoutLobby, type GreedyScouts } from "./early-greedy"
import { chooseValueSpending, readValueModel, valueState, valueVocabulary, type ValueModel, type ValueState } from "./value-search"
type Oracle = { gold: number; xp: number; rolls: number; from: number; through: number; life: number; items: number; levelStage: number }
type GoldRow = Record<string, number>
type AnchorBoard = BoardMetrics & { stage: number; score: number; maxItems: number; threeItemUnits: number; unitsWithItems: number; graded?: { score: number; wins: number; fights: number }[]; profile?: ReturnType<typeof profileLineup>; ablation?: { variant: string; score: number; wins: number; fights: number }[] }
type EarlyGreedy = { through: number; buy: boolean; field: boolean }
type ValueRecord = { id: string; stage: number; a: number; x: number; n: number; e: number; f: ValueState; place?: number }
import { ablateAgainstAnchors, contextEffects, unitEffects, itemEffects, itemStudy, loadStageLineups, stageScores, bracketScores, loadPlacedLineups, type PlacedLineup, gradedAnchorScores, profileAnchors, profileLineup, anchorStages, anchorWeightTotal, loadTrainingAnchors, scoreAgainstTrainingAnchors } from "./training-anchors"
import type { Side } from "../types"
import { actionFeatures, observation, rankOptions, actorFor, applyLearnerGradient, createReadoutScoreCache, blankLearner, boardObservation, expandCritic, expandEarlyMarket, expandEntityObservation, expandKindOptions, expandLateBoardEffects, expandMoveIntents, expandMoveVisit, expandStage20TownEconomy, expandPolicyObservation, expandPreparationHistory, preparationHistorySize, onlyOptionReadoutsUpdated, placementEstimate, placementFeatures, publicLobbyObservation, readLearner, reinforce, steeringFor, sumLearnerGradients, usesEntityObservation, usesExpandedCritic, usesExpandedObservation, usesLateBoardEffects, usesMoveIntents, type Decision, type Episode, type Learner, type Option, type PrepActor } from "./reinforcement"
import { evaluatedOptions, evaluatedPreferenceGain, fullMenuPreferenceTarget, rankedPreferenceBounds, type SearchTrainingExample } from "./search-tape"
import { optionResidualSplit } from "./option-residual"
import { deployLineup } from "./deploy-lineup"
import { improveFormation } from "./formation"
import { annotateUnitImitation, unitContext, type UnitContext, type UnitImitation } from "./unit-imitation"

const preparationActionSlots: Partial<Record<string, number>> = {
  reroll: 1, xp: 2, buy: 3, sell: 4, move: 5, switch: 5, equip: 6, combine: 6, lock: 7,
}
const preparationActionScales = [32, 12, 6, 12, 8, 16, 8, 4]

// Headless lobbies have no clients, so the per-field change log that feeds network patches is never read.
// Level 1 drops the change log. Level 2 also stores primitive fields as plain properties instead of tracked accessors.
const schemaTracking = process.env.PAC_NO_SCHEMA_TRACKING
if (schemaTracking === "1" || schemaTracking === "2") {
  // eslint-disable-next-line @typescript-eslint/no-require-imports
  const schema = require("@colyseus/schema")
  const tree = schema.ChangeTree.prototype
  tree.change = tree.indexedOperation = tree.operation = () => {}
  if (schemaTracking === "2") {
    const lean = new WeakMap<object, PropertyDescriptorMap>()
    schema.Schema.initialize = (instance: { constructor: { [Symbol.metadata]?: Record<string, { name: string; type: unknown }> & { "~descriptors"?: PropertyDescriptorMap } } }) => {
      Object.defineProperty(instance, "~changes", { value: new schema.ChangeTree(instance), enumerable: false, writable: true })
      let descriptors = lean.get(instance.constructor)
      if (!descriptors) {
        descriptors = {}
        const metadata = instance.constructor[Symbol.metadata]
        const tracked = metadata?.["~descriptors"] ?? {}
        const primitive = new Set(Object.keys(metadata ?? {}).map(key => metadata![key])
          .filter(field => typeof field?.type === "string").map(field => field.name))
        for (const [name, descriptor] of Object.entries(tracked)) {
          if (primitive.has(name)) {
            // Same visibility as the tracked accessor, with the value held directly.
            descriptors[name] = { value: undefined, writable: true, enumerable: descriptor.enumerable ?? false, configurable: true }
          } else if (!(name.startsWith("_") && primitive.has(name.slice(1)))) descriptors[name] = descriptor
        }
        lean.set(instance.constructor, descriptors)
      }
      Object.defineProperties(instance, descriptors)
    }
  }
}

type ControlSwap = { anchor: boolean; mask: boolean; economy: boolean; roster: boolean; learnerKinds?: string[]; levels: (number | null)[]; craft: Readonly<Policy> }
type PreparationIntervention = "budget" | "formation" | "both"
type Entrant = { id: string; policy: Readonly<Policy>; learner?: Learner; foundation?: boolean; lineupPolicy?: boolean; lineupBias?: number; lineupSelector?: boolean; strategyOnly?: boolean; strategyStage?: number; strategyWeight?: number; spendingMacros?: boolean; draftPolicy?: boolean; spendingBook?: SpendingBook | ValueModel; spendingLimit?: number; collect?: boolean; bestWithinKind?: boolean; targetTemperature?: number; greedyTargetMix?: number; trainRankedTargets?: boolean; kindTemperature?: number; scriptedParticipation?: number; actorStartStage?: number; actorLastStage?: number; prepReversalPenalty?: number; prepStateRevisitPenalty?: number; oracle?: Oracle; earlyGreedy?: EarlyGreedy; preparationIntervention?: PreparationIntervention; controlSwap?: ControlSwap }
type Search = { seat: number; stage: number; phase: GamePhaseState; requireAction?: string; requiredActions?: string[]; option?: number; future?: number; learner: Learner; scriptedDraft?: boolean; draftAtCommand?: boolean; diagnostic?: "economy" | "field" | "items" | "plans"; fieldingTarget?: "field" | "replace"; phaseAlignedFutures?: boolean; commitFieldAudit?: boolean; preparationSeed?: number; preparationModel?: Learner }
type SearchCandidate = { index: number; kind: string; prior: number; action: Action; label: string; features?: readonly number[]; boardChange?: "field" | "replace" }
type SpendingBranch = { seat: number; stage: number; future: number; intent: SpendingIntent; findLevel?: boolean }
type SpendingRoot = ReturnType<typeof spendingState> & { signature: string; stage: number }
type CraftDecision = Decision & { unitContext?: UnitContext; actions?: Action[]; repositionIndices?: number[] }
type Match = { search?: Search; spendingBranch?: SpendingBranch; seed: number; seats: Entrant[]; workerGradient?: { trace: number; roundFeedback: number; decisionTrace: number; balancePhases: boolean; earlyTerminalThrough?: number; terminalCritic?: boolean; stopCriticEncoder?: boolean; advantageExponential?: boolean; stage20TownEconomyOnly?: boolean; earlyMarketOnly?: boolean; bothOptionReadoutsOnly?: boolean }; balancePreparationStates?: true; roundFeedback?: boolean; roundFeedbackCraftOnly?: boolean; frozenPlacementCredit?: boolean; craftPlacementCredit?: number; diagnostics?: boolean; anchorTraining?: boolean; captureFinals?: boolean; captureStages?: boolean; captureRounds?: boolean; captureCritic?: boolean; captureCriticFeatures?: boolean; captureActionAudit?: boolean; auditScriptedPrefix?: boolean; captureBoardAudit?: boolean; captureBothBoardAudits?: boolean; captureCraftParity?: boolean; captureCraftProbe?: boolean; captureCraftTargets?: boolean; captureCraftTrajectory?: boolean; captureCraftUnits?: boolean; captureCraftTrajectoryRange?: readonly [number, number]; captureCraftTrajectoryPreludeActions?: number; capturePrepStateVisits?: boolean; captureFightStops?: boolean; captureAnchorBoards?: boolean; stageMatched?: boolean; itemStudy?: boolean; itemEffects?: boolean; unitEffects?: boolean; contextEffects?: boolean; finalBrackets?: boolean; anchorAblation?: boolean; anchorGraded?: boolean; captureGold?: boolean; captureValueStates?: boolean; exploreSpending?: number }
type CraftParity = { attempts: number; offered: number; missing: Record<string, number>;
  compared: number; topKind: number; topTargetAmongKind: number; predictedKinds: Record<string, number>; missingDetails: { stage: number; accepted: boolean; detail: unknown }[] }
type CraftTrajectoryCounts = { attempts: number; offered: number; accepted: number; rejected: number; duplicates: number; recorded: number }
const craftParityStages = [5, 9, 13, 17, 20, 23]
type CraftProbe = { kind: string; legal: string[]; state: number[]; board: number[]; turn: number[] }
type BoardMetrics = {
  policy: string; level: number; gold: number; xp: number; life: number; field: number; stars: number;
  legendary: number; completedItems: number; fieldComponents: number; traitItems: number;
  unequipped: number; bench: number; tiers: number; deepTraits: number;
}
type FinalBoard = { policy: string; place: number; stage: number; side: Side; emptySlots: number; fillableSlots: number }
type StageBoard = Pick<FinalBoard, "policy" | "side">
type PveRecord = { policy: string; outcome: BattleResult }
type OpponentRound = { stage: number; result: BattleResult }
type CriticForecast = { stage: number; expectedPlace: number; place: number; features?: number[]; lobbyFeatures?: number[] }
type LineupDecisions = { proposed: number; accepted: number; alternatives?: number; multiChoice?: number; selectedAlternate?: number }
type PrepReversal = { stage: number } & (
  { type: "lock"; shop: string; locked: boolean } |
  { type: "move"; source: string; target?: string; fromX: number; fromY: number; toX: number; toY: number }
)
type PrepReversals = { lockOffered: number; lockSelected: number; moveOffered: number; moveSelected: number }
type Result = { seed: number; stageMatched?: unknown[]; finalBracket?: unknown[]; anchorBoards?: AnchorBoard[]; anchorProfiles?: ReturnType<typeof profileAnchors>; greedyStats?: { purchases: number; swaps: number; errors: number; preparations: number }; goldAudit?: { policy: string; place: number; rounds: number; endGold: number; retained: number; rows: GoldRow }[]; valueStates?: ValueRecord[]; valueGain?: { decisions: number; changed: number; gain: number }; moveVisitAudit?: Record<string, number>; order: string[]; spending?: { root: SpendingRoot; place: number }; spendingChoices?: Record<SpendingIntent, number>; stages?: Record<number, BoardMetrics[]>; anchorScores?: { policy: string; score: number }[]; finalBoards?: FinalBoard[]; finalCaptureTiming?: "pre-combat"; finalRule?: string | null; pveResults?: Record<number, PveRecord[]>; stageBoards?: Record<number, StageBoard[]>; opponentRounds?: OpponentRound[]; criticForecasts?: CriticForecast[]; actionAudit?: Record<string, ActionAudit>; craftParity?: Record<string, CraftParity>; craftProbe?: CraftProbe[]; craftTargets?: Decision[]; craftTrajectory?: CraftDecision[]; craftTrajectoryAudit?: Record<string, CraftTrajectoryCounts>; craftTrajectoryPrelude?: Record<number, { seats: number; decisions: number }>; prepStateVisits?: Record<number, PrepStateVisits>; fightStopExamples?: Decision[]; lineupDecisions?: LineupDecisions; prefixHashes?: Record<number, string>; preFightBoards?: Record<number, PreFightBoard[]>; controlActions?: Record<number, Record<string, number>>; episodes?: Episode[]; workerGradient?: WorkerGradient; nativeRL?: { prepActions: number; prepCutoffs: number; prepReversals?: PrepReversals }; search?: { signature: string; candidates: SearchCandidate[]; place: number; policyIndex?: number; successorPlace?: number; nextCombat?: SearchCombat } }
type PrepStateVisits = { moves: number; unchanged: number; revisits: number }
type ActionAudit = { actions: Record<string, number>; consecutiveShopUnlocks: number; shopAdvanceWhileFillable: number }
type PreFightBoard = BoardMetrics & { seat: number; capacity: number; countedField: number }
type SearchCombat = { result: BattleResult; life: number; fielded: number }
type ShardTelemetry = ReturnType<typeof rolloutTelemetry>
type WorkerGradient = {
  gradient: Learner; weight: number; decisions: number; episodes: number;
  meanReward: number; baselineLoss: number; telemetry: ShardTelemetry
}
type Reply = { type: "self-play-result"; result: Result } | { type: "self-play-result"; error: string }
const baseline: Entrant = { id: "baseline", policy: baselinePolicy }
const keys = Object.keys(policyBounds) as (keyof Policy)[]

const positionSensitivePokemon = new Set([Pkm.DITTO, Pkm.MELTAN, Pkm.MANTYKE, Pkm.REMORAID])

function ordinaryReversibleMove(unit: Pokemon) {
  return !positionSensitivePokemon.has(unit.name) && unit.evolutionRule.type !== EvolutionRuleType.PLACEMENT &&
    !PassiveEffects[unit.passive]?.some(effect => effect instanceof OnChangePositionEffect || effect instanceof OnSpotlightChangeEffect) &&
    (unit.positionY > 0 || !unit.items.size && (!unit.tm || unit.tm === Ability.DEFAULT))
}

// Variants use our native Craft engine. All rollouts start from a fresh lobby.
const strategyVariants: { patch: Partial<Policy>; features: number[] }[] = [
  { patch: {}, features: [0, 0, 0, 0] },
  { patch: { carouselPreference: 3, lateDraft: 1, draftRoles: 1, lineupProgression: 1 }, features: [1, 0, 0, 0] },
  { patch: { marketDiscipline: 1, roleLineup: 1, lineupProgression: 1, verticalPlan: 1 }, features: [0, 1, 0, 0] },
  { patch: { marketDiscipline: 2, lateLineup: 1, fittedLineup: 3, traitRewardFit: 1, verticalPlan: 1 },
    features: [0, 0, 1, 0] },
  { patch: { carouselPreference: 3, midRolls: 11, healthToRollDown: 44, pveTactics: 1, tempoRepair: 1 },
    features: [0, 0, 0, 1] }
]
const strategyOptions: Option[] = strategyVariants.map(({ features }, i) => ({
  kind: "advance", details: features, bias: i === 0 ? 1 : 0
}))

function spendingOptions(room: TrainingRoom, player: Player) {
  const { features, canLevel, canRoll, eligible } = spendingState(room, player)
  if (!eligible) return []
  const option = (intent: SpendingIntent, index: number, data: number[]) => ({
    intent, index: index + strategyOptions.length,
    option: { kind: "advance", details: [...Array(4).fill(0),
      Number(index === 0), Number(index === 1), Number(index === 2),
      ...Array(index * 3).fill(0), ...data], bias: -0.8 } as Option
  })
  // Each macro sees its own evidence and is masked when native commands cannot realize it.
  return [
    option("bank", 0, [features[2], features[3], 1 - features[10]]),
    ...(canLevel ? [option("level", 1, [1 - features[5], features[7], features[2]])] : []),
    ...(canRoll ? [option("roll", 2, [features[8], features[3], features[10]])] : [])
  ]
}

function seeded(seed: number) {
  const draw = () => {
    seed = (seed + 0x6d2b79f5) | 0
    let n = Math.imul(seed ^ seed >>> 15, 1 | seed)
    n ^= n + Math.imul(n ^ n >>> 7, 61 | n)
    return ((n ^ n >>> 14) >>> 0) / 4294967296
  }
  return trackPolicySeed(draw, () => seed, value => { seed = value })
}

function shuffle<T>(array: T[], random: () => number): T[] {
  for (let i = array.length - 1; i > 0; i--) {
    const j = Math.floor(random() * (i + 1))
    const previous = array[i]
    array[i] = array[j]
    array[j] = previous
  }
  return array
}

async function worker() {
  class SelfPlayRoom extends TrainingRoom {
    static readonly nativeFleetHost = process.env.PAC_RUST_GAME === "1"
    policies = new Map<string, Readonly<Policy>>()
    spendingBooks = new Map<string, { book: SpendingBook | ValueModel; remaining: number }>()
    oracles = new Map<string, Oracle>()
    greedySeats = new Map<string, EarlyGreedy>()
    private greedyScouts?: GreedyScouts
    greedyStats = { purchases: 0, swaps: 0, errors: 0, preparations: 0 }
    private oracleLife = new Set<string>()
    goldAudit?: Map<string, GoldRow>

    /** Attribute every change in a seat's gold to the command that caused it. */
    startGoldAudit() {
      const audit = this.goldAudit = new Map<string, GoldRow>()
      const kinds: Record<string, string> = { OnBuyPokemonCommand: "buy", OnSellPokemonCommand: "sell",
        OnShopRerollCommand: "reroll", OnLevelUpCommand: "xp", OnUpdateCommand: "income" }
      const unanswered = new Set<string>()
      const dispatch = this.dispatcher.dispatch
      this.dispatcher.dispatch = ((command, payload) => {
        const players = [...this.state.players.values()]
        const before = players.map(player => player.money)
        const stage = this.state.stageLevel
        const result = dispatch.call(this.dispatcher, command, payload)
        const kind = kinds[command.constructor.name.replace(/\d+$/, "")] ?? "other"
        const bucket = stage <= 9 ? "early" : stage <= 19 ? "mid" : "late"
        const add = (id: string, key: string, amount: number) => {
          let row = audit.get(id)
          if (!row) audit.set(id, row = {})
          row[bucket + "/" + key] = (row[bucket + "/" + key] ?? 0) + amount
        }
        const deltas = players.map((player, index) => player.money - before[index])
        const payday = kind === "income" && deltas.filter(delta => delta > 0).length >= 2
        for (const [index, player] of players.entries()) {
          const delta = deltas[index]
          if (delta) add(player.id, kind, delta)
          if (payday && delta > 0) {
            add(player.id, "interest", player.interest)
            add(player.id, "paydays", 1)
          }
        }
        if (kind === "buy" || kind === "reroll") {
          const value = payload as { playerId?: string } | string
          const id = typeof value === "string" ? value : value?.playerId
          if (id && kind === "buy" && deltas[players.findIndex(player => player.id === id)] < 0) {
            add(id, "buys", 1)
            unanswered.delete(id)
          } else if (id && kind === "reroll") {
            add(id, "rerolls", 1)
            if (!deltas[players.findIndex(player => player.id === id)]) add(id, "freeRerolls", 1)
            // The previous refresh was followed by no purchase.
            if (unanswered.has(id)) add(id, "emptyRerolls", 1)
            unanswered.add(id)
          }
        }
        return result
      }) as typeof dispatch
    }
    valueCapture?: { explore: number; seed: number; records: ValueRecord[] }
    valueGain = { decisions: 0, changed: 0, gain: 0 }
    spendingChoices: Record<SpendingIntent, number> = { craft: 0, bank: 0, level: 0, roll: 0 }
    spendingBranch?: SpendingBranch
    spendingSeat?: string
    spendingRoot?: SpendingRoot
    actors = new Map<string, PrepActor>()
    preparationActor?: PrepActor
    actorStartStages = new Map<string, number>()
    actorLastStages = new Map<string, number>()
    entityActors = new Set<string>()
    moveIntentActors = new Set<string>()
    townEconomyActors = new Map<string, TownEconomyScope>()
    earlyMarketActors = new Set<string>()
    lateBoardEffectActors = new Set<string>()
    actionEffectActors = new Set<string>()
    preparationHistoryActors = new Set<string>()
    private preparationHistory = new Map<string, { stage: number; counts: number[] }>()
    moveVisitHistories = new Map<string, LayoutHistory>()
    moveVisitChoices = new WeakMap<Action, VisitTarget>()
    moveVisitAudit = { offered: 0, newTargets: 0, revisitTargets: 0, otherContextTargets: 0, selected: 0,
      selectedRepeat: 0, selectedNew: 0, positionMatches: 0, positionDivergences: 0, skipped: 0 }
    prepReversalActors = new Map<string, number>()
    prepReversalStats: PrepReversals = { lockOffered: 0, lockSelected: 0, moveOffered: 0, moveSelected: 0 }
    private prepReversals = new Map<string, PrepReversal>()
    prepStateVisitSeats = new Set<string>()
    prepStateRevisitPenalties = new Map<string, number>()
    prepStateVisits: Record<number, PrepStateVisits> = {}
    private visitedPrepStates = new Map<string, { stage: number; states: Set<string>; revisitStreak: number }>()

    private pendingPrepReversal(player: Player, action: Action): PrepReversal | undefined {
      const stage = this.state.stageLevel
      if (action.type === "lock") return { type: "lock", stage, shop: player.shop.join(","), locked: !player.shopLocked }
      // Native switch always crosses the bench boundary. Dragging within a zone can be reversible.
      if (action.type !== "move") return
      const unit = player.board.get(action.id!)
      const x = action.x!, y = action.y!
      if (!unit || unit.positionX === x && unit.positionY === y ||
          (unit.positionY === 0) !== (y === 0) || !ordinaryReversibleMove(unit)) return
      // The last bench column can carry a Double Up trade.
      if (y === 0 && (unit.positionX === 7 || x === 7)) return
      const target = player.getPokemonAt(x, y)
      if (target && !ordinaryReversibleMove(target)) return
      return { type: "move", stage, source: unit.id, target: target?.id, fromX: unit.positionX, fromY: unit.positionY, toX: x, toY: y }
    }

    private prepReversalStillApplies(player: Player, reversal: PrepReversal) {
      if (reversal.type === "lock") {
        return player.shopLocked === reversal.locked && player.shop.join(",") === reversal.shop
      }
      return player.getPokemonAt(reversal.toX, reversal.toY)?.id === reversal.source &&
        player.getPokemonAt(reversal.fromX, reversal.fromY)?.id === reversal.target
    }

    private biasPrepReversal(player: Player, actions: Action[], options: Option[], penalty?: number) {
      if (penalty === undefined || this.state.phase !== GamePhaseState.PICK) return
      const reversal = this.prepReversals.get(player.id)
      if (!reversal || reversal.stage !== this.state.stageLevel || !this.prepReversalStillApplies(player, reversal)) return
      const indices: number[] = []
      for (const [index, action] of actions.entries()) {
        if (reversal.type === "lock") {
          if (action.type !== "lock") continue
          if (penalty) options[index].kindBias = -penalty
        } else {
          if (action.type !== "move") continue
          const undo = action.id === reversal.source && action.x === reversal.fromX && action.y === reversal.fromY ||
            reversal.target !== undefined && action.id === reversal.target && action.x === reversal.toX && action.y === reversal.toY
          if (!undo) continue
          if (penalty) options[index].bias = (options[index].bias ?? 0) - penalty
        }
        indices.push(index)
      }
      if (indices.length) return { type: reversal.type, indices }
    }

    private recordPreparationAction(player: Player, action: Action) {
      if (!this.preparationHistoryActors.has(player.id) || this.state.phase !== GamePhaseState.PICK) return
      const stage = this.state.stageLevel
      let history = this.preparationHistory.get(player.id)
      if (history?.stage !== stage) {
        history = { stage, counts: Array<number>(preparationHistorySize).fill(0) }
        this.preparationHistory.set(player.id, history)
      }
      history.counts[0]++
      const slot = preparationActionSlots[action.type]
      if (slot !== undefined) history.counts[slot]++
    }

    private observePrepPositionChange(player: Player, action: Action) {
      if (!this.prepStateVisitSeats.has(player.id) || this.state.phase !== GamePhaseState.PICK) return
      const stage = this.state.stageLevel
      let window = this.visitedPrepStates.get(player.id)
      if (window?.stage !== stage) {
        window = { stage, states: new Set(), revisitStreak: 0 }
        this.visitedPrepStates.set(player.id, window)
      }
      const before = this.craftCommandState(player)
      window.states.add(before)
      const current = window
      return () => {
        const after = this.craftCommandState(player)
        let repeated = false
        if (action.type === "move" || action.type === "switch") {
          const stats = this.prepStateVisits[stage] ??= { moves: 0, unchanged: 0, revisits: 0 }
          stats.moves++
          if (before === after) stats.unchanged++
          else if (current.states.has(after)) {
            stats.revisits++
            repeated = true
          }
        }
        current.revisitStreak = repeated ? current.revisitStreak + 1 : 0
        current.states.add(after)
      }
    }

    private biasRepeatedPreparationMoves(player: Player, options: Option[]) {
      const penalty = this.prepStateRevisitPenalties.get(player.id)
      if (!penalty || this.state.phase !== GamePhaseState.PICK) return
      const visit = this.visitedPrepStates.get(player.id)
      if (!visit?.revisitStreak || visit.stage !== this.state.stageLevel) return
      const bias = -penalty * Math.min(visit.revisitStreak, 2)
      for (const option of options) {
        if (option.kind === "move" || option.kind === "switch") option.kindBias = (option.kindBias ?? 0) + bias
      }
    }

    protected performBoardAction(player: Player, action: Action) {
      const watchReversals = this.prepReversalActors.has(player.id) && this.state.phase === GamePhaseState.PICK
      const reversal = watchReversals ? this.pendingPrepReversal(player, action) : undefined
      if (watchReversals) this.prepReversals.delete(player.id)
      const observePositionChange = this.observePrepPositionChange(player, action)
      const result = super.performBoardAction(player, action)
      const history = this.state.phase === GamePhaseState.PICK ? this.moveVisitHistories.get(player.id) : undefined
      if (history) {
        const observed = history.observe(player, this.state.stageLevel)
        const target = this.moveVisitChoices.get(action)
        if (target) {
          this.moveVisitAudit.selected++
          this.moveVisitAudit.selectedRepeat += target.features[2]
          this.moveVisitAudit.selectedNew += target.features[1]
          if (observed?.layout === target.layout) this.moveVisitAudit.positionMatches++
          else this.moveVisitAudit.positionDivergences++
        }
      }
      observePositionChange?.()
      this.recordPreparationAction(player, action)
      if (reversal && this.prepReversalStillApplies(player, reversal)) this.prepReversals.set(player.id, reversal)
      return result
    }

    policyBoardObservation(player: Player, model: Learner) {
      const board = boardObservation(this, player)
      if (!model.preparationHistory) return board
      const history = this.preparationHistory.get(player.id)
      const current = this.state.phase === GamePhaseState.PICK && history?.stage === this.state.stageLevel
      return board.concat(preparationActionScales.map((scale, index) =>
        current ? Math.min(1, history.counts[index] / scale) : 0))
    }
    scriptedSchedules = new Map<string, { seed: number; participation: number }>()
    criticAudit = new Map<string, { learner: Learner; forecasts: Map<number, Omit<CriticForecast, "stage" | "place">>; captureFeatures: boolean }>()
    foundations = new Map<string, Readonly<Policy>>()
    macroPlayers = new Set<string>()
    draftPlayers = new Set<string>()
    strategyOnlyPlayers = new Set<string>()
    strategyStages = new Map<string, number>()
    lineupPlayers = new Map<string, number>()
    lineupSelectors = new Set<string>()
    lineupDecisions = { proposed: 0, accepted: 0 }
    lineupSelectorDecisions = { alternatives: 0, multiChoice: 0, selectedAlternate: 0 }
    recordDraft = new Map<string, (changed: boolean) => void>()
    strategyIntents = new Map<string, SpendingIntent>()
    recordStrategy = new Map<string, (index: number) => void>()
    actionAuditSeats = new Set<string>()
    actionAudit: Record<string, ActionAudit> = {}
    private previousAuditedAction = new Map<string, { kind: string; stage: number; phase: GamePhaseState; shop?: string }>()
    fightStopModels = new Map<string, Learner>()
    fightStopExamples: Decision[] = []
    private capturedFightStops = new Set<string>()
    unitImitationActors = new Map<string, { head: UnitImitation; learner: Learner }>()
    controlSwaps = new Map<string, ControlSwap>()
    controlActions: Record<number, Record<string, number>> = {}

    private countControlAction(action: Action) {
      const row = this.controlActions[this.state.stageLevel] ??= {}
      row[action.type] = (row[action.type] ?? 0) + 1
    }
    private cappedCraftChoice?: { playerId: string; accept: (action: Action) => boolean }
    budgetSeats = new Set<string>()
    formationSeats = new Set<string>()
    private formationStage = -1
    prepActions = 0
    prepCutoffs = 0
    private fightActionsSeen = new Map<string, string>()
    private simulationTime = 0
    search?: Search
    searchSeat?: string
    draftBranchFailed = false
    searchRoot?: Omit<NonNullable<Result["search"]>, "place">

    private actorIsActive(id: string) {
      const stage = this.state.stageLevel
      return this.actors.has(id) && !this.strategyStages.has(id) && !this.lineupPlayers.has(id) &&
        stage >= (this.actorStartStages.get(id) ?? 0) &&
        stage <= (this.actorLastStages.get(id) ?? Infinity)
    }

    protected scriptedOpponents() {
      return this.opponents().filter(player => {
        if (this.state.phase === GamePhaseState.TOWN && this.controlSwaps.get(player.id)?.anchor &&
            !this.controlSwaps.get(player.id)!.learnerKinds?.includes("town")) return true
        if (this.actorIsActive(player.id) && !this.foundations.has(player.id)) return false
        const schedule = this.scriptedSchedules.get(player.id)
        return !schedule || seeded(schedule.seed ^ Math.imul(this.state.stageLevel, 0x27d4eb2d))() < schedule.participation
      })
    }

    private auditAction(player: Player, action: Action) {
      const { stageLevel, phase } = this.state
      const key = stageLevel + "/" + GamePhaseState[phase]
      const row = this.actionAudit[key] ??= { actions: {}, consecutiveShopUnlocks: 0, shopAdvanceWhileFillable: 0 }
      let kind = action.type as string
      if ((kind === "switch" || kind === "move") && phase === GamePhaseState.PICK) {
        const source = player.board.get(action.id ?? "")
        const target = player.getPokemonAt(action.x!, action.y!)
        if (source?.positionY === 0 && action.y! > 0) kind = target ? "replace" : "field"
        else if (source && source.positionY > 0) kind = action.y === 0 ? target ? "replace" : "bench" : "reposition"
      }
      row.actions[kind] = (row.actions[kind] ?? 0) + 1
      const previous = this.previousAuditedAction.get(player.id)
      const shop = kind === "lock" ? JSON.stringify([...player.shop]) : undefined
      if (kind === "lock" && player.shopLocked && previous?.kind === "lock" &&
          previous.stage === stageLevel && previous.phase === phase && previous.shop === shop) {
        row.consecutiveShopUnlocks++
      }
      if (kind === "advance" && phase === GamePhaseState.PICK &&
          this.getTeamSize(player.board) < getMaxTeamSize(player.experienceManager.level, this.state.specialGameRule) &&
          [...player.board.values()].some(unit => unit.positionY === 0 && unit.canBePlaced && unit.doesCountForTeamSize)) {
        row.shopAdvanceWhileFillable++
      }
      this.previousAuditedAction.set(player.id, { kind, stage: stageLevel, phase, shop })
    }

    private choose(player: ReturnType<SelfPlayRoom["opponents"]>[number], actions: Action[]) {
      const config = this.search
      if (config?.commitFieldAudit && config.option !== undefined && this.searchRoot && player.id === this.searchSeat &&
          this.state.stageLevel === config.stage && this.state.phase === GamePhaseState.PICK) {
        // Both arms close preparation after the selected decision, including timer-triggered action passes.
        const advance = actions.find(action => action.type === "advance")
        if (advance) return advance
      }
      const actor = this.actors.get(player.id)
      const state = observation(this, player)
      const probe = this.criticAudit.get(player.id)
      const stage = this.state.stageLevel
      if (probe && this.state.phase === GamePhaseState.PICK && [5, 9, 13, 17].includes(stage) &&
          !probe.forecasts.has(stage)) {
        const board = this.policyBoardObservation(player, probe.learner)
        probe.forecasts.set(stage, {
          expectedPlace: placementEstimate(probe.learner, state, board),
          ...(probe.captureFeatures ? {
            features: placementFeatures(probe.learner, state, board),
            lobbyFeatures: publicLobbyObservation(this, player),
          } : {}),
        })
      }
      const options = actionFeatures(this, player, actions, this.entityActors.has(player.id), this.actionEffectActors.has(player.id),
        this.moveIntentActors.has(player.id), this.lateBoardEffectActors.has(player.id))
      const imitation = this.unitImitationActors.get(player.id)
      if (imitation && this.state.phase === GamePhaseState.PICK && stage <= 26) {
        annotateUnitImitation(imitation.head, unitContext(this, player), state,
          usesExpandedObservation(imitation.learner) ? this.policyBoardObservation(player, imitation.learner) : undefined,
          actions, options)
      }
      if (this.earlyMarketActors.has(player.id)) annotateEarlyMarket(this, player, actions, options)
      const townEconomyScope = this.townEconomyActors.get(player.id)
      if (townEconomyScope && inTownEconomyScope(stage, this.state.phase, townEconomyScope)) {
        const features = marketFeatures(this, player, actions)
        for (const option of options) {
          const row = features[option.kind as EconomicKind]
          if (row) option.stage20TownEconomy = row
        }
      }
      const history = this.state.phase === GamePhaseState.PICK ? this.moveVisitHistories.get(player.id) : undefined
      const frame = history?.observe(player, stage)
      if (history && frame) for (const [index, action] of actions.entries()) {
        if (action.type !== "move" && action.type !== "switch") continue
        const projected = history.project(player, frame, action)
        if (projected) {
          options[index].moveVisit = projected.features
          this.moveVisitChoices.set(action, projected)
          this.moveVisitAudit.offered++
          this.moveVisitAudit.newTargets += projected.features[1]
          this.moveVisitAudit.revisitTargets += projected.features[2]
          this.moveVisitAudit.otherContextTargets += projected.features[3]
        } else this.moveVisitAudit.skipped++
      }
      const auditModel = this.fightStopModels.get(player.id)
      if (auditModel && (this.state.phase === GamePhaseState.FIGHT || this.state.phase === GamePhaseState.PICK) &&
          [4, 5, 7, 8, 10, 13].includes(stage) && options.length > 1) {
        const key = [player.id, stage, this.state.phase].join("/")
        const advance = options.findIndex(option => option.kind === "advance")
        if (advance >= 0 && !this.capturedFightStops.has(key)) {
          this.capturedFightStops.add(key)
          const criticInput = usesExpandedObservation(auditModel) ? this.policyBoardObservation(player, auditModel) : undefined
          const actorTarget = options.map((_, index) => Number(index === advance))
          if (this.state.phase === GamePhaseState.PICK) {
            for (const entry of rankOptions(auditModel, state, options, criticInput)) actorTarget[entry.index] = entry.prior
          }
          this.fightStopExamples.push({ state, options, chosen: advance, stage, criticInput, actorTarget })
        }
      }
      if (this.foundations.has(player.id)) for (const option of options) {
        if (option.kind === "advance") {
          option.bias = state[16] === 1 ? 6.8 : state[16] === -1 ? 5.5 : 4.1
        } else if (option.kind === "lock" || option.kind === "remove") option.bias = -2.5
        else if (option.kind === "move" || option.kind === "switch" || option.kind === "sell") option.bias = -1.5
      }
      const alternate = config?.preparationModel && this.preparationActor && player.id === this.searchSeat &&
        this.state.stageLevel === config.stage && this.state.phase === config.phase
      const reversalPenalty = this.prepReversalActors.get(player.id)
      const reversal = alternate ? undefined : this.biasPrepReversal(player, actions, options, reversalPenalty)
      if (!alternate) this.biasRepeatedPreparationMoves(player, options)
      const sampled = alternate
        ? this.preparationActor!(state, actionFeatures(this, player, actions,
          usesEntityObservation(config.preparationModel!), !!config.preparationModel!.actionEffects,
          usesMoveIntents(config.preparationModel!), usesLateBoardEffects(config.preparationModel!)))
        : actor?.(state, options, !this.strategyOnlyPlayers.has(player.id)) ?? { index: 0 }
      const selected = sampled.steering
        ? townSteeringAction(this.state.avatars.get(player.id)!, sampled.steering)
        : actions[sampled.index]
      if (reversal) {
        this.prepReversalStats[reversal.type === "lock" ? "lockOffered" : "moveOffered"]++
        if (reversal.indices.includes(sampled.index)) {
          this.prepReversalStats[reversal.type === "lock" ? "lockSelected" : "moveSelected"]++
        }
      }
      if (reversalPenalty !== undefined && selected.type === "advance") this.prepReversals.delete(player.id)
      if (this.actionAuditSeats.has(player.id)) this.auditAction(player, selected)
      if (config?.diagnostic && config.option !== undefined && this.searchRoot &&
          this.searchSeat === player.id && this.searchRoot.successorPlace === undefined) {
        this.searchRoot.successorPlace = placementEstimate(config.learner, state, this.policyBoardObservation(player, config.learner))
      }
      if (!config || this.searchRoot || this.searchSeat !== player.id ||
          config.commitFieldAudit && selected.type !== "advance" ||
          this.state.stageLevel !== config.stage || this.state.phase !== config.phase ||
          config.requireAction && !actions.some(action => action.type === config.requireAction) ||
          config.requiredActions?.some(kind => !actions.some(action => action.type === kind))) return selected
      const extra = usesExpandedObservation(config.learner) || usesExpandedCritic(config.learner)
        ? this.policyBoardObservation(player, config.learner) : undefined
      const candidates = rankOptions(config.learner, state, options, extra, 0, stage).map(rank => {
        const action = actions[rank.index]
        const unit = player.board.get(action.id ?? "") ?? (action.x !== undefined && action.y !== undefined ? player.getPokemonAt(action.x, action.y) : undefined)
        const choice = player.choices.find(entry => entry.id === action.id)
        const item = action.type === "town" ? [...this.state.floatingItems.values()].find(entry => entry.x === action.x && entry.y === action.y) : undefined
        const portal = action.type === "town" ? [...this.state.portals.values()].find(entry => entry.x === action.x && entry.y === action.y) : undefined
        const name = action.type === "buy" || action.type === "remove" ? player.shop[action.index!] :
          choice ? choice.pokemons[action.index!] ?? choice.items[action.index!] : item?.name ?? portal?.map ?? unit?.name
        const target = config.diagnostic === "field" && unit?.positionY === 0 && unit.doesCountForTeamSize &&
          (action.y ?? 0) > 0 && (action.type === "move" || action.type === "switch")
          ? player.getPokemonAt(action.x!, action.y!) ?? null : undefined
        const boardChange = target === null ? "field" as const :
          target?.doesCountForTeamSize ? "replace" as const : undefined
        return { ...rank, action, boardChange, ...(config.scriptedDraft ? { features: options[rank.index].details } : {}), label: [action.type, name, action.item, action.other,
          action.x === undefined ? undefined : `(${action.x.toFixed(1)}, ${action.y!.toFixed(1)})`].filter(Boolean).join(" ") }
      })
      if (config.diagnostic === "field" && !candidates.some(candidate =>
        candidate.boardChange && (!config.fieldingTarget || candidate.boardChange === config.fieldingTarget))) return selected
      // IDs differ between cloned lobbies. Compare observations and ordered legal-action semantics.
      this.searchRoot = { signature: JSON.stringify([state, options, candidates.map(candidate => candidate.label),
        ...(extra ? [extra] : [])]), candidates, ...(config.diagnostic ? { policyIndex: sampled.index } : {}) }
      if (config.preparationSeed !== undefined) {
        Math.random = phasePolicyRandom(() => this.state.stageLevel * 3 + this.state.phase, config.future!,
          config.stage * 3 + config.phase, Math.random, seeded)
        return selected
      }
      if (config.option === undefined) return selected
      if (!actions[config.option]) throw new Error("Search action is no longer legal")
      if (config.phaseAlignedFutures) {
        const key = () => this.state.stageLevel * 3 + this.state.phase
        Math.random = phasePolicyRandom(key, config.future!, key(), seeded(config.future!), seeded)
      } else {
        Math.random = seeded(config.future!)
      }
      if (actions[config.option].type === "steer") {
        return townSteeringAction(this.state.avatars.get(player.id)!, steeringFor(config.learner, state, options, config.option, extra))
      }
      return actions[config.option]
    }

    pickChoice(playerId: string, choiceId: string, choiceIndex: number, bypassLackOfSpace = false) {
      if (this.cappedCraftChoice?.playerId === playerId) {
        if (this.cappedCraftChoice.accept({ type: "choice", id: choiceId, index: choiceIndex })) {
          return super.pickChoice(playerId, choiceId, choiceIndex, bypassLackOfSpace)
        }
        return
      }
      const audit = this.craftParityPlayer?.id === playerId ? this.craftParityPlayer : this.craftTrajectoryPlayer(playerId)
      if (audit) {
        const finish = this.auditCraftAction(audit, { type: "choice", id: choiceId, index: choiceIndex })
        try {
          return super.pickChoice(playerId, choiceId, choiceIndex, bypassLackOfSpace)
        } finally {
          finish?.()
        }
      }
      const search = this.search
      if (search?.draftAtCommand && !this.searchRoot && playerId === this.searchSeat &&
          this.state.stageLevel === search.stage && this.state.phase === search.phase) {
        const player = this.state.players.get(playerId)!
        const draft = player.choices.find(choice => choice.id === choiceId)
        if (draft?.type === "legendary") {
          const choices = this.legalActions(player).filter(action => action.type === "choice" && action.id === choiceId)
          if (choices.length >= 2) {
            const action = this.choose(player, [{ type: "advance" }, ...choices])
            if (action.type === "choice") {
              super.pickChoice(playerId, choiceId, action.index!, bypassLackOfSpace)
              this.draftBranchFailed = player.choices.some(choice => choice.id === choiceId)
              return
            }
          }
        }
      }
      if (this.draftPlayers.has(playerId)) {
        const player = this.state.players.get(playerId)
        const choice = player?.choices.find(entry => entry.id === choiceId)
        if (player && (choice?.type === "legendary" || choice?.type === "unique")) {
          const legal = this.legalActions(player).filter(action => action.type === "choice" && action.id === choiceId)
          if (legal.length > 1 && legal.some(action => action.index === choiceIndex)) {
            const options = actionFeatures(this, player, legal, this.entityActors.has(player.id), this.actionEffectActors.has(player.id),
              this.moveIntentActors.has(player.id), this.lateBoardEffectActors.has(player.id))
            for (const [index, option] of options.entries()) {
              // A prior for the native pick keeps the policy near the incumbent while it learns.
              if (legal[index].index === choiceIndex) option.bias = 1
            }
            const selected = legal[this.actors.get(playerId)!(observation(this, player), options).index].index!
            this.recordDraft.get(playerId)?.(selected !== choiceIndex)
            if (selected !== choiceIndex) {
              super.pickChoice(playerId, choiceId, selected, bypassLackOfSpace)
              if (!player.choices.some(entry => entry.id === choiceId)) return
            }
          }
        }
      }
      return super.pickChoice(playerId, choiceId, choiceIndex, bypassLackOfSpace)
    }

    craftParityModels = new Map<string, Learner>()
    captureCraftParity = false
    craftParity: Record<string, CraftParity> = {}
    captureCraftProbe = false
    craftProbe: CraftProbe[] = []
    captureCraftTargets = false
    craftTargets: Decision[] = []
    craftTrajectoryRange?: readonly [number, number]
    craftTrajectoryPreludeActions = 0
    craftTrajectoryPrelude: Record<number, { seats: number; decisions: number }> = {}
    captureCraftUnits = false
    craftTrajectory: CraftDecision[] = []
    craftTrajectoryAudit: Record<string, CraftTrajectoryCounts> = {}
    private craftTrajectoryWindows = new Map<string, { stage: number; advanced: boolean; seen: Set<string> }>()
    private recordedCraftTargets = new Set<string>()
    private craftParityPlayer?: Player

    private capturesCraftTrajectory() {
      const range = this.craftTrajectoryRange
      return range !== undefined && this.state.stageLevel >= range[0] && this.state.stageLevel <= range[1]
    }

    private craftTrajectoryPlayer(id: string) {
      if (!this.capturesCraftTrajectory() || this.state.phase !== GamePhaseState.PICK ||
          !this.craftParityModels.has(id) || this.actorIsActive(id)) return
      return this.state.players.get(id)
    }

    private craftCommandState(player: Player) {
      return JSON.stringify([player.money, player.experienceManager.level, player.experienceManager.experience,
        player.shopFreeRolls, player.gameStats.rerollCount, [...player.shop], player.shopLocked, [...player.items],
        [...player.choices].map(choice => choice.id), [...player.board.values()].map(unit =>
          [unit.id, unit.name, unit.positionX, unit.positionY, unit.stars, [...unit.items], [...unit.dishes]])])
    }

    actorWithPreparationStates(player: Player, actor: PrepActor, decisions: Decision[]): PrepActor {
      let stage = -1
      const groups = new Map<string, number>()
      return (state, options, record) => {
        const previous = decisions.length
        const chosen = actor(state, options, record)
        if (decisions.length === previous || this.state.phase !== GamePhaseState.PICK) return chosen
        if (stage !== this.state.stageLevel) {
          stage = this.state.stageLevel
          groups.clear()
        }
        const key = this.craftCommandState(player)
        let group = groups.get(key)
        if (group === undefined) {
          group = groups.size
          groups.set(key, group)
        }
        decisions[previous].preparationState = group
        return chosen
      }
    }

    private auditCraftAction(player: Player, action: Action, includeTrajectory = true) {
      const legacy = this.craftParityPlayer === player
      const trajectory = includeTrajectory && this.craftTrajectoryPlayer(player.id)
        ? (this.craftTrajectoryAudit[action.type] ??= {
          attempts: 0, offered: 0, accepted: 0, rejected: 0, duplicates: 0, recorded: 0
        }) : undefined
      if (!legacy && !trajectory) return
      const row = legacy ? (this.craftParity[action.type] ??= {
        attempts: 0, offered: 0, missing: {}, compared: 0, topKind: 0, topTargetAmongKind: 0, predictedKinds: {}, missingDetails: [],
      }) : undefined
      if (row) row.attempts++
      if (trajectory) trajectory.attempts++
      const stage = this.state.stageLevel
      const random = Math.random
      let options: Action[]
      try {
        Math.random = seeded(this.state.stageLevel)
        options = this.legalActions(player)
      } finally {
        Math.random = random
      }
      if (trajectory && this.budgetSeats.has(player.id)) options = this.withoutReposition(player, options)
      const fields = Object.keys(action) as (keyof Action)[]
      // Item combinations are commutative. Keep the older parity audit's exact command match.
      const exact = options.findIndex(option => fields.every(key => option[key] === action[key]))
      const selected = exact >= 0 || !trajectory || action.type !== "combine" ? exact : options.findIndex(option =>
        option.type === "combine" && option.item === action.other && option.other === action.item)
      const legacyRow = exact >= 0 ? row : undefined
      let finishTrajectory: (() => void) | undefined
      if (selected >= 0) {
        if (legacyRow) legacyRow.offered++
        if (trajectory) trajectory.offered++
        const model = this.craftParityModels.get(player.id)
        if (!model) return
        const state = observation(this, player)
        const legacyProbe = legacyRow && this.captureCraftProbe
        const legacyTargets = legacyRow && this.captureCraftTargets
        const board = legacyProbe ? boardObservation(this, player) : undefined
        const contextual = legacyTargets || trajectory && (usesExpandedObservation(model) || usesExpandedCritic(model))
          ? this.policyBoardObservation(player, model) : undefined
        if (legacyProbe) {
          const turn = this.preparationHistory.get(player.id)
          this.craftProbe.push({ kind: action.type, legal: [...new Set(options.map(option => option.type))], state,
            board: board!, turn: preparationActionScales.map((scale, index) =>
              turn?.stage === this.state.stageLevel ? Math.min(1, turn.counts[index] / scale) : 0) })
        }
        if ((legacyProbe || trajectory) && (!this.capturesCraftTrajectory() || action.type !== "advance")) {
          this.recordPreparationAction(player, action)
        }
        const optionsWithFeatures = actionFeatures(this, player, options,
          usesEntityObservation(model), !!model.actionEffects, usesMoveIntents(model), usesLateBoardEffects(model))
        if (trajectory) {
          const advance = action.type === "advance"
          const units = this.captureCraftUnits ? unitContext(this, player) : undefined
          const repositionIndices = units ? options.flatMap((option, index) =>
            this.isOrdinaryReposition(player, option) ? [index] : []) : undefined
          const before = advance ? undefined : this.craftCommandState(player)
          finishTrajectory = () => {
            if (!advance && before === this.craftCommandState(player)) {
              trajectory.rejected++
              return
            }
            trajectory.accepted++
            let window = this.craftTrajectoryWindows.get(player.id)
            if (window?.stage !== stage) {
              window = { stage, advanced: false, seen: new Set() }
              this.craftTrajectoryWindows.set(player.id, window)
            }
            const key = createHash("sha256").update(JSON.stringify(units
              ? [state, optionsWithFeatures, selected, contextual, units]
              : [state, optionsWithFeatures, selected, contextual])).digest("hex")
            if (advance && window.advanced || window.seen.has(key)) {
              trajectory.duplicates++
              return
            }
            if (advance) window.advanced = true
            window.seen.add(key)
            this.craftTrajectory.push({ state, options: optionsWithFeatures, chosen: selected, stage, criticInput: contextual,
              ...(units ? { unitContext: units, actions: options, repositionIndices } : {}),
              actorTarget: optionsWithFeatures.map((_, index) => Number(index === selected)) })
            trajectory.recorded++
          }
        }
        if (legacyTargets) {
          const key = [player.id, stage, action.type].join("/")
          if (!this.recordedCraftTargets.has(key)) {
            const targets = optionsWithFeatures.filter(option => option.kind === action.type)
            if (targets.length > 1) {
              const chosen = targets.indexOf(optionsWithFeatures[selected])
              this.recordedCraftTargets.add(key)
              this.craftTargets.push({ state, options: targets, chosen, stage, criticInput: contextual,
                actorTarget: targets.map((_, index) => Number(index === chosen)) })
            }
          }
        }
        if (legacyRow) {
          const rankings = rankOptions(model, state, optionsWithFeatures,
            usesExpandedObservation(model) ? this.policyBoardObservation(player, model) : undefined)
          const priorsByKind = new Map<string, number>()
          for (const entry of rankings) {
            const kind = options[entry.index].type
            priorsByKind.set(kind, (priorsByKind.get(kind) ?? 0) + entry.prior)
          }
          legacyRow.compared++
          const predicted = [...priorsByKind].reduce((best, entry) => entry[1] > best[1] ? entry : best)[0]
          legacyRow.predictedKinds[predicted] = (legacyRow.predictedKinds[predicted] ?? 0) + 1
          if (predicted === action.type) legacyRow.topKind++
          if (rankings.find(entry => options[entry.index].type === action.type)?.index === exact) legacyRow.topTargetAmongKind++
        }
      }
      if (row && exact < 0) {
        row.missing[stage] = (row.missing[stage] ?? 0) + 1
        const source = action.id ? player.board.get(action.id) : undefined
        const destination = action.x !== undefined && action.y !== undefined
          ? player.getPokemonAt(action.x, action.y) : undefined
        const snapshot = () => JSON.stringify([player.money, [...player.shop], player.shopLocked,
          [...player.items], [...player.choices].map(choice => choice.id),
          [...player.board.values()].map(unit => [unit.name, unit.positionX, unit.positionY, unit.stars, [...unit.items]])])
        const before = snapshot()
        const detail = { item: action.item, x: action.x, y: action.y, source: source?.name,
          target: destination?.name, held: destination ? [...destination.items] : undefined,
          sourceCanBeBenched: source?.canBeBenched, sourceCanBePlaced: source?.canBePlaced,
          targetCanBeBenched: destination?.canBeBenched, targetCanBePlaced: destination?.canBePlaced,
          choicePosition: action.type === "choice" ? player.choices.findIndex(choice => choice.id === action.id) : undefined,
          choiceIndex: action.index, choices: player.choices.map(choice => choice.type),
          capacity: getMaxTeamSize(player.experienceManager.level, this.state.specialGameRule),
          active: this.getTeamSize(player.board) }
        return () => {
          finishTrajectory?.()
          row.missingDetails.push({ stage, accepted: snapshot() !== before, detail })
        }
      }
      return finishTrajectory
    }

    private auditCraftCommands(prepare: () => void, legacyPlayer?: Player, accept?: (action: Action) => boolean) {
      const dispatch = this.dispatcher.dispatch
      this.dispatcher.dispatch = ((command, payload) => {
        const value = payload as {
          playerId?: string; client?: { auth?: { uid?: string } }
          pokemonId?: string; index?: number; detail?: Record<string, unknown>
        }
        const id = (typeof payload === "string" ? payload : value?.client?.auth?.uid ?? value?.playerId)
        const player = legacyPlayer ?? (id ? this.craftTrajectoryPlayer(id) : undefined)
        if (!player) return dispatch.call(this.dispatcher, command, payload)
        const kind = command.constructor.name.replace(/\d+$/, "")
        const detail = value?.detail
        let action: Action | undefined
        if (kind === "OnLevelUpCommand") action = { type: "xp" }
        if (kind === "OnShopRerollCommand") action = { type: "reroll" }
        if (kind === "OnBuyPokemonCommand") action = { type: "buy", index: value.index }
        if (kind === "OnSellPokemonCommand") action = { type: "sell", id: value.pokemonId }
        if (kind === "OnDragDropPokemonCommand" && detail) action = {
          type: "move", id: detail.id as string, x: detail.x as number, y: detail.y as number,
        }
        if (kind === "OnDragDropCombineCommand" && detail) action = {
          type: "combine", item: detail.itemA as Action["item"], other: detail.itemB as Action["other"],
        }
        if (kind === "OnDragDropItemCommand" && detail?.zone === "board") {
          const index = detail.index as number
          action = { type: "equip", item: detail.id as Action["item"], x: index % 8, y: Math.floor(index / 8) }
        }
        if (action && accept && !accept(action)) return
        const finish = action && !accept ? this.auditCraftAction(player, action) : undefined
        try {
          return dispatch.call(this.dispatcher, command, payload)
        } finally {
          finish?.()
        }
      }) as typeof dispatch
      try {
        prepare()
      } finally {
        this.dispatcher.dispatch = dispatch
      }
    }

    private auditCraftPreparation(player: Player, plan: Plan) {
      const prepare = () => {
        super.prepareOpponent(player, plan)
        if (this.captureCraftProbe) this.auditCraftAction(player, { type: "advance" }, false)
      }
      this.craftParityPlayer = player
      try {
        if (this.capturesCraftTrajectory()) prepare()
        else this.auditCraftCommands(prepare, player)
      } finally {
        this.craftParityPlayer = undefined
      }
    }

    prepareOpponent(player: Player, plan: Plan) {
      const greedy = this.greedySeats.get(player.id)
      if (greedy?.buy && this.greedyScouts && this.state.stageLevel <= greedy.through) {
        this.greedyStats.preparations++
        try { this.greedyStats.purchases += greedyPurchases(this, player, this.greedyScouts) }
        catch { this.greedyStats.errors++ }
      }
      if (this.captureCraftParity && this.craftParityModels.has(player.id) && !this.actorIsActive(player.id) &&
          craftParityStages.includes(this.state.stageLevel)) {
        return this.auditCraftPreparation(player, plan)
      }
      const search = this.search
      if (search?.scriptedDraft && !search.draftAtCommand && !this.searchRoot && player.id === this.searchSeat &&
          this.state.stageLevel === search.stage && this.state.phase === search.phase) {
        const draft = player.choices[0]
        if (draft?.type === "legendary") {
          const choices = this.legalActions(player).filter(action => action.type === "choice" && action.id === draft.id)
          if (choices.length >= 2) {
            const action = this.choose(player, [{ type: "advance" }, ...choices])
            if (action.type === "choice") {
              this.performBoardAction(player, action)
              this.draftBranchFailed = player.choices.some(choice => choice.id === draft.id)
            }
          }
        }
      }
      const branch = this.spendingBranch
      if (branch && this.spendingSeat === player.id && (branch.findLevel ? branch.stage <= this.state.stageLevel : branch.stage === this.state.stageLevel) && !this.spendingRoot) {
        const state = spendingState(this, player)
        if (branch.findLevel && !(state.eligible && state.canLevel)) return super.prepareOpponent(player, plan)
        const combatant = (unit: Pokemon) =>
          [unit.name, unit.positionX, unit.positionY, unit.stars, unit.maxHP, unit.skill, [...unit.items]]
        const publicBoards = [...this.state.players.values()].map(other => [
          other.life, other.experienceManager.level,
          [...other.board.values()].filter(unit => unit.positionY > 0).map(combatant)
        ])
        const signature = JSON.stringify([state, this.state.stageLevel, player.money,
          player.experienceManager.experience, [...player.shop], [...player.items],
          [...player.choices].map(choice => [choice.type, [...choice.pokemons], [...choice.items]]),
          [...player.board.values()].map(combatant), publicBoards])
        this.spendingRoot = { ...state, signature, stage: this.state.stageLevel }
        // Every arm gets the same future random stream at the shared root.
        Math.random = seeded(branch.future)
        return super.prepareOpponent(player, plan, branch.intent)
      }
      const policy = this.spendingBooks.get(player.id)
      const capture = this.valueCapture
      if (capture && !policy) {
        // Record the state before preparation, with an occasional uniformly random spending intent.
        const state = spendingState(this, player)
        const options = intents.filter(intent => intent === "bank" || intent === "level" && state.canLevel || intent === "roll" && state.canRoll)
        let salt = this.state.stageLevel
        for (let i = 0; i < player.id.length; i++) salt = Math.imul(salt ^ player.id.charCodeAt(i), 16777619)
        const draw = seeded(capture.seed ^ salt)
        const random = state.eligible && draw() < capture.explore
        const intent = random ? options[Math.floor(draw() * options.length)] : "craft"
        capture.records.push({ id: player.id, stage: this.state.stageLevel, a: intents.indexOf(intent), x: Number(random),
          n: options.length, e: Number(state.eligible), f: valueState(this, player, state) })
        return super.prepareOpponent(player, plan, intent)
      }
      if (!policy) return super.prepareOpponent(player, plan, this.strategyIntents.get(player.id))
      const state = spendingState(this, player)
      let intent: SpendingIntent = "craft"
      if (policy.remaining > 0 && policy.book.version === 2) {
        const choice = chooseValueSpending(policy.book, this, player, state)
        intent = choice.intent
        if (state.eligible) {
          this.valueGain.decisions++
          this.valueGain.changed += Number(intent !== "craft")
          this.valueGain.gain += choice.gain
        }
      } else if (policy.remaining > 0) intent = chooseSpending(policy.book as SpendingBook, state)
      if (intent !== "craft") policy.remaining--
      if (state.eligible) this.spendingChoices[intent]++
      return super.prepareOpponent(player, plan, intent)
    }

    prepareOpponents() {
      // Greedy seats judge options against the boards the lobby fielded last round.
      if (this.greedySeats.size) this.greedyScouts = scoutLobby(this)
      // Headroom tests: an unfair per-round grant shows what a marginal resource is worth to this policy.
      for (const player of this.opponents()) {
        const grant = this.oracles.get(player.id)
        if (!grant) continue
        const stage = this.state.stageLevel
        const life = grant.life && !this.oracleLife.has(player.id) ? grant.life : 0
        if (life) this.oracleLife.add(player.id)
        const items: Item[] = []
        if (grant.items && [6, 12, 18].includes(stage)) {
          const draw = seeded(stage ^ Math.imul(player.id.length + player.id.charCodeAt(player.id.length - 1), 0x9e3779b1))
          for (let i = 0; i < grant.items; i++) items.push(ItemComponents[Math.floor(draw() * ItemComponents.length)])
        }
        const level = grant.levelStage === stage
        const active = stage >= grant.from && stage <= grant.through
        const gold = active ? grant.gold : 0, rolls = active ? grant.rolls : 0, xp = active ? grant.xp : 0
        this.applyPolicyGrant(player, { life, items, level, gold, rolls, xp })
      }
      for (const player of this.opponents()) {
        const base = this.foundations.get(player.id)
        if (!base || this.lineupPlayers.has(player.id)) continue
        const interventionStage = this.strategyStages.get(player.id)
        if (interventionStage !== undefined && interventionStage !== this.state.stageLevel) {
          this.policies.set(player.id, base)
          this.strategyIntents.delete(player.id)
          continue
        }
        const macros = this.macroPlayers.has(player.id) ? spendingOptions(this, player) : []
        const options = strategyOptions.concat(macros.map(macro => macro.option))
        const choice = this.actors.get(player.id)!(observation(this, player), options)
        const macro = macros[choice.index - strategyOptions.length]
        this.recordStrategy.get(player.id)?.(macro?.index ?? choice.index)
        this.strategyIntents.set(player.id, macro?.intent ?? "craft")
        this.policies.set(player.id, { ...base, ...(macro ? {} : strategyVariants[choice.index].patch) })
      }
      if (this.capturesCraftTrajectory()) {
        const craftSeats = this.scriptedOpponents().filter(player => this.craftTrajectoryPlayer(player.id))
        const stage = this.state.stageLevel
        if (this.craftTrajectoryPreludeActions && craftSeats.length && !Object.hasOwn(this.craftTrajectoryPrelude, stage)) {
          const before = this.prepActions
          this.playBoardActions(this.craftTrajectoryPreludeActions, craftSeats)
          this.craftTrajectoryPrelude[stage] = { seats: craftSeats.length, decisions: this.prepActions - before }
        }
        this.auditCraftCommands(() => super.prepareOpponents())
        for (const player of craftSeats) this.auditCraftAction(player, { type: "advance" })?.()
      } else super.prepareOpponents()
      for (const player of this.opponents()) {
        const greedy = this.greedySeats.get(player.id)
        if (!greedy?.field || !this.greedyScouts || this.state.stageLevel > greedy.through) continue
        if (!greedy.buy) this.greedyStats.preparations++
        try { this.greedyStats.swaps += greedyLineup(this, player, this.greedyScouts) }
        catch { this.greedyStats.errors++ }
      }
      this.playBoardActions(32)
    }

    private chooseCombatLineup(player: Player, proposals: readonly LineupProposal[]) {
      const bias = this.lineupPlayers.get(player.id)
      if (bias === undefined) return 1
      const options: Option[] = [{ kind: "advance" }, ...proposals.map((proposal): Option => ({
        kind: "advance", bias,
        details: [1, proposal.initialGain / 12, proposal.confirmationGain / 12, proposal.swapCount / 3,
          proposal.positionChangeCount / 8, proposal.forecastCoverage, ...(proposal.formation ?? [])],
      }))]
      const selected = this.actors.get(player.id)!(observation(this, player), options).index
      this.lineupDecisions.proposed++
      if (selected > 0) this.lineupDecisions.accepted++
      return selected
    }

    protected acceptCombatLineup(player: Player, proposal: LineupProposal) {
      return this.chooseCombatLineup(player, [proposal]) === 1
    }

    protected combatLineupSelector(player: Player): LineupSelector | undefined {
      if (!this.lineupSelectors.has(player.id)) return
      return proposals => {
        const selected = this.chooseCombatLineup(player, proposals)
        this.lineupSelectorDecisions.alternatives += proposals.length
        this.lineupSelectorDecisions.multiChoice += Number(proposals.length > 1)
        this.lineupSelectorDecisions.selectedAlternate += Number(selected === 2)
        return selected
      }
    }

    useSimulationClock() {
      this.simulationTime = this.clock.currentTime
      Object.assign(this.clock, { now: () => this.simulationTime })
    }

    protected advanceSimulationClock(dt: number) {
      this.simulationTime += dt
      if (this.rustGame) this.rustGame.advanceClock(dt)
      else this.clock.tick()
    }

    private timedOptions(player: ReturnType<SelfPlayRoom["opponents"]>[number]) {
      return JSON.stringify([player.money, [...player.items], player.choices[0]?.id,
        [...player.wanderers].filter(([, wanderer]) =>
          wanderer.type === WandererType.CATCHABLE || wanderer.type === WandererType.OUTLAW).map(([id]) => id)])
    }

    resolvePreparationTimers() {
      if (![...this.actors.keys()].some(id => this.actorIsActive(id))) return
      this.tick(0)
      while (this.state.time > 0) {
        const delay = Math.max(1, this.rustGame?.nextTimerDelay() ?? Math.min(...this.clock.delayed
          .filter(timer => timer.active && !timer.paused).map(timer => timer.time - timer.elapsedTime)))
        if (delay >= this.state.time) break
        const seats = this.opponents().filter(player => this.actorIsActive(player.id))
        const before = seats.map(player => this.timedOptions(player))
        this.state.time -= delay
        this.advanceSimulationClock(delay)
        const changed = seats.filter((player, index) => before[index] !== this.timedOptions(player))
        if (changed.length) this.playBoardActions(16, changed)
      }
      const remaining = Math.max(0, this.state.time - 1)
      this.state.time -= remaining
      this.advanceSimulationClock(remaining)
    }

    playFightActions() {
      const active = this.opponents().filter(player => this.actorIsActive(player.id) && !this.controlSwaps.get(player.id)?.anchor)
      this.rustGame?.refreshFightOptions(active.map(player => [player.id, this.timedOptions(player)] as const))
      const changed = active.filter(player => this.fightActionsSeen.get(player.id) !== this.state.stageLevel + "/" + this.timedOptions(player))
      if (!changed.length) return
      this.playBoardActions(16, changed)
      for (const player of changed) this.fightActionsSeen.set(player.id, this.state.stageLevel + "/" + this.timedOptions(player))
    }

    finalizeLearnerFormation() {
      if (!this.formationSeats.size || this.formationStage === this.state.stageLevel) return
      this.formationStage = this.state.stageLevel
      for (const player of this.opponents()) {
        if (!this.formationSeats.has(player.id) || !this.actorIsActive(player.id)) continue
        const swap = this.controlSwaps.get(player.id)
        if (swap && !swap.anchor) {
          // Every control arm ends preparation with Craft's own team choice and placement.
          const random = Math.random
          try {
            Math.random = seeded(this.state.stageLevel ^ 0x51ed)
            deployCraftLineup(this, player, this.plans.get(player.id)!, swap.craft)
            if (!PVEStages[this.state.stageLevel]) improveFormation(this, player, swap.craft.searchDepth)
          } catch { /* Keep the legal board already placed. */ } finally {
            Math.random = random
          }
          continue
        }
        const field = [...player.board.values()].filter(unit => unit.positionY > 0)
        const movable = field.filter(unit => unit.canBePlaced && unit.canBeBenched && ordinaryReversibleMove(unit))
        deployLineup(this, player, movable, [3, 4, 2, 5, 1, 6, 0, 7], 1)
        // Depth one explores positions only and cannot exchange a fielded unit for a bench unit.
        if (movable.length === field.length && !PVEStages[this.state.stageLevel]) improveFormation(this, player, 1)
      }
    }

    private isOrdinaryReposition(player: Player, action: Action) {
      return action.type === "move" && !!action.y && this.pendingPrepReversal(player, action)?.type === "move"
    }

    private withoutReposition(player: Player, actions: Action[]) {
      return actions.filter(action => !this.isOrdinaryReposition(player, action))
    }

    private preparationControlMenu(player: Player, legal: Action[], anchor = false) {
      // Non-anchor arms leave all placement to the shared Craft lineup pass.
      if (!anchor) return legal.filter(action => action.type !== "move" && action.type !== "switch")
      const capacity = getMaxTeamSize(player.experienceManager.level, this.state.specialGameRule)
      const canField = this.state.phase === GamePhaseState.PICK && this.getTeamSize(player.board) < capacity
      return legal.filter(action => {
        if (action.type !== "move" && action.type !== "switch") return true
        const source = player.board.get(action.id!)
        return canField && source?.positionY === 0 && source.canBePlaced && source.doesCountForTeamSize &&
          !!action.y && !player.getPokemonAt(action.x!, action.y)
      })
    }

    private playCappedCraft(player: Player, swap: ControlSwap, maxActions: number) {
      let used = 0
      let learnerActing = false
      const owned = swap.learnerKinds ?? []
      const learnerMenu = () => this.legalActions(player).filter(action =>
        action.type === "advance" || owned.includes(action.type))
      // The learner spends from the same action budget on the decision kinds it owns.
      const learnerWindow = () => {
        let rerolled = false
        while (used < maxActions) {
          const menu = learnerMenu()
          if (menu.length < 2) break
          const action = this.choose(player, menu)
          used++
          if (action.type === "advance") break
          learnerActing = true
          try { this.performBoardAction(player, action) } finally { learnerActing = false }
          if (action.type === "reroll") { rerolled = true; break }
        }
        return rerolled
      }
      const accept = (action: Action) => {
        if (learnerActing) return true
        if (owned.includes(action.type)) return false
        // A learner that owns purchases sees every shop before Craft refreshes it.
        if (action.type === "reroll" && owned.includes("buy")) learnerWindow()
        if (used >= maxActions) return false
        const keys = Object.keys(action) as (keyof Action)[]
        const actions = this.legalActions(player)
        const offered = swap.mask ? this.preparationControlMenu(player, actions, true) : actions
        const legal = offered.find(option => keys.every(key => option[key] === action[key])) ??
          (action.type === "combine" ? offered.find(option =>
            option.type === "combine" && option.item === action.other && option.other === action.item) : undefined)
        if (!legal) return false
        used++
        this.countControlAction(legal)
        if (this.actionAuditSeats.has(player.id)) this.auditAction(player, legal)
        return true
      }
      const craftPass = () => {
        this.cappedCraftChoice = { playerId: player.id, accept }
        try {
          this.auditCraftCommands(() => playPrep(this, player, this.plans.get(player.id)!, swap.craft), player, accept)
        } finally {
          this.cappedCraftChoice = undefined
        }
      }
      craftPass()
      if (owned.length && this.state.phase === GamePhaseState.PICK) {
        // After each learner refresh Craft shops again from the new offers.
        while (learnerWindow() && used < maxActions) craftPass()
        if (owned.includes("buy")) {
          // Craft fields whatever the learner bought last.
          learnerActing = true
          try { deployCraftLineup(this, player, this.plans.get(player.id)!, swap.craft) }
          catch { /* Keep the legal board already placed. */ } finally { learnerActing = false }
        }
      }
      this.prepActions += used
      this.prepCutoffs += Number(used === maxActions)
    }

    private controlSwapAction(player: Player, legal: Action[], swap: ControlSwap) {
      const actions = this.preparationControlMenu(player, legal)
      const level = swap.levels[this.state.stageLevel]
      const xp = swap.economy && level != null && this.state.phase === GamePhaseState.PICK && player.experienceManager.level < level
        ? actions.find(action => action.type === "xp") : undefined
      const roster = (action: Action) => action.type === "buy" || action.type === "sell" || action.type === "remove" || action.type === "move" || action.type === "switch"
      let craftAction = xp
      if (!craftAction && swap.roster) {
        const random = Math.random
        try {
          // Pokémon templates created during a proposal must not advance the lobby's random stream.
          Math.random = seeded(this.state.stageLevel)
          craftAction = playPrep(this, player, this.plans.get(player.id)!, swap.craft, "craft", actions.filter(roster))
        } finally {
          Math.random = random
        }
      }
      if (craftAction) {
        this.countControlAction(craftAction)
        if (this.actionAuditSeats.has(player.id)) this.auditAction(player, craftAction)
        return craftAction
      }
      return this.choose(player, actions.filter(action => (!swap.economy || level == null || action.type !== "xp") &&
        (!swap.roster || !roster(action))))
    }

    private playBoardActions(maxActions: number, seats = this.opponents().filter(player => this.actorIsActive(player.id))) {
      let choosing = seats.filter(player => {
        const swap = this.state.phase === GamePhaseState.PICK ? this.controlSwaps.get(player.id) : undefined
        if (!swap?.anchor) return true
        this.playCappedCraft(player, swap, maxActions)
        return false
      })
      // Interleave individual actions so seats compete for the same live shop pool.
      for (let turn = 0; choosing.length && turn < maxActions; turn++) {
        choosing = choosing.filter(player => {
          const legal = this.legalActions(player)
          const actions = this.state.phase === GamePhaseState.PICK && this.budgetSeats.has(player.id)
            ? this.withoutReposition(player, legal)
            : legal
          if (!actions.length) return false
          const swap = this.controlSwaps.get(player.id)
          const action = swap ? this.controlSwapAction(player, actions, swap) : this.choose(player, actions)
          this.prepActions++
          if (action.type === "advance") return false
          this.performBoardAction(player, action)
          return !this.foundations.has(player.id)
        })
      }
      this.prepCutoffs += choosing.length
    }

    driveOpponents() {
      super.driveOpponents()
      for (const player of this.opponents()) {
        const swap = this.controlSwaps.get(player.id)
        const learnerTown = swap?.anchor && swap.learnerKinds?.includes("town")
        if (!this.actorIsActive(player.id) || swap?.anchor && !learnerTown) continue
        const legal = this.legalActions(player)
        // In the choices arm the learner only walks the carousel and answers prompts.
        const options = learnerTown ? legal.filter(action => ["advance", "town", "steer", "choice"].includes(action.type)) : legal
        if (!options.length) continue
        const action = learnerTown ? this.choose(player, options)
          : swap ? this.controlSwapAction(player, options, swap) : this.choose(player, options)
        if (action.type === "town") this.moveToTownTarget(player.id, action.x!, action.y!)
        else if (action.type !== "advance") this.performBoardAction(player, action)
      }
    }
    opponents() { return [...this.state.players.values()].filter(player => player.alive) }
    opponentPolicy(player: { id: string }) {
      const swap = this.controlSwaps.get(player.id)
      return swap?.anchor ? swap.craft : this.policies.get(player.id) ?? baselinePolicy
    }
  }

  const server = new Server({ transport: new WebSocketTransport(), greet: false })
  server.define("self-play", SelfPlayRoom)
  await server.listen(0, "127.0.0.1")
  let trainingAnchors: Side[] | undefined
  let placedLineups: PlacedLineup[] | undefined
  let stageLineups: Map<number, Side[]> | undefined
  const nativeRandom = Math.random
  const nativeTimeout = globalThis.setTimeout
  function boardMetrics(player: Player, policy: string): BoardMetrics {
    const active = [...player.board.values()].filter(unit => unit.positionY > 0)
    const items = active.flatMap(unit => [...unit.items])
    const traitDepths = [...player.synergies].map(([trait, count]) =>
      (SynergyTiersThresholds[trait] ?? []).filter(threshold => count >= threshold).length)
    return {
      policy, life: player.life, level: player.experienceManager.level,
      xp: player.experienceManager.experience, gold: player.money, field: active.length,
      stars: active.reduce((total, unit) => total + unit.stars, 0),
      legendary: active.filter(unit => unit.rarity === Rarity.LEGENDARY).length,
      completedItems: items.filter(item => !ItemComponents.includes(item)).length,
      fieldComponents: items.filter(item => ItemComponents.includes(item)).length,
      traitItems: items.filter(item => Object.hasOwn(SynergyGivenByItem, item)).length,
      unequipped: player.items.length, bench: player.board.size - active.length,
      tiers: traitDepths.reduce((total, depth) => total + depth, 0),
      deepTraits: traitDepths.filter(depth => depth >= 3).length
    }
  }

  let readoutCache: ReturnType<typeof createReadoutScoreCache> | undefined
  async function play(match: Match): Promise<Result> {
    if (match.workerGradient?.bothOptionReadoutsOnly) readoutCache ??= createReadoutScoreCache()
    else readoutCache = undefined
    const cache = readoutCache
    if (cache) {
      // Each worker runs one match at a time and reuses this single arena.
      cache.cursor = 0
      cache.recorded = 0
      const learners = match.seats.filter(seat => seat.collect).map(seat => JSON.stringify(seat.learner))
      if (!learners.length || learners.some(learner => learner !== learners[0])) {
        throw new Error("All cached learner seats must use the exact update checkpoint.")
      }
    }
    Math.random = seeded(match.seed)
    let room: SelfPlayRoom | undefined
    try {
      const nativeGame = SelfPlayRoom.nativeFleetHost
        ? {seed:match.seed, entrants:match.seats.map(seat => seat.id)} : undefined
      const { roomId } = await matchMaker.createRoom("self-play", { key: crypto.randomUUID(), agents: false, headless: true, nativeGame })
      room = activeRooms.get(roomId)! as SelfPlayRoom
      room.setSimulationInterval()
      room.rustGame?.activatePolicySources()
      const seats = [...room.state.players.values()]
      room.spendingBranch = match.spendingBranch
      if (match.captureGold) room.startGoldAudit()
      if (match.captureValueStates) room.valueCapture = { explore: match.exploreSpending ?? 0, seed: match.seed ^ 0x2c1b3c6d, records: [] }
      if (match.spendingBranch) room.spendingSeat = seats[match.spendingBranch.seat].id
      room.search = match.search
      const searchPlayer = match.search ? seats[match.search.seat] : undefined
      room.searchSeat = searchPlayer?.id
      // Independently rotate initial plans and seats so neither group gets a fixed role.
      const initial = [...room.plans.values()]
      initial.push({ ...initial[match.seed % initial.length] })
      const dealer = seeded(match.seed ^ 0x5f1c)
      shuffle(initial, dealer)
      const records = new Map<string, Decision[]>()
      const roundHistory = new Map<string, [stage: number, reward: number][]>()
      const historyLength = new Map<string, number>()
      const challengerSeats = match.captureRounds ? seats.filter((_, i) => match.seats[i].id === "challenger") : []
      const incumbentIds = new Set(match.captureRounds
        ? seats.flatMap((player, i) => match.seats[i].id === "incumbent" ? [player.id] : []) : [])
      const craftFeedbackIds = match.roundFeedbackCraftOnly
        ? new Set(seats.flatMap((player, i) => {
          const entrant = match.seats[i]
          return entrant.id === "incumbent" && !entrant.learner ? [player.id] : []
        }))
        : undefined
      const opponentRounds: OpponentRound[] = []
      for (const player of challengerSeats) historyLength.set(player.id, player.history.length)
      seats.forEach((player, index) => {
        room!.plans.set(player.id, initial[index])
        const entrant = match.seats[index]
        room!.policies.set(player.id, entrant.policy)
        if ((match.captureCraftParity || match.captureCraftTrajectory) && entrant.id === "challenger" && entrant.learner) {
          room!.craftParityModels.set(player.id, entrant.learner)
          room!.captureCraftParity = !!match.captureCraftParity
          room!.captureCraftUnits = !!match.captureCraftUnits
          room!.craftTrajectoryRange = match.captureCraftTrajectoryRange
          room!.craftTrajectoryPreludeActions = match.captureCraftTrajectoryPreludeActions ?? 0
          if (match.captureCraftTrajectory && entrant.learner.preparationHistory) room!.preparationHistoryActors.add(player.id)
        }
        if (match.captureCraftProbe && entrant.id === "challenger") {
          room!.captureCraftProbe = true
          room!.captureCraftTargets = !!match.captureCraftTargets
          room!.preparationHistoryActors.add(player.id)
        }
        if (entrant.scriptedParticipation !== undefined) room!.scriptedSchedules.set(player.id, {
          seed: match.seed ^ Math.imul(index + 1, 0x9e3779b1), participation: entrant.scriptedParticipation,
        })
        if (entrant.oracle) room!.oracles.set(player.id, entrant.oracle)
        if (entrant.earlyGreedy) room!.greedySeats.set(player.id, entrant.earlyGreedy)
        if (entrant.spendingBook) room!.spendingBooks.set(player.id, {
          book: entrant.spendingBook, remaining: entrant.spendingLimit ?? Infinity
        })
        if (entrant.learner) {
          if (entrant.learner.unitImitation) {
            room!.unitImitationActors.set(player.id, { head: entrant.learner.unitImitation, learner: entrant.learner })
          }
          if (entrant.controlSwap) {
            room!.controlSwaps.set(player.id, entrant.controlSwap)
            room!.formationSeats.add(player.id)
          }
          const intervention = entrant.preparationIntervention
          if (intervention === "budget" || intervention === "both") room!.budgetSeats.add(player.id)
          if (intervention === "formation" || intervention === "both") room!.formationSeats.add(player.id)
          if (entrant.learner.earlyMarket) room!.earlyMarketActors.add(player.id)
          if (entrant.learner.stage20TownEconomy || entrant.learner.stage20PaidBias) {
            room!.townEconomyActors.set(player.id, entrant.learner)
          }
          if (entrant.learner.moveVisitReadout) room!.moveVisitHistories.set(player.id, new LayoutHistory())
          if (entrant.prepReversalPenalty !== undefined) room!.prepReversalActors.set(player.id, entrant.prepReversalPenalty)
          if (entrant.actorStartStage) room!.actorStartStages.set(player.id, entrant.actorStartStage)
          if (entrant.actorLastStage) room!.actorLastStages.set(player.id, entrant.actorLastStage)
          if (match.captureActionAudit && entrant.id === "challenger") room!.actionAuditSeats.add(player.id)
          if (match.capturePrepStateVisits && entrant.id === "challenger") room!.prepStateVisitSeats.add(player.id)
          if (entrant.prepStateRevisitPenalty) room!.prepStateRevisitPenalties.set(player.id, entrant.prepStateRevisitPenalty)
          if (match.captureFightStops && entrant.id === "challenger") room!.fightStopModels.set(player.id, entrant.learner)
          if (match.captureCritic && entrant.id === "challenger") {
            room!.criticAudit.set(player.id, { learner: entrant.learner, forecasts: new Map(), captureFeatures: !!match.captureCriticFeatures })
          }
          if (usesEntityObservation(entrant.learner)) room!.entityActors.add(player.id)
          if (usesMoveIntents(entrant.learner)) room!.moveIntentActors.add(player.id)
          if (usesLateBoardEffects(entrant.learner)) room!.lateBoardEffectActors.add(player.id)
          if (entrant.learner.actionEffects) room!.actionEffectActors.add(player.id)
          if (entrant.learner.preparationHistory) room!.preparationHistoryActors.add(player.id)
          if (entrant.foundation) room!.foundations.set(player.id, entrant.policy)
          if (entrant.spendingMacros) room!.macroPlayers.add(player.id)
          if (entrant.draftPolicy) room!.draftPlayers.add(player.id)
          if (entrant.strategyOnly) room!.strategyOnlyPlayers.add(player.id)
          if (entrant.strategyStage) room!.strategyStages.set(player.id, entrant.strategyStage)
          if (entrant.lineupPolicy) room!.lineupPlayers.set(player.id, entrant.lineupBias ?? .7)
          if (entrant.lineupSelector) room!.lineupSelectors.add(player.id)
          const decisions = entrant.collect ? [] as Decision[] : undefined
          if (decisions) {
            records.set(player.id, decisions)
            if (match.roundFeedback) {
              roundHistory.set(player.id, [])
              historyLength.set(player.id, player.history.length)
            }
            if (entrant.draftPolicy) room!.recordDraft.set(player.id, changed => {
              const decision = decisions.at(-1)!
              decision.draft = changed ? "change" : "keep"
              decision.actorWeight = entrant.strategyWeight ?? 1
            })
            if (entrant.foundation) room!.recordStrategy.set(player.id, index => {
              const decision = decisions.at(-1)!
              decision.strategy = index
              decision.actorWeight = entrant.strategyWeight ?? 1
            })
          }
          const seatSalt = Math.imul(index + 1, 132127)
          const ordinaryRandom = seeded(match.seed ^ seatSalt)
          const search = match.search
          const preparationSeed = search?.preparationSeed
          const preparationRandom = preparationSeed && !search?.preparationModel && index === search?.seat
            ? seeded(match.seed ^ seatSalt ^ Math.imul(preparationSeed, 0x6d2b79f5)) : ordinaryRandom
          const futureRandom = preparationSeed !== undefined ? seeded(search!.future! ^ seatSalt) : undefined
          const random = futureRandom ? () => {
            const inPreparation = room!.state.stageLevel === search!.stage && room!.state.phase === search!.phase
            if (inPreparation) return preparationRandom()
            return room!.searchRoot ? futureRandom() : ordinaryRandom()
          } : ordinaryRandom
          const policyRandom = entrant.lineupPolicy && !entrant.collect ? undefined : random
          const actor = actorFor(entrant.learner, policyRandom, decisions,
            () => room!.state.stageLevel, entrant.bestWithinKind, entrant.targetTemperature,
            usesExpandedObservation(entrant.learner) || decisions && usesExpandedCritic(entrant.learner)
              ? () => room!.policyBoardObservation(player, entrant.learner!) : undefined, entrant.kindTemperature,
            entrant.greedyTargetMix, entrant.trainRankedTargets, decisions ? cache : undefined)
          room!.actors.set(player.id, match.balancePreparationStates && decisions
            ? room!.actorWithPreparationStates(player, actor, decisions) : actor)
          const alternative = index === search?.seat ? search.preparationModel : undefined
          if (alternative) {
            if (alternative.preparationHistory) room!.preparationHistoryActors.add(player.id)
            room!.preparationActor = actorFor(alternative, random, undefined, undefined, entrant.bestWithinKind,
              undefined, usesExpandedObservation(alternative) ? () => room!.policyBoardObservation(player, alternative) : undefined)
          }
        }
      })
      room.useSimulationClock()
      // Native callbacks for wanderers, reward items, and transformations must follow game time.
      globalThis.setTimeout = ((callback: (...args: unknown[]) => void, delay?: number, ...args: unknown[]) =>
        room!.clock.setTimeout(callback, delay ?? 0, ...args)) as unknown as typeof setTimeout
      const stages: Record<number, BoardMetrics[]> = {}
      const anchorScores = new Map<number, number[]>()
      const finals = new Map<string, Omit<FinalBoard, "place" | "policy">>()
      let lastCapturedPrep = -1
      const pveResults: Record<number, PveRecord[]> = {}
      const stageBoards: Record<number, StageBoard[]> = {}
      const prefixHashes: Record<number, string> = {}
      const preFightBoards: Record<number, PreFightBoard[]> = {}
      let nextCombat: SearchCombat | undefined
      let fieldedAtCommit: number | undefined
      if (match.anchorTraining || match.captureAnchorBoards) trainingAnchors ??= loadTrainingAnchors()
      const anchorBoards: AnchorBoard[] = []
      const stageMatched: { policy: string; stage: number; life: number; fights: number; wins: number; draws: number; items?: unknown; effects?: unknown; unitEffects?: unknown; context?: unknown; profile?: unknown }[] = []
      const stageMatchedDone = new Set<number>()
      const itemStudyStages = match.itemStudy ? [18, 20, 22, 24] : []
      const anchorBoardStages = new Set<number>()
      const sampleAnchors = (stage: number) => {
        anchorScores.set(stage, seats.map(player => player.alive
          ? scoreAgainstTrainingAnchors(trainingAnchors!, captureSide(player), stage, match.seed, room!.state.specialGameRule || null)
          : 0))
      }
      for (let tick = 0; tick < 24_000 && !room.state.gameFinished; tick++) {
        const { phase, stageLevel } = room.state
        if (match.auditScriptedPrefix && [4, 5, 8, 9, 12, 13, 17, 20].includes(stageLevel) && !prefixHashes[stageLevel]) {
          const snapshot = seats.map(player => ({
            life: player.life, gold: player.money, rank: player.rank, alive: player.alive,
            level: player.experienceManager.level, xp: player.experienceManager.experience,
            shop: [...player.shop], locked: player.shopLocked, choices: [...player.choices].map(choice => [
              choice.type, [...choice.pokemons], [...choice.items], [...choice.costs]
            ]), items: [...player.items], map: player.map,
            board: [...player.board.values()].map(unit => [
              unit.name, unit.positionX, unit.positionY, unit.stars, unit.maxHP, unit.atk, [...unit.items]
            ])
          }))
          prefixHashes[stageLevel] = createHash("sha256").update(JSON.stringify([phase, snapshot])).digest("hex")
        }
        if (match.diagnostics && phase === GamePhaseState.PICK && [16, 20, 24, 28].includes(stageLevel) && !stages[stageLevel]) {
          room.tick(0)
          stages[stageLevel] = seats.flatMap((player, index) => {
            if (!player.alive) return []
            return [boardMetrics(player, match.seats[index].id)]
          })
        }
        if (match.captureStages && phase === GamePhaseState.PICK && [24, 28].includes(stageLevel) && !stageBoards[stageLevel]) {
          room.tick(0)
          stageBoards[stageLevel] = seats.flatMap((player, index) => player.alive
            ? [{ policy: match.seats[index].id, side: captureSide(player) }] : [])
        }
        if (match.anchorTraining && phase === GamePhaseState.PICK &&
            anchorStages.some(({ stage }) => stage === stageLevel) && !anchorScores.has(stageLevel)) {
          room.tick(0)
          sampleAnchors(stageLevel)
        }
        if (phase === GamePhaseState.PICK) {
          const capture = match.captureFinals && stageLevel !== lastCapturedPrep
          const auditBoard = match.captureBoardAudit && [4, 5, 6, 7, 8, 9, 10, 13, 17, 18, 20, 21, 22, 23].includes(stageLevel) &&
            !preFightBoards[stageLevel]
          if (capture || auditBoard) room.tick(0)
          room.resolvePreparationTimers()
          room.finalizeLearnerFormation()
          if (match.stageMatched && !stageMatchedDone.has(stageLevel) && (stageLineups ??= loadStageLineups()).has(stageLevel)) {
            // Same stage, real ranked boards: is this policy's board ahead of or behind people at this point in the game?
            stageMatchedDone.add(stageLevel)
            room.tick(0)
            for (const [index, player] of seats.entries()) {
              if (!player.alive) continue
              const side = captureSide(player)
              stageMatched.push({ policy: match.seats[index].id, stage: stageLevel, life: player.life,
                ...(stageLevel === 22 ? { profile: profileLineup(side.units.filter(unit => unit.y > 0)) } : {}),
                ...stageScores(stageLineups, side, stageLevel, match.seed, room.state.specialGameRule || null),
                ...(match.contextEffects && [10, 14, 18, 20, 22, 24, 26].includes(stageLevel) ? { context: contextEffects(stageLineups, side, stageLevel, match.seed, room.state.specialGameRule || null) } : {}),
                ...(match.unitEffects && [14, 18, 22, 24].includes(stageLevel) ? { unitEffects: unitEffects(stageLineups, side, stageLevel, match.seed, room.state.specialGameRule || null) } : {}),
                ...(match.itemEffects && [14, 18, 22, 24].includes(stageLevel) ? { effects: itemEffects(stageLineups, side, stageLevel, match.seed, room.state.specialGameRule || null) } : {}),
                ...(itemStudyStages.includes(stageLevel) ? { items: itemStudy(stageLineups, side, stageLevel, match.seed, room.state.specialGameRule || null) } : {}) })
            }
          }
          if (match.captureAnchorBoards && anchorStages.some(({ stage }) => stage === stageLevel) && !anchorBoardStages.has(stageLevel)) {
            // Score each prepared board against reserved 1400-1449 training lineups. The held-out boards are never read here.
            anchorBoardStages.add(stageLevel)
            room.tick(0)
            for (const [index, player] of seats.entries()) {
              if (!player.alive) continue
              const side = captureSide(player)
              let score = 0
              for (let sample = 0; sample < 3; sample++) {
                score += scoreAgainstTrainingAnchors(trainingAnchors!, side, stageLevel, match.seed + sample * 7919, room.state.specialGameRule || null) / 3
              }
              const fieldedUnits = side.units.filter(unit => unit.y > 0)
              anchorBoards.push({ ...boardMetrics(player, match.seats[index].id), stage: stageLevel, score,
                maxItems: Math.max(0, ...fieldedUnits.map(unit => unit.items.length)),
                threeItemUnits: fieldedUnits.filter(unit => unit.items.length >= 3).length,
                unitsWithItems: fieldedUnits.filter(unit => unit.items.length > 0).length,
                ...(match.anchorAblation ? { profile: profileLineup(fieldedUnits) } : {}),
                ...(match.anchorGraded && stageLevel >= 24 ? { graded: gradedAnchorScores(trainingAnchors!, side, stageLevel, match.seed, room.state.specialGameRule || null), profile: profileLineup(fieldedUnits) } : {}),
                ...(match.anchorAblation && stageLevel >= 24 ? { ablation: ablateAgainstAnchors(trainingAnchors!, side, stageLevel, match.seed, room.state.specialGameRule || null) } : {}) })
            }
          }
          if (auditBoard) {
            preFightBoards[stageLevel] = seats.flatMap((player, seat) =>
              player.alive && (match.captureBothBoardAudits || match.seats[seat].id === "challenger")
                ? [{ ...boardMetrics(player, match.seats[seat].id), seat, countedField: room!.getTeamSize(player.board),
                  capacity: getMaxTeamSize(player.experienceManager.level, room!.state.specialGameRule) }] : [])
          }
          if (match.search?.commitFieldAudit && match.search.option !== undefined &&
              match.search.stage === stageLevel && room.searchRoot) {
            fieldedAtCommit = [...searchPlayer!.board.values()].filter(unit =>
              unit.positionY > 0 && unit.doesCountForTeamSize).length
          }
          if (capture) {
            lastCapturedPrep = stageLevel
            for (const player of seats) if (player.alive) {
              const units = [...player.board.values()].filter(unit => unit.doesCountForTeamSize)
              const capacity = getMaxTeamSize(player.experienceManager.level, room.state.specialGameRule)
              const emptySlots = Math.max(0, capacity - units.filter(unit => unit.positionY > 0).length)
              const readyBench = units.filter(unit => unit.positionY === 0 && unit.canBePlaced).length
              finals.set(player.id, { stage: stageLevel, side: captureSide(player),
                emptySlots, fillableSlots: Math.min(emptySlots, readyBench) })
            }
          }
        }
        if (phase === GamePhaseState.FIGHT && !room.state.simulationPaused) room.playFightActions()
        if (phase === GamePhaseState.TOWN) room.townTicks = 2500
        else room.advance()
        const pveParticipants = match.diagnostics && phase === GamePhaseState.FIGHT &&
          PVEStages[stageLevel] && !pveResults[stageLevel] ? seats.map(seat => seat.alive) : undefined
        const auditCombat = match.search?.commitFieldAudit && match.search.option !== undefined &&
          match.search.stage === stageLevel && phase === GamePhaseState.FIGHT && room.searchRoot && !nextCombat
        const previousHistoryLength = auditCombat ? searchPlayer!.history.length : undefined
        room.tick(16)
        await Promise.resolve()
        if (auditCombat && searchPlayer!.history.length > previousHistoryLength!) {
          if (fieldedAtCommit === undefined) throw new Error("Missing pre-combat field count.")
          nextCombat = { result: searchPlayer!.history.at(-1)!.result, life: searchPlayer!.life, fielded: fieldedAtCommit }
        }
        if (match.roundFeedback && phase === GamePhaseState.FIGHT) {
          for (const player of seats) {
            const rounds = roundHistory.get(player.id)
            if (!rounds || player.history.length === historyLength.get(player.id)) continue
            historyLength.set(player.id, player.history.length)
            const latest = player.history.at(-1)
            if (latest && latest.id !== "pve" &&
                (!craftFeedbackIds || craftFeedbackIds.has(latest.id) && !latest.name.startsWith("Ghost of "))) {
              const reward = latest.result === BattleResult.WIN ? 1 : latest.result === BattleResult.DEFEAT ? -1 : 0
              rounds.push([stageLevel, reward])
            }
          }
        }
        if (match.captureRounds && phase === GamePhaseState.FIGHT) for (const player of challengerSeats) {
          if (player.history.length === historyLength.get(player.id)) continue
          historyLength.set(player.id, player.history.length)
          const latest = player.history.at(-1)
          if (latest && incumbentIds.has(latest.id) && !latest.name.startsWith("Ghost of ")) {
            opponentRounds.push({ stage: stageLevel, result: latest.result })
          }
        }
        if (room.draftBranchFailed) throw new Error("Native draft branch did not consume its selection.")
        if (match.search?.scriptedDraft && room.searchRoot && searchPlayer &&
            (match.search.option === undefined || !searchPlayer.alive)) {
          // Native solo ranks update only for surviving seats. At elimination,
          // this seat's reported rank is final and the other combats are irrelevant.
          return { seed: match.seed, order: [], search: { ...room.searchRoot, place: searchPlayer.rank } }
        }
        if (pveParticipants && (room.state.phase !== phase || room.state.stageLevel !== stageLevel || room.state.gameFinished)) {
          pveResults[stageLevel] = seats.flatMap((seat, index) => {
            const outcome = seat.history.at(-1)?.result
            return pveParticipants[index] && outcome ? [{ policy: match.seats[index].id, outcome }] : []
          })
        }
      }
      if (!room.state.gameFinished) throw new Error("Game did not complete at seed " + match.seed + " " + JSON.stringify({
        stage: room.state.stageLevel, phase: room.state.phase, time: room.state.time, paused: room.state.simulationPaused,
        seats: seats.map((player, index) => [match.seats[index].id, player.alive, player.life, room!.getTeamSize(player.board), player.choices.length]) }))
      room.rustGame?.finish()
      const order = seats.map((player, index) => ({ id: match.seats[index].id, rank: player.rank }))
        .sort((a, b) => a.rank - b.rank)
      if (order.some((place, i) => place.rank !== i + 1)) {
        throw new Error("Game returned incomplete placements at seed " + match.seed)
      }
      // If the match ends early, carry the champion's final board forward without assuming upgrades.
      if (match.anchorTraining) {
        for (const { stage } of anchorStages) if (!anchorScores.has(stage)) sampleAnchors(stage)
      }
      const finalBoards: FinalBoard[] = match.captureFinals ? seats.flatMap((player, index) => {
        const final = finals.get(player.id)
        return final ? [{ ...final, policy: match.seats[index].id, place: player.rank }] : []
      }) : []
      const frozenRanks = match.frozenPlacementCredit
        ? order.filter(entry => entry.id === "frozen" || entry.id === "incumbent").map(entry => entry.rank) : []
      if (match.frozenPlacementCredit && !frozenRanks.length) throw new Error("Missing frozen opponents for placement credit.")
      const craftRanks = match.craftPlacementCredit
        ? order.filter(entry => entry.id === "incumbent").map(entry => entry.rank) : []
      if (match.craftPlacementCredit && craftRanks.length !== match.craftPlacementCredit) {
        throw new Error("Craft placement credit requires the scheduled count of scripted opponents.")
      }
      const search = room.searchRoot ? { ...room.searchRoot, place: seats[match.search!.seat].rank, ...(nextCombat ? { nextCombat } : {}) } : undefined
      const spending = room.spendingRoot && match.spendingBranch
        ? { root: room.spendingRoot, place: seats[match.spendingBranch.seat].rank } : undefined
      return { seed: match.seed, ...(room.moveVisitHistories.size ? { moveVisitAudit: room.moveVisitAudit } : {}), ...(spending ? { spending } : {}), ...(match.captureAnchorBoards ? { anchorBoards } : {}), ...(match.anchorAblation ? { anchorProfiles: profileAnchors(trainingAnchors!) } : {}), ...(room.greedySeats.size ? { greedyStats: room.greedyStats } : {}), ...(room.goldAudit ? { goldAudit: seats.map((player, index) => ({ policy: match.seats[index].id, place: player.rank, rounds: player.history.length, endGold: player.money, retained: [...player.board.values()].reduce((sum, unit) => sum + getSellPrice(unit, room!.state.specialGameRule), 0), rows: room!.goldAudit!.get(player.id) ?? {} })) } : {}), ...(room.valueCapture ? { valueStates: room.valueCapture.records.map(record => ({ ...record, id: undefined, place: seats.find(player => player.id === record.id)!.rank })) } : {}), ...(room.spendingBooks.size ? { valueGain: room.valueGain } : {}), ...(room.spendingBooks.size ? { spendingChoices: room.spendingChoices } : {}), ...(search ? { search } : {}), order: order.map(player => player.id), ...(match.diagnostics ? { stages, pveResults } : {}),
        ...(room.lineupPlayers.size ? { lineupDecisions: {
          ...room.lineupDecisions, ...(room.lineupSelectors.size ? room.lineupSelectorDecisions : {}),
        } } : {}),
        ...(room.actors.size ? { nativeRL: { prepActions: room.prepActions, prepCutoffs: room.prepCutoffs,
          ...(room.prepReversalActors.size ? { prepReversals: room.prepReversalStats } : {}),
        } } : {}),
        ...(records.size ? { episodes: seats.flatMap(player => {
          const decisions = records.get(player.id)
          const rounds = roundHistory.get(player.id)
          const actorStartStage = room!.actorStartStages.get(player.id)
          const actorLastStage = room!.actorLastStages.get(player.id)
          if ((actorStartStage || actorLastStage) && decisions?.some(({ stage }) => (stage ?? 0) < (actorStartStage ?? 0) ||
              (stage ?? Infinity) > (actorLastStage ?? Infinity))) {
            throw new Error("A training seat acted outside its native takeover window.")
          }
          return decisions ? [{ place: player.rank, decisions,
            ...(frozenRanks.length ? { frozenOpponentScore: frozenRanks.filter(rank => rank > player.rank).length / frozenRanks.length } : {}),
            ...(craftRanks.length ? { craftOpponentScore: craftRanks.filter(rank => rank > player.rank).length / craftRanks.length } : {}),
            ...(actorStartStage ? { actorStartStage } : {}),
            ...(rounds ? { rounds } : {}) }] : []
        }) } : {}),
        ...(match.captureStages ? { stageBoards } : {}),
        ...(match.captureRounds ? { opponentRounds } : {}),
        ...(match.captureActionAudit ? { actionAudit: room.actionAudit } : {}),
        ...(match.capturePrepStateVisits ? { prepStateVisits: room.prepStateVisits } : {}),
        ...(match.auditScriptedPrefix ? { prefixHashes } : {}),
        ...(match.captureBoardAudit ? { preFightBoards } : {}),
        ...(room.controlSwaps.size ? { controlActions: room.controlActions } : {}),
        ...(match.captureCraftParity ? { craftParity: room.craftParity } : {}),
        ...(match.captureCraftProbe ? { craftProbe: room.craftProbe } : {}),
        ...(match.captureFightStops ? { fightStopExamples: room.fightStopExamples } : {}),
        ...(match.captureCraftTargets ? { craftTargets: room.craftTargets } : {}),
        ...(match.captureCraftTrajectory ? { craftTrajectory: room.craftTrajectory, craftTrajectoryAudit: room.craftTrajectoryAudit,
          ...(match.captureCraftTrajectoryPreludeActions ? { craftTrajectoryPrelude: room.craftTrajectoryPrelude } : {}),
        } : {}),
        ...(match.captureCritic ? { criticForecasts: seats.flatMap(player =>
          [...(room!.criticAudit.get(player.id)?.forecasts ?? [])].map(([stage, forecast]) => ({
            stage, ...forecast, place: player.rank,
          }))) } : {}),
        ...(match.stageMatched ? { stageMatched } : {}),
        ...(match.finalBrackets ? { finalBracket: finalBoards.map(final => ({ policy: final.policy, place: final.place, stage: final.stage,
          ...bracketScores(placedLineups ??= loadPlacedLineups(), final.side, final.place, final.stage, match.seed, room.state.specialGameRule || null),
          profile: profileLineup(final.side.units.filter(unit => unit.y > 0)),
          items: final.side.units.filter(unit => unit.y > 0).reduce((sum, unit) => sum + unit.items.length, 0) })) } : {}),
        ...(match.captureFinals && !match.finalBrackets ? { finalBoards, finalCaptureTiming: "pre-combat", finalRule: room.state.specialGameRule || null } : {}),
        ...(match.anchorTraining ? { anchorScores: match.seats.map(({ id }, index) => ({
          policy: id, score: anchorStages.reduce((sum, { stage, weight }) =>
            sum + weight * anchorScores.get(stage)![index], 0) / anchorWeightTotal
        })) } : {}) }
    } finally {
      room?.rustGame?.dispose()
      Math.random = nativeRandom
      globalThis.setTimeout = nativeTimeout
      await room?.disconnect()
    }
  }

  const finish = (result: Result, match: Match): Result => {
    if (!match.workerGradient) return result
    const learner = match.seats.find(seat => seat.collect)?.learner
    const episodes = result.episodes
    if (!learner || !episodes?.length) throw new Error("Missing worker rollout data.")
    const { trace, roundFeedback, decisionTrace, balancePhases, earlyTerminalThrough, terminalCritic,
      stopCriticEncoder, advantageExponential, stage20TownEconomyOnly, earlyMarketOnly, bothOptionReadoutsOnly } = match.workerGradient
    const report = reinforce(learner, episodes, .18, 1, trace, balancePhases, true, 0, roundFeedback,
      decisionTrace, earlyTerminalThrough, terminalCritic, stopCriticEncoder, advantageExponential, match.balancePreparationStates, stage20TownEconomyOnly, earlyMarketOnly, bothOptionReadoutsOnly)
    const { gradient, weight } = report.gradientBatch!
    const workerGradient: WorkerGradient = {
      gradient, weight, decisions: report.decisions, episodes: report.episodes,
      meanReward: report.meanReward, baselineLoss: report.baselineLoss,
      telemetry: rolloutTelemetry(episodes, roundFeedback > 0,
        stage20TownEconomyOnly ? learner : undefined)
    }
    return { ...result, episodes: undefined, workerGradient }
  }
  const reply = (message: Reply) => {
    if (process.connected) process.send?.(message, error => {
      if (error) process.exit(1)
    })
  }
  process.on("disconnect", () => process.exit(0))
  process.on("message", (message: { type: string; match: Match }) => {
    if (message?.type !== "self-play-match") return
    void play(message.match).then(result => finish(result, message.match))
      .then(result => reply({ type: "self-play-result", result }),
        error => reply({ type: "self-play-result", error: error instanceof Error ? error.stack ?? error.message : String(error) }))
  })
}

class Pool {
  children: ChildProcess[]
  constructor(size: number) {
    this.children = Array.from({ length: size }, () => fork(process.argv[1], ["--worker"], {
      stdio: ["ignore", "ignore", "inherit", "ipc"]
    }))
  }
  async run(matches: Match[], label: string, onResult?: (result: Result, index: number) => Promise<void>) {
    let position = 0
    let completed = 0
    const results: Result[] = []
    await Promise.all(this.children.map(async child => {
      while (position < matches.length) {
        const index = position++
        results[index] = await new Promise<Result>((resolve, reject) => {
          const cleanup = () => {
            clearTimeout(timeout)
            child.off("exit", exit)
            child.off("message", reply)
          }
          const exit = (code: number | null) => { cleanup(); reject(new Error("Self-play worker exited " + code)) }
          const reply = (message: Reply) => {
            if (message?.type !== "self-play-result") return
            cleanup()
            if ("result" in message) resolve(message.result)
            else reject(new Error(message.error))
          }
          const timeout = setTimeout(() => { cleanup(); reject(new Error("Self-play match timed out at seed " + matches[index].seed +
            (matches[index].search ? ", decision " + matches[index].search.option + ", future " + matches[index].search.future : ""))) }, 240_000)
          child.once("exit", exit)
          child.on("message", reply)
          child.send({ type: "self-play-match", match: matches[index] }, error => { if (error) { cleanup(); reject(error) } })
        })
        if (onResult) await onResult(results[index], index)
        completed++
        if (completed === matches.length || completed % 8 === 0) console.log(label, completed + "/" + matches.length)
      }
    }))
    return results
  }
  close() { this.children.forEach(child => child.kill()) }
}

function mutate(parent: Entrant, id: string, random: () => number): Entrant {
  const policy = { ...parent.policy }
  for (const key of shuffle([...keys], random).slice(0, 4 + Math.floor(random() * 5))) {
    const [low, high] = policyBounds[key]
    const width = Math.max(1, Math.round((high - low) * (0.18 + random() * 0.18)))
    const sign = random() < 0.5 ? -1 : 1
    policy[key] = Math.max(low, Math.min(high, policy[key] + sign * width))
  }
  return { id, policy }
}

function refine(parents: Entrant[], id: string, random: () => number) {
  const [primary, donor] = parents
  const policy = { ...primary.policy }
  if (donor && random() < 0.65) {
    const differing = keys.filter(key => policy[key] !== donor.policy[key])
    for (const key of shuffle(differing, random).slice(0, 2)) policy[key] = donor.policy[key]
  }
  for (const key of shuffle([...keys], random).slice(0, 1 + Math.floor(random() * 3))) {
    const [low, high] = policyBounds[key]
    const amount = Math.max(1, Math.round((high - low) * 0.10))
    const value = policy[key]
    const step = value <= low ? amount : value >= high ? -amount : random() < 0.5 ? -amount : amount
    policy[key] = Math.max(low, Math.min(high, value + step))
  }
  return { id, policy }
}

function standings(results: Result[], entrants: Entrant[], anchorWeight = 0) {
  return entrants.map(entrant => {
    const scores = results.flatMap(result => result.order.flatMap((id, index) => id === entrant.id ? [index + 1] : []))
    const meanPlace = scores.reduce((sum, place) => sum + place, 0) / scores.length
    const anchorFitness = anchorWeight ? results.flatMap(result => result.anchorScores ?? [])
      .filter(entry => entry.policy === entrant.id).reduce((sum, entry) => sum + entry.score, 0) / scores.length : 0
    return { ...entrant, matches: scores.length, meanPlace, fitness: meanPlace - anchorWeight * anchorFitness,
      ...(anchorWeight ? { anchorFitness } : {}), wins: scores.filter(place => place === 1).length,
      topFour: scores.filter(place => place <= 4).length }
  }).sort((a, b) => a.fitness - b.fitness || b.wins - a.wins)
}

function argument(name: string, fallback: string, args = process.argv) {
  return args.find(arg => arg.startsWith("--" + name + "="))?.slice(name.length + 3) ?? fallback
}

async function searchGame(path: string) {
  const learner = readLearner(path)
  const seed = Number(argument("seed", "852079"))
  const stage = Number(argument("search-stage", "1"))
  const seat = Number(argument("search-seat", "0"))
  const actions = Number(argument("search-actions", "6"))
  const actionIndicesArg = argument("search-action-indices", "")
  const actionIndices = actionIndicesArg ? [...new Set(actionIndicesArg.split(",").map(index => Number(index)))] : []
  if (actionIndicesArg && !/^\d+(,\d+)*$/.test(actionIndicesArg) ||
      actionIndices.some(index => !Number.isSafeInteger(index))) throw new Error("Invalid search action indices.")
  const futures = Number(argument("search-futures", "6"))
  const futureOffset = Number(argument("search-future-offset", "0"))
  const workers = Number(argument("workers", "8"))
  const phaseName = argument("search-phase", "pick")
  const phases: Record<string, GamePhaseState> = { pick: GamePhaseState.PICK, town: GamePhaseState.TOWN, fight: GamePhaseState.FIGHT }
  if (!Number.isSafeInteger(seed) || !Number.isInteger(stage) || stage < 0 || stage > 60 ||
      !Number.isInteger(seat) || seat < 0 || seat > 7 || !Number.isInteger(actions) || actions < 1 || actions > 64 ||
      !Number.isInteger(futures) || futures < 2 || futures > 128 || !Number.isSafeInteger(futureOffset) || futureOffset < 0 || !Number.isInteger(workers) || workers < 1 || workers > 24 ||
      !Object.hasOwn(phases, phaseName)) throw new Error("Invalid native search parameters.")
  const draftPolicy = argument("search-draft-policy", "")
  const draftAtCommand = process.argv.includes("--search-draft-at-command")
  const rankedTargets = process.argv.includes("--search-ranked-targets")
  const trainingExample = process.argv.includes("--search-training-example")
  const pairedPreferenceExample = process.argv.includes("--search-preference-example")
  const diagnostic = argument("search-diagnostic", "")
  const phaseAlignedFutures = process.argv.includes("--search-phase-aligned-futures")
  const commitFieldAudit = process.argv.includes("--search-audit-field-on-advance")
  const fieldingTarget = argument("search-fielding-target", "")
  const frozenPath = argument("search-frozen", "")
  const scriptedPath = argument("search-scripted", "")
  const scriptedOpening = process.argv.includes("--search-scripted-opening")
  const preparationPlans = Number(argument("search-preparation-plans", "0"))
  const preparationPaths = argument("search-preparation-models", "").split(",").filter(Boolean)
  if (preparationPaths.length && preparationPaths.length !== preparationPlans - 1) {
    throw new Error("Provide one checkpoint per alternative preparation plan.")
  }
  const preparationModels = preparationPaths.map(path => readLearner(path))
  if (!Number.isInteger(preparationPlans) || preparationPlans < 0 || preparationPlans === 1 || preparationPlans > 8 ||
      preparationPlans && (!scriptedOpening || diagnostic !== "plans" || pairedPreferenceExample)) {
    throw new Error("Preparation-plan search requires two to eight plans and a scripted opening.")
  }
  if (diagnostic && (!["economy", "field", "items", ...(preparationPlans ? ["plans"] : [])].includes(diagnostic) || trainingExample ||
      draftPolicy || phaseName !== "pick" || actions < (diagnostic === "items" ? 3 : 5))) {
    throw new Error("Decision diagnostics require native preparation and enough alternatives for the selected category.")
  }
  if (phaseAlignedFutures && (!diagnostic || trainingExample)) {
    throw new Error("Phase-aligned futures require a decision diagnostic or a paired preference export.")
  }
  if (fieldingTarget && (diagnostic !== "field" || fieldingTarget !== "field" && fieldingTarget !== "replace") ||
      (frozenPath || scriptedPath) && (!diagnostic || !frozenPath || !scriptedPath)) {
    throw new Error("Fielding targets and the mixed opponent lobby are only available for decision diagnostics.")
  }
  if (scriptedOpening && (!scriptedPath || !frozenPath || !diagnostic || phaseName !== "pick" || stage < 2)) {
    throw new Error("A scripted search opening requires a later preparation stage and mixed opponents.")
  }
  if ((trainingExample || pairedPreferenceExample) && (draftPolicy || phaseName !== "pick" || !argument("output", ""))) {
    throw new Error("Search training examples require a direct preparation policy and an output folder.")
  }
  if (pairedPreferenceExample && (!diagnostic || actionIndices.length)) {
    throw new Error("Preference examples require diagnostic branches that include the sampled policy action.")
  }
  if (draftAtCommand && !draftPolicy) throw new Error("Command-timed draft search requires a scripted draft policy.")
  if (commitFieldAudit && (diagnostic !== "field" || fieldingTarget !== "field" || PVEStages[stage] ||
      pairedPreferenceExample || actionIndices.length)) {
    throw new Error("The field-on-advance audit requires native PvP preparation and a legal empty field slot.")
  }
  const config: Search = {
    learner, seat, stage, commitFieldAudit, scriptedDraft: !!draftPolicy, draftAtCommand, phase: phases[phaseName],
    requireAction: argument("search-require-action", "") || undefined,
    requiredActions: diagnostic === "economy" ? ["xp", "reroll"] : diagnostic === "items" ? ["equip"] :
      argument("search-require-actions", "").split(",").filter(Boolean),
    diagnostic: diagnostic ? diagnostic as Search["diagnostic"] : undefined,
    fieldingTarget: fieldingTarget ? fieldingTarget as Search["fieldingTarget"] : undefined, phaseAlignedFutures,
  }
  if (draftPolicy && config.phase !== GamePhaseState.PICK) throw new Error("Scripted draft search runs in preparation.")
  const seatPolicy = draftPolicy ? { id: "draft-search", policy: readPolicy(draftPolicy) } :
    { id: "learner", policy: baselinePolicy, learner, bestWithinKind: rankedTargets }
  const seats = Array<Entrant>(8).fill(seatPolicy)
  if (frozenPath && scriptedPath) {
    const scripted = { id: "craft", policy: readPolicy(scriptedPath) }
    if (scriptedOpening) seats[seat] = { ...seatPolicy, policy: scripted.policy, actorStartStage: stage }
    const frozen = { id: "frozen", policy: baselinePolicy, learner: readLearner(frozenPath), bestWithinKind: true }
    const opponents = shuffle([frozen, frozen, frozen, scripted, scripted, scripted, scripted], seeded(seed ^ 0x5e6d))
    for (let index = 0; index < seats.length; index++) if (index !== seat) seats[index] = opponents.pop()!
  }
  const pool = new Pool(workers)
  try {
    const [discovery] = await pool.run([{ seed, seats, search: config }], "Discovered search root")
    const root = discovery.search
    if (!root) throw new Error("The search seat did not reach that decision in this game.")
    if (preparationPlans) {
      const rootHash = createHash("sha256").update(root.signature).digest("hex")
      const futureSeeds = Array.from({ length: futures }, (_, i) => (seed + 873211 * (futureOffset + i + 1)) | 0)
      const jobs = Array.from({ length: futures * preparationPlans }, (_, index) => ({
        seed, seats, search: { ...config, preparationSeed: index % preparationPlans,
          preparationModel: preparationModels[index % preparationPlans - 1], future: futureSeeds[Math.floor(index / preparationPlans)] }
      }))
      const simulated = await pool.run(jobs, "Native preparation plans")
      const placements = Array.from({ length: preparationPlans }, () => [] as number[])
      simulated.forEach((result, index) => {
        if (result.search?.signature !== root.signature) throw new Error("Preparation plans reached different root states.")
        placements[index % preparationPlans].push(result.search.place)
      })
      const split = Math.floor(futures / 2)
      const sum = (places: number[]) => places.reduce((total, place) => total + place, 0)
      const selected = placements.reduce((best, places, index) =>
        sum(places.slice(0, split)) < sum(placements[best].slice(0, split)) ? index : best, 0)
      const holdoutPlacementGain = (sum(placements[0].slice(split)) - sum(placements[selected].slice(split))) / (futures - split)
      const summary = { seed, seat, stage, rootHash, diagnostic, scriptedOpening, mixedOpponents: true,
        phaseAlignedFutures: true, futuresPerAction: futures, futureSeeds, placements, selected, holdoutPlacementGain,
        preparationModelHashes: preparationPaths.map(path => createHash("sha256").update(readFileSync(path)).digest("hex")) }
      const output = argument("output", "")
      if (output) {
        await mkdir(output, { recursive: true })
        await writeFile(join(output, "rl-search.json"), JSON.stringify(summary, null, 2) + "\n")
      }
      console.log("PAC_RL_PREPARATION_PLANS=" + JSON.stringify(summary))
      return
    }
    const represented = new Set<string>()
    const diverse = root.candidates.filter(candidate => {
      const key = candidate.kind === "town" ? candidate.label.replace(/ \(.*$/, "") : candidate.kind
      if (represented.has(key)) return false
      represented.add(key)
      return true
    })
    const diagnosticKinds = diagnostic === "economy" ? ["reroll", "xp", "advance"] :
      diagnostic === "field" ? ["field", "replace", "advance"] :
      diagnostic === "items" ? ["equip", "combine", "advance"] : []
    const priorityKinds = [config.requireAction, ...diagnosticKinds, ...argument("search-prioritize", "").split(",")].filter(Boolean)
    const prioritized = priorityKinds.flatMap(kind => {
      const candidate = root.candidates.find(option => option.kind === kind || option.boardChange === kind)
      return candidate ? [candidate] : []
    })
    const policyChoice = root.candidates.find(candidate => candidate.index === root.policyIndex)
    const preferred = [...new Set([...(policyChoice ? [policyChoice] : []), ...prioritized, ...diverse])]
    const selected = commitFieldAudit
      ? [root.candidates.find(candidate => candidate.kind === "advance")!,
        root.candidates.find(candidate => candidate.boardChange === "field")!]
      : actionIndices.length ? actionIndices.map(index => {
      const choice = root.candidates.find(candidate => candidate.index === index)
      if (!choice) throw new Error("Search action index was not legal at the root: " + index)
      return choice
    }) : [...preferred, ...root.candidates.filter(candidate => !preferred.includes(candidate))].slice(0, actions)
    const rootHash = createHash("sha256").update(root.signature).digest("hex")
    const futureSeeds = Array.from({ length: futures }, (_, i) => (seed + 873211 * (futureOffset + i + 1)) | 0)
    const scores = selected.map(candidate => ({ ...candidate, placements: [] as number[],
      ...(commitFieldAudit ? { nextCombat: [] as SearchCombat[] } : {}),
      ...(diagnostic ? { successorPlaces: [] as number[] } : {}) }))
    const output = argument("output", "")
    if (output) await mkdir(output, { recursive: true })
    const jobs = futureSeeds.flatMap(future => selected.map(candidate => ({
      seed, seats, search: { ...config, option: candidate.index, future }
    })))
    const evaluated = futureSeeds.map(() => 0)
    let writes = Promise.resolve()
    await pool.run(jobs, "Native search rollouts", async (simulation, index) => {
      if (simulation.search?.signature !== root.signature) {
        throw new Error("Native replay reached different legal options before the branch.")
      }
      const future = Math.floor(index / scores.length)
      const result = scores[index % scores.length]
      result.placements[future] = simulation.search.place
      if (result.nextCombat) {
        if (!simulation.search.nextCombat) throw new Error("The branch did not record its next native combat.")
        result.nextCombat[future] = simulation.search.nextCombat
      }
      if (result.successorPlaces) result.successorPlaces[future] = simulation.search.successorPlace ?? simulation.search.place
      evaluated[future]++
      if (output && evaluated[future] === scores.length) {
        const complete = evaluated.flatMap((n, i) => n === scores.length ? [i] : [])
        const checkpoint = JSON.stringify({
          seed, seat, stage, rootHash, futureSeeds: complete.map(i => futureSeeds[i]),
          scores: scores.map(score => ({ ...score, placements: complete.map(i => score.placements[i]) }))
        }, null, 2) + "\n"
        writes = writes.then(async () => {
          await writeFile(join(output, "rl-search-progress.tmp"), checkpoint)
          await rename(join(output, "rl-search-progress.tmp"), join(output, "rl-search-progress.json"))
        })
        await writes
      }
    })
    if ((trainingExample || pairedPreferenceExample) && scores.length < 2) throw new Error("Search learning requires at least two legal branches.")
    if (trainingExample || pairedPreferenceExample) {
      const [state, legal, , criticInput] = JSON.parse(root.signature) as [number[], Option[], string[], number[]?]
      const evaluatedIndices = scores.map(({ index }) => index)
      const baselineOption = pairedPreferenceExample ? root.policyIndex : undefined
      if (pairedPreferenceExample && (baselineOption === undefined || !evaluatedIndices.includes(baselineOption))) {
        throw new Error("The search did not evaluate the policy's native action.")
      }
      const example: SearchTrainingExample = {
        version: 2, checkpointHash: createHash("sha256").update(JSON.stringify(learner)).digest("hex"), rootHash,
        stage, state, options: legal, evaluatedIndices, futureSeeds, placements: scores.map(score => score.placements),
        futureMode: phaseAlignedFutures ? "phase-aligned" : "sequential",
        criticInput, baselineOption,
      }
      await writeFile(join(output, "rl-search-training.json"), JSON.stringify(example) + "\n")
    }
    const ranked = scores.map(candidate => ({
      ...candidate, placementCounts: Array.from({ length: 8 }, (_, i) => candidate.placements.filter(place => place === i + 1).length),
      meanPlace: candidate.placements.reduce((sum, place) => sum + place, 0) / futures
    })).sort((left, right) => left.meanPlace - right.meanPlace || right.prior - left.prior)
    const summary = { seed, seat, stage, phase: phaseName, rootHash, draftAtCommand, rankedTargets,
      ...(scriptedOpening ? { scriptedOpening: true } : {}), legalActions: root.candidates.length,
      futuresPerAction: futures, futureSeeds, best: ranked[0], alternatives: ranked.slice(1),
      ...(diagnostic ? { diagnostic, policyIndex: root.policyIndex,
        ...(config.fieldingTarget ? { fieldingTarget: config.fieldingTarget } : {}),
        ...(commitFieldAudit ? { commitFieldAudit: true } : {}),
        ...(phaseAlignedFutures ? { phaseAlignedFutures } : {}),
        ...(frozenPath ? { mixedOpponents: true } : {}) } : {}) }
    if (output) {
      await writeFile(join(output, "rl-search.json"), JSON.stringify(summary, null, 2) + "\n")
    }
    console.log("PAC_RL_SEARCH=" + JSON.stringify(summary))
  } finally { pool.close() }
}

async function collectSpending(path: string) {
  const policy = readPolicy(path)
  const start = Number(argument("seed", "9475031"))
  const count = Number(argument("roots", "12"))
  const findLevel = process.argv.includes("--search-fieldable-level")
  const futures = Number(argument("futures", "4"))
  const futureOffset = Number(argument("future-offset", "0"))
  const workers = Number(argument("workers", "12"))
  const output = argument("output", ".full-build/spending-search")
  const input = argument("search-roots-input", "")
  if (!Number.isSafeInteger(start) || !Number.isInteger(count) || count < 1 || count > 128 ||
      !Number.isInteger(futureOffset) || futureOffset < 0 || futureOffset > 1000 ||
      !Number.isInteger(futures) || futures < 2 || futures > 32 ||
      !Number.isInteger(workers) || workers < 1 || workers > 24 || input && findLevel) {
    throw new Error("Invalid spending search size.")
  }
  const stages = [13, 15, 16, 18, 21, 22, 23, 24, 25, 26].filter(stage => !(stage in PVEStages))
  type Position = { seed: number; seat: number; stage: number; alternative?: SpendingIntent }
  const positions: Position[] = input ? JSON.parse(await readFile(input, "utf8")) : Array.from({ length: count }, (_, index) => {
    const seed = start + index
    const random = seeded(seed ^ 0x77d6)
    return { seed, seat: Math.floor(random() * 8), stage: findLevel ? 12 : stages[Math.floor(random() * stages.length)] }
  })
  if (!Array.isArray(positions) || !positions.length || positions.length > 128 || positions.some(position =>
      !position || !Number.isSafeInteger(position.seed) || !Number.isInteger(position.seat) || position.seat < 0 || position.seat > 7 ||
      !Number.isInteger(position.stage) || position.stage < 12 || position.stage > 28 ||
      position.alternative !== undefined && !intents.slice(1).includes(position.alternative))) {
    throw new Error("Invalid spending search roots.")
  }
  const seats: Entrant[] = Array(8).fill({ id: "craft", policy })
  const futureSeed = (seed: number, sample: number) => (Math.imul(seed, 0x57a678ff) + Math.imul(sample + futureOffset + 1, 0x576987f1)) | 0
  const pool = new Pool(workers)
  try {
    const discoveries = await pool.run(positions.map(position => ({
      seed: position.seed, seats, spendingBranch: { ...position, future: futureSeed(position.seed, 0), intent: "craft", findLevel }
    })), "Spending search roots")
    type Root = Position & { root: SpendingRoot; ranks: Partial<Record<SpendingIntent, number[]>> }
    const roots = positions.flatMap((position, i): Root[] => {
      const found = discoveries[i].spending
      return found?.root.eligible ? [{ ...position, stage: found.root.stage, root: found.root, ranks: { craft: [found.place] } }] : []
    })
    const jobs = roots.flatMap((position, i) => intents.flatMap(intent => {
      if (position.alternative && intent !== "craft" && intent !== position.alternative) return []

      if (intent === "level" && !position.root.canLevel || intent === "roll" && !position.root.canRoll) return []
      return Array.from({ length: futures }, (_, sample) => ({
        i, intent, sample, match: { seed: position.seed, seats, spendingBranch: {
          seat: position.seat, stage: position.stage, intent, future: futureSeed(position.seed, sample)
        } }
      })).filter(job => job.sample > 0 || job.intent !== "craft")
    }))
    const results = await pool.run(jobs.map(job => job.match), "Native spending branches")
    for (const [i, job] of jobs.entries()) {
      const root = roots[job.i]
      const found = results[i].spending
      if (found?.root.signature !== root.root.signature) throw new Error("Spending replay diverged before seed " + root.seed)
      const ranks = root.ranks[job.intent] ?? (root.ranks[job.intent] = [])
      ranks[job.sample] = found.place
    }
    const summary = { version: 1, positions: positions.length, requestedFutures: futures, futureOffset, games: jobs.length + discoveries.length,
      roots: roots.map(({ root, ...rest }) => ({ ...rest, features: root.features })) }
    await mkdir(output, { recursive: true })
    await writeFile(join(output, "spending-search.json"), JSON.stringify(summary, null, 2) + "\n")
    console.log("PAC_SPENDING_SEARCH=" + JSON.stringify(summary))
  } finally { pool.close() }
}

function rolloutTelemetry(episodes: Episode[], roundFeedback = false, townEconomyScope?: TownEconomyScope) {
  const actionCounts: Record<string, number> = {}
  const phaseCounts = { town: 0, fight: 0, prep: 0 }
  let latePrepDecisions = 0
  let openingSeatsReached = 0
  let feedbackDecisions = 0
  let pvpRounds = 0
  let pvpWins = 0
  const townEconomyMenusByStage: Record<number, number> | undefined =
    townEconomyScope === undefined ? undefined : {}
  for (const episode of episodes) {
    const rounds = roundFeedback ? episode.rounds : undefined
    const feedbackStages = rounds?.length ? new Set(rounds.map(([stage]) => stage)) : undefined
    if (rounds) {
      pvpRounds += rounds.length
      for (const [, reward] of rounds) if (reward === 1) pvpWins++
    }
    if (episode.actorStartStage && episode.decisions.length) openingSeatsReached++
    for (const { state, options, chosen, strategy, draft, stage } of episode.decisions) {
      const action = draft ? "draft-" + draft : strategy === undefined ? options[chosen].kind : "strategy-" + strategy
      actionCounts[action] = (actionCounts[action] ?? 0) + 1
      phaseCounts[state[16] === 1 ? "town" : state[16] === -1 ? "fight" : "prep"]++
      if (townEconomyMenusByStage && stage !== undefined && state[16] === 1 &&
          inTownEconomyScope(stage, GamePhaseState.TOWN, townEconomyScope) &&
          options.some(option => option.stage20TownEconomy)) {
        townEconomyMenusByStage[stage] = (townEconomyMenusByStage[stage] ?? 0) + 1
      }
      if (state[16] === 0 && stage !== undefined) {
        if (stage >= 17) latePrepDecisions++
        if (feedbackStages?.has(stage)) feedbackDecisions++
      }
    }
  }
  return { actionCounts, phaseCounts, latePrepDecisions, openingSeatsReached,
    ...(townEconomyMenusByStage ? { townEconomyMenusByStage } : {}),
    ...(roundFeedback ? { roundCredit: { feedbackDecisions, pvpRounds, pvpWins } } : {}) }
}

function combineWorkerUpdates(model: Learner, parts: WorkerGradient[], rate: number, stage20TownEconomyOnly = false, earlyMarketOnly = false) {
  if (!parts.length) throw new Error("No worker gradients.")
  const gradient = sumLearnerGradients(parts.map(part => part.gradient))
  const weight = parts.reduce((total, part) => total + part.weight, 0)
  const episodes = parts.reduce((total, part) => total + part.episodes, 0)
  return {
    model: applyLearnerGradient(model, gradient, rate / (stage20TownEconomyOnly || earlyMarketOnly ? Math.max(1, weight) : weight), 1, stage20TownEconomyOnly, earlyMarketOnly),
    gradientBatch: { gradient, weight },
    decisions: parts.reduce((total, part) => total + part.decisions, 0),
    effectiveDecisions: Math.round(weight),
    episodes,
    meanReward: parts.reduce((total, part) => total + part.meanReward * part.episodes, 0) / episodes,
    baselineLoss: parts.reduce((total, part) => total + part.baselineLoss * part.weight, 0) / (stage20TownEconomyOnly || earlyMarketOnly ? Math.max(1, weight) : weight),
    clipFraction: 0,
  }
}

async function train(retainedPool?: Pool) {
  if (argument("search-draft-policy", "")) throw new Error("--search-draft-policy requires --rl-search.")
  const generations = Number(argument("generations", "3"))
  const games = Number(argument("games", "12"))
  const workers = Number(argument("workers", "8"))
  const validationGames = Number(argument("validation-games", "20"))
  const seed = Number(argument("seed", "8200"))
  const output = argument("output", ".full-build/self-play")
  const candidate = argument("candidate", "")
  const spendingBook = argument("spending-book", "")
  const spendingLimit = Number(argument("spending-limit", "0"))
  if (!Number.isSafeInteger(spendingLimit) || spendingLimit < 0 || spendingLimit && !spendingBook) {
    throw new Error("A spending intervention limit requires an evaluator.")
  }
  if (spendingBook && !candidate) throw new Error("A spending evaluator requires a candidate base policy.")
  const parent = argument("parent", "")
  const inherited = parent ? { id: "parent", policy: readPolicy(parent) } : undefined
  const opponent = argument("opponent", "")
  const rlControl = argument("rl-control", "")
  const controlBestWithinKind = process.argv.includes("--rl-control-best-within-kind")
  const foundationPath = argument("rl-foundation", "")
  const fullActions = process.argv.includes("--rl-full-actions")
  const controlFoundation = process.argv.includes("--rl-control-foundation")
  const spendingMacros = process.argv.includes("--rl-spending-macros")
  const draftPolicy = process.argv.includes("--rl-draft-policy")
  if (fullActions && foundationPath) throw new Error("Full-action RL controls gameplay directly and cannot use a scripted foundation.")
  if (draftPolicy && !foundationPath) throw new Error("Draft policy requires an RL foundation.")
  if (spendingMacros && !foundationPath) throw new Error("Spending macros require an RL foundation.")
  if (controlFoundation && (!rlControl || !foundationPath)) throw new Error("A foundation control requires --rl-control and --rl-foundation.")
  if (controlBestWithinKind && (!rlControl || controlFoundation)) {
    throw new Error("Best-within-kind control requires a direct-action opponent checkpoint.")
  }
  const scriptedParticipation = Number(argument("scripted-participation", "1"))
  if (!Number.isFinite(scriptedParticipation) || scriptedParticipation < 0 || scriptedParticipation > 1 ||
      scriptedParticipation !== 1 && (!opponent || rlControl || !fullActions)) {
    throw new Error("Scripted participation requires a fixed scripted opponent and full native actions.")
  }
  const nativeBase = foundationPath ? readPolicy(foundationPath) : baselinePolicy
  const rival: Entrant = rlControl ? {
    id: "incumbent", policy: controlFoundation ? nativeBase : baselinePolicy, foundation: controlFoundation,
    bestWithinKind: controlBestWithinKind, learner: rlControl === "blank" ? blankLearner() : readLearner(rlControl)
  } : opponent ? { id: "incumbent", policy: readPolicy(opponent),
    ...(scriptedParticipation !== 1 ? { scriptedParticipation } : {}) } : baseline
  const endgame = process.argv.includes("--endgame")
  const late = process.argv.includes("--late")
  const frontier = process.argv.includes("--frontier")
  const refinement = late && frontier && !!inherited && process.argv.includes("--refine")
  const diagnostics = process.argv.includes("--diagnostics")
  const finalBrackets = process.argv.includes("--final-brackets")
  const captureFinals = finalBrackets || process.argv.includes("--capture-finals")
  const captureStages = process.argv.includes("--capture-stages")
  const captureRounds = process.argv.includes("--capture-opponent-rounds")
  const captureActionAudit = process.argv.includes("--capture-action-audit")
  const captureFightStops = process.argv.includes("--capture-fight-stops")
  const captureBothBoardAudits = process.argv.includes("--capture-both-board-audits")
  const oracleGrant: Oracle = { gold: Number(argument("oracle-gold", "0")), xp: Number(argument("oracle-xp", "0")), rolls: Number(argument("oracle-rolls", "0")),
    from: Number(argument("oracle-from", "0")), through: Number(argument("oracle-through", "60")), life: Number(argument("oracle-life", "0")),
    items: Number(argument("oracle-items", "0")), levelStage: Number(argument("oracle-level-stage", "0")) }
  if (Object.values(oracleGrant).some(amount => !Number.isInteger(amount) || amount < 0 || amount > 60)) throw new Error("Oracle grants are whole numbers from 0 to 60.")
  const oracle = oracleGrant.gold || oracleGrant.xp || oracleGrant.rolls || oracleGrant.life || oracleGrant.items || oracleGrant.levelStage ? oracleGrant : undefined
  const captureGold = process.argv.includes("--capture-gold")
  const anchorAblation = process.argv.includes("--anchor-ablation")
  const anchorGraded = process.argv.includes("--anchor-graded")
  const captureAnchorBoards = anchorAblation || anchorGraded || process.argv.includes("--capture-anchor-boards")
  const greedyThrough = Number(argument("early-greedy", "0"))
  const greedyMode = argument("early-greedy-mode", "both")
  if (!Number.isInteger(greedyThrough) || greedyThrough < 0 || greedyThrough > 60 || !["both", "buy", "field"].includes(greedyMode) ||
      greedyThrough && !candidate) throw new Error("Simulation-greedy play needs a scripted candidate, a last stage and a mode.")
  const earlyGreedy: EarlyGreedy | undefined = greedyThrough
    ? { through: greedyThrough, buy: greedyMode !== "field", field: greedyMode !== "buy" } : undefined
  if (oracle && !candidate) throw new Error("Oracle grants apply to a scripted candidate.")
  const captureValueStates = process.argv.includes("--capture-value-states")
  const exploreSpending = Number(argument("explore-spending", "0"))
  if (!(exploreSpending >= 0 && exploreSpending <= 1) || exploreSpending && !captureValueStates) {
    throw new Error("Spending exploration is a probability and requires --capture-value-states.")
  }
  const captureBoardAudit = captureBothBoardAudits || process.argv.includes("--capture-board-audit")
  const captureCraftTargets = process.argv.includes("--capture-craft-targets")
  const captureCraftTrajectory = process.argv.includes("--capture-craft-trajectory")
  const captureCraftUnits = process.argv.includes("--capture-craft-units")
  if (captureCraftUnits && !captureCraftTrajectory) throw new Error("Unit context requires Craft trajectory capture.")
  const captureCraftTrajectoryFromStage = Number(argument("capture-craft-trajectory-from-stage", "1"))
  const captureCraftTrajectoryThroughStage = Number(argument("capture-craft-trajectory-through-stage", "60"))
  const captureCraftTrajectoryPreludeActions = Number(argument("capture-craft-trajectory-prelude-actions", "0"))
  if (!Number.isSafeInteger(captureCraftTrajectoryFromStage) || !Number.isSafeInteger(captureCraftTrajectoryThroughStage) ||
      captureCraftTrajectoryFromStage < 1 || captureCraftTrajectoryThroughStage > 60 ||
      captureCraftTrajectoryFromStage > captureCraftTrajectoryThroughStage) {
    throw new Error("Craft trajectory capture requires a stage range from 1 to 60, in order.")
  }
  const captureCraftProbe = captureCraftTargets || process.argv.includes("--capture-craft-probe")
  const captureCraftParity = captureCraftProbe || process.argv.includes("--capture-craft-parity")
  const captureCriticFeatures = process.argv.includes("--capture-critic-features")
  const captureCritic = captureCriticFeatures || process.argv.includes("--capture-critic")
  const anchorPressure = Number(argument("anchor-pressure", "0"))
  const reinforcement = process.argv.includes("--rl")
  const stage20TownEconomyOnly = process.argv.includes("--expanded-stage20-town-economy")
  const earlyMarketOnly = process.argv.includes("--rl-early-market-only")
  const bothOptionReadoutsOnly = process.argv.includes("--both-option-readouts-only")
  const foundationStrategyOnly = process.argv.includes("--rl-foundation-strategy-only")
  const foundationLineup = process.argv.includes("--rl-foundation-lineup")
  const lineupSelector = process.argv.includes("--rl-lineup-selector")
  if (lineupSelector && !foundationLineup) throw new Error("The lineup selector requires --rl-foundation-lineup.")
  const lineupBias = Number(argument("rl-lineup-bias", ".7"))
  if (!Number.isFinite(lineupBias) || Math.abs(lineupBias) > 2 || lineupBias !== .7 && !foundationLineup) {
    throw new Error("An optional lineup bias from -2 to 2 requires the learned lineup mode.")
  }
  const strategyStage = Number(argument("rl-foundation-strategy-stage", "0"))
  if (foundationStrategyOnly && (!foundationPath || !reinforcement)) {
    throw new Error("Strategy-only learning requires reinforcement training with a foundation.")
  }
  if (!Number.isInteger(strategyStage) || strategyStage < 0 || strategyStage > 60 ||
      strategyStage && (!foundationPath || draftPolicy || !spendingMacros ||
        !reinforcement && !argument("rl-eval", ""))) {
    throw new Error("A single strategy intervention needs a foundation, spending options, and a stage from 1 to 60.")
  }
  if (foundationLineup && (!foundationPath || !nativeBase.combatLineup || strategyStage ||
      spendingMacros || draftPolicy || !reinforcement && !argument("rl-eval", ""))) {
    throw new Error("Lineup learning requires a combat search foundation and cannot use spending or draft interventions.")
  }
  const targetTemperature = Number(argument("rl-target-temperature", "1"))
  if (!Number.isFinite(targetTemperature) || targetTemperature < .1 || targetTemperature > 1 ||
      targetTemperature !== 1 && (!reinforcement || !fullActions)) {
    throw new Error("A target temperature from 0.1 to 1 requires direct native RL.")
  }
  const trainingTargetMix = Number(argument("rl-greedy-target-mix", "0"))
  const trainRankedTargets = process.argv.includes("--rl-train-ranked-targets")
  if (trainRankedTargets && (!reinforcement || !fullActions || targetTemperature !== 1 || trainingTargetMix)) {
    throw new Error("Ranked-target training requires full-action RL with ordinary target temperature and no target mixture.")
  }
  if (!Number.isFinite(trainingTargetMix) || trainingTargetMix < 0 || trainingTargetMix >= 1 ||
      trainingTargetMix && (!reinforcement || !fullActions || targetTemperature !== 1)) {
    throw new Error("Greedy target mixing requires native training with ordinary target temperature.")
  }
  const learningRate = Number(argument("rl-rate", "0.18"))
  if (!Number.isFinite(learningRate) || learningRate <= 0 || learningRate > 2) throw new Error("Invalid native RL learning rate.")
  const strategyWeight = Number(argument("rl-strategy-weight", "1"))
  if (!Number.isFinite(strategyWeight) || strategyWeight < 1 || strategyWeight > 12) {
    throw new Error("Strategy weight must be between 1 and 12.")
  }
  const epochs = Number(argument("rl-epochs", "1"))
  if (!Number.isSafeInteger(epochs) || epochs < 1 || epochs > 8) throw new Error("Invalid RL optimizer epoch count.")
  const trace = Number(argument("rl-trace", "1"))
  if (!Number.isFinite(trace) || trace < 0 || trace > 1) throw new Error("Invalid RL stage trace.")
  const frozenPlacementCredit = process.argv.includes("--rl-frozen-placement-credit")
  const craftPlacementCredit = process.argv.includes("--rl-craft-placement-credit")
  if (frozenPlacementCredit && (!reinforcement || !fullActions || !argument("rl-sparring", "") || !argument("opponent", ""))) {
    throw new Error("Frozen placement credit requires direct native RL with neural and scripted opponents.")
  }
  const decisionTrace = Number(argument("rl-decision-trace", "1"))
  const earlyTerminalThrough = Number(argument("rl-early-terminal-through", "0"))
  if (!Number.isFinite(decisionTrace) || decisionTrace < 0 || decisionTrace > 1 ||
      decisionTrace !== 1 && (!reinforcement || !fullActions)) {
    throw new Error("Action-level credit assignment requires direct native RL.")
  }
  if (!Number.isSafeInteger(earlyTerminalThrough) || earlyTerminalThrough < 0 || earlyTerminalThrough > 40 ||
      earlyTerminalThrough && (decisionTrace === 1 || trace !== 1)) {
    throw new Error("Early terminal targets require an action-level credit trace and a stage trace of 1.")
  }
  const terminalCritic = process.argv.includes("--rl-terminal-critic")
  if (terminalCritic && (!reinforcement || !fullActions || trace === 1 && decisionTrace === 1)) {
    throw new Error("Terminal critic supervision requires bootstrapped direct native policy training.")
  }
  const stopCriticEncoder = process.argv.includes("--rl-stop-critic-encoder")
  if (stopCriticEncoder && (!reinforcement || !fullActions)) {
    throw new Error("Critic encoder isolation requires direct native policy training.")
  }
  const balancePhases = process.argv.includes("--rl-balance-phases")
  const balancePreparationStates = process.argv.includes("--rl-balance-preparation-states")
  if (balancePreparationStates && (!reinforcement || !fullActions || !balancePhases)) {
    throw new Error("Preparation state balancing requires direct-action RL with --rl-balance-phases.")
  }
  const gradientOnly = process.argv.includes("--rl-gradient-only")
  const workerGradients = process.argv.includes("--rl-worker-gradients")
  const exportPolicyMenus = process.argv.includes("--rl-export-policy-menus")
  if (exportPolicyMenus && (!reinforcement || !fullActions || workerGradients)) {
    throw new Error("Policy menu export requires native learner rollouts with decision records.")
  }
  if (workerGradients && (!gradientOnly || !fullActions)) {
    throw new Error("Worker gradients require direct synchronized RL training.")
  }
  const targetKl = Number(argument("rl-target-kl", "0"))
  const roundFeedback = Number(argument("rl-round-feedback", "0"))
  const roundFeedbackCraftOnly = process.argv.includes("--rl-round-feedback-craft-only")
  if (!Number.isFinite(roundFeedback) || roundFeedback < 0 || roundFeedback > .5 ||
      roundFeedback && (!reinforcement || !fullActions || trace !== 1 || decisionTrace !== 1)) {
    throw new Error("Round feedback requires direct native RL, a placement trace of 1, and a weight up to 0.5.")
  }
  if (!Number.isFinite(targetKl) || targetKl < 0 || targetKl > 0.2 || targetKl && (!reinforcement || gradientOnly)) {
    throw new Error("A positive KL target requires local RL training and must be at most 0.2.")
  }
  if (trainRankedTargets && (epochs !== 1 || targetKl)) {
    throw new Error("Ranked-target training requires one optimizer epoch without KL backtracking.")
  }
  const advantageExponential = process.argv.includes("--rl-advantage-exponential")
  if (advantageExponential && (!reinforcement || !fullActions || epochs !== 1 || targetKl ||
      trace !== 1 || decisionTrace !== 1 || roundFeedback || frozenPlacementCredit)) {
    throw new Error("Exponential actor advantages require one epoch of full-action RL and terminal placement credit without KL backtracking.")
  }
  if (gradientOnly && (!reinforcement || generations !== 1 || epochs !== 1)) {
    throw new Error("Gradient shards require --rl, one generation, and one optimizer epoch.")
  }
  const trainOnly = gradientOnly || process.argv.includes("--rl-only")
  const budget = Number(argument("rl-budget-ms", "0"))
  if (!Number.isSafeInteger(budget) || budget < 0 || ((budget || trainOnly) && !reinforcement)) {
    throw new Error("The RL budget and training-only mode require --rl.")
  }
  const resume = argument("rl-checkpoint", "")
  const sparringPath = argument("rl-sparring", "")
  const scriptedSeats = Number(argument("rl-scripted-seats", "2"))
  const learnerSeats = Number(argument("rl-learner-seats", "4"))
  if (roundFeedbackCraftOnly &&
      (!roundFeedback || rival.id !== "incumbent" || rival.learner || ![3, 4].includes(scriptedSeats) || scriptedParticipation !== 1)) {
    throw new Error("Craft-only round feedback requires positive feedback and three or four full-strength scripted opponents.")
  }
  const lateLearnersFromStage = Number(argument("rl-late-learners-from-stage", "0"))
  const lateLearnersThroughStage = Number(argument("rl-late-learners-through-stage", "0"))
  if (!Number.isSafeInteger(lateLearnersFromStage) || lateLearnersFromStage < 0 || lateLearnersFromStage > 60 ||
      lateLearnersFromStage && (!reinforcement || !fullActions || !opponent || !sparringPath || scriptedParticipation !== 1)) {
    throw new Error("Training stage takeover requires a start stage from 1 to 60, full native RL, frozen sparring, and full-strength scripted opponents.")
  }
  if (!Number.isSafeInteger(lateLearnersThroughStage) || lateLearnersThroughStage < 0 || lateLearnersThroughStage > 60 ||
      lateLearnersThroughStage && (!lateLearnersFromStage || lateLearnersThroughStage < lateLearnersFromStage)) {
    throw new Error("The training takeover end stage must be at or after its start stage, and at most 60.")
  }
  const takeover = lateLearnersFromStage ? {
    lateLearnersFromStage,
    ...(lateLearnersThroughStage ? { lateLearnersThroughStage } : {})
  } : {}
  const sparringBestWithinKind = process.argv.includes("--rl-sparring-best-within-kind")
  const rlEvaluation = argument("rl-eval", "")
  const prepReversalPenalty = Number(argument("rl-prep-reversal-penalty", "0"))
  const capturePrepReversals = process.argv.includes("--capture-prep-reversals")
  const prepStateRevisitPenalty = Number(argument("rl-eval-prep-state-revisit-penalty", "0"))
  const capturePrepStateVisits = process.argv.includes("--capture-prep-state-visits") || prepStateRevisitPenalty > 0
  if (!Number.isFinite(prepStateRevisitPenalty) || prepStateRevisitPenalty < 0 || prepStateRevisitPenalty > 2 ||
      capturePrepStateVisits && (!fullActions || !rlEvaluation)) {
    throw new Error("Preparation state visit capture requires direct checkpoint evaluation and a penalty from zero to two.")
  }
  if (!Number.isFinite(prepReversalPenalty) || prepReversalPenalty < 0 || prepReversalPenalty > 2 ||
      (prepReversalPenalty > 0 || capturePrepReversals) && (!fullActions || !reinforcement && !rlEvaluation)) {
    throw new Error("Preparation reversal diagnostics require direct-action RL and a penalty from 0 to 2.")
  }
  const prepReversalOptions = prepReversalPenalty || capturePrepReversals ? { prepReversalPenalty } : {}
  const actorStartStage = Number(argument("rl-eval-start-stage", "0"))
  if (!Number.isInteger(actorStartStage) || actorStartStage < 0 || actorStartStage > 60 ||
      actorStartStage && (!rlEvaluation || !fullActions || !opponent || scriptedParticipation !== 1)) {
    throw new Error("The late-play diagnostic needs full native actions and a fixed full-strength scripted opponent.")
  }
  if (captureCraftTrajectory && (!rlEvaluation || !fullActions || !opponent || scriptedParticipation !== 1 || !actorStartStage)) {
    throw new Error("Craft trajectory capture requires direct checkpoint evaluation with a fixed scripted opening.")
  }
  if (!Number.isSafeInteger(captureCraftTrajectoryPreludeActions) || captureCraftTrajectoryPreludeActions < 0 ||
      captureCraftTrajectoryPreludeActions > 16 || captureCraftTrajectoryPreludeActions &&
      (!captureCraftTrajectory || captureCraftTrajectoryThroughStage >= actorStartStage)) {
    throw new Error("A Craft trajectory prelude requires up to 16 decisions per seat before the normal actor starts.")
  }
  const actorLastStage = Number(argument("rl-eval-last-stage", "0"))
  if (!Number.isInteger(actorLastStage) || actorLastStage < 0 || actorLastStage > 60 ||
      actorLastStage && (!actorStartStage || actorLastStage < actorStartStage)) {
    throw new Error("A takeover end stage must be at or after its start stage.")
  }
  const intervention = argument("rl-eval-preparation-intervention", "")
  if (intervention && (!rlEvaluation || !fullActions || !opponent ||
      !["budget", "formation", "both"].includes(intervention))) {
    throw new Error("Preparation intervention requires direct checkpoint evaluation against a scripted opponent.")
  }
  const controlArm = argument("rl-eval-preparation-control", "")
  // Full Craft preparation with one decision set handed to the learner.
  const leaveOneOut: Record<string, string[]> = {
    "anchor-loo-rerolls": ["reroll"], "anchor-loo-roster": ["buy", "sell"],
    "anchor-loo-items": ["equip", "combine"], "anchor-loo-choices": ["choice", "town"],
  }
  const curvePath = argument("rl-eval-craft-level-curve", "")
  let controlSwap: ControlSwap | undefined
  if (controlArm || curvePath) {
    if (!rlEvaluation || !fullActions || !opponent || intervention || !curvePath ||
        !["learner", "economy", "roster", "both", "anchor", "anchor-unmasked", ...Object.keys(leaveOneOut)].includes(controlArm)) {
      throw new Error("Preparation control swaps require Wave evaluation against Craft and a registered level curve.")
    }
    const levels = JSON.parse(await readFile(curvePath, "utf8")) as (number | null)[]
    if (!Array.isArray(levels) || levels.length < 24 ||
        levels.some(level => level !== null && (!Number.isInteger(level) || level < 1 || level > 9))) {
      throw new Error("A Craft level curve must contain integer levels or null by stage.")
    }
    controlSwap = { anchor: controlArm.startsWith("anchor"), mask: controlArm === "anchor",
      ...(leaveOneOut[controlArm] ? { learnerKinds: leaveOneOut[controlArm] } : {}), economy: controlArm === "economy" || controlArm === "both",
      roster: controlArm === "roster" || controlArm === "both", levels,
      craft: rival.policy }
  }
  const bestWithinKind = process.argv.includes("--rl-eval-best-within-kind")
  const kindTemperature = Number(argument("rl-eval-kind-temperature", "1"))
  const evalTargetTemperature = Number(argument("rl-eval-target-temperature", "1"))
  const evalTargetMix = Number(argument("rl-eval-greedy-target-mix", "0"))
  if (!Number.isFinite(evalTargetMix) || evalTargetMix < 0 || evalTargetMix >= 1 ||
      evalTargetMix && (!rlEvaluation || !fullActions || bestWithinKind || evalTargetTemperature !== 1)) {
    throw new Error("Greedy target mixing requires native evaluation with sampled targets.")
  }
  if (!Number.isFinite(evalTargetTemperature) || evalTargetTemperature < .1 || evalTargetTemperature > 1 ||
      evalTargetTemperature !== 1 && (!rlEvaluation || !fullActions || bestWithinKind)) {
    throw new Error("Target temperature requires sampled-target full-action evaluation.")
  }
  if (!Number.isFinite(kindTemperature) || kindTemperature < .25 || kindTemperature > 2 ||
      kindTemperature !== 1 && (!rlEvaluation || !fullActions)) {
    throw new Error("Action-kind temperature requires full-action checkpoint evaluation.")
  }
  if (bestWithinKind && (!rlEvaluation || !fullActions)) {
    throw new Error("Best-within-kind decoding requires full-action checkpoint evaluation.")
  }
  if ((reinforcement || rlEvaluation) && (anchorPressure || candidate || late || frontier || endgame || parent)) {
    throw new Error("Native RL uses full-game placement only. Remove evolutionary or anchor-training options.")
  }
  if (fullActions && !reinforcement && !rlEvaluation) throw new Error("Full-action mode requires RL training or evaluation.")
  if (rlControl && !rlEvaluation && !candidate) throw new Error("--rl-control requires --rl-eval or a fixed candidate.")
  if (rlControl && opponent) throw new Error("Choose one evaluation control.")
  if ((resume || sparringPath) && !reinforcement) throw new Error("RL checkpoints and sparring require --rl.")
  if (![2, 3, 4].includes(scriptedSeats) || scriptedSeats !== 2 &&
      (!reinforcement || !fullActions || !opponent || !!rlControl || !sparringPath)) {
    throw new Error("Changing the scripted seat count requires full-action RL with both scripted and frozen opponents.")
  }
  if (scriptedSeats === 4 && (learnerSeats !== 4 || scriptedParticipation !== 1 ||
      lateLearnersFromStage || frozenPlacementCredit || foundationPath)) {
    throw new Error("Four scripted seats require four learners and full-strength scripted play throughout the game.")
  }
  if (![2, 4].includes(learnerSeats) || learnerSeats !== 4 &&
      (!reinforcement || !fullActions || !opponent || !sparringPath || foundationPath)) {
    throw new Error("Two learner seats require full-action RL with both scripted and frozen opponents and no foundation.")
  }
  if (craftPlacementCredit && (!reinforcement || !fullActions || !gradientOnly || !bothOptionReadoutsOnly ||
      !opponent || ![3, 4].includes(scriptedSeats) || scriptedParticipation !== 1 || frozenPlacementCredit)) {
    throw new Error("Craft placement credit requires scoped terminal gradients and three or four full-strength scripted seats.")
  }
  if (sparringBestWithinKind && (!reinforcement || !fullActions || !sparringPath)) {
    throw new Error("Best-within-kind sparring requires a full-action RL run and an opponent checkpoint.")
  }
  if (reinforcement && rlEvaluation) throw new Error("Choose training or standalone checkpoint evaluation.")
  if (bothOptionReadoutsOnly && !reinforcement) throw new Error("--both-option-readouts-only requires native RL training.")
  if (earlyMarketOnly && !reinforcement) throw new Error("--rl-early-market-only requires native RL training.")
  if (stage20TownEconomyOnly && !reinforcement) throw new Error("--expanded-stage20-town-economy requires native RL training.")
  let fixed: Entrant | undefined = candidate ? { id: "challenger", policy: readPolicy(candidate), spendingBook: spendingBook ? (JSON.parse(readFileSync(spendingBook, "utf8")).version === 2 ? { ...readValueModel(spendingBook), fixtures: undefined } : readSpendingBook(spendingBook)) : undefined, spendingLimit: spendingLimit || undefined, ...(oracle ? { oracle } : {}), ...(earlyGreedy ? { earlyGreedy } : {}) } :
    rlEvaluation ? { id: "challenger", policy: actorStartStage ? rival.policy : nativeBase, foundation: !!foundationPath, spendingMacros, draftPolicy,
      ...prepReversalOptions,
      ...(prepStateRevisitPenalty ? { prepStateRevisitPenalty } : {}),
      ...(foundationLineup ? { lineupPolicy: true, lineupBias, ...(lineupSelector ? { lineupSelector } : {}) } : {}),
      ...(strategyStage ? { strategyStage } : {}),
      ...(actorStartStage ? { actorStartStage } : {}),
      ...(actorLastStage ? { actorLastStage } : {}),
      ...(intervention ? { preparationIntervention: intervention as PreparationIntervention } : {}),
      ...(controlSwap ? { controlSwap } : {}),
      bestWithinKind, ...(kindTemperature !== 1 ? { kindTemperature } : {}),
      ...(evalTargetTemperature !== 1 ? { targetTemperature: evalTargetTemperature } : {}),
      ...(evalTargetMix ? { greedyTargetMix: evalTargetMix } : {}),
      learner: rlEvaluation === "blank" ? blankLearner() : readLearner(rlEvaluation) } : undefined
  if (![generations, games, workers, validationGames].every(n => Number.isInteger(n) && n > 0)
    || workers > 24 || generations > 20 || games > 200 || validationGames > 200 || validationGames % 2 !== 0
    || !Number.isSafeInteger(seed) || !Number.isFinite(anchorPressure) || anchorPressure < 0 || anchorPressure > 12) throw new Error("Invalid self-play run size or seed")
  await mkdir(output, { recursive: true })
  const random = seeded(seed)
  const pool = retainedPool ?? new Pool(workers)
  const league: { generation: number; summary: ReturnType<typeof standings>; results: Result[] }[] = []
  const specialist = (id: string, settings: Partial<Policy>): Entrant => ({ id, policy: { ...baselinePolicy, ...settings } })
  let entrants = [
    baseline,
    specialist("tempo", { freeSpendUntil: 7, earlyReserve: 3, levelPace: -1, midRolls: 9, xpReserve: 7 }),
    specialist("economy", { healthyReserve: 47, earlyReserve: 17, lateReserve: 29, levelNineStage: 22, midRolls: 3 }),
    specialist("reroll", { levelPace: 2, healthToRollDown: 46, pairValue: 15, midRolls: 12, lateRolls: 25 }),
    specialist("synergy", { traitValue: 14, pairValue: 11, carryItems: 3, componentHoldUntil: 4 }),
    specialist("carry", { carryItems: 6, componentHoldUntil: 3, searchDepth: 1, pairValue: 8 }),
    specialist("search", { searchDepth: 2 }),
    mutate(baseline, "g0-m0", random)
  ]
  const controls = [refinement && inherited ? rival : baseline, ...(inherited && late ? [inherited] : [])]
  if (inherited && frontier) {
    const candidate = (id: string, settings: Partial<Policy>): Entrant => ({ id, policy: { ...inherited.policy, ...settings } })
    entrants = [refinement ? rival : baseline, inherited,
      candidate("focus", { verticalPlan: 1, traitRewardFit: 1 }),
      candidate("market", { marketDiscipline: 1, lateHorizon: 2 }),
      candidate("roles", { fittedLineup: 1, lateLineup: 1, draftRoles: 1, lateDraft: 1 }),
      candidate("craft", { combatCraft: 1, pveTactics: 1, traitRewardFit: 1 }),
      candidate("focus-market", { verticalPlan: 1, marketDiscipline: 2, lateReserve: 9 }),
      candidate("focus-roles", { verticalPlan: 1, roleLineup: 1, draftRoles: 1, lateDraft: 1 })]
  } else if (inherited && late) {
    const latePolicy = (id: string, settings: Partial<Policy>) => ({ id, policy: { ...inherited.policy, ...settings } })
    entrants = [baseline, inherited,
      latePolicy("bank", { lateBank: 2 }),
      latePolicy("market", { lateMarket: 2, lateDraft: 1 }),
      latePolicy("craft", { lateCraft: 1, carryItems: 3 }),
      latePolicy("draft-search", { lateDraft: 1, searchDepth: 2 }),
      latePolicy("bank-market", { lateBank: 1, lateMarket: 1, lateDraft: 1 }),
      latePolicy("craft-market", { lateMarket: 1, lateCraft: 2, lateDraft: 1 })]
  } else if (inherited && endgame) {
    const endgamePolicy = (id: string, settings: Partial<Policy>) => ({ id, policy: { ...inherited.policy, ...settings } })
    entrants = [baseline, inherited,
      endgamePolicy("bank-xp", { saveForNine: 1, levelNineStage: 22, xpReserve: 5 }),
      endgamePolicy("bank-search", { saveForNine: 1, lateReserve: 25, searchDepth: 1 }),
      endgamePolicy("stabilize", { healthToRollDown: 47, midRolls: 12, lateRolls: 27, pairValue: 18 }),
      endgamePolicy("items-and-xp", { saveForNine: 1, carryItems: 5, carouselPreference: 2 }),
      endgamePolicy("roll-cheap", { levelPace: 1, healthToRollDown: 29, pairValue: 18, lateRolls: 27, traitValue: 13 }),
      mutate(inherited, "g0-m0", random)]
  } else if (inherited) {
    entrants = [baseline, inherited,
      { id: "carousel", policy: { ...inherited.policy, carouselPreference: 3 } },
      { id: "search", policy: { ...inherited.policy, searchDepth: 2 } },
      { id: "carousel-search", policy: { ...inherited.policy, carouselPreference: 4, searchDepth: 1 } },
      ...Array.from({ length: 3 }, (_, i) => mutate(inherited, "g0-m" + i, random))]
  }
  try {
    if (reinforcement) {
      let model = resume ? readLearner(resume) : blankLearner()
      if (bothOptionReadoutsOnly && (!fullActions || !model.factorizedActions || !model.optionReadout || model.moveVisitReadout ||
          earlyMarketOnly || stage20TownEconomyOnly || epochs !== 1 || decisionTrace !== 1 || targetKl ||
          trace !== 1 && (!terminalCritic || craftPlacementCredit) ||
          roundFeedback && !roundFeedbackCraftOnly || frozenPlacementCredit)) {
        throw new Error("Both-readout training requires exclusive optimizer scope and terminal critic supervision for stage traces.")
      }
      if (earlyMarketOnly) {
        if (stage20TownEconomyOnly || !fullActions || !resume || epochs !== 1 || trace !== 1 ||
            decisionTrace !== 1 || targetKl || roundFeedback || earlyTerminalThrough || terminalCritic ||
            stopCriticEncoder || advantageExponential || balancePreparationStates || frozenPlacementCredit ||
            trainRankedTargets || prepReversalPenalty) {
          throw new Error("Early market requires a factorized checkpoint and unshaped native terminal training.")
        }
        model = expandEarlyMarket(model)
      }
      if (stage20TownEconomyOnly) {
        if (!fullActions || !resume || epochs !== 1 || trace !== 1 || decisionTrace !== 1 || targetKl || roundFeedback ||
            earlyTerminalThrough || terminalCritic || stopCriticEncoder || advantageExponential || balancePreparationStates ||
            trainingTargetMix || targetTemperature !== 1) {
          throw new Error("Stage 20 town economy requires a factorized full-action checkpoint and ordinary terminal training.")
        }
        model = expandStage20TownEconomy(model)
      }
      if (model.moveVisitReadout && (!fullActions || trace !== 1 || decisionTrace !== 1 ||
          roundFeedback || frozenPlacementCredit || trainRankedTargets || prepReversalPenalty ||
          prepStateRevisitPenalty)) {
        throw new Error("Preparation revisit training requires stochastic full actions and unshaped terminal returns.")
      }
      if (trainRankedTargets && !model.factorizedActions) {
        throw new Error("Ranked-target training requires a factorized-action checkpoint.")
      }
      const metrics: (Omit<ReturnType<typeof reinforce>, "model" | "gradientBatch"> & {
        update: number; lobbies: number; actionCounts: Record<string, number>; phaseCounts: Record<string, number>; prepCutoffs: number
      })[] = []
      const frozen: Learner[] = []
      const sparring = sparringPath ? readLearner(sparringPath) : undefined
      const sparringHash = sparring ? createHash("sha256").update(JSON.stringify(sparring)).digest("hex") : undefined
      const scriptedOpponentHash = opponent && fullActions
        ? createHash("sha256").update(JSON.stringify(rival.policy)).digest("hex") : undefined
      const started = performance.now()
      let longestUpdate = 0
      for (let update = 0; update < generations; update++) {
        if (budget && update > 0 && performance.now() - started + longestUpdate >= budget) break
        const updateStarted = performance.now()
        const current: Entrant = { id: "learner", policy: nativeBase, foundation: !!foundationPath,
          learner: model, collect: true, strategyOnly: foundationStrategyOnly, strategyWeight,
          ...prepReversalOptions,
          ...(foundationLineup ? { lineupPolicy: true, lineupBias, ...(lineupSelector ? { lineupSelector } : {}) } : {}),
          ...(strategyStage ? { strategyStage } : {}),
          spendingMacros, draftPolicy, targetTemperature, greedyTargetMix: trainingTargetMix,
          ...(trainRankedTargets ? { trainRankedTargets } : {}) }
        const lateEntrant: Entrant = lateLearnersFromStage
          ? { ...current, policy: rival.policy, actorStartStage: lateLearnersFromStage,
              ...(lateLearnersThroughStage ? { actorLastStage: lateLearnersThroughStage } : {}) }
          : current
        const opponent: Entrant = { id: "frozen", policy: nativeBase, foundation: !!foundationPath,
          spendingMacros: !sparring && spendingMacros, bestWithinKind: sparringBestWithinKind,
          learner: sparring ?? (frozen.length ? frozen[Math.floor(update / 2) % frozen.length] : undefined) }
        const jobs = Array.from({ length: games }, (_, index) => {
          const matchSeed = seed + update * games + index
          const seats = Array.from({ length: 8 }, (_, seat) => {
            if (fullActions && seat >= 8 - scriptedSeats && rival.id === "incumbent") return rival
            if (foundationLineup) return seat < 4 ? current : rival.id === "incumbent" ? rival : { id: "craft", policy: nativeBase }
            if (strategyStage) return seat < 4 ? current : { id: "craft", policy: nativeBase }
            if (foundationPath && seat >= 6) return { id: "craft", policy: nativeBase }
            if (opponent.learner && seat >= (foundationPath ? (sparring ? 4 : 5) : fullActions ? learnerSeats : 6)) return opponent
            return seat < 2 ? lateEntrant : current
          })
          return { seed: matchSeed, stageMatched: process.argv.includes("--stage-matched"), finalBrackets, captureFinals, roundFeedback: roundFeedback > 0, frozenPlacementCredit,
            ...(craftPlacementCredit ? { craftPlacementCredit: scriptedSeats } : {}),
            ...(roundFeedbackCraftOnly ? { roundFeedbackCraftOnly } : {}),
            ...(balancePreparationStates ? { balancePreparationStates: true as const } : {}),
            ...(workerGradients ? { workerGradient: {
              trace, roundFeedback, decisionTrace, balancePhases, earlyTerminalThrough, terminalCritic, stopCriticEncoder,
              ...(advantageExponential ? { advantageExponential } : {}),
              ...(stage20TownEconomyOnly ? { stage20TownEconomyOnly } : {}),
              ...(earlyMarketOnly ? { earlyMarketOnly } : {}),
              ...(bothOptionReadoutsOnly ? { bothOptionReadoutsOnly } : {})
            } } : {}),
            seats: shuffle(seats, seeded(matchSeed ^ 0x72d5)) }
        })
        const matches = await pool.run(jobs, "RL self-play update " + (model.updates + 1))
        if (captureFinals) {
          const boards = matches.map(({ seed, finalBoards }) => ({ seed, finalBoards }))
          await writeFile(join(output, "training-boards.tmp"), JSON.stringify({ update: model.updates + 1, matches: boards }) + "\n")
          await rename(join(output, "training-boards.tmp"), join(output, "training-boards.json"))
        }
        const episodes = matches.flatMap(match => match.episodes ?? [])
        if (exportPolicyMenus) {
          const lobbies = matches.map(match => {
            const groups = new Map<string, Decision[]>()
            for (const episode of match.episodes ?? []) for (const decision of episode.decisions) {
              if (decision.stage === undefined || decision.options.length < 2) continue
              const band = Math.floor(Math.max(0, decision.stage - 1) / 8)
              const key = [decision.state[16], band, decision.options[decision.chosen].kind].join("/")
              const group = groups.get(key) ?? []
              group.push(decision)
              groups.set(key, group)
            }
            return { seed: match.seed, strata: Array.from(groups, ([key, decisions]) => {
              const count = Math.min(2, decisions.length)
              const samples = Array.from({ length: count }, (_, index) => {
                const { state, options, stage, criticInput } = decisions[Math.floor((index + .5) * decisions.length / count)]
                return { state, options, stage, criticInput }
              })
              return { key, population: decisions.length, samples }
            }) }
          })
          if (!lobbies.every(lobby => lobby.strata.length)) throw new Error("A native calibration lobby did not record any action menus.")
          await writeFile(join(output, "rl-policy-menus.json"), JSON.stringify({ version: 1, lobbies }) + "\n")
          return
        }
        const prior = model
        const workerParts = workerGradients ? matches.map(match => {
          if (!match.workerGradient) throw new Error("A worker did not report its gradient.")
          return match.workerGradient
        }) : []
        const { model: trained, gradientBatch, ...report } = workerGradients
          ? combineWorkerUpdates(prior, workerParts, learningRate, stage20TownEconomyOnly, earlyMarketOnly)
          : reinforce(prior, episodes, learningRate, epochs, trace, balancePhases, gradientOnly, targetKl, roundFeedback,
            decisionTrace, earlyTerminalThrough, terminalCritic, stopCriticEncoder, advantageExponential, balancePreparationStates,
            stage20TownEconomyOnly, earlyMarketOnly, bothOptionReadoutsOnly && (roundFeedback > 0 || trace !== 1))
        if (gradientBatch) {
          const baseHash = createHash("sha256").update(JSON.stringify(prior)).digest("hex")
          await writeFile(join(output, "rl-gradient.json"), JSON.stringify({
            baseHash, baseUpdates: prior.updates, seed, games: matches.length, trace, balancePhases,
            ...(balancePreparationStates ? { balancePreparationStates } : {}),
            foundation: !!foundationPath, policy: nativeBase, strategyWeight, sparringHash, sparringBestWithinKind,
            scriptedOpponentHash, ...(scriptedSeats !== 2 ? { scriptedSeats } : {}),
            ...(learnerSeats !== 4 ? { learnerSeats } : {}),
            ...(scriptedParticipation !== 1 ? { scriptedParticipation } : {}),
            ...takeover, ...(frozenPlacementCredit ? { frozenPlacementCredit } : {}),
            ...(craftPlacementCredit ? { craftPlacementCredit } : {}), targetTemperature, decisionTrace,
            ...(earlyTerminalThrough ? { earlyTerminalThrough } : {}),
            ...(terminalCritic ? { terminalCritic } : {}),
            ...(stopCriticEncoder ? { stopCriticEncoder } : {}),
            ...(trainingTargetMix ? { greedyTargetMix: trainingTargetMix } : {}),
            ...(trainRankedTargets ? { trainRankedTargets } : {}),
            ...(advantageExponential ? { advantageExponential } : {}),
            ...(strategyStage ? { strategyStage } : {}),
            ...(foundationLineup ? { lineupPolicy: true, lineupBias, ...(lineupSelector ? { lineupSelector } : {}) } : {}),
            ...(foundationStrategyOnly ? { strategyOnly: true } : {}),
            spendingMacros, draftPolicy, fullActions, roundFeedback,
            ...(stage20TownEconomyOnly ? { stage20TownEconomyOnly } : {}),
            ...(earlyMarketOnly ? { earlyMarketOnly } : {}),
            ...(bothOptionReadoutsOnly ? { bothOptionReadoutsOnly,
              ...(workerGradients ? { scopedReadoutGradients: true } : {}) } : {}),
            ...(roundFeedbackCraftOnly ? { roundFeedbackCraftOnly } : {}),
            ...(prepReversalPenalty ? { prepReversalPenalty } : {}),
            ...gradientBatch
          }) + "\n")
        }
        model = bothOptionReadoutsOnly ? onlyOptionReadoutsUpdated(prior, trained, true) : trained
        frozen.push(prior)
        const { roundCredit, ...telemetryTotal } = rolloutTelemetry(episodes, roundFeedback > 0,
          stage20TownEconomyOnly ? prior : undefined)
        const { actionCounts, phaseCounts } = telemetryTotal
        for (const { telemetry } of workerParts) {
          telemetryTotal.latePrepDecisions += telemetry.latePrepDecisions
          telemetryTotal.openingSeatsReached += telemetry.openingSeatsReached
          for (const [action, count] of Object.entries(telemetry.actionCounts)) actionCounts[action] = (actionCounts[action] ?? 0) + count
          phaseCounts.town += telemetry.phaseCounts.town
          phaseCounts.fight += telemetry.phaseCounts.fight
          phaseCounts.prep += telemetry.phaseCounts.prep
          if (telemetryTotal.townEconomyMenusByStage && telemetry.townEconomyMenusByStage) {
            for (const [stage, count] of Object.entries(telemetry.townEconomyMenusByStage)) {
              const byStage = telemetryTotal.townEconomyMenusByStage
              byStage[Number(stage)] = (byStage[Number(stage)] ?? 0) + count
            }
          }
          if (roundCredit && telemetry.roundCredit) {
            roundCredit.feedbackDecisions += telemetry.roundCredit.feedbackDecisions
            roundCredit.pvpRounds += telemetry.roundCredit.pvpRounds
            roundCredit.pvpWins += telemetry.roundCredit.pvpWins
          }
        }
        let frozenTrials = 0
        let frozenWins = 0
        if (fullActions && opponent.learner) for (const match of matches) {
          for (const [index, id] of match.order.entries()) if (id === "learner") {
            frozenTrials += match.order.filter(other => other === "frozen").length
            frozenWins += match.order.slice(index + 1).filter(other => other === "frozen").length
          }
        }
        const lineupChoices = lineupSelector ? matches.reduce((total, match) => {
          const choices = match.lineupDecisions
          total.proposed += choices?.proposed ?? 0
          total.accepted += choices?.accepted ?? 0
          total.alternatives += choices?.alternatives ?? 0
          total.multiChoice += choices?.multiChoice ?? 0
          total.selectedAlternate += choices?.selectedAlternate ?? 0
          return total
        }, { proposed: 0, accepted: 0, alternatives: 0, multiChoice: 0, selectedAlternate: 0 }) : undefined
        const prepReversals = prepReversalPenalty || capturePrepReversals ? matches.reduce((total, match) => {
          const recorded = match.nativeRL?.prepReversals
          if (recorded) for (const key of Object.keys(total) as (keyof PrepReversals)[]) total[key] += recorded[key]
          return total
        }, { lockOffered: 0, lockSelected: 0, moveOffered: 0, moveSelected: 0 }) : undefined
        const moveVisitAudit: Record<string, number> = {}
        if (model.moveVisitReadout) for (const match of matches) for (const [key, value] of Object.entries(match.moveVisitAudit ?? {})) {
          moveVisitAudit[key] = (moveVisitAudit[key] ?? 0) + value
        }
        const craftSeatsBeaten = craftPlacementCredit ? Array<number>(scriptedSeats + 1).fill(0) : undefined
        if (craftSeatsBeaten) for (const { order } of matches) {
          let behind = 0
          for (const id of [...order].reverse()) {
            if (id === "incumbent") behind++
            if (id === "learner") craftSeatsBeaten[behind]++
          }
        }
        const stats = { update: model.updates, lobbies: matches.length,
          ...(craftSeatsBeaten ? { craftSeatsBeaten } : {}),
          ...(model.moveVisitReadout ? { moveVisitAudit } : {}),
          ...(stage20TownEconomyOnly ? { stage20TownEconomyOnly } : {}),
          ...(earlyMarketOnly ? { earlyMarketOnly } : {}),
          ...(bothOptionReadoutsOnly ? { bothOptionReadoutsOnly } : {}), ...report, ...telemetryTotal, ...takeover,
          ...(balancePreparationStates ? { balancePreparationStates } : {}),
          ...(lineupChoices ? { lineupDecisions: lineupChoices } : {}),
          ...(prepReversals ? { prepReversals } : {}),
          ...(prepReversalPenalty ? { prepReversalPenalty } : {}),
          ...(frozenTrials ? { frozenScore: frozenWins / frozenTrials, frozenTrials } : {}),
          ...(scriptedOpponentHash ? { scriptedOpponentHash, scriptedSeats } : {}),
          ...(learnerSeats !== 4 ? { learnerSeats } : {}),
          ...(roundCredit ? { roundFeedback, ...roundCredit } : {}),
          ...(trainRankedTargets ? { trainRankedTargets } : {}),
          ...(advantageExponential ? { advantageExponential } : {}),
          ...(roundFeedbackCraftOnly ? { roundFeedbackCraftOnly } : {}),
          prepCutoffs: matches.reduce((sum, match) => sum + (match.nativeRL?.prepCutoffs ?? 0), 0) }
        metrics.push(stats)
        console.log("PAC_RL_UPDATE=" + JSON.stringify(stats))
        await writeFile(join(output, "rl-checkpoint.tmp"), JSON.stringify(model, null, 2) + "\n")
        await rename(join(output, "rl-checkpoint.tmp"), join(output, "rl-checkpoint.json"))
        await writeFile(join(output, "rl-training.tmp"), JSON.stringify(metrics, null, 2) + "\n")
        await rename(join(output, "rl-training.tmp"), join(output, "rl-training.json"))
        longestUpdate = Math.max(longestUpdate, performance.now() - updateStarted)
      }
      console.log("PAC_RL_TIMING=" + JSON.stringify({ elapsedMs: Math.round(performance.now() - started), updates: metrics.length }))
      if (trainOnly) return
      fixed = { id: "challenger", policy: nativeBase, foundation: !!foundationPath, spendingMacros, draftPolicy, learner: model,
        ...(trainRankedTargets ? { bestWithinKind: true } : {}),
        ...(capturePrepReversals ? { prepReversalPenalty: 0 } : {}),
        ...(lineupSelector ? { lineupPolicy: true, lineupBias, lineupSelector } : {}) }
    }
    for (let generation = 0; generation < (fixed ? 0 : generations); generation++) {
      const start = seed + generation * games
      const schedule = Array.from({ length: games }, (_, i) => ({
        seed: start + i, diagnostics, anchorTraining: anchorPressure > 0, seats: shuffle([...entrants], seeded((start + i) ^ 0x72d5))
      }))
      const results = await pool.run(schedule, "Training generation " + (generation + 1))
      const summary = standings(results, entrants, anchorPressure)
      league.push({ generation, summary, results })
      console.log("Generation", generation + 1, summary.map(p => [p.id, p.meanPlace.toFixed(2), ...(p.anchorFitness === undefined ? [] : [p.anchorFitness.toFixed(3)])]))
      await writeFile(join(output, "league.json"), JSON.stringify(league, null, 2) + "\n")
      if (generation + 1 === generations) break
      const elite = summary.filter(p => !controls.some(control => control.id === p.id)).slice(0, 3)
      entrants = [...controls, ...elite, ...Array.from({ length: 8 - controls.length - elite.length }, (_, i) => {
        const id = "g" + (generation + 1) + "-m" + i
        const parent = elite[i % elite.length]
        return refinement
          ? refine([parent, elite[(i + 1) % elite.length]], id, random)
          : mutate(!late && i === 3 ? baseline : parent, id, random)
      })]
    }

    const finalists = fixed ? [fixed] : league.at(-1)!.summary.filter(p => !controls.some(control => control.id === p.id)).slice(0, 2)
    const validation: {
      contender: Entrant; summary: ReturnType<typeof standings>; pairScore: number; pairPoints: number[]; results: Result[]
    }[] = []
    const schedule = finalists.flatMap(contender => Array.from({ length: validationGames }, (_, i) => {
      // Each pair plays the same seed with the two groups' seats reversed.
      // Identical policies make a mirror an exact replay, so state capture plays distinct lobbies.
      const matchSeed = seed + 1_000_000 + (captureValueStates ? i : Math.floor(i / 2))
      const group = shuffle([true, true, true, true, false, false, false, false], seeded(matchSeed ^ 0x5623))
      return { seed: matchSeed, diagnostics, captureFinals, captureStages, captureRounds, captureCritic, captureCriticFeatures, captureActionAudit, captureBoardAudit, captureBothBoardAudits, finalBrackets, stageMatched: process.argv.includes("--stage-matched"), itemStudy: process.argv.includes("--item-study"), itemEffects: process.argv.includes("--item-effects"), unitEffects: process.argv.includes("--unit-effects"), contextEffects: process.argv.includes("--context-effects"), captureAnchorBoards, anchorAblation, anchorGraded, captureGold, captureValueStates, exploreSpending, captureCraftParity, captureCraftProbe, captureCraftTargets, captureCraftTrajectory, captureCraftUnits, captureFightStops, capturePrepStateVisits, auditScriptedPrefix: actorStartStage !== 0,
        ...(captureCraftTrajectory ? { captureCraftTrajectoryRange:
          [captureCraftTrajectoryFromStage, captureCraftTrajectoryThroughStage] as const,
          ...(captureCraftTrajectoryPreludeActions ? { captureCraftTrajectoryPreludeActions } : {}),
        } : {}),
        seats: group.map(candidate => candidate !== (i % 2 === 1) ? contender : rival) }
    }))
    const trials = await pool.run(schedule, "Mirrored validation")
    for (const [index, contender] of finalists.entries()) {
      const results = trials.slice(index * validationGames, (index + 1) * validationGames)
      const summary = standings(results, [contender, rival])
      const pairPoints = results.map(game => game.order.reduce((sum, id, position) =>
        id === contender.id ? sum + game.order.slice(position + 1).filter(other => other === rival.id).length : sum, 0))
      const pairScore = pairPoints.reduce((sum, n) => sum + n, 0) / (16 * results.length)
      console.log("Validation", contender.id, pairScore.toFixed(4), summary.map(p => [p.id, p.meanPlace.toFixed(2)]))
      validation.push({ contender, summary, pairScore, pairPoints, results })
    }
    validation.sort((a, b) => b.pairScore - a.pairScore)
    const best = validation[0]
    // Select for an external benchmark only after a separate self-play validation.
    let spendingInterval: [number, number] | undefined
    if (spendingBook) {
      const paired = best.pairPoints.filter((_, index) => index % 2 === 0)
        .map((first, index) => (first + best.pairPoints[index * 2 + 1]) / 32)
      const bootstrap = seeded(seed ^ 0x13aa)
      const distribution = Array.from({ length: 4000 }, () =>
        paired.reduce(sum => sum + paired[Math.floor(bootstrap() * paired.length)], 0) / paired.length
      ).sort((a, b) => a - b)
      spendingInterval = [distribution[100], distribution[3900]]
    }
    const promoted = best.pairScore >= 0.55 && (!spendingInterval || spendingInterval[0] > 0.5)
    const champion = promoted ? best.contender : rival
    if (captureValueStates) {
      // One compressed line per game keeps the labeled states out of the pretty-printed report.
      function* games() {
        yield JSON.stringify({ format: 1, vocabulary: valueVocabulary, explore: exploreSpending }) + "\n"
        for (const result of best.results) {
          yield JSON.stringify({ seed: result.seed, order: result.order, states: result.valueStates }) + "\n"
          delete result.valueStates
        }
      }
      const pending = join(output, "value-states.pending")
      await pipeline(Readable.from(games()), createGzip({ level: 6 }), createWriteStream(pending))
      await rename(pending, join(output, "value-states.jsonl.gz"))
    }
    if (captureCraftUnits) {
      // A full shard can exceed the JavaScript string limit. Compress one native
      // labeled decision at a time and retain exact mirror membership.
      const { contender, results } = best
      function* records() {
        yield JSON.stringify({ format: 1, intervention: contender.preparationIntervention ?? null,
          results: results.map(({ craftTrajectory, ...result }) => ({ ...result, labels: craftTrajectory?.length ?? 0 })) }) + "\n"
        for (const [game, result] of results.entries()) {
          for (const decision of result.craftTrajectory ?? []) yield JSON.stringify({ game, decision }) + "\n"
        }
      }
      const pending = join(output, "craft-units.pending")
      await pipeline(Readable.from(records()), createGzip({ level: 1 }), createWriteStream(pending))
      await rename(pending, join(output, "craft-units.jsonl.gz"))
    } else {
      await writeFile(join(output, "validation.json"),
        JSON.stringify({ promoted, champion, validation, spendingInterval }, null, captureCraftTrajectory ? undefined : 2) + "\n")
    }
    if (!reinforcement && !rlEvaluation && !spendingBook) {
      await writeFile(join(output, "champion.json"), JSON.stringify(champion.policy, null, 2) + "\n")
      await writeFile(join(output, "challenger.json"), JSON.stringify(best.contender.policy, null, 2) + "\n")
    }
  } finally { if (!retainedPool) pool.close() }
}

const validationSwitches = new Set([
  "--rl-full-actions", "--rl-eval-best-within-kind", "--rl-control-best-within-kind", "--diagnostics",
  "--capture-opponent-rounds", "--capture-action-audit", "--capture-board-audit", "--capture-prep-reversals",
  "--capture-prep-state-visits", "--capture-critic", "--capture-critic-features", "--capture-craft-parity",
  "--capture-finals", "--capture-stages"
])
const validationValues = new Set([
  "--rl-eval", "--opponent", "--rl-control", "--output", "--workers", "--validation-games", "--seed",
  "--generations", "--games", "--scripted-participation", "--rl-eval-start-stage", "--rl-eval-last-stage",
  "--rl-eval-kind-temperature", "--rl-eval-target-temperature", "--rl-eval-greedy-target-mix",
  "--rl-prep-reversal-penalty", "--rl-eval-prep-state-revisit-penalty"
])

/** Any fixed-opponent evaluation shard: plays games and writes validation.json, never trains. */
function isEvaluationShard(args: string[], workers: number) {
  const games = Number(argument("validation-games", "", args))
  return args.includes("--workers=" + workers) && Number.isSafeInteger(games) && games >= 2 && games <= 512 && games % 2 === 0 &&
    !!argument("output", "", args) && !args.some(arg => arg === "--rl" || arg.startsWith("--generations") && arg !== "--generations=0" ||
      ["--shard-daemon", "--validation-daemon", "--evaluation-daemon", "--worker"].includes(arg))
}

function isValidationShard(args: string[], workers: number) {
  const values = new Map<string, string>()
  for (const arg of args) {
    const split = arg.indexOf("=")
    const name = split < 0 ? arg : arg.slice(0, split)
    const value = split < 0 ? "" : arg.slice(split + 1)
    if (values.has(name) ||
        (split < 0 ? !validationSwitches.has(name) : !validationValues.has(name) || !value.trim())) return false
    values.set(name, value)
  }
  const games = Number(values.get("--validation-games"))
  return values.has("--rl-full-actions") && values.has("--rl-eval") && values.get("--rl-eval") !== "blank" &&
    values.has("--opponent") !== values.has("--rl-control") && values.get("--rl-control") !== "blank" &&
    values.has("--output") && values.has("--workers") && Number(values.get("--workers")) === workers &&
    Number.isSafeInteger(games) && games >= 2 && games <= 200 && games % 2 === 0
}

async function serveNativeShards(path: string, workers: number, mode: "gradient" | "validation" | "evaluation" = "gradient") {
  const validationOnly = mode !== "gradient"
  if (!path || !Number.isSafeInteger(workers) || workers < 1 || workers > 24) {
    throw new Error("A retained shard daemon requires a local socket and valid worker count.")
  }
  if (validationOnly && process.argv.includes("--shard-daemon")) throw new Error("Choose one retained daemon mode.")
  let pool = new Pool(workers)
  const base = process.argv.slice(0, 2)
  let busy = false
  // An evaluation daemon holds 16 game processes (about 13 GB with replay boards). Release them when no shard comes.
  let idle: NodeJS.Timeout | undefined
  let served = 0
  const quit = () => { server.close(); pool.close(); process.exit(0) }
  const rest = () => {
    if (mode !== "evaluation") return
    clearTimeout(idle)
    // Game processes grow about 30 MB per shard, so a simulator retires after twelve and the next shard starts a fresh one.
    if (served >= 12) setTimeout(quit, 500)
    else idle = setTimeout(quit, 120_000)
  }
  const server = createServer({ allowHalfOpen: true }, socket => {
    socket.setEncoding("utf8")
    let body = ""
    socket.on("error", error => console.error(error.message))
    socket.on("data", chunk => {
      body += chunk
      if (body.length > 64_000) socket.destroy()
    })
    socket.on("end", () => {
      void (async () => {
        if (busy) throw new Error("The native workers are already serving a shard.")
        const args: unknown = JSON.parse(body)
        if (!Array.isArray(args) || args.some(value => typeof value !== "string") ||
            (mode === "evaluation" ? !isEvaluationShard(args, workers) : validationOnly ? !isValidationShard(args, workers) :
              !["--rl", "--rl-full-actions", "--rl-gradient-only", "--rl-worker-gradients",
                "--generations=1", "--workers=" + workers].every(flag => args.includes(flag)))) {
          throw new Error(validationOnly ? "The retained validation worker accepts fixed-opponent checkpoint validation shards only."
            : "The retained worker accepts native gradient shards only.")
        }
        const previous = process.argv
        busy = true
        clearTimeout(idle)
        try {
          process.argv = base.concat(args)
          const start = performance.now()
          await train(pool)
          socket.end(JSON.stringify({ success: true, elapsedMs: Math.round(performance.now() - start) }))
        } catch (error) {
          if (validationOnly) {
            // A rejected worker can leave other matches running. Never reuse that pool for a new request.
            pool.close()
            pool = new Pool(workers)
          }
          throw error
        } finally {
          process.argv = previous
          busy = false
          served++
          rest()
        }
      })().catch(error => socket.end(JSON.stringify({ success: false, error: String(error) })))
    })
  })
  server.once("close", () => pool.close())
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject)
    server.listen(path, () => resolve())
  }).catch(error => { pool.close(); throw error })
  await chmod(path, 0o600)
  rest()
  for (const signal of ["SIGINT", "SIGTERM"] as const) {
    process.once(signal, () => server.close())
  }
}

async function trainFromSearch(path: string) {
  const model = readLearner(path)
  const output = argument("output", "")
  const files = argument("search-samples", "").split(",").filter(Boolean)
  const targetKl = Number(argument("rl-target-kl", ".01"))
  const rate = Number(argument("rl-rate", ".3"))
  const pairedPreferences = process.argv.includes("--search-paired-preferences")
  const readoutOnly = process.argv.includes("--search-readout-only")
  const requireFutureAgreement = process.argv.includes("--search-agreeing-futures")
  if (!output || !files.length || !Number.isFinite(rate) || rate <= 0 || rate > 2 ||
      !Number.isFinite(targetKl) || targetKl <= 0 || targetKl > .2) {
    throw new Error("Search learning requires sampled roots, an output folder, and a valid learning rate and KL bound.")
  }
  if (readoutOnly && (!pairedPreferences || !model.optionReadout || !model.factorizedActions)) {
    throw new Error("Readout-only search fitting requires paired preferences and factorized option readouts.")
  }
  if (requireFutureAgreement && !readoutOnly) {
    throw new Error("Agreeing-future search fitting requires the scoped readout optimizer.")
  }
  const modelHash = createHash("sha256").update(JSON.stringify(model)).digest("hex")
  const roots = new Set<string>()
  const episodes: Episode[] = []
  const preferenceExamples: { example: SearchTrainingExample; indices: number[]; baseline: number }[] = []
  const searchPriors = (learner: Learner, example: SearchTrainingExample) => {
    const priors = Array<number>(example.options.length).fill(0)
    const stage = example.version === 2 ? example.stage : undefined
    for (const { index, prior } of rankOptions(learner, example.state, example.options, example.criticInput, 0, stage)) {
      priors[index] = prior
    }
    return priors
  }
  let futures = 0
  for (const file of files) {
    const example = JSON.parse(await readFile(file, "utf8")) as SearchTrainingExample
    const indices = evaluatedOptions(example)
    if (!indices || example.checkpointHash !== modelHash || !/^[a-f0-9]{64}$/.test(example.rootHash) ||
        roots.has(example.rootHash)) {
      throw new Error("Invalid or repeated matched search sample: " + file)
    }
    if (readoutOnly && (example.version !== 2 || !optionResidualSplit(example.state, example.stage) ||
        (requireFutureAgreement && example.placements[0].length < 4))) {
      throw new Error("Readout-only search fitting requires complete native preparation tapes.")
    }
    roots.add(example.rootHash)
    const priors = searchPriors(model, example)
    const estimates = example.placements.map(places => places.reduce((sum, place) => sum + place, 0) / places.length)
    futures += example.placements.reduce((sum, places) => sum + places.length, 0)
    if (pairedPreferences) {
      const baseline = example.baselineOption
      if (baseline === undefined || !Number.isInteger(baseline) || !indices.includes(baseline)) {
        throw new Error("Preference samples need the policy's actual action among the paired alternatives.")
      }
      const branch = indices.indexOf(baseline)
      const reference = example.placements[branch]
      const actorTarget = example.version === 2
        ? fullMenuPreferenceTarget(priors, indices, example.placements, baseline, requireFutureAgreement)
        : example.placements.map((places, index) => {
          const gains = places.map((place, future) => reference[future] - place)
          const mean = estimates[branch] - estimates[index]
          const estimatorVariance = gains.reduce((sum, gain) => sum + (gain - mean) ** 2, 0) /
            (gains.length * (gains.length - 1))
          return priors[index] * Math.exp(mean / Math.sqrt(.25 + estimatorVariance))
        })
      if (example.version === 1) {
        const total = actorTarget.reduce((sum, mass) => sum + mass, 0)
        actorTarget.forEach((mass, index) => { actorTarget[index] = mass / total })
      }
      episodes.push({ place: estimates[branch], decisions: [{
        state: example.state, options: example.options, chosen: baseline, stage: example.stage,
        criticInput: example.criticInput, actorTarget,
      }] })
      preferenceExamples.push({ example, indices, baseline })
      continue
    }
    for (const [branch, place] of estimates.entries()) {
      const index = indices[branch]
      episodes.push({ place, decisions: [{
        state: example.state, options: example.options, chosen: index, stage: example.stage, criticInput: example.criticInput,
        // Unevaluated actions receive no invented returns.
        actorWeight: priors[index],
      }] })
    }
  }
  if (!pairedPreferences) {
    const normalization = episodes.length / roots.size
    for (const { decisions: [decision] } of episodes) {
      decision.actorWeight = decision.actorWeight! * normalization
    }
  }
  const fit = (samples: Episode[]) => reinforce(model, samples, rate, 1, 1, false, false, targetKl,
    0, 1, 0, false, false, false, false, false, false, readoutOnly)
  const result = fit(episodes)
  if (!("policyKl" in result)) throw new Error("Search training did not measure its policy update.")
  const { model: trained, policyKl, actorStepScale } = result
  await mkdir(output, { recursive: true })
  if (pairedPreferences && preferenceExamples.length >= 9) {
    const heldOut = preferenceExamples.map((sample, index) => ({ ...sample, index, fold: Math.floor(index / 3) % 3 }))
    const foldResults = [0, 1, 2].flatMap(fold => {
      const fitted = fit(heldOut.filter(root => root.fold !== fold).map(root => episodes[root.index])).model
      return heldOut.filter(root => root.fold === fold).map(({ example, indices }) => {
        const before = searchPriors(model, example)
        const after = searchPriors(fitted, example)
        const metrics = evaluatedPreferenceGain(before, after, indices, example.placements)
        return { rootHash: example.rootHash, fold, gain: metrics.conditionalGain, ...metrics,
          ...(readoutOnly ? { ranked: rankedPreferenceBounds(before, after, example.options, indices, example.placements) } : {}) }
      })
    })
    const random = seeded(612949)
    const summarizeGains = (gains: number[]) => {
      const means = Array.from({ length: 8000 }, () => gains.reduce(total =>
        total + gains[Math.floor(random() * gains.length)], 0) / gains.length).sort((a, b) => a - b)
      return { meanPlacementGain: gains.reduce((sum, gain) => sum + gain, 0) / gains.length,
        interval95: [means[200], means[7800]] }
    }
    const estimateHoldout = preferenceExamples.map(({ example, indices, baseline }) => {
      const referenceIndex = indices.indexOf(baseline)
      const middle = Math.floor(example.placements[0].length / 2)
      const halves = example.placements.map(places => [places.slice(0, middle), places.slice(middle)] as const)
      const best = [0, 1].map(side => halves.reduce((winner, row, index) =>
        row[side].reduce((a, b) => a + b, 0) < halves[winner][side].reduce((a, b) => a + b, 0)
          ? index : winner, referenceIndex))
      const reference = halves[referenceIndex]
      const gain = best.reduce((sum, index, side) => {
        const test = 1 - side
        return sum + reference[test].reduce((total, place, future) => total + place - halves[index][test][future], 0) /
          reference[test].length / 2
      }, 0)
      return { gain, agree: best[0] === best[1] }
    })
    const conditionalPlacementGain = summarizeGains(foldResults.map(root => root.conditionalGain))
    const audit = { roots: foldResults.length, folds: 3, ...conditionalPlacementGain, conditionalPlacementGain,
      fixedMassPlacementGain: summarizeGains(foldResults.map(root => root.fixedMassPlacementGain)),
      evaluatedMass: {
        meanBaseline: foldResults.reduce((sum, root) => sum + root.baselineEvaluatedMass, 0) / foldResults.length,
        meanFitted: foldResults.reduce((sum, root) => sum + root.fittedEvaluatedMass, 0) / foldResults.length,
        meanShift: foldResults.reduce((sum, root) => sum + root.evaluatedMassShift, 0) / foldResults.length,
      },
      heldOutFutures: { ...summarizeGains(estimateHoldout.map(root => root.gain)),
        topActionAgreement: estimateHoldout.filter(root => root.agree).length / estimateHoldout.length },
      decisions: foldResults }
    await writeFile(join(output, "rl-preference-cv.tmp"), JSON.stringify(audit, null, 2) + "\n")
    await rename(join(output, "rl-preference-cv.tmp"), join(output, "rl-preference-cv.json"))
  }
  await writeFile(join(output, "rl-checkpoint.tmp"), JSON.stringify(trained, null, 2) + "\n")
  await rename(join(output, "rl-checkpoint.tmp"), join(output, "rl-checkpoint.json"))
  console.log("PAC_RL_SEARCH_UPDATE=" + JSON.stringify({
    update: trained.updates, roots: roots.size, futures, policyKl, actorStepScale,
    ...(readoutOnly ? { readoutOnly: true } : {}),
    ...(requireFutureAgreement ? { requireFutureAgreement: true } : {}),
    ...(pairedPreferences ? { objective: "paired placement preferences" } : {})
  }))
}

const searchPath = argument("rl-search", "")
const spendingPath = argument("spending-search", "")
const searchTrainingPath = argument("rl-train-search", "")
const criticCheckpoint = argument("initialize-critic", "")
const actorCheckpoint = argument("initialize-actor", "")
const entityCheckpoint = argument("initialize-entities", "")
const effectsCheckpoint = argument("initialize-action-effects", "")
const historyCheckpoint = argument("initialize-preparation-history", "")
const factorizedCheckpoint = argument("initialize-factorized-actions", "")
const kindOptionsCheckpoint = argument("initialize-kind-options", "")
const moveIntentsCheckpoint = argument("initialize-move-intents", "")
const lateBoardEffectsCheckpoint = argument("initialize-late-board-effects", "")
const moveVisitCheckpoint = argument("initialize-preparation-revisit", "")
const townEconomyCheckpoint = argument("initialize-stage20-town-economy", "")
const earlyMarketCheckpoint = argument("initialize-early-market", "")
const initializers = [criticCheckpoint, actorCheckpoint, entityCheckpoint, effectsCheckpoint,
  historyCheckpoint, factorizedCheckpoint, kindOptionsCheckpoint, moveIntentsCheckpoint, lateBoardEffectsCheckpoint,
  moveVisitCheckpoint, townEconomyCheckpoint, earlyMarketCheckpoint].filter(Boolean)
async function initializeNetwork(path: string) {
  const output = argument("output", "")
  if (!output || initializers.some(input => input !== path)) {
    throw new Error("Network setup requires one starting checkpoint and an output folder.")
  }
  let learner = readLearner(path)
  if (criticCheckpoint) learner = expandCritic(learner)
  if (actorCheckpoint) learner = expandPolicyObservation(learner)
  if (entityCheckpoint) learner = expandEntityObservation(learner)
  if (effectsCheckpoint) learner = { ...learner, actionEffects: true }
  if (historyCheckpoint) learner = expandPreparationHistory(learner)
  if (factorizedCheckpoint) learner = { ...learner, factorizedActions: true }
  if (kindOptionsCheckpoint) learner = expandKindOptions(learner)
  if (moveIntentsCheckpoint) learner = expandMoveIntents(learner)
  if (lateBoardEffectsCheckpoint) learner = expandLateBoardEffects(learner)
  if (moveVisitCheckpoint) learner = expandMoveVisit(learner)
  if (townEconomyCheckpoint) learner = expandStage20TownEconomy(learner)
  if (earlyMarketCheckpoint) learner = expandEarlyMarket(learner)
  await mkdir(output, { recursive: true })
  await writeFile(join(output, "checkpoint.json"), JSON.stringify(learner) + "\n")
}

const validationDaemon = process.argv.includes("--validation-daemon")
const evaluationDaemon = process.argv.includes("--evaluation-daemon")
void (process.argv.includes("--worker") ? worker() : process.argv.includes("--shard-daemon") || validationDaemon || evaluationDaemon
  ? serveNativeShards(argument("shard-socket", ""), Number(argument("workers", "2")),
    evaluationDaemon ? "evaluation" : validationDaemon ? "validation" : "gradient")
  : searchPath ? searchGame(searchPath) : spendingPath ? collectSpending(spendingPath) :
  searchTrainingPath ? trainFromSearch(searchTrainingPath) : initializers.length
    ? initializeNetwork(initializers[0]) : train()).catch(error => {
  console.error(error)
  process.exit(1)
})
