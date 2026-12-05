import { ExpTable } from './.upstream/app/config'
import { canSell } from './.upstream/app/core/pokemon-entity'
import { EvolutionManager } from './.upstream/app/core/evolution-logic/evolution-manager'
import Shop, { getBuyPrice, getSellPrice } from './.upstream/app/models/shop'
import PokemonFactory from './.upstream/app/models/pokemon-factory'
import { EvolutionType } from './.upstream/app/types/EvolutionRules'
import { Pkm, PkmFamily } from './.upstream/app/types/enum/Pokemon'
import { getFirstAvailablePositionInBench, getMaxTeamSize } from './.upstream/app/utils/board'
import { getLevelUpCost } from './.upstream/app/models/colyseus-models/experience-manager'
import { applyMove, legalMoves, makePlayer, seededRandom, type Move } from './engine'
import { captureSide } from './replays'
import type { Scenario, Side, Unit } from './types'

export type Action = ({ type: 'move' } & Move)
  | { type: 'buy'; index: number }
  | { type: 'sell'; unit: string }
  | { type: 'reroll' | 'xp' | 'fight' }

export function prepare(scenario: Scenario, actions: Action[], seed: number) {
  const saved = Math.random
  Math.random = seededRandom(seed ^ 0x457f1a2c)
  try {
    const state: any = {
      stageLevel: scenario.stage, specialGameRule: scenario.rule,
      lightX: scenario.player.lightX ?? 3, lightY: scenario.player.lightY ?? 2,
      additionalPokemons: [], shop: new Shop()
    }
    const player = makePlayer(scenario.player, 'prep', { state })
    const rule = state.specialGameRule
    player.experienceManager.experience = scenario.xp
    player.experienceManager.expNeeded = ExpTable[player.experienceManager.level] ?? 255
    player.money = scenario.gold
    player.shopFreeRolls = scenario.freeRolls
    scenario.shop.forEach((name, index) => player.shop[index] = name as Pkm)
    scenario.additions.forEach(name => state.shop.addAdditionalPokemon(name as Pkm, state))
    let idCounter = 0
    const ids = new Map([...player.board.keys()].map(raw => [raw, raw.slice(5)]))
    function side(): Side {
      const snapshot = captureSide(player)
      for (const unit of snapshot.units) {
        if (!ids.has(unit.id)) ids.set(unit.id, 'purchase-' + ++idCounter)
        unit.id = ids.get(unit.id)!
      }
      return snapshot
    }
    const resolve = (key: string) => [...player.board.values()].find(p => ids.get(p.id) === key)
    const capacity = () => getMaxTeamSize(player.experienceManager.level, rule)
    const countTeam = () => [...player.board.values()].filter(p => p.positionY > 0 && p.doesCountForTeamSize).length
    const free = () => getFirstAvailablePositionInBench(player.board)
    const xpCost = getLevelUpCost(rule)

    // The recording does not include the live shared bag. Start with the game's
    // standard bag and remove copies we can see on both boards and in the shop.
    const known = [...scenario.player.units, ...scenario.opponent.units,
      ...scenario.shop.map(name => ({ name, stars: 1 }))]
    for (const unit of known) {
      const species = PkmFamily[unit.name as Pkm] ?? unit.name as Pkm
      for (const rarityPool of [state.shop.commonPool, state.shop.uncommonPool, state.shop.rarePool, state.shop.epicPool, state.shop.ultraPool]) {
        for (let copies = 3 ** Math.max(0, (unit.stars ?? 1) - 1); copies > 0; copies--) {
          const index = rarityPool.indexOf(species)
          if (index < 0) break
          rarityPool.splice(index, 1)
        }
      }
    }

    function buyable(index: number) {
      const name = player.shop[index]
      if (!name || name === Pkm.DEFAULT || player.money < getBuyPrice(name, rule)) return false
      const p = PokemonFactory.createPokemonFromName(name)
      return free() !== null || (p.evolutionRule?.type === EvolutionType.COUNT && EvolutionManager.canEvolveIfGettingOne(p, player))
    }

    for (const action of actions) {
      const snapshot = side()
      if (action.type === 'move') {
        const current = resolve(action.unit)
        if (!current) throw new Error('That unit is no longer available.')
        const other = [...player.board.values()].find(p => p.positionX === action.x && p.positionY === action.y)
        if (current.positionY === 0 && action.y > 0 && (!current.canBePlaced || (!other && current.doesCountForTeamSize && countTeam() >= capacity()))) {
          throw new Error('Swap with a fielded unit, or unlock another slot.')
        }
        if (action.y === 0 && !current.canBeBenched) throw new Error('That unit cannot be benched.')
        if (other?.positionY === 0 && current.positionY > 0 && (!other.canBePlaced || !current.canBeBenched)) throw new Error('Those units cannot swap.')
        const next = applyMove(snapshot, action, true)
        for (const unit of next.units) {
          const p = resolve(unit.id)!
          p.positionX = unit.x
          p.positionY = unit.y
        }
        player.updateSynergies()
      } else if (action.type === 'buy') {
        if (!Number.isInteger(action.index) || !buyable(action.index)) throw new Error('That purchase is unavailable.')
        const name = player.shop[action.index]
        const pokemon = PokemonFactory.createPokemonFromName(name, player)
        player.money -= getBuyPrice(name, rule)
        pokemon.positionX = free() ?? -1
        pokemon.positionY = 0
        player.board.set(pokemon.id, pokemon)
        player.shop[action.index] = Pkm.DEFAULT
        pokemon.onAcquired(player)
        for (const p of [...player.board.values()]) {
          if (player.board.has(p.id) && p.hasEvolution && p.evolutionRule.type === EvolutionType.COUNT) EvolutionManager.tryEvolve(p, player, { type: EvolutionType.COUNT, state, stageLevel: state.stageLevel })
        }
      } else if (action.type === 'sell') {
        const unit = resolve(action.unit)
        if (!unit || unit.positionY !== 0 || !canSell(unit.name, rule)) throw new Error('Select a benched unit to sell.')
        player.board.delete(unit.id)
        state.shop.releasePokemon(unit.name, player, state)
        player.addMoney(getSellPrice(unit, rule), false, null)
        player.items.push(...unit.items)
        unit.afterSell(player)
      } else if (action.type === 'reroll') {
        const cost = player.shopFreeRolls > 0 ? 0 : 1
        if (player.money < cost) throw new Error('You are out of gold.')
        player.money -= cost
        if (player.shopFreeRolls > 0) player.shopFreeRolls -= 1
        player.gameStats.rerollCount += 1
        player.gameStats.rerollCountSinceLastDitto += 1
        state.shop.assignShop(player, true, state)
      } else if (action.type === 'xp') {
        if (player.money < xpCost || !player.experienceManager.canLevelUp()) throw new Error('XP is unavailable.')
        player.addExperience(4)
        player.money -= xpCost
      } else {
        throw new Error('Unknown preparation action.')
      }
    }

    const playerSide = side()
    const actionsAllowed: Action[] = legalMoves(playerSide, true).filter(move => {
      const unit = resolve(move.unit)!
      const target = [...player.board.values()].find(p => p.positionX === move.x && p.positionY === move.y)
      if (move.y === 0 && !unit.canBeBenched) return false
      if (unit.positionY === 0 && move.y > 0 && (!unit.canBePlaced || (!target && unit.doesCountForTeamSize && countTeam() >= capacity()))) return false
      return !(target?.positionY === 0 && unit.positionY > 0 && !target.canBePlaced)
    }).map(move => ({ type: 'move', ...move }))
    if (player.money || player.shopFreeRolls) actionsAllowed.push({ type: 'reroll' })
    if (player.money >= xpCost && player.experienceManager.canLevelUp()) actionsAllowed.push({ type: 'xp' })
    player.shop.forEach((_, index) => { if (buyable(index)) actionsAllowed.push({ type: 'buy', index }) })
    playerSide.units.filter((p: Unit) => p.y === 0 && canSell(p.name as Pkm, rule)).forEach(p => actionsAllowed.push({ type: 'sell', unit: p.id }))
    if (countTeam()) actionsAllowed.push({ type: 'fight' })
    return {
      player: playerSide, gold: player.money, xp: player.experienceManager.experience,
      xpNeeded: player.experienceManager.expNeeded, level: player.experienceManager.level,
      shop: [...player.shop].map((name, index) => ({ name, index, cost: name === Pkm.DEFAULT ? 0 : getBuyPrice(name, rule) })),
      freeRolls: player.shopFreeRolls, capacity: capacity(), active: countTeam(), legalActions: actionsAllowed
    }
  } finally {
    Math.random = saved
  }
}
