import { RustGameRoom, type NativeSeat, type PolicyGrant } from "./rust-game"
import type { Client } from "../.full-upstream/node_modules/colyseus"
import GameRoom from "../.full-upstream/app/rooms/game-room"
import Player from "../.full-upstream/app/models/colyseus-models/player"
import {
  OnBuyPokemonCommand, OnDragDropPokemonCommand, OnDragDropItemCommand,
  OnDragDropCombineCommand, OnJoinCommand, OnLevelUpCommand, OnSellPokemonCommand,
  OnShopRerollCommand, OnUpdateCommand, OnUpdatePhaseCommand, OnLockCommand, OnPickBerryCommand, OnPokemonCatchCommand, OnRemoveFromShopCommand, OnSwitchBenchAndBoardCommand
} from "../.full-upstream/app/rooms/commands/game-commands"
import { GameMode, GamePhaseState } from "../.full-upstream/app/types/enum/Game"
import { NonPkm, Pkm, PkmDuos, PkmFamily, type PkmDuo } from "../.full-upstream/app/types/enum/Pokemon"
import { Item, ItemComponents, ItemComponentsNoScarf, CraftableItemsNoScarves, SynergyStones, ConsumableItems, UnholdableItems, Mulches, Dishes, Berries, Flavors, MemoryDiscs, OgerponMasks, TMs, SynergyGivenByItem } from "../.full-upstream/app/types/enum/Item"
import { Synergy } from "../.full-upstream/app/types/enum/Synergy"
import { Role, Transfer, type IDragDropItemMessage } from "../.full-upstream/app/types"
import { getFreeSpaceOnBench, getMaxTeamSize, getFirstAvailablePositionInBench, getFirstAvailablePositionOnBoard } from "../.full-upstream/app/utils/board"
import { getPokemonData } from "../.full-upstream/app/models/precomputed/precomputed-pokemon-data"
import { WandererType } from "../.full-upstream/app/types/enum/Wanderer"
import { getSynergyTier } from "../.full-upstream/app/core/synergies"
import { FlowerPotMons, getFlowerPotsUnlocked } from "../.full-upstream/app/core/flower-pots"
import { getLevelUpCost } from "../.full-upstream/app/models/colyseus-models/experience-manager"
import { Passive } from "../.full-upstream/app/types/enum/Passive"
import { Ability } from "../.full-upstream/app/types/enum/Ability"
import { AbilityStrategies } from "../.full-upstream/app/core/abilities/abilities"
import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import { canSell } from "../.full-upstream/app/core/pokemon-entity"
import { EvolutionManager } from "../.full-upstream/app/core/evolution-logic/evolution-manager"
import { isMegaPokemon } from "../.full-upstream/app/core/evolution-logic/mega-evolution"
import { AtlasTree, STAGE_ATLAS_UNLOCKED, type AtlasNodeId } from "../.full-upstream/app/config/game/atlas"
import PokemonFactory from "../.full-upstream/app/models/pokemon-factory"
import { EvolutionType } from "../.full-upstream/app/types/EvolutionRules"
import { ItemRecipe } from "../.full-upstream/app/types/enum/Item"
import { getBuyPrice } from "../.full-upstream/app/models/shop"
import { askCodex } from "./coach.mjs"
import type { SpendingIntent } from "./spending-search"
import { carouselItemValue, playPrep, type Plan } from "./agent"
import { deployedPolicy, type Policy } from "./policy"
import { improveFormation } from "./formation"
import { freezeLineupScouts, improveCombatLineup, type LineupProposal, type LineupSelector } from "./combat-lineup"
import { forecastOpponents } from "./matchup-forecast"
import { improveCarryTransition } from "./carry-transition"
import { prepareNeutralEncounter } from "./pve-tactics"
import { PVEStages } from "../.full-upstream/app/models/pve-stages"
import { applyVerticalPlan } from "./vertical-plan"
import { reviewAction, watchedActions, type Correction } from "./mistakes"
import { publicRating, recordResult, TARGET_ELO } from "./rating"

// Astral Barrage can cast after the last enemy despawns. Keep its cast and movement but drop targetless attacks.
const astralBarrage = AbilityStrategies[Ability.ASTRAL_BARRAGE]
const processAstralBarrage = astralBarrage.process.bind(astralBarrage)
astralBarrage.process = (pokemon, board, target, crit, preventDefaultAnim) => {
  const firstNewCommand = pokemon.commands.length
  processAstralBarrage(pokemon, board, target, crit, preventDefaultAnim)
  let hasEnemy = false
  board.forEach((_x, _y, entity) => {
    if (entity && entity.team !== pokemon.team) hasEnemy = true
  })
  if (!hasEnemy) pokemon.commands.splice(firstNewCommand)
}

