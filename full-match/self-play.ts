import { WandererType } from "../.full-upstream/app/types/enum/Wanderer"
import { Server, matchMaker } from "../.full-upstream/node_modules/colyseus"
import { WebSocketTransport } from "../.full-upstream/node_modules/@colyseus/ws-transport"
import { BattleResult, GamePhaseState, Rarity } from "../.full-upstream/app/types/enum/Game"
import { ItemComponents, SynergyGivenByItem } from "../.full-upstream/app/types/enum/Item"
import { PVEStages } from "../.full-upstream/app/models/pve-stages"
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
import type { Plan } from "./agent"
import { chooseSpending, intents, readSpendingBook, spendingState, type SpendingBook, type SpendingIntent } from "./spending-search"
import { anchorStages, anchorWeightTotal, loadTrainingAnchors, scoreAgainstTrainingAnchors } from "./training-anchors"
import type { Side } from "../types"
import { actionFeatures, observation, rankOptions, actorFor, applyLearnerGradient, blankLearner, boardObservation, expandCritic, expandEntityObservation, expandPolicyObservation, placementEstimate, placementFeatures, publicLobbyObservation, readLearner, reinforce, steeringFor, sumLearnerGradients, usesEntityObservation, usesExpandedCritic, usesExpandedObservation, type Decision, type Episode, type Learner, type Option, type PrepActor } from "./reinforcement"

