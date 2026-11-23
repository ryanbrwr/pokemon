import { mkdir, readFile, writeFile } from "node:fs/promises"
import { join } from "node:path"

const [validationPath, outputDirectory, anchorPath] = process.argv.slice(2)
if (!validationPath || !outputDirectory || !anchorPath) {
  throw new Error("Usage: validation-finish-manifest.mjs VALIDATION.json OUTPUT_DIR PUBLIC_FINALS.json")
}
const { validation } = JSON.parse(await readFile(validationPath, "utf8"))
const [test] = validation
const scores = test.summary.map(entry => entry.id)
if (scores.length !== 2 || test.results.some(game => !game.stageBoards)) {
  throw new Error("Run mirrored validation with --capture-stages.")
}
const stages = [24, 28]
await mkdir(outputDirectory, { recursive: true })
const gamesBySeed = Map.groupBy(test.results, game => game.seed)
const policies = await Promise.all(scores.map(async policy => {
  const captures = await Promise.all([...gamesBySeed.entries()].map(async ([seed, games]) => {
    const boards = stages.map(stage => [stage, games.flatMap(game =>
      (game.stageBoards[stage] ?? []).filter(board => board.policy === policy).map(board => board.side))])
    const path = join(outputDirectory, `${policy}-${seed}.json`)
    await writeFile(path, JSON.stringify({ seed, boards, codexStages: [] }))
    return path
  }))
  return { name: policy, captures }
}))
const bands = [{ name: "1450–1500 fresh", file: anchorPath, min: 1450, max: 1500 }]
await writeFile(join(outputDirectory, "manifest.json"), JSON.stringify({ policies, bands, stages, seedReplicates: 2 }))