export const activeRooms = new Map<string, TrainingRoom>()
const traits = [Synergy.WATER, Synergy.GROUND, Synergy.GHOST, Synergy.STEEL, Synergy.POISON, Synergy.FIELD, Synergy.FIRE]
const avatars = ["0007/Normal", "0328/Normal", "0092/Normal", "0304/Normal", "0029/Normal", "0190/Normal", "0155/Normal"]
const seats = ["Reef", "Quarry", "Hex", "Foundry", "Bramble", "Trail", "Ember"]
type Options = { key: string; agents: boolean; headless: boolean; nativeGame?: {seed: number; entrants: string[]} }
export type Action = {
  type: string; id?: string; x?: number; y?: number; index?: number; item?: Item; other?: Item
  zone?: "berry-tree-zone" | "flower-pot-zone"
}
export function townSteeringAction(avatar: { x: number; y: number }, vector: readonly [number, number]): Action {
  // Continuous relative offsets in native minigame coordinates.
  return { type: "town", x: avatar.x + vector[0] * 100, y: avatar.y + vector[1] * 100 }
}
const recipes = Object.values(ItemRecipe)
const nectarForms: Partial<Record<Item, Pkm>> = {
  [Item.PINK_NECTAR]: Pkm.ORICORIO_PA_U, [Item.YELLOW_NECTAR]: Pkm.ORICORIO_POMPOM,
  [Item.RED_NECTAR]: Pkm.ORICORIO_BAILE, [Item.PURPLE_NECTAR]: Pkm.ORICORIO_SENSU
}
const hasRecipe = (a: Item, b: Item) => recipes.some(parts =>
  parts?.length === 2 && (parts[0] === a && parts[1] === b || parts[0] === b && parts[1] === a))

// Item effects can consume the drop or transform the target before ordinary slot validation.
function specialItemDrop(item: Item, unit: Pokemon, player: Player): boolean | undefined {
  if (unit.passive === Passive.RECYCLE && ((Berries as readonly Item[]).includes(item) || ConsumableItems.includes(item))) return true
  const nectarForm = nectarForms[item]
  if (nectarForm) return unit.passive === Passive.NECTAR && unit.name !== nectarForm
  if ((TMs as readonly Item[]).includes(item)) return unit.types.has(Synergy.HUMAN)
  if (OgerponMasks.includes(item)) {
    return [Passive.OGERPON_TEAL, Passive.OGERPON_WELLSPRING, Passive.OGERPON_HEARTHFLAME, Passive.OGERPON_CORNERSTONE]
      .includes(unit.passive) && (unit.items.size < 3 || [...unit.items].some(held => OgerponMasks.includes(held)))
  }
  if ((Flavors as readonly Item[]).includes(item) && unit.skill !== Ability.DECORATE) return false
  if ((MemoryDiscs as readonly Item[]).includes(item) && PkmFamily[unit.name] !== Pkm.TYPE_NULL) return false
  switch (item) {
    case Item.METEORITE: return unit.passive === Passive.ALIEN_DNA
    case Item.ROTOM_CATALOG: return unit.passive === Passive.ROTOM
    case Item.ZYGARDE_CUBE: return unit.name === Pkm.ZYGARDE_10 || unit.name === Pkm.ZYGARDE_50
    case Item.FIRE_SHARD: return unit.types.has(Synergy.FIRE) && player.life > 3
    case Item.CELL_BATTERY: return unit.types.has(Synergy.ELECTRIC) && !unit.supercharged
    case Item.RECYCLE_TICKET:
      return [...unit.items].some(held => ItemRecipe[held] || ItemComponents.includes(held))
    case Item.EXCHANGE_TICKET:
    case Item.RICH_MULCH: return false
    case Item.SOOTHE_BELL:
    case Item.LAPRAS_PASSPORT: return true
    case Item.CHEF_HAT: if (!unit.types.has(Synergy.GOURMET)) return false; break
    case Item.PICNIC_SET: return unit.canEat
    case Item.MALICIOUS_ARMOR:
    case Item.AUSPICIOUS_ARMOR: if (unit.passive !== Passive.CHARCADET) return false; break
    case Item.SCROLL_OF_DARKNESS:
    case Item.SCROLL_OF_WATERS: if (unit.passive !== Passive.KUBFU) return false; break
    case Item.RARE_CANDY: {
      const evolution = EvolutionManager.getEvolution(unit, player, { type: EvolutionType.ONE_TIME_EFFECT })
      return !!evolution && evolution !== Pkm.DEFAULT && !isMegaPokemon(evolution) && unit.items.size < 3
    }
    case Item.AMAZE_MULCH: return FlowerPotMons.includes(unit.name)
    case Item.SHINY_STONE: if (unit.passive === Passive.PRISM || unit.passive === Passive.BLOSSOM) return true; break
    case Item.SURFBOARD: if (unit.name === Pkm.PIKACHU) return true; break
    case Item.BRONZE_DOJO_TICKET:
    case Item.SILVER_DOJO_TICKET:
    case Item.GOLD_DOJO_TICKET: return !NonPkm.includes(unit.name)
  }
}

const clamp = (n: number, low: number, high: number) => Math.max(low, Math.min(high, n))

// A native self-play host needs the Colyseus transport constructor and GameRoom's
// policy helper methods. Running the upstream GameRoom constructor would allocate a
// second Matter engine and its arena walls before any policy acts.
const TrainingRoomBase = process.env.PAC_RUST_GAME === "1" ? new Proxy(GameRoom, {
  construct(target, args, newTarget) {
    const native = (newTarget as typeof GameRoom & { nativeFleetHost?: boolean }).nativeFleetHost
    const parent = native ? Object.getPrototypeOf(target) : target
    return Reflect.construct(parent, args, newTarget)
  }
}) : GameRoom

