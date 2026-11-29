const fs = require("node:fs")
const path = require("node:path")
const { createHash } = require("node:crypto")
const zlib = require("node:zlib")

const protocol = "raw-weight-cache/v1"
const sha = value => createHash("sha256").update(value).digest("hex")

function checkedCache(cache, key) {
  if (typeof key !== "string" || !/^[a-f0-9]{64}$/.test(key)) throw new Error("Invalid weight digest")
  const bytes = fs.readFileSync(path.join(cache, key))
  if (sha(bytes) !== key) {
    throw Object.assign(new Error("Invalid cached weight bytes for " + key), { code: "CACHE_DIGEST" })
  }
  return bytes
}

function cachedWeights(values, cache) {
  if (values.protocol !== protocol) throw new Error("Unsupported cached weight envelope")
  const { prefix, suffix, fragment, sha256 } = values.checkpoint
  if (typeof prefix !== "string" || typeof suffix !== "string") throw new Error("Invalid checkpoint live strings")
  const checkpoint = Buffer.concat([Buffer.from(prefix, "utf8"), checkedCache(cache, fragment), Buffer.from(suffix, "utf8")])
  if (sha(checkpoint) !== sha256) throw new Error("Reconstructed checkpoint SHA256 mismatch")
  const weights = { "checkpoint.json": checkpoint, "sparring.json": checkedCache(cache, values.sparring) }
  if (values.opponent !== null) weights["opponent.json"] = checkedCache(cache, values.opponent)
  return { files: weights, hashes: { checkpoint: sha256, sparring: values.sparring, opponent: values.opponent } }
}

function publish(weights, directory) {
  const parent = path.dirname(directory)
  fs.mkdirSync(parent, { recursive: true })
  const scratch = fs.mkdtempSync(path.join(parent, ".weights-pending-"))
  try {
    for (const [name, data] of Object.entries(weights)) fs.writeFileSync(path.join(scratch, name), data, { flag: "wx" })
    try {
      fs.renameSync(scratch, directory)
    } catch (error) {
      if (error.code !== "EEXIST" && error.code !== "ENOTEMPTY") throw error
      if (fs.readdirSync(directory).length !== Object.keys(weights).length ||
          !Object.entries(weights).every(([name, data]) => fs.readFileSync(path.join(directory, name)).equals(data))) {
        throw new Error("Existing training weights are different: " + directory)
      }
    }
  } finally {
    fs.rmSync(scratch, { recursive: true, force: true })
  }
}

function decode(wire) {
  if (!/^[gb][A-Za-z0-9+/]+={0,2}$/.test(wire) || wire.length >= 122000) throw new Error("Invalid packed payload")
  const bytes = Buffer.from(wire.slice(1), "base64")
  const plain = (wire[0] === "b" ? zlib.brotliDecompressSync : zlib.gunzipSync)(bytes, { maxOutputLength: 4 * 1024 * 1024 })
  return JSON.parse(plain.toString("utf8"))
}

function cacheKeys(value) {
  const keys = value.split(",")
  if (keys.length === 0 || keys.some(key => !/^[a-f0-9]{64}$/.test(key)) ||
      keys.join(",") !== [...new Set(keys)].sort().join(",")) throw new Error("Invalid cache key manifest")
  return keys
}

function attest(cache, keys) {
  for (const key of keys) checkedCache(cache, key)
  console.log("PAC_WEIGHT_CACHE_STAGED_V1=" + keys.join(","))
}

function existingObject(cache, key) {
  try {
    checkedCache(cache, key)
    return true
  } catch (error) {
    if (error.code === "ENOENT" || error.code === "CACHE_DIGEST") return false
    throw error
  }
}

function inventory(cache, keys) {
  const present = [], missing = []
  for (const key of keys) (existingObject(cache, key) ? present : missing).push(key)
  console.log("PAC_WEIGHT_CACHE_INVENTORY_V1=" + JSON.stringify({ present, missing }))
}

function install(cache, staging, staged, required) {
  if (fs.readdirSync(staging).sort().join(",") !== staged.join(",")) throw new Error("Invalid cache archive members")
  const stagedKeys = new Set(staged)
  if (!staged.every(key => required.includes(key))) throw new Error("Cache archive contains unrequested objects")
  for (const key of required) checkedCache(stagedKeys.has(key) ? staging : cache, key)
  for (const key of staged) {
    if (!existingObject(cache, key)) fs.renameSync(path.join(staging, key), path.join(cache, key))
  }
  attest(cache, required)
}

function main(args) {
  const [mode, ...parameters] = args
  if (mode === "check") {
    const [cache, keys] = parameters
    attest(cache, cacheKeys(keys))
  } else if (mode === "inventory") {
    const [cache, keys] = parameters
    inventory(cache, cacheKeys(keys))
  } else if (mode === "install") {
    const [cache, staging, staged, required = staged] = parameters
    install(cache, staging, cacheKeys(staged), cacheKeys(required))
  } else if (mode === "unpack") {
    const [directory, cache, count, ...parts] = parameters
    const chunkCount = Number(count)
    if (!Number.isSafeInteger(chunkCount) || chunkCount < 1 || chunkCount > 4 ||
        parts.length < chunkCount) throw new Error("Invalid chunk count")
    const weights = cachedWeights(decode(parts.slice(0, chunkCount).join("")), cache)
    publish(weights.files, directory)
    console.log("PAC_WEIGHT_CACHE_READY_V1=" + JSON.stringify(weights.hashes))
  } else {
    throw new Error("Unknown weight cache command")
  }
}

if (require.main === module) main(process.argv.slice(2))
