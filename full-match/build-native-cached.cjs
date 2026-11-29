const { createHash } = require("node:crypto")
const { readFileSync, realpathSync } = require("node:fs")
const { dirname, join, resolve } = require("node:path")
const esbuild = require("esbuild")

const [, , output] = process.argv
if (!output) throw new Error("Usage: node full-match/build-native-cached.cjs OUTPUT")

const roomFile = realpathSync("full-match/room.ts")
const playerFile = realpathSync(".full-upstream/app/models/colyseus-models/player.ts")
const pokemonFile = join(dirname(playerFile), "pokemon.ts")
const pokemonSourceHash = createHash("sha256").update(readFileSync(pokemonFile)).digest("hex")
if (pokemonSourceHash !== "fdb4fe98487a8c0994eb8ed0223bad2f6ba48dac48c0ff622ffa33ee7f824eaf") {
  throw new Error("The upstream Pokémon implementation changed. Revalidate the read-only templates.")
}

const cachedSellability = `const sellabilityByRule = new Map<Parameters<typeof canSell>[1], Map<Pkm, boolean>>()
function sellableInNativeMenu(name: Pkm, rule: Parameters<typeof canSell>[1]) {
  let catalog = sellabilityByRule.get(rule)
  if (!catalog) sellabilityByRule.set(rule, catalog = new Map())
  let allowed = catalog.get(name)
  if (allowed === undefined) {
    allowed = canSell(name, rule)
    catalog.set(name, allowed)
  }
  return allowed
}

`

function replaceOnce(source, from, to) {
  const index = source.indexOf(from)
  if (index < 0 || source.indexOf(from, index + from.length) >= 0) {
    throw new Error("A native cache no longer matches its source expression.")
  }
  return source.slice(0, index) + to + source.slice(index + from.length)
}

function cachedRoom(source) {
  const withCache = replaceOnce(source, "const avatars = ", cachedSellability + "const avatars = ")
  return replaceOnce(withCache, "canSell(unit.name, rule)", "sellableInNativeMenu(unit.name, rule)")
}

function cachedPlayer(source) {
  const from = "    const newRegionalPokemons = PRECOMPUTED_REGIONAL_MONS.filter((p) =>\n" +
    "      new PokemonClasses[p](p).isInRegion(this.map, state)\n    )"
  const to = `    const newRegionalPokemons = PRECOMPUTED_REGIONAL_MONS.filter((p) => {
      let template = regionalPokemonTemplates.get(p)
      if (!template) {
        template = new PokemonClasses[p](p)
        regionalPokemonTemplates.set(p, template)
      }
      return template.isInRegion(this.map, state)
    })`
  return replaceOnce(source, from, to) +
    "\nconst regionalPokemonTemplates = new Map<Pkm, InstanceType<(typeof PokemonClasses)[Pkm]>>()\n"
}

const transforms = new Map([[roomFile, cachedRoom], [playerFile, cachedPlayer]])
const seen = new Set()
esbuild.build({
  entryPoints: ["full-match/self-play.ts"],
  bundle: true,
  platform: "node",
  format: "cjs",
  packages: "external",
  tsconfig: "tsconfig.full.json",
  outfile: resolve(output),
  logLevel: "warning",
  plugins: [{
    name: "native-template-cache",
    setup(build) {
      build.onLoad({ filter: /\/(room|player)\.ts$/ }, ({ path }) => {
        const transform = transforms.get(path)
        if (!transform) return
        const contents = transform(readFileSync(path, "utf8"))
        seen.add(path)
        return { contents, loader: "ts", resolveDir: dirname(path) }
      })
      build.onEnd(() => {
        if (seen.size !== transforms.size) return { errors: [{ text: "The native bundle omitted a cache target." }] }
      })
    },
  }],
}).catch(error => {
  console.error(error)
  process.exitCode = 1
})