export class TrainingRoom extends TrainingRoomBase {
  rustGame?: RustGameRoom
  trainingKey = ""
  humanId = "local-player"
  localAgents = true
  headless = false
  speed = 3
  manual = true
  fastFight = false
  requestedAdvance = false
  policy = ""
  plans = new Map<string, Plan>()
  lastPrep = 0
  townKey = ""
  generating = false
  disposed = false
  advicePending = false
  lastActionTime = Date.now()
  transition = 0
  mistakeAlerts = true
  private corrections: Correction[] = []
  ratingSettled = false
  private correctionTimes = new Map<string, number>()
  townTicks = 0
  private townTarget?: { x: number; y: number }

  async onCreate(options: Options & Parameters<GameRoom["onCreate"]>[0]) {
    if (activeRooms.size >= 12) throw new Error("Close an old practice match first.")
    if (!options.key) throw new Error("Use the local practice launcher.")
    this.trainingKey = options.key
    this.localAgents = options.agents
    this.headless = options.headless
    if (!options.nativeGame) await super.onCreate({
      users: {}, preparationId: "local", name: "Local practice", ownerName: "You",
      noElo: true, gameMode: GameMode.CLASSIC, specialGameRule: null,
      minRank: null, maxRank: null, tournamentId: null, bracketId: null
    })
    this.maxClients = 1
    this.autoDispose = false
    const nativeSeats: NativeSeat[] = []
    const add = (id: string, name: string, avatar: string, rank: number, role: Role) => {
      // Opponents use actual seats so shops, drafts and income apply to everyone.
      const elo = id === this.humanId ? publicRating().rating : TARGET_ELO
      if (options.nativeGame) {
        nativeSeats.push({ id, name, elo, avatar, isBot: false, rank, role })
        return id
      }
      const p = new Player(id, name, elo, 1, avatar, false, rank, new Map(), "", role, this.state)
      p.loadingProgress = id === this.humanId ? 0 : 100
      this.state.players.set(id, p)
      this.state.shop.assignShop(p, false, this.state)
      return id
    }
    add(this.humanId, "You", "0258/Normal", 1, Role.BASIC)
    seats.forEach((name, i) => {
      const id = add("seat-" + i, name, avatars[i], i + 2, Role.BOT)
      this.plans.set(id, {
        traits: [traits[i]], reserve: 20, leveling: ["push", "balance", "roll"][i % 3],
        pick: -1, style: i % 2 ? "spread" : "balanced"
      })
    })
    if (options.nativeGame) {
      this.rustGame = new RustGameRoom(this, options.nativeGame.seed, options.nativeGame.entrants, nativeSeats)
    }
    this.policy = options.agents ? "Codex policies enabled" : "Local engine policies"
    this.onMessage("training-control", (client, message) => {
      if (client.auth?.uid !== this.humanId) return
      if (message.type === "advance") this.advance()
      if (message.type === "speed" && [1, 2, 3, 5].includes(message.speed)) this.speed = message.speed
      if (message.type === "manual") this.manual = message.enabled === true
      if (message.type === "mistakes") this.mistakeAlerts = message.enabled === true
    })
    activeRooms.set(this.roomId, this)
    this.clock.setInterval(() => {
      if (!this.clients.length && Date.now() - this.lastActionTime > 300_000) void this.disconnect()
    }, 60_000)
    if (this.headless && !this.rustGame) this.startGame()
  }

  onMessage(type: string | number, callback: any, validatedCallback?: any) {
    if (validatedCallback || !watchedActions.has(type)) {
      return validatedCallback ? super.onMessage(type, callback, validatedCallback) : super.onMessage(type, callback)
    }
    return super.onMessage(type, (client, message) => {
      const player = this.state.players.get(this.humanId)
      if (!this.mistakeAlerts || this.headless || !player || client.auth?.uid !== this.humanId) {
        return callback(client, message)
      }
      let performed = false
      try {
        const correction = reviewAction(this, type, player, message, () => {
          performed = true
          callback(client, message)
        })
        if (correction) this.sendCorrection(client, correction)
      } catch (error) {
        if (!performed) callback(client, message)
        console.warn("Mistake review:", (error as Error).message)
      }
    })
  }

  sendCorrection(client: Client, correction: Correction) {
    const key = correction.action + ":" + correction.move
    const now = Date.now()
    if (now - (this.correctionTimes.get(key) ?? 0) < 12_000) return
    this.correctionTimes.set(key, now)
    if (this.corrections.length < 24) this.corrections.push(correction)
    if (this.correctionTimes.size > 60) this.correctionTimes.delete(this.correctionTimes.keys().next().value!)
    client.send("training-mistake", correction)
  }

  settleRating() {
    if (this.headless || this.ratingSettled) return
    const player = this.state.players.get(this.humanId)
    if (!player || (player.alive && !this.state.gameFinished)) return
    const place = player.alive ? 1 : player.rank
    const ratings = [...this.state.players.values()].filter(p => p.id !== this.humanId).map(p => p.elo)
    const result = recordResult(this.roomId, place, ratings, this.corrections)
    this.ratingSettled = true
    if (result) {
      player.elo = result.rating
      const client = this.clients.find(client => client.auth?.uid === this.humanId)
      client?.send("training-rating", publicRating())
    }
  }

  async onAuth(_client: Client, options: { trainingKey?: string }): Promise<any> {
    if (options?.trainingKey !== this.trainingKey) throw new Error("Invalid local match key")
    return { uid: this.humanId, displayName: "You" }
  }

