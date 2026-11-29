const { mkdirSync, writeFileSync, readFileSync, linkSync, unlinkSync } = require("node:fs")
const { join, resolve } = require("node:path")

const active = new WeakMap()
const sampleBands = [[1, 8], [9, 16], [17, 23], [24, null]]

function settings() {
  const directory = process.env.PAC_NATIVE_TRAJECTORY_DIR
  if (!directory) return
  const samplesPerStratum = Number(process.env.PAC_NATIVE_TRAJECTORY_PER_STRATUM ?? "1")
  if (!Number.isSafeInteger(samplesPerStratum) || samplesPerStratum < 1 || samplesPerStratum > 4) {
    throw new Error("PAC_NATIVE_TRAJECTORY_PER_STRATUM must be an integer from 1 through 4.")
  }
  return {
    directory: resolve(directory), samplesPerStratum,
    lateMenus: process.env.PAC_NATIVE_TRAJECTORY_LATE_MENUS === "1",
    preparationMenus: process.env.PAC_NATIVE_TRAJECTORY_PREPARATION_MENUS === "1"
  }
}

function validateTrajectoryLaunch(reinforcement, fullActions) {
  if (settings() && (!reinforcement || !fullActions)) {
    throw new Error("Native trajectory sampling requires --rl --rl-full-actions.")
  }
}

function startTrajectory(room, seed, players, entrants) {
  const config = settings()
  if (!config) return
  const learners = new Map(players.flatMap((player, seat) => entrants[seat].collect
    ? [[player.id, { player, seat, policy: entrants[seat].id, modelUpdate: entrants[seat].learner?.updates, model: entrants[seat].learner }]] : []))
  active.set(room, { ...config, seed, learners, strata: new Map(), decision: 0 })
}

function mix(value) {
  value = Math.imul(value ^ value >>> 16, 0x21f0aaad)
  value = Math.imul(value ^ value >>> 15, 0x735a2d97)
  return (value ^ value >>> 15) >>> 0
}

function hashBand(seed, key) {
  let hash = seed >>> 0
  for (const character of key) hash = Math.imul(hash ^ character.charCodeAt(0), 16777619)
  return hash
}

function snapshot(room, player) {
  const { hp, level, xp, xpNeeded, gold, active, capacity, board, items, traits, shop, choices } = room.snapshot(player)
  const ids = new Map()
  const scopedId = (kind, index, id) => {
    const stableId = kind + "/" + index
    ids.set(id, stableId)
    return stableId
  }
  const rule = room.state.specialGameRule || null
  const wanderers = [...player.wanderers].map(([id, wanderer], index) => ({
    id: scopedId("wanderer", index, id), pokemon: wanderer.pkm, type: wanderer.type
  }))
  const view = { hp, level, xp, xpNeeded, gold, active, capacity, items, traits, shop, shopLocked: player.shopLocked,
    freeRerolls: player.shopFreeRolls, rule, wanderers,
    board: board.map((unit, index) => ({ ...unit, id: scopedId("unit", index, unit.id) })),
    choices: choices.map((choice, index) => ({ ...choice, id: scopedId("choice", index, choice.id) })) }
  return { ids, view }
}

function actionView(action, ids) {
  const { id, ...fields } = action
  if (id === undefined) return fields
  const stableId = ids.get(id)
  if (stableId === undefined) throw new Error("A native action referenced an object outside the sampled menu context.")
  return { ...fields, id: stableId }
}

function recordTrajectory(room, player, actions, options, state, sampled, selected, extraFor) {
  const trajectory = active.get(room)
  const learner = trajectory?.learners.get(player.id)
  if (!learner || !room.actors.has(player.id)) return

  const stage = room.state.stageLevel
  const phase = room.state.phase
  const band = sampleBands.findIndex(([start, end]) => stage >= start && (end === null || stage <= end))
  const index = sampled.index
  const kind = actions[index].type
  const decision = trajectory.decision++
  const key = [phase, band, kind].join("/")
  let stratum = trajectory.strata.get(key)
  if (!stratum) {
    stratum = { phase, band, kind, population: 0, salt: hashBand(trajectory.seed, key), samples: [] }
    trajectory.strata.set(key, stratum)
  }
  const count = ++stratum.population
  // Algorithm R with a stream independent of the native game RNG.
  const slot = count <= trajectory.samplesPerStratum ? count - 1
    : Math.floor(mix(stratum.salt ^ count) / 4294967296 * count)
  if (slot >= trajectory.samplesPerStratum) return

  const completeMenu = options.length > 1 && stage <= 26 &&
    (trajectory.lateMenus && stage >= 14 || trajectory.preparationMenus && state[16] === 0)
  const { ids, view } = snapshot(room, player)
  const { seat, policy, modelUpdate } = learner
  stratum.samples[slot] = {
    seat, policy, modelUpdate, decision, stage, phase, observation: [...state], state: view,
    legalOptions: actions.map(action => actionView(action, ids)), chosenIndex: index,
    selectedAction: actionView(selected, ids), selectedFeatures: structuredClone(options[index]),
    ...(completeMenu ? { options: structuredClone(options), criticInput: extraFor(learner.model) } : {}),
    ...(sampled.steering ? { steering: [...sampled.steering] } : {})
  }
}

function finishTrajectory(room) {
  const trajectory = active.get(room)
  if (!trajectory) return
  active.delete(room)
  const { directory, seed, samplesPerStratum } = trajectory
  const placementBySeat = new Map([...trajectory.learners.values()].map(({ player, seat }) => [seat, player.rank]))
  const strata = [...trajectory.strata.values()].map(({ phase, band, kind, population, samples }) => ({
    phase, stageRange: sampleBands[band] ?? [0, 0], kind, population,
    samples: samples.sort((a, b) => a.decision - b.decision).map(sample => ({
      ...sample, finalPlacement: placementBySeat.get(sample.seat)
    }))
  }))
  const contents = JSON.stringify({ version: 1, seed, samplesPerStratum, strata }) + "\n"
  mkdirSync(directory, { recursive: true })
  const path = join(directory, "lobby-" + seed + ".json")
  const pending = path + "." + process.pid + ".tmp"
  writeFileSync(pending, contents, { flag: "wx" })
  try {
    linkSync(pending, path)
  } catch (error) {
    if (error.code !== "EEXIST" || readFileSync(path, "utf8") !== contents) throw error
  } finally {
    unlinkSync(pending)
  }
}

module.exports = { startTrajectory, recordTrajectory, finishTrajectory, validateTrajectoryLaunch }