type Entrant = { id: string; policy: Readonly<Policy>; learner?: Learner; foundation?: boolean; strategyWeight?: number; spendingMacros?: boolean; draftPolicy?: boolean; spendingBook?: SpendingBook; spendingLimit?: number; collect?: boolean; bestWithinKind?: boolean; targetTemperature?: number; kindTemperature?: number }
type Search = { seat: number; stage: number; phase: GamePhaseState; requireAction?: string; requiredActions?: string[]; option?: number; future?: number; learner: Learner; scriptedDraft?: boolean; draftAtCommand?: boolean; diagnostic?: "economy" | "field" | "items"; fieldingTarget?: "field" | "replace"; phaseAlignedFutures?: boolean }
type SearchCandidate = { index: number; kind: string; prior: number; action: Action; label: string; features?: readonly number[]; boardChange?: "field" | "replace" }
type SearchTrainingExample = {
  version: 1; checkpointHash: string; rootHash: string; stage: number;
  state: number[]; options: Option[]; placements: number[][]; criticInput?: number[]; baselineOption?: number;
}
type SpendingBranch = { seat: number; stage: number; future: number; intent: SpendingIntent; findLevel?: boolean }
type SpendingRoot = ReturnType<typeof spendingState> & { signature: string; stage: number }
type Match = { search?: Search; spendingBranch?: SpendingBranch; seed: number; seats: Entrant[]; workerGradient?: { trace: number; decisionTrace: number; balancePhases: boolean; earlyTerminalThrough?: number }; roundFeedback?: boolean; diagnostics?: boolean; anchorTraining?: boolean; captureFinals?: boolean; captureStages?: boolean; captureRounds?: boolean; captureCritic?: boolean; captureCriticFeatures?: boolean }
type BoardMetrics = {
  policy: string; level: number; gold: number; xp: number; life: number; field: number; stars: number;
  legendary: number; completedItems: number; fieldComponents: number; traitItems: number;
  unequipped: number; bench: number; tiers: number; deepTraits: number;
}
type FinalBoard = { policy: string; place: number; stage: number; side: Side }
type StageBoard = Pick<FinalBoard, "policy" | "side">
type PveRecord = { policy: string; outcome: BattleResult }
type OpponentRound = { stage: number; result: BattleResult }
type CriticForecast = { stage: number; expectedPlace: number; place: number; features?: number[]; lobbyFeatures?: number[] }
type Result = { seed: number; order: string[]; spending?: { root: SpendingRoot; place: number }; spendingChoices?: Record<SpendingIntent, number>; stages?: Record<number, BoardMetrics[]>; anchorScores?: { policy: string; score: number }[]; finalBoards?: FinalBoard[]; finalRule?: string | null; pveResults?: Record<number, PveRecord[]>; stageBoards?: Record<number, StageBoard[]>; opponentRounds?: OpponentRound[]; criticForecasts?: CriticForecast[]; episodes?: Episode[]; workerGradient?: WorkerGradient; nativeRL?: { prepActions: number; prepCutoffs: number }; search?: { signature: string; candidates: SearchCandidate[]; place: number; policyIndex?: number; successorPlace?: number } }
type ShardTelemetry = ReturnType<typeof rolloutTelemetry>
type WorkerGradient = {
  gradient: Learner; weight: number; decisions: number; episodes: number;
  meanReward: number; baselineLoss: number; telemetry: ShardTelemetry
}
type Reply = { type: "self-play-result"; result: Result } | { type: "self-play-result"; error: string }
const baseline: Entrant = { id: "baseline", policy: baselinePolicy }
const keys = Object.keys(policyBounds) as (keyof Policy)[]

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
  return () => {
    seed = (seed + 0x6d2b79f5) | 0
    let n = Math.imul(seed ^ seed >>> 15, 1 | seed)
    n ^= n + Math.imul(n ^ n >>> 7, 61 | n)
    return ((n ^ n >>> 14) >>> 0) / 4294967296
  }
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
    policies = new Map<string, Readonly<Policy>>()
    spendingBooks = new Map<string, { book: SpendingBook; remaining: number }>()
    spendingChoices: Record<SpendingIntent, number> = { craft: 0, bank: 0, level: 0, roll: 0 }
    spendingBranch?: SpendingBranch
    spendingSeat?: string
    spendingRoot?: SpendingRoot
    actors = new Map<string, PrepActor>()
    entityActors = new Set<string>()
    criticAudit = new Map<string, { learner: Learner; forecasts: Map<number, Omit<CriticForecast, "stage" | "place">>; captureFeatures: boolean }>()
    foundations = new Map<string, Readonly<Policy>>()
    macroPlayers = new Set<string>()
    draftPlayers = new Set<string>()
    recordDraft = new Map<string, (changed: boolean) => void>()
    strategyIntents = new Map<string, SpendingIntent>()
    recordStrategy = new Map<string, (index: number) => void>()
    prepActions = 0
    prepCutoffs = 0
    private fightActionsSeen = new Map<string, string>()
    private simulationTime = 0
    search?: Search
    searchSeat?: string
    draftBranchFailed = false
    searchRoot?: Omit<NonNullable<Result["search"]>, "place">

    protected scriptedOpponents() {
      return this.opponents().filter(player => !this.actors.has(player.id) || this.foundations.has(player.id))
    }

    private choose(player: ReturnType<SelfPlayRoom["opponents"]>[number], actions: Action[]) {
      const actor = this.actors.get(player.id)
      const state = observation(this, player)
      const probe = this.criticAudit.get(player.id)
      const stage = this.state.stageLevel
      if (probe && this.state.phase === GamePhaseState.PICK && [5, 9, 13, 17].includes(stage) &&
          !probe.forecasts.has(stage)) {
        const board = boardObservation(this, player)
        probe.forecasts.set(stage, {
          expectedPlace: placementEstimate(probe.learner, state, board),
          ...(probe.captureFeatures ? {
            features: placementFeatures(probe.learner, state, board),
            lobbyFeatures: publicLobbyObservation(this, player),
          } : {}),
        })
      }
      const options = actionFeatures(this, player, actions, this.entityActors.has(player.id))
      if (this.foundations.has(player.id)) for (const option of options) {
        if (option.kind === "advance") {
          option.bias = state[16] === 1 ? 6.8 : state[16] === -1 ? 5.5 : 4.1
        } else if (option.kind === "lock" || option.kind === "remove") option.bias = -2.5
        else if (option.kind === "move" || option.kind === "switch" || option.kind === "sell") option.bias = -1.5
      }
      const sampled = actor?.(state, options) ?? { index: 0 }
      const selected = sampled.steering
        ? townSteeringAction(this.state.avatars.get(player.id)!, sampled.steering)
        : actions[sampled.index]
      const config = this.search
      if (config?.diagnostic && config.option !== undefined && this.searchRoot &&
          this.searchSeat === player.id && this.searchRoot.successorPlace === undefined) {
        this.searchRoot.successorPlace = placementEstimate(config.learner, state, boardObservation(this, player))
      }
      if (!config || this.searchRoot || this.searchSeat !== player.id ||
          this.state.stageLevel !== config.stage || this.state.phase !== config.phase ||
          config.requireAction && !actions.some(action => action.type === config.requireAction) ||
          config.requiredActions?.some(kind => !actions.some(action => action.type === kind))) return selected
      const extra = usesExpandedObservation(config.learner) || usesExpandedCritic(config.learner)
        ? boardObservation(this, player) : undefined
      const candidates = rankOptions(config.learner, state, options, extra).map(rank => {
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
      if (config.option === undefined) return selected
      if (!actions[config.option]) throw new Error("Search action is no longer legal")
      if (config.phaseAlignedFutures) {
        const key = () => this.state.stageLevel * 3 + this.state.phase
        const streams = new Map([[key(), seeded(config.future!)]])
        Math.random = () => {
          const phaseKey = key()
          const stream = streams.get(phaseKey) ?? seeded(config.future! ^ Math.imul(phaseKey + 1, 0x9e3779b1))
          streams.set(phaseKey, stream)
          return stream()
        }
      } else {
        Math.random = seeded(config.future!)
      }
      if (actions[config.option].type === "steer") {
        return townSteeringAction(this.state.avatars.get(player.id)!, steeringFor(config.learner, state, options, config.option, extra))
      }
      return actions[config.option]
    }

    pickChoice(playerId: string, choiceId: string, choiceIndex: number, bypassLackOfSpace = false) {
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
            const options = actionFeatures(this, player, legal, this.entityActors.has(player.id))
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

    prepareOpponent(player: Player, plan: Plan) {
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
      if (!policy) return super.prepareOpponent(player, plan, this.strategyIntents.get(player.id))
      const state = spendingState(this, player)
      const intent = policy.remaining > 0 ? chooseSpending(policy.book, state) : "craft"
      if (intent !== "craft") policy.remaining--
      if (state.eligible) this.spendingChoices[intent]++
      return super.prepareOpponent(player, plan, intent)
    }

    prepareOpponents() {
      for (const player of this.opponents()) {
        const base = this.foundations.get(player.id)
        if (!base) continue
        const macros = this.macroPlayers.has(player.id) ? spendingOptions(this, player) : []
        const options = strategyOptions.concat(macros.map(macro => macro.option))
        const choice = this.actors.get(player.id)!(observation(this, player), options)
        const macro = macros[choice.index - strategyOptions.length]
        this.recordStrategy.get(player.id)?.(macro?.index ?? choice.index)
        this.strategyIntents.set(player.id, macro?.intent ?? "craft")
        this.policies.set(player.id, { ...base, ...(macro ? {} : strategyVariants[choice.index].patch) })
      }
      super.prepareOpponents()
      this.playBoardActions(32)
    }

    useSimulationClock() {
      this.simulationTime = this.clock.currentTime
      Object.assign(this.clock, { now: () => this.simulationTime })
    }

    protected advanceSimulationClock(dt: number) {
      this.simulationTime += dt
      this.clock.tick()
    }

    private timedOptions(player: ReturnType<SelfPlayRoom["opponents"]>[number]) {
      return JSON.stringify([player.money, [...player.items], player.choices[0]?.id,
        [...player.wanderers].filter(([, wanderer]) =>
          wanderer.type === WandererType.CATCHABLE || wanderer.type === WandererType.OUTLAW).map(([id]) => id)])
    }

    resolvePreparationTimers() {
      if (!this.actors.size) return
      this.tick(0)
      while (this.state.time > 0) {
        const delay = Math.max(1, Math.min(...this.clock.delayed
          .filter(timer => timer.active && !timer.paused).map(timer => timer.time - timer.elapsedTime)))
        if (delay >= this.state.time) break
        const seats = this.opponents().filter(player => this.actors.has(player.id))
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
      const changed = this.opponents().filter(player => this.actors.has(player.id) &&
        this.fightActionsSeen.get(player.id) !== this.state.stageLevel + "/" + this.timedOptions(player))
      if (!changed.length) return
      this.playBoardActions(16, changed)
      for (const player of changed) this.fightActionsSeen.set(player.id, this.state.stageLevel + "/" + this.timedOptions(player))
    }

    private playBoardActions(maxActions: number, seats = this.opponents().filter(player => this.actors.has(player.id))) {
      let choosing = seats
      // Interleave individual actions so seats compete for the same live shop pool.
      for (let turn = 0; choosing.length && turn < maxActions; turn++) {
        choosing = choosing.filter(player => {
          const actions = this.legalActions(player)
          if (!actions.length) return false
          const action = this.choose(player, actions)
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
        if (!this.actors.has(player.id)) continue
        const options = this.legalActions(player)
        if (!options.length) continue
        const action = this.choose(player, options)
        if (action.type === "town") this.moveToTownTarget(player.id, action.x!, action.y!)
        else if (action.type !== "advance") this.performBoardAction(player, action)
      }
    }
    opponents() { return [...this.state.players.values()].filter(player => player.alive) }
    opponentPolicy(player: { id: string }) { return this.policies.get(player.id) ?? baselinePolicy }
  }

  const server = new Server({ transport: new WebSocketTransport(), greet: false })
  server.define("self-play", SelfPlayRoom)
  await server.listen(0, "127.0.0.1")
  let trainingAnchors: Side[] | undefined
  const nativeRandom = Math.random
  const nativeTimeout = globalThis.setTimeout
  async function play(match: Match): Promise<Result> {
    Math.random = seeded(match.seed)
    let room: SelfPlayRoom | undefined
    try {
      const { roomId } = await matchMaker.createRoom("self-play", { key: crypto.randomUUID(), agents: false, headless: true })
      room = activeRooms.get(roomId)! as SelfPlayRoom
      room.setSimulationInterval()
      const seats = [...room.state.players.values()]
      room.spendingBranch = match.spendingBranch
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
      const opponentRounds: OpponentRound[] = []
      for (const player of challengerSeats) historyLength.set(player.id, player.history.length)
      seats.forEach((player, index) => {
        room!.plans.set(player.id, initial[index])
        const entrant = match.seats[index]
        room!.policies.set(player.id, entrant.policy)
        if (entrant.spendingBook) room!.spendingBooks.set(player.id, {
          book: entrant.spendingBook, remaining: entrant.spendingLimit ?? Infinity
        })
        if (entrant.learner) {
          if (match.captureCritic && entrant.id === "challenger") {
            room!.criticAudit.set(player.id, { learner: entrant.learner, forecasts: new Map(), captureFeatures: !!match.captureCriticFeatures })
          }
          if (usesEntityObservation(entrant.learner)) room!.entityActors.add(player.id)
          if (entrant.foundation) room!.foundations.set(player.id, entrant.policy)
          if (entrant.spendingMacros) room!.macroPlayers.add(player.id)
          if (entrant.draftPolicy) room!.draftPlayers.add(player.id)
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
          const random = seeded(match.seed ^ Math.imul(index + 1, 132127))
          room!.actors.set(player.id, actorFor(entrant.learner, random, decisions,
            () => room!.state.stageLevel, entrant.bestWithinKind, entrant.targetTemperature,
            usesExpandedObservation(entrant.learner) || decisions && usesExpandedCritic(entrant.learner)
              ? () => boardObservation(room!, player) : undefined, entrant.kindTemperature))
        }
      })
      room.useSimulationClock()
      // Native callbacks for wanderers, reward items, and transformations must follow game time.
      globalThis.setTimeout = ((callback: (...args: unknown[]) => void, delay?: number, ...args: unknown[]) =>
        room!.clock.setTimeout(callback, delay ?? 0, ...args)) as unknown as typeof setTimeout
      const stages: Record<number, BoardMetrics[]> = {}
      const anchorScores = new Map<number, number[]>()
      const finals = new Map<string, { stage: number; side: Side }>()
      let lastCapturedPrep = -1
      const pveResults: Record<number, PveRecord[]> = {}
      const stageBoards: Record<number, StageBoard[]> = {}
      if (match.anchorTraining) trainingAnchors ??= loadTrainingAnchors()
      const sampleAnchors = (stage: number) => {
        anchorScores.set(stage, seats.map(player => player.alive
          ? scoreAgainstTrainingAnchors(trainingAnchors!, captureSide(player), stage, match.seed, room!.state.specialGameRule || null)
          : 0))
      }
      for (let tick = 0; tick < 24_000 && !room.state.gameFinished; tick++) {
        const { phase, stageLevel } = room.state
        if (match.diagnostics && phase === GamePhaseState.PICK && [16, 20, 24, 28].includes(stageLevel) && !stages[stageLevel]) {
          room.tick(0)
          stages[stageLevel] = seats.flatMap((player, index) => {
            if (!player.alive) return []
            const active = [...player.board.values()].filter(unit => unit.positionY > 0)
            const items = active.flatMap(unit => [...unit.items])
            const traitDepths = [...player.synergies].map(([trait, count]) =>
              (SynergyTiersThresholds[trait] ?? []).filter(threshold => count >= threshold).length)
            return [{
              policy: match.seats[index].id, life: player.life, level: player.experienceManager.level,
              xp: player.experienceManager.experience, gold: player.money, field: active.length,
              stars: active.reduce((total, unit) => total + unit.stars, 0),
              legendary: active.filter(unit => unit.rarity === Rarity.LEGENDARY).length,
              completedItems: items.filter(item => !ItemComponents.includes(item)).length,
              fieldComponents: items.filter(item => ItemComponents.includes(item)).length,
              traitItems: items.filter(item => Object.hasOwn(SynergyGivenByItem, item)).length,
              unequipped: player.items.length, bench: player.board.size - active.length,
              tiers: traitDepths.reduce((total, depth) => total + depth, 0),
              deepTraits: traitDepths.filter(depth => depth >= 3).length
            }]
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
        if (match.captureFinals && phase === GamePhaseState.PICK && stageLevel !== lastCapturedPrep) {
          lastCapturedPrep = stageLevel
          room.tick(0)
          for (const player of seats) if (player.alive) {
            finals.set(player.id, { stage: stageLevel, side: captureSide(player) })
          }
        }
        if (phase === GamePhaseState.PICK) room.resolvePreparationTimers()
        if (phase === GamePhaseState.FIGHT && !room.state.simulationPaused) room.playFightActions()
        if (phase === GamePhaseState.TOWN) room.townTicks = 2500
        else room.advance()
        const pveParticipants = match.diagnostics && phase === GamePhaseState.FIGHT &&
          PVEStages[stageLevel] && !pveResults[stageLevel] ? seats.map(seat => seat.alive) : undefined
        room.tick(16)
        await Promise.resolve()
        if (match.roundFeedback && phase === GamePhaseState.FIGHT) {
          for (const player of seats) {
            const rounds = roundHistory.get(player.id)
            if (!rounds || player.history.length === historyLength.get(player.id)) continue
            historyLength.set(player.id, player.history.length)
            const latest = player.history.at(-1)
            if (latest && latest.id !== "pve") {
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
      if (!room.state.gameFinished) throw new Error("Game did not complete at seed " + match.seed)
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
      const search = room.searchRoot ? { ...room.searchRoot, place: seats[match.search!.seat].rank } : undefined
      const spending = room.spendingRoot && match.spendingBranch
        ? { root: room.spendingRoot, place: seats[match.spendingBranch.seat].rank } : undefined
      return { seed: match.seed, ...(spending ? { spending } : {}), ...(room.spendingBooks.size ? { spendingChoices: room.spendingChoices } : {}), ...(search ? { search } : {}), order: order.map(player => player.id), ...(match.diagnostics ? { stages, pveResults } : {}),
        ...(room.actors.size ? { nativeRL: { prepActions: room.prepActions, prepCutoffs: room.prepCutoffs } } : {}),
        ...(records.size ? { episodes: seats.flatMap(player => {
          const decisions = records.get(player.id)
          const rounds = roundHistory.get(player.id)
          return decisions ? [{ place: player.rank, decisions, ...(rounds ? { rounds } : {}) }] : []
        }) } : {}),
        ...(match.captureStages ? { stageBoards } : {}),
        ...(match.captureRounds ? { opponentRounds } : {}),
        ...(match.captureCritic ? { criticForecasts: seats.flatMap(player =>
          [...(room!.criticAudit.get(player.id)?.forecasts ?? [])].map(([stage, forecast]) => ({
            stage, ...forecast, place: player.rank,
          }))) } : {}),
        ...(match.captureFinals ? { finalBoards, finalRule: room.state.specialGameRule || null } : {}),
        ...(match.anchorTraining ? { anchorScores: match.seats.map(({ id }, index) => ({
          policy: id, score: anchorStages.reduce((sum, { stage, weight }) =>
            sum + weight * anchorScores.get(stage)![index], 0) / anchorWeightTotal
        })) } : {}) }
    } finally {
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
    const { trace, decisionTrace, balancePhases, earlyTerminalThrough } = match.workerGradient
    const report = reinforce(learner, episodes, .18, 1, trace, balancePhases, true, 0, 0, decisionTrace, earlyTerminalThrough)
    const { gradient, weight } = report.gradientBatch!
    const workerGradient: WorkerGradient = {
      gradient, weight, decisions: report.decisions, episodes: report.episodes,
      meanReward: report.meanReward, baselineLoss: report.baselineLoss, telemetry: rolloutTelemetry(episodes)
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
        error => reply({ type: "self-play-result", error: String(error) }))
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
          const finish = (result: Result, match: Match): Result => {
    if (!match.workerGradient) return result
    const learner = match.seats.find(seat => seat.collect)?.learner
    const episodes = result.episodes
    if (!learner || !episodes?.length) throw new Error("Missing worker rollout data.")
    const { trace, decisionTrace, balancePhases } = match.workerGradient
    const report = reinforce(learner, episodes, .18, 1, trace, balancePhases, true, 0, 0, decisionTrace)
    const { gradient, weight } = report.gradientBatch!
    const workerGradient: WorkerGradient = {
      gradient, weight, decisions: report.decisions, episodes: report.episodes,
      meanReward: report.meanReward, baselineLoss: report.baselineLoss, telemetry: rolloutTelemetry(episodes)
    }
    return { ...result, episodes: undefined, workerGradient }
  }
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

function argument(name: string, fallback: string) {
  return process.argv.find(arg => arg.startsWith("--" + name + "="))?.slice(name.length + 3) ?? fallback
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
  const fieldingTarget = argument("search-fielding-target", "")
  const frozenPath = argument("search-frozen", "")
  const scriptedPath = argument("search-scripted", "")
  if (diagnostic && (!["economy", "field", "items"].includes(diagnostic) || trainingExample ||
      draftPolicy || phaseName !== "pick" || actions < 5)) {
    throw new Error("Decision diagnostics require five direct preparation alternatives and held-out evaluation.")
  }
  if (phaseAlignedFutures && (!diagnostic || trainingExample || pairedPreferenceExample)) {
    throw new Error("Phase-aligned futures are only available in decision diagnostics.")
  }
  if (fieldingTarget && (diagnostic !== "field" || fieldingTarget !== "field" && fieldingTarget !== "replace") ||
      (frozenPath || scriptedPath) && (!diagnostic || !frozenPath || !scriptedPath)) {
    throw new Error("Fielding targets and the mixed opponent lobby are only available for decision diagnostics.")
  }
  if ((trainingExample || pairedPreferenceExample) && (draftPolicy || phaseName !== "pick" || !argument("output", ""))) {
    throw new Error("Search training examples require a direct preparation policy and an output folder.")
  }
  if (pairedPreferenceExample && (!diagnostic || actionIndices.length)) {
    throw new Error("Preference examples require diagnostic branches that include the sampled policy action.")
  }
  if (draftAtCommand && !draftPolicy) throw new Error("Command-timed draft search requires a scripted draft policy.")
  const config: Search = {
    learner, seat, stage, scriptedDraft: !!draftPolicy, draftAtCommand, phase: phases[phaseName],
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
    const frozen = { id: "frozen", policy: baselinePolicy, learner: readLearner(frozenPath), bestWithinKind: true }
    const opponents = shuffle([frozen, frozen, frozen, scripted, scripted, scripted, scripted], seeded(seed ^ 0x5e6d))
    for (let index = 0; index < seats.length; index++) if (index !== seat) seats[index] = opponents.pop()!
  }
  const pool = new Pool(workers)
  try {
    const [discovery] = await pool.run([{ seed, seats, search: config }], "Discovered search root")
    const root = discovery.search
    if (!root) throw new Error("The search seat did not reach that decision in this game.")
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
    const selected = actionIndices.length ? actionIndices.map(index => {
      const choice = root.candidates.find(candidate => candidate.index === index)
      if (!choice) throw new Error("Search action index was not legal at the root: " + index)
      return choice
    }) : [...preferred, ...root.candidates.filter(candidate => !preferred.includes(candidate))].slice(0, actions)
    const rootHash = createHash("sha256").update(root.signature).digest("hex")
    const futureSeeds = Array.from({ length: futures }, (_, i) => (seed + 873211 * (futureOffset + i + 1)) | 0)
    const scores = selected.map(candidate => ({ ...candidate, placements: [] as number[],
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
      const options = scores.map(({ index }) => legal[index])
      // Match the full policy's action-kind prior after conditioning on the evaluated branches.
      const conditioned = options.map(option => {
        const admissible = options.filter(other => other.kind === option.kind).length
        const total = legal.filter(other => other.kind === option.kind).length
        return { ...option, bias: (option.bias ?? 0) + Math.log(admissible / total) }
      })
      const example: SearchTrainingExample = {
        version: 1, checkpointHash: createHash("sha256").update(JSON.stringify(learner)).digest("hex"), rootHash,
        stage, state, options: conditioned, placements: scores.map(score => score.placements), criticInput,
        ...(pairedPreferenceExample ? { baselineOption: scores.findIndex(score => score.index === root.policyIndex) } : {})
      }
      await writeFile(join(output, "rl-search-training.json"), JSON.stringify(example) + "\n")
    }
    const ranked = scores.map(candidate => ({
      ...candidate, placementCounts: Array.from({ length: 8 }, (_, i) => candidate.placements.filter(place => place === i + 1).length),
      meanPlace: candidate.placements.reduce((sum, place) => sum + place, 0) / futures
    })).sort((left, right) => left.meanPlace - right.meanPlace || right.prior - left.prior)
    const summary = { seed, seat, stage, phase: phaseName, rootHash, draftAtCommand, rankedTargets, legalActions: root.candidates.length,
      futuresPerAction: futures, futureSeeds, best: ranked[0], alternatives: ranked.slice(1),
      ...(diagnostic ? { diagnostic, policyIndex: root.policyIndex,
        ...(config.fieldingTarget ? { fieldingTarget: config.fieldingTarget } : {}),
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

function rolloutTelemetry(episodes: Episode[]) {
  const actionCounts: Record<string, number> = {}
  const phaseCounts = { town: 0, fight: 0, prep: 0 }
  for (const { decisions } of episodes) for (const { state, options, chosen, strategy, draft } of decisions) {
    const action = draft ? "draft-" + draft : strategy === undefined ? options[chosen].kind : "strategy-" + strategy
    actionCounts[action] = (actionCounts[action] ?? 0) + 1
    phaseCounts[state[16] === 1 ? "town" : state[16] === -1 ? "fight" : "prep"]++
  }
  return { actionCounts, phaseCounts }
}

function combineWorkerUpdates(model: Learner, parts: WorkerGradient[], rate: number) {
  if (!parts.length) throw new Error("No worker gradients.")
  const gradient = sumLearnerGradients(parts.map(part => part.gradient))
  const weight = parts.reduce((total, part) => total + part.weight, 0)
  const episodes = parts.reduce((total, part) => total + part.episodes, 0)
  return {
    model: applyLearnerGradient(model, gradient, rate / weight),
    gradientBatch: { gradient, weight },
    decisions: parts.reduce((total, part) => total + part.decisions, 0),
    effectiveDecisions: Math.round(weight),
    episodes,
    meanReward: parts.reduce((total, part) => total + part.meanReward * part.episodes, 0) / episodes,
    baselineLoss: parts.reduce((total, part) => total + part.baselineLoss * part.weight, 0) / weight,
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
  if (controlBestWithinKind && (!rlControl || !fullActions)) {
    throw new Error("Best-within-kind control requires a full-action opponent checkpoint.")
  }
  const nativeBase = foundationPath ? readPolicy(foundationPath) : baselinePolicy
  const rival: Entrant = rlControl ? {
    id: "incumbent", policy: controlFoundation ? nativeBase : baselinePolicy, foundation: controlFoundation,
    bestWithinKind: controlBestWithinKind, learner: rlControl === "blank" ? blankLearner() : readLearner(rlControl)
  } : opponent ? { id: "incumbent", policy: readPolicy(opponent) } : baseline
  const endgame = process.argv.includes("--endgame")
  const late = process.argv.includes("--late")
  const frontier = process.argv.includes("--frontier")
  const refinement = late && frontier && !!inherited && process.argv.includes("--refine")
  const diagnostics = process.argv.includes("--diagnostics")
  const captureFinals = process.argv.includes("--capture-finals")
  const captureStages = process.argv.includes("--capture-stages")
  const captureRounds = process.argv.includes("--capture-opponent-rounds")
  const captureCriticFeatures = process.argv.includes("--capture-critic-features")
  const captureCritic = captureCriticFeatures || process.argv.includes("--capture-critic")
  const anchorPressure = Number(argument("anchor-pressure", "0"))
  const reinforcement = process.argv.includes("--rl")
  const targetTemperature = Number(argument("rl-target-temperature", "1"))
  if (!Number.isFinite(targetTemperature) || targetTemperature < .1 || targetTemperature > 1 ||
      targetTemperature !== 1 && (!reinforcement || !fullActions)) {
    throw new Error("A target temperature from 0.1 to 1 requires direct native RL.")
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
  const decisionTrace = Number(argument("rl-decision-trace", "1"))
  const earlyTerminalThrough = Number(argument("rl-early-terminal-through", "0"))
  if (!Number.isFinite(decisionTrace) || decisionTrace < 0 || decisionTrace > 1 ||
      decisionTrace !== 1 && (!reinforcement || !fullActions || trace !== 1)) {
    throw new Error("Action-level credit assignment requires direct native RL and a stage trace of 1.")
  }
  if (!Number.isSafeInteger(earlyTerminalThrough) || earlyTerminalThrough < 0 || earlyTerminalThrough > 40 ||
      earlyTerminalThrough && decisionTrace === 1) {
    throw new Error("Early terminal targets require an action-level credit trace.")
  }
  const balancePhases = process.argv.includes("--rl-balance-phases")
  const gradientOnly = process.argv.includes("--rl-gradient-only")
  const workerGradients = process.argv.includes("--rl-worker-gradients")
  if (workerGradients && (!gradientOnly || !fullActions)) {
    throw new Error("Worker gradients require direct synchronized RL training.")
  }
  const targetKl = Number(argument("rl-target-kl", "0"))
  const roundFeedback = Number(argument("rl-round-feedback", "0"))
  if (!Number.isFinite(roundFeedback) || roundFeedback < 0 || roundFeedback > .5 ||
      roundFeedback && (!reinforcement || !fullActions || trace !== 1 || decisionTrace !== 1 || workerGradients)) {
    throw new Error("Round feedback requires direct native RL, a placement trace of 1, and a weight up to 0.5.")
  }
  if (!Number.isFinite(targetKl) || targetKl < 0 || targetKl > 0.2 || targetKl && (!reinforcement || gradientOnly)) {
    throw new Error("A positive KL target requires local RL training and must be at most 0.2.")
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
  const sparringBestWithinKind = process.argv.includes("--rl-sparring-best-within-kind")
  const rlEvaluation = argument("rl-eval", "")
  const bestWithinKind = process.argv.includes("--rl-eval-best-within-kind")
  const kindTemperature = Number(argument("rl-eval-kind-temperature", "1"))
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
  if (rlControl && !rlEvaluation) throw new Error("--rl-control requires --rl-eval.")
  if (rlControl && opponent) throw new Error("Choose one evaluation control.")
  if ((resume || sparringPath) && !reinforcement) throw new Error("RL checkpoints and sparring require --rl.")
  if (![2, 3].includes(scriptedSeats) || scriptedSeats !== 2 &&
      (!reinforcement || !fullActions || !opponent || !!rlControl || !sparringPath)) {
    throw new Error("Changing the scripted seat count requires full-action RL with both scripted and frozen opponents.")
  }
  if (sparringBestWithinKind && (!reinforcement || !fullActions || !sparringPath)) {
    throw new Error("Best-within-kind sparring requires a full-action RL run and an opponent checkpoint.")
  }
  if (reinforcement && rlEvaluation) throw new Error("Choose training or standalone checkpoint evaluation.")
  let fixed: Entrant | undefined = candidate ? { id: "challenger", policy: readPolicy(candidate), spendingBook: spendingBook ? readSpendingBook(spendingBook) : undefined, spendingLimit: spendingLimit || undefined } :
    rlEvaluation ? { id: "challenger", policy: nativeBase, foundation: !!foundationPath, spendingMacros, draftPolicy,
      bestWithinKind, ...(kindTemperature !== 1 ? { kindTemperature } : {}),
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
          learner: model, collect: true, strategyWeight, spendingMacros, draftPolicy, targetTemperature }
        const opponent: Entrant = { id: "frozen", policy: nativeBase, foundation: !!foundationPath,
          spendingMacros: !sparring && spendingMacros, bestWithinKind: sparringBestWithinKind,
          learner: sparring ?? (frozen.length ? frozen[Math.floor(update / 2) % frozen.length] : undefined) }
        const jobs = Array.from({ length: games }, (_, index) => {
          const matchSeed = seed + update * games + index
          const seats = Array.from({ length: 8 }, (_, seat) => {
            if (fullActions && seat >= 8 - scriptedSeats && rival.id === "incumbent") return rival
            if (foundationPath && seat >= 6) return { id: "craft", policy: nativeBase }
            if (opponent.learner && seat >= (foundationPath ? (sparring ? 4 : 5) : fullActions ? 4 : 6)) return opponent
            return current
          })
          return { seed: matchSeed, captureFinals, roundFeedback: roundFeedback > 0,
            ...(workerGradients ? { workerGradient: { trace, decisionTrace, balancePhases, earlyTerminalThrough } } : {}),
            seats: shuffle(seats, seeded(matchSeed ^ 0x72d5)) }
        })
        const matches = await pool.run(jobs, "RL self-play update " + (model.updates + 1))
        if (captureFinals) {
          const boards = matches.map(({ seed, finalBoards }) => ({ seed, finalBoards }))
          await writeFile(join(output, "training-boards.tmp"), JSON.stringify({ update: model.updates + 1, matches: boards }) + "\n")
          await rename(join(output, "training-boards.tmp"), join(output, "training-boards.json"))
        }
        const episodes = matches.flatMap(match => match.episodes ?? [])
        const prior = model
        const workerParts = workerGradients ? matches.map(match => {
          if (!match.workerGradient) throw new Error("A worker did not report its gradient.")
          return match.workerGradient
        }) : []
        const { model: trained, gradientBatch, ...report } = workerGradients
          ? combineWorkerUpdates(prior, workerParts, learningRate)
          : reinforce(prior, episodes, learningRate, epochs, trace, balancePhases, gradientOnly, targetKl, roundFeedback, decisionTrace, earlyTerminalThrough)
        if (gradientBatch) {
          const baseHash = createHash("sha256").update(JSON.stringify(prior)).digest("hex")
          await writeFile(join(output, "rl-gradient.json"), JSON.stringify({
            baseHash, baseUpdates: prior.updates, seed, games: matches.length, trace, balancePhases,
            foundation: !!foundationPath, policy: nativeBase, strategyWeight, sparringHash, sparringBestWithinKind,
            scriptedOpponentHash, ...(scriptedSeats !== 2 ? { scriptedSeats } : {}), targetTemperature, decisionTrace,
            ...(earlyTerminalThrough ? { earlyTerminalThrough } : {}),
            spendingMacros, draftPolicy, fullActions, roundFeedback, ...gradientBatch
          }) + "\n")
        }
        model = trained
        frozen.push(prior)
        const { actionCounts, phaseCounts } = rolloutTelemetry(episodes)
        for (const { telemetry } of workerParts) {
          for (const [action, count] of Object.entries(telemetry.actionCounts)) actionCounts[action] = (actionCounts[action] ?? 0) + count
          phaseCounts.town += telemetry.phaseCounts.town
          phaseCounts.fight += telemetry.phaseCounts.fight
          phaseCounts.prep += telemetry.phaseCounts.prep
        }
        let frozenTrials = 0
        let frozenWins = 0
        if (fullActions && opponent.learner) for (const match of matches) {
          for (const [index, id] of match.order.entries()) if (id === "learner") {
            frozenTrials += match.order.filter(other => other === "frozen").length
            frozenWins += match.order.slice(index + 1).filter(other => other === "frozen").length
          }
        }
        const observedRounds = roundFeedback ? episodes.flatMap(episode => episode.rounds ?? []) : []
        const feedbackDecisions = roundFeedback ? episodes.reduce((total, episode) => {
          const stages = new Set(episode.rounds?.map(([stage]) => stage))
          return total + episode.decisions.filter(decision => decision.state[16] === 0 &&
            decision.stage !== undefined && stages.has(decision.stage)).length
        }, 0) : 0
        const stats = { update: model.updates, lobbies: matches.length, ...report, actionCounts, phaseCounts,
          ...(frozenTrials ? { frozenScore: frozenWins / frozenTrials, frozenTrials } : {}),
          ...(scriptedOpponentHash ? { scriptedOpponentHash, scriptedSeats } : {}),
          ...(roundFeedback ? { roundFeedback, feedbackDecisions, pvpRounds: observedRounds.length,
            pvpWins: observedRounds.filter(([, reward]) => reward === 1).length } : {}),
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
      fixed = { id: "challenger", policy: nativeBase, foundation: !!foundationPath, spendingMacros, draftPolicy, learner: model }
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
      const matchSeed = seed + 1_000_000 + Math.floor(i / 2)
      const group = shuffle([true, true, true, true, false, false, false, false], seeded(matchSeed ^ 0x5623))
      return { seed: matchSeed, diagnostics, captureFinals, captureStages, captureRounds, captureCritic, captureCriticFeatures,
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
    await writeFile(join(output, "validation.json"), JSON.stringify({ promoted, champion, validation, spendingInterval }, null, 2) + "\n")
    if (!reinforcement && !rlEvaluation && !spendingBook) {
      await writeFile(join(output, "champion.json"), JSON.stringify(champion.policy, null, 2) + "\n")
      await writeFile(join(output, "challenger.json"), JSON.stringify(best.contender.policy, null, 2) + "\n")
    }
  } finally { if (!retainedPool) pool.close() }
}

async function serveNativeShards(path: string, workers: number) {
  if (!path || !Number.isSafeInteger(workers) || workers < 1 || workers > 24) {
    throw new Error("A retained shard daemon requires a local socket and valid worker count.")
  }
  const pool = new Pool(workers)
  const base = process.argv.slice(0, 2)
  let busy = false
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
            !["--rl", "--rl-full-actions", "--rl-gradient-only", "--rl-worker-gradients",
              "--generations=1", "--workers=" + workers].every(flag => args.includes(flag))) {
          throw new Error("The retained worker accepts native gradient shards only.")
        }
        const previous = process.argv
        busy = true
        try {
          process.argv = base.concat(args)
          const start = performance.now()
          await train(pool)
          socket.end(JSON.stringify({ success: true, elapsedMs: Math.round(performance.now() - start) }))
        } finally {
          process.argv = previous
          busy = false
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
  if (!output || !files.length || !Number.isFinite(rate) || rate <= 0 || rate > 2 ||
      !Number.isFinite(targetKl) || targetKl <= 0 || targetKl > .2) {
    throw new Error("Search learning requires sampled roots, an output folder, and a valid learning rate and KL bound.")
  }
  const modelHash = createHash("sha256").update(JSON.stringify(model)).digest("hex")
  const roots = new Set<string>()
  const episodes: Episode[] = []
  const preferenceExamples: SearchTrainingExample[] = []
  let futures = 0
  for (const file of files) {
    const example = JSON.parse(await readFile(file, "utf8")) as SearchTrainingExample
    if (example.version !== 1 || example.checkpointHash !== modelHash || !/^[a-f0-9]{64}$/.test(example.rootHash) ||
        roots.has(example.rootHash) || !Array.isArray(example.options) || example.options.length < 2 ||
        example.placements.length !== example.options.length || example.placements.some(places =>
          places.length < 2 || places.length !== example.placements[0].length ||
          places.some(place => !Number.isInteger(place) || place < 1 || place > 8))) {
      throw new Error("Invalid or repeated matched search sample: " + file)
    }
    roots.add(example.rootHash)
    const priors = new Map(rankOptions(model, example.state, example.options, example.criticInput).map(row => [row.index, row.prior]))
    const estimates = example.placements.map(places => places.reduce((sum, place) => sum + place, 0) / places.length)
    futures += example.placements.reduce((sum, places) => sum + places.length, 0)
    if (pairedPreferences) {
      const baseline = example.baselineOption
      if (baseline === undefined || !Number.isInteger(baseline) || !example.placements[baseline]) {
        throw new Error("Preference samples need the policy's actual action among the paired alternatives.")
      }
      const reference = example.placements[baseline]
      const masses = example.placements.map((places, index) => {
        const gains = places.map((place, future) => reference[future] - place)
        const mean = estimates[baseline] - estimates[index]
        const estimatorVariance = gains.reduce((sum, gain) => sum + (gain - mean) ** 2, 0) /
          (gains.length * (gains.length - 1))
        return priors.get(index)! * Math.exp(mean / Math.sqrt(.25 + estimatorVariance))
      })
      const total = masses.reduce((sum, mass) => sum + mass, 0)
      episodes.push({ place: estimates[baseline], decisions: [{
        state: example.state, options: example.options, chosen: baseline, stage: example.stage,
        criticInput: example.criticInput, actorTarget: masses.map(mass => mass / total),
      }] })
      preferenceExamples.push(example)
      continue
    }
    for (const [index, place] of estimates.entries()) {
      episodes.push({ place, decisions: [{
        state: example.state, options: example.options, chosen: index, stage: example.stage, criticInput: example.criticInput,
        // Each root contributes one conditional expected-placement gradient.
        actorWeight: priors.get(index)!,
      }] })
    }
  }
  if (!pairedPreferences) {
    const normalization = episodes.length / roots.size
    for (const { decisions: [decision] } of episodes) {
      decision.actorWeight = decision.actorWeight! * normalization
    }
  }
  const result = reinforce(model, episodes, rate, 1, 1, false, false, targetKl)
  if (!("policyKl" in result)) throw new Error("Search training did not measure its policy update.")
  const { model: trained, policyKl, actorStepScale } = result
  await mkdir(output, { recursive: true })
  if (pairedPreferences && preferenceExamples.length >= 9) {
    const heldOut = preferenceExamples.map((example, index) => ({ example, index, fold: Math.floor(index / 3) % 3 }))
    const foldResults = [0, 1, 2].flatMap(fold => {
      const fitted = reinforce(model, heldOut.filter(root => root.fold !== fold).map(root => episodes[root.index]),
        rate, 1, 1, false, false, targetKl).model
      return heldOut.filter(root => root.fold === fold).map(({ example }) => {
        const scores = (learner: Learner) => rankOptions(learner, example.state, example.options, example.criticInput)
        const current = new Map(scores(model).map(row => [row.index, row.prior]))
        const candidate = scores(fitted)
        const gains = example.placements[0].map((_, future) => candidate.reduce((total, row) =>
          total + (current.get(row.index)! - row.prior) * example.placements[row.index][future], 0))
        return { rootHash: example.rootHash, fold, gain: gains.reduce((a, b) => a + b, 0) / gains.length }
      })
    })
    const random = seeded(612949)
    const summarizeGains = (gains: number[]) => {
      const means = Array.from({ length: 8000 }, () => gains.reduce(total =>
        total + gains[Math.floor(random() * gains.length)], 0) / gains.length).sort((a, b) => a - b)
      return { meanPlacementGain: gains.reduce((sum, gain) => sum + gain, 0) / gains.length,
        interval95: [means[200], means[7800]] }
    }
    const estimateHoldout = preferenceExamples.map(example => {
      const middle = Math.floor(example.placements[0].length / 2)
      const halves = example.placements.map(places => [places.slice(0, middle), places.slice(middle)] as const)
      const best = [0, 1].map(side => halves.reduce((winner, row, index) =>
        row[side].reduce((a, b) => a + b, 0) < halves[winner][side].reduce((a, b) => a + b, 0)
          ? index : winner, example.baselineOption!))
      const reference = halves[example.baselineOption!]
      const gain = best.reduce((sum, index, side) => {
        const test = 1 - side
        return sum + reference[test].reduce((total, place, future) => total + place - halves[index][test][future], 0) /
          reference[test].length / 2
      }, 0)
      return { gain, agree: best[0] === best[1] }
    })
    const audit = { roots: foldResults.length, folds: 3, ...summarizeGains(foldResults.map(root => root.gain)),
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
    ...(pairedPreferences ? { objective: "paired placement preferences" } : {})
  }))
}

const searchPath = argument("rl-search", "")
const spendingPath = argument("spending-search", "")
const searchTrainingPath = argument("rl-train-search", "")
const criticCheckpoint = argument("initialize-critic", "")
const actorCheckpoint = argument("initialize-actor", "")
const entityCheckpoint = argument("initialize-entities", "")
async function initializeNetwork(path: string) {
  const output = argument("output", "")
  if (!output || [criticCheckpoint, actorCheckpoint, entityCheckpoint].some(input => input && input !== path)) {
    throw new Error("Network setup requires one starting checkpoint and an output folder.")
  }
  let learner = readLearner(path)
  if (criticCheckpoint) learner = expandCritic(learner)
  if (actorCheckpoint) learner = expandPolicyObservation(learner)
  if (entityCheckpoint) learner = expandEntityObservation(learner)
  await mkdir(output, { recursive: true })
  await writeFile(join(output, "checkpoint.json"), JSON.stringify(learner) + "\n")
}

void (process.argv.includes("--worker") ? worker() : process.argv.includes("--shard-daemon")
  ? serveNativeShards(argument("shard-socket", ""), Number(argument("workers", "2")))
  : searchPath ? searchGame(searchPath) : spendingPath ? collectSpending(spendingPath) :
  searchTrainingPath ? trainFromSearch(searchTrainingPath) : criticCheckpoint || actorCheckpoint || entityCheckpoint
    ? initializeNetwork(criticCheckpoint || actorCheckpoint || entityCheckpoint) : train()).catch(error => {
  console.error(error)
  process.exit(1)
})