  async onJoin(client: Client) {
    this.lastActionTime = Date.now()
    this.dispatcher.dispatch(new OnJoinCommand(), { client })
  }

  async onReconnect(client: Client) {
    this.dispatcher.dispatch(new OnJoinCommand(), { client })
  }

  async onLeave() {
    this.lastActionTime = Date.now()
  }

  async onDispose() {
    this.disposed = true
    activeRooms.delete(this.roomId)
    if (!this.rustGame) this.presence.unsubscribe("room-deleted", (this as any).onRoomDeleted)
  }

  startGame() {
    if (this.state.gameLoaded) return
    this.state.gameLoaded = true
    // v7 GameRoom.startGame: the first OnUpdatePhaseCommand (phase null) runs initializeTownPhase,
    // which initializes the mini game.
    this.dispatcher.dispatch(new OnUpdatePhaseCommand())
    this.setSimulationInterval(dt => {
      if (this.disposed) return
      try { this.settleRating() }
      catch (error) { console.warn("Training rating:", (error as Error).message) }
      if (this.state.gameFinished || this.state.simulationPaused) return
      try { this.tick(Math.min(28, dt)) }
      catch (error) { console.error("Training tick:", (error as Error).message) }
    })
  }

  advance() {
    this.lastActionTime = Date.now()
    if (this.state.phase === GamePhaseState.FIGHT) this.fastFight = true
    else this.requestedAdvance = true
  }

  protected advanceSimulationClock(_dt: number) {}

  tick(dt: number) {
    const state = this.state
    if (state.phase === GamePhaseState.PICK && this.lastPrep !== state.stageLevel) {
      this.lastPrep = state.stageLevel
      this.fastFight = false
      if (this.localAgents && (state.stageLevel === 1 || state.stageLevel % 5 === 0)) {
        this.generating = true
        this.policy = "Codex is planning opponents"
        void this.refitPlans().then(() => {
          this.policy = "Codex policies · stage " + state.stageLevel
        }).catch(() => {
          this.policy = "Local fallback · Codex unavailable"
        }).finally(() => {
          if (!this.disposed) this.prepareOpponents()
          this.generating = false
        })
      } else this.prepareOpponents()
    }
    if (this.generating) return
    if (state.phase === GamePhaseState.TOWN) {
      const avatar = state.avatars.get(this.humanId)
      if (this.townTarget && avatar && avatar.timer <= 0) {
        this.moveToTownTarget(this.humanId, this.townTarget.x, this.townTarget.y)
        this.townTarget = undefined
      }
      const key = state.stageLevel + "/" + Math.floor(state.time / 500)
      if (this.townKey !== key) {
        this.townKey = key
        this.driveOpponents()
      }
    } else this.townTarget = undefined
    if (this.rustGame) return this.rustGame.tick(dt)
    if (this.requestedAdvance) {
      state.time = -1
      this.requestedAdvance = false
    } else if ((this.manual || this.headless) && state.phase === GamePhaseState.PICK) return
    else if (this.headless && state.phase === GamePhaseState.TOWN && this.townTicks <= 0) return

    const tempo = this.fastFight ? 22 : this.headless ? 12 : state.phase === GamePhaseState.TOWN ? 1 : this.speed
    const phase = state.phase
    const stage = state.stageLevel
    for (let i = 0; i < tempo; i++) {
      if (this.headless && state.phase === GamePhaseState.TOWN) {
        if (this.townTicks > 0) this.townTicks -= dt
        else if (i > 0) break
      }
      this.advanceSimulationClock(dt)
      if (state.simulationPaused) break
      this.dispatcher.dispatch(new OnUpdateCommand(), { deltaTime: dt })
      if (phase !== state.phase || stage !== state.stageLevel || state.simulationPaused || state.gameFinished) {
        this.transition += 1
        break
      }
    }
  }

  applyPolicyGrant(player: Player, changes: PolicyGrant) {
    if (this.rustGame) return this.rustGame.grant(player.id, changes)
    player.life += changes.life
    for (const item of changes.items) player.items.push(item as Item)
    if (changes.level && player.experienceManager.canLevelUp()) {
      player.experienceManager.addExperience(player.experienceManager.expNeeded - player.experienceManager.experience)
    }
    player.money += changes.gold
    player.shopFreeRolls += changes.rolls
    if (changes.xp && player.experienceManager.canLevelUp()) player.experienceManager.addExperience(changes.xp)
  }

  pickChoice(playerId: string, choiceId: string, index: number, bypassLackOfSpace = false) {
    if (this.rustGame) return this.rustGame.pick(playerId, choiceId, index, bypassLackOfSpace)
    return super.pickChoice(playerId, choiceId, index)
  }

  fakeClient(playerId: string) {
    return { auth: { uid: playerId }, send() {} } as unknown as Client
  }

  snapshot(player: Player, privateState = true) {
    return {
      name: player.name, hp: player.life, rank: player.rank,
      level: player.experienceManager.level,
      xp: privateState ? player.experienceManager.experience : undefined,
      xpNeeded: privateState ? player.experienceManager.expNeeded : undefined,
      gold: privateState ? player.money : undefined,
      active: this.getTeamSize(player.board),
      capacity: getMaxTeamSize(player.experienceManager.level, this.state.specialGameRule),
      board: [...player.board.values()].filter(p => privateState || p.positionY > 0).map(p => ({
        id: privateState ? p.id : undefined, name: p.name, stars: p.stars,
        x: p.positionX, y: p.positionY, items: [...p.items], range: p.range,
        traits: [...p.types], hp: p.hp
      })),
      items: privateState ? [...player.items] : undefined,
      traits: Object.fromEntries([...player.synergies].filter(([, value]) => value > 0)),
      shop: privateState ? [...player.shop].map((name, index) => ({
        name, index, cost: name === Pkm.DEFAULT ? 0 : getBuyPrice(name, this.state.specialGameRule),
        traits: name === Pkm.DEFAULT ? [] : getPokemonData(name)?.types ?? []
      })) : undefined,
      choices: privateState ? [...player.choices].map(c => ({ id: c.id, type: c.type, pokemon: [...c.pokemons], items: [...c.items], costs: [...c.costs] })) : undefined,
      recent: privateState ? [...player.history].slice(-3).map(r => ({ result: r.result, weather: r.weather, opponent: r.name })) : undefined
    }
  }

  legalActions(p: Player): Action[] {
    if (!p.alive || this.state.gameFinished) return []
    const fighting = this.state.phase === GamePhaseState.FIGHT
    const town = this.state.phase === GamePhaseState.TOWN
    const picking = this.state.phase === GamePhaseState.PICK
    const result: Action[] = [{ type: "advance" }]
    if (town) {
      const avatar = this.state.avatars.get(p.id)
      if (avatar && avatar.timer <= 0 && !avatar.portalId) {
        const targets = avatar.itemId ? [] : [...this.state.portals.values(), ...this.state.floatingItems.values()].filter(target => !target.avatarId)
        result.push(...targets.map(target => ({ type: "town", x: target.x, y: target.y })),
          { type: "steer" }, { type: "town", x: avatar.x, y: avatar.y })
      }
    }
    if (this.generating) return [{ type: "advance" }]
    if (p.money > 0 || p.shopFreeRolls > 0) result.push({ type: "reroll" })
    if (p.money >= getLevelUpCost(this.state.specialGameRule) && p.experienceManager.canLevelUp()) result.push({ type: "xp" })
    result.push({ type: "lock" })
    const trees = town ? 0 : getSynergyTier(p.synergies, Synergy.GRASS)
    for (let index = 0; index < trees; index++) if (p.berryTreesStages[index] >= 3) result.push({ type: "berry", index })
    const benchSpace = getFreeSpaceOnBench(p.board)
    const rule = this.state.specialGameRule
    const active = this.getTeamSize(p.board)
    const capacity = getMaxTeamSize(p.experienceManager.level, rule)
    const units = [...p.board.values()]
    const positions = new Map(units.map(unit => [unit.positionY * 8 + unit.positionX, unit]))
    const canAcquire = (names: readonly Pkm[]) => {
      if (benchSpace >= names.length) return true
      const copy = PokemonFactory.createPokemonFromName(names[0], p)
      return copy.evolutionRule.type === EvolutionType.COUNT && EvolutionManager.canEvolveIfGettingOne(copy, p)
    }
    for (const [id, wanderer] of p.wanderers) {
      if (wanderer.type === WandererType.OUTLAW || wanderer.type === WandererType.CATCHABLE && canAcquire([wanderer.pkm])) {
        result.push({ type: "catch", id })
      }
    }
    p.shop.forEach((name, index) => {
      if (name === Pkm.DEFAULT || p.money < getBuyPrice(name, rule)) return
      result.push({ type: "remove", index })
      if (canAcquire([name])) result.push({ type: "buy", index })
    })
    // The native client exposes the first pending prompt, then reveals the next.
    for (const choice of p.choices.slice(0, 1)) {
      const length = choice.pokemons.length || choice.items.length
      for (let index = 0; index < length; index++) {
        const name = choice.pokemons[index]
        if ((choice.costs[index] ?? 0) <= p.money &&
            (!name || canAcquire(PkmDuos[name as PkmDuo] ?? [name as Pkm]))) {
          result.push({ type: "choice", id: choice.id, index })
        }
      }
    }
    for (const unit of units) {
      if (town && unit.positionY > 0) continue
      if ((!fighting || unit.positionY === 0) && canSell(unit.name, rule)) result.push({ type: "sell", id: unit.id })
      if (picking) {
        const destination = unit.positionY > 0
          ? getFirstAvailablePositionInBench(p.board)
          : unit.canBePlaced && (active < capacity || !unit.doesCountForTeamSize)
            ? getFirstAvailablePositionOnBoard(p.board, unit.range) : null
        if (typeof destination === "number") result.push({ type: "switch", id: unit.id, x: destination, y: 0 })
        else if (destination) result.push({ type: "switch", id: unit.id, x: destination[0], y: destination[1] })
      }
      for (let square = 0; square < 32; square++) {
        const x = square % 8, y = Math.floor(square / 8)
        const target = positions.get(square)
        if (unit === target) continue
        const merge = unit.name === Pkm.MELTAN && target?.name === Pkm.MELMETAL
        if (unit.name === Pkm.DITTO && unit.positionY === 0 && y > 0 && target && !target.canBeCloned) continue
        if (!picking && !(y === 0 && unit.positionY === 0)) continue
        const special = merge || target && unit.name === Pkm.DITTO && unit.positionY === 0 && target.canBeCloned
        if (!special && y === 0 && unit.positionY > 0 && (!unit.canBeBenched ||
          (target && (!target.canBePlaced || active >= capacity && !unit.doesCountForTeamSize)))) continue
        if (!special && y > 0 && (!unit.canBePlaced || target && !target.canBeBenched ||
          unit.positionY === 0 && active >= capacity && (!target && unit.doesCountForTeamSize ||
            target?.doesCountForTeamSize === false))) continue
        result.push({ type: "move", id: unit.id, x, y })
      }
      // The game client only permits bench item drops during combat.
      if (fighting && unit.positionY > 0) continue
      for (const item of new Set(p.items)) {
        const special = specialItemDrop(item, unit, p)
        if (special === false) continue
        if (special === undefined) {
          if ((Dishes as readonly Item[]).includes(item)) {
            if (!unit.canEat || unit.dishes.has(item)) continue
          } else {
            const unholdable = (UnholdableItems as readonly Item[]).includes(item)
            const consumable = ConsumableItems.includes(item)
            const heldComponent = [...unit.items].find(held => ItemComponents.includes(held))
            const combines = heldComponent !== undefined && ItemComponents.includes(item)
            if (unholdable && !consumable || !unit.canHoldItems && !(unholdable && consumable)) continue
            if (!unholdable && unit.items.size >= 3 && !combines || unit.items.has(item) && !combines) continue
            if (combines && !hasRecipe(item, heldComponent)) continue
            if ((SynergyStones as readonly Item[]).includes(item) && unit.types.has(SynergyGivenByItem[item])) continue
          }
        }
        result.push({ type: "equip", item, x: unit.positionX, y: unit.positionY })
      }
    }
    if (!town) {
      for (const item of new Set(p.items)) {
        if (!(Mulches as readonly Item[]).includes(item)) continue
        for (let index = 0; index < trees; index++) result.push({ type: "equip", item, index, zone: "berry-tree-zone" })
        for (let index = 0; index < getFlowerPotsUnlocked(p).length; index++) {
          const plant = p.flowerPots[index]
          if (plant && (item !== Item.RICH_MULCH || plant.evolution !== Pkm.DEFAULT)) {
            result.push({ type: "equip", item, index, zone: "flower-pot-zone" })
          }
        }
      }
    }

    const inventory = new Set(p.items)
    for (const item of inventory) {
      if (inventory.has(Item.EXCHANGE_TICKET) &&
          (ItemComponentsNoScarf.includes(item) || (SynergyStones as readonly Item[]).includes(item) || CraftableItemsNoScarves.includes(item))) {
        result.push({ type: "combine", item: Item.EXCHANGE_TICKET, other: item })
      }
      if (inventory.has(Item.RECYCLE_TICKET) && ItemRecipe[item]?.length === 2) {
        result.push({ type: "combine", item: Item.RECYCLE_TICKET, other: item })
      }
    }
    for (const recipe of recipes) {
      if (recipe?.length !== 2) continue
      const [item, other] = recipe
      if (p.items.includes(item) && p.items.includes(other) && (item !== other || p.items.filter(i => i === item).length >= 2)) {
        result.push({ type: "combine", item, other })
      }
    }
    return result
  }

  observe(includeActions = true) {
    const player = this.state.players.get(this.humanId)!
    return {
      stage: this.state.stageLevel, phase: this.state.phase === null ? "LOADING" : GamePhaseState[this.state.phase], time: this.state.roundTime,
      gameFinished: this.state.gameFinished, alive: player.alive, policy: this.policy, pending: this.generating,
      player: this.snapshot(player),
      actions: includeActions ? this.legalActions(player) : undefined,
      field: [...this.state.players.values()].filter(p => p.id !== this.humanId).map(p => this.snapshot(p, false)),
      town: this.state.phase === GamePhaseState.TOWN ? {
        avatar: this.state.avatars.get(player.id)?.toJSON(),
        items: [...this.state.floatingItems.values()].map(item => item.toJSON()),
        portals: [...this.state.portals.values()].map(portal => portal.toJSON())
      } : undefined
    }
  }

  async refitPlans() {
    const answer = await askCodex("bots", {
      stage: this.state.stageLevel,
      seats: this.opponents().map(p => ({ seat: Number(p.id.slice(5)), previousPlan: this.plans.get(p.id), ...this.snapshot(p) }))
    })
    let valid = 0
    for (const update of answer.plans ?? []) {
      const id = "seat-" + update.seat
      const before = this.plans.get(id)
      if (!before) continue
      const preferred = (update.traits ?? []).filter((name: string) => Object.hasOwn(Synergy, name)).slice(0, 3)
      this.plans.set(id, {
        traits: preferred.length ? preferred : before.traits,
        reserve: Number.isFinite(update.reserve) ? clamp(update.reserve, 0, 50) : before.reserve,
        leveling: ["push", "balance", "roll"].includes(update.leveling) ? update.leveling : before.leveling,
        pick: Number.isInteger(update.pick) ? update.pick : -1,
        shopPriorities: Array.isArray(update.shopPriorities)
          ? [...new Set(update.shopPriorities.filter((name: string) => Object.hasOwn(Pkm, name)))].slice(0, 4) as Pkm[]
          : [],
        style: ["front", "balanced", "spread"].includes(update.style) ? update.style : before.style
      })
      valid++
    }
    if (!valid) throw new Error("Missing opponent plans")
  }

  opponents() {
    return [...this.state.players.values()].filter(p => p.alive && p.id !== this.humanId)
  }

  protected scriptedOpponents() { return this.opponents() }

  protected acceptCombatLineup(_player: Player, _proposal: LineupProposal): boolean { return true }

  protected combatLineupSelector(_player: Player): LineupSelector | undefined { return undefined }

  // Lab Atlas policy (v7, stage >= 20): spend every Emera on the first unlockable node in AtlasTree.nodes
  // declaration order. Deterministic and policy-independent; documented in sim-rs/game-parity/README.md.
  atlasChoice(player: Player): AtlasNodeId | undefined {
    if (this.state.gameFinished || this.state.stageLevel < STAGE_ATLAS_UNLOCKED) return
    return (Object.keys(AtlasTree.nodes) as AtlasNodeId[]).find(nodeId => player.atlasManager.canUnlockNode(nodeId, player))
  }

  spendAtlas(player: Player) {
    for (let nodeId = this.atlasChoice(player); nodeId; nodeId = this.atlasChoice(player)) this.unlockAtlasNode(player.id, nodeId)
  }

  // Same as GameRoom's Transfer.ATLAS_NODE message handler.
  unlockAtlasNode(playerId: string, nodeId: AtlasNodeId) {
    if (this.state.gameFinished || this.state.stageLevel < STAGE_ATLAS_UNLOCKED) return
    const player = this.state.players.get(playerId)
    if (!player) return
    try { player.atlasManager.unlockNode(nodeId, player, this as unknown as GameRoom) }
    catch (error) { console.error(error) }
  }

  prepareOpponents() {
    if (!this.rustGame) for (const player of this.opponents()) this.spendAtlas(player)
    const players = this.scriptedOpponents()
    for (const player of players) {
      try { this.prepareOpponent(player, this.plans.get(player.id)!) }
      catch (error) { console.warn(player.name + " prep:", (error as Error).message) }
    }
    // Evaluate likely matchups only after everyone has made their shop and draft decisions.
    for (const player of players) {
      try {
        const policy = this.opponentPolicy(player)
        if (policy.pveTactics && prepareNeutralEncounter(this, player)) continue
        const neutral = Object.hasOwn(PVEStages, this.state.stageLevel)
        if (policy.formationTrials < 2 && (!neutral || policy.formationTrials === 0)) {
          improveFormation(this, player, policy.searchDepth)
        }
      }
      catch { /* Keep the legal formation already placed. */ }
    }
    const combatLineupPlayers = players.filter(player => this.opponentPolicy(player).combatLineup)
    if (this.state.stageLevel >= 13 && combatLineupPlayers.length) {
      const scouts = freezeLineupScouts(this)
      const forecast = combatLineupPlayers.some(player => this.opponentPolicy(player).combatLineup >= 2)
        ? forecastOpponents([...this.state.players.values()].filter(player => player.alive)) : undefined
      for (const player of combatLineupPlayers) {
        try {
          improveCombatLineup(this, player, scouts, this.opponentPolicy(player).combatLineup, forecast?.get(player.id),
            proposal => this.acceptCombatLineup(player, proposal), this.combatLineupSelector(player))
        }
        catch { /* Optional search leaves the ordinary formation playable. */ }
      }
    }
    const transitionPlayers = players.filter(player => this.opponentPolicy(player).carryTransition)
    if (this.state.stageLevel >= 17 && transitionPlayers.length && !Object.hasOwn(PVEStages, this.state.stageLevel)) {
      const scouts = freezeLineupScouts(this)
      const forecast = forecastOpponents([...this.state.players.values()].filter(player => player.alive))
      for (const player of transitionPlayers) {
        try { improveCarryTransition(this, player, scouts, forecast.get(player.id)) }
        catch { /* Keep the prepared board when the forecast is unavailable. */ }
      }
    }
  }

  opponentPolicy(_p: Player): Readonly<Policy> { return deployedPolicy }

  prepareOpponent(p: Player, plan: Plan, spending?: SpendingIntent) {
    const policy = this.opponentPolicy(p)
    const route = policy.verticalPlan ? applyVerticalPlan(this, p, plan) : plan
    playPrep(this, p, route, policy, spending)
  }

  move(client: Client, id: string, x: number, y: number) {
    this.dispatcher.dispatch(new OnDragDropPokemonCommand(), { client, detail: { id, x, y } })
  }

  equip(client: Client, item: Item, x: number, y: number) {
    this.dispatcher.dispatch(new OnDragDropItemCommand(), { client, detail: { id: item, index: x + 8 * y, zone: "board" } as IDragDropItemMessage })
  }

  protected moveToTownTarget(id: string, x: number, y: number) {
    // The minigame consumes a relative vector with Y pointing up.
    const avatar = this.state.avatars.get(id)
    if (avatar) this.miniGame.applyVector(id, x - avatar.x, avatar.y - y)
  }

  driveOpponents() {
    const reserved = new Set<string>()
    for (const [index, p] of this.scriptedOpponents().entries()) {
      const avatar = this.state.avatars.get(p.id)
      if (!avatar || avatar.itemId || avatar.portalId || avatar.timer > 0) continue
      const targets = [...this.state.portals.values(), ...this.state.floatingItems.values()].filter(target => !target.avatarId)
      if (!targets.length) continue
      const policy = this.opponentPolicy(p)
      const preference = this.state.stageLevel >= 17 && policy.lateCarousel
        ? policy.lateCarousel : policy.carouselPreference
      const plan = this.plans.get(p.id)
      let target = targets[(index + this.state.stageLevel) % targets.length]
      if (preference && plan) {
        const score = (option: typeof target) => {
          const value = "name" in option ? carouselItemValue(option.name, p, plan)
            : [...this.state.symbols.values()].filter(symbol => symbol.portalId === option.id)
              .reduce((sum, symbol) => sum + (plan.traits.includes(symbol.synergy) ? 3 : 0)
                + Math.min(4, p.synergies.get(symbol.synergy) ?? 0) * 0.75, 0)
          const distance = Math.hypot(option.x - avatar.x, option.y - avatar.y)
          return preference * value - distance / 20 - (reserved.has(option.id) ? 16 : 0)
        }
        target = targets.sort((a, b) => score(b) - score(a))[0]
      }
      reserved.add(target.id)
      this.moveToTownTarget(p.id, target.x, target.y)
    }
  }

  perform(action: Action) {
    const p = this.state.players.get(this.humanId)!
    this.lastActionTime = Date.now()
    if (!p.alive || this.state.gameFinished) throw new Error("This episode is complete.")
    if (action.type === "advance") {
      this.townTarget = undefined
      return this.advance()
    }
    if (this.generating) throw new Error("The opponents are still preparing.")
    const phase = this.state.phase
    if ((action.type === "town" || action.type === "steer") && phase === GamePhaseState.TOWN &&
        Number.isFinite(action.x) && Number.isFinite(action.y)) {
      const avatar = this.state.avatars.get(p.id)
      if (!avatar) throw new Error("There is no available carousel move.")
      this.townTarget = action.type === "steer"
        ? { x: avatar.x + action.x!, y: avatar.y + action.y! }
        : { x: action.x!, y: action.y! }
      this.townTicks = Math.max(0, avatar.timer) + 2500
      return
    }
    if (phase === GamePhaseState.TOWN && !this.legalActions(p).some(option =>
      option.type === action.type && option.id === action.id && option.index === action.index &&
      option.x === action.x && option.y === action.y && option.item === action.item && option.other === action.other
    )) throw new Error("That action is unavailable during the carousel.")
    return this.performBoardAction(p, action)
  }

  protected performBoardAction(p: Player, action: Action) {
    const client = this.fakeClient(p.id)
    switch (action.type) {
      case "buy":
        if (!Number.isInteger(action.index) || action.index! < 0 || action.index! >= p.shop.length) throw new Error("Invalid shop slot.")
        return this.dispatcher.dispatch(new OnBuyPokemonCommand(), { playerId: p.id, index: action.index! })
      case "remove": return this.dispatcher.dispatch(new OnRemoveFromShopCommand(), { playerId: p.id, index: action.index! })
      case "lock": return this.dispatcher.dispatch(new OnLockCommand(), p.id)
      case "berry": return this.dispatcher.dispatch(new OnPickBerryCommand(), { playerId: p.id, berryIndex: action.index! })
      case "catch": return this.dispatcher.dispatch(new OnPokemonCatchCommand(), { client, playerId: p.id, id: action.id! })
      case "reroll": return this.dispatcher.dispatch(new OnShopRerollCommand(), p.id)
      case "xp": return this.dispatcher.dispatch(new OnLevelUpCommand(), p.id as any)
      case "sell":
        if (!action.id || !p.board.has(action.id)) throw new Error("Unknown unit.")
        return this.dispatcher.dispatch(new OnSellPokemonCommand(), { client, pokemonId: action.id })
      case "switch": return this.dispatcher.dispatch(new OnSwitchBenchAndBoardCommand(), { client, pokemonId: action.id! })
      case "move":
        if (!action.id || !p.board.has(action.id) || !Number.isInteger(action.x) || !Number.isInteger(action.y)) throw new Error("Specify a unit and grid coordinates.")
        return this.move(client, action.id, action.x!, action.y!)
      case "choice":
        if (!action.id || !Number.isInteger(action.index)) throw new Error("Specify a choice and option.")
        return this.pickChoice(p.id, action.id, action.index!)
      case "combine":
        if (!action.item || !action.other || !p.items.includes(action.item) || !p.items.includes(action.other)) throw new Error("Specify two available items.")
        return this.dispatcher.dispatch(new OnDragDropCombineCommand(), { client, detail: { itemA: action.item, itemB: action.other } })
      case "equip":
        if (action.zone && action.item && p.items.includes(action.item) && Number.isInteger(action.index)) {
          return this.dispatcher.dispatch(new OnDragDropItemCommand(), { client, detail:
            { id: action.item, zone: action.zone, index: action.index! } as IDragDropItemMessage })
        }
        if (!action.item || !p.items.includes(action.item) || !Number.isInteger(action.x) || !Number.isInteger(action.y)) throw new Error("Specify an available item and grid coordinates.")
        return this.equip(client, action.item, action.x!, action.y!)
      default: throw new Error("Unknown training action.")
    }
  }
}
