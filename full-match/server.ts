import { Server, matchMaker } from "../.full-upstream/node_modules/colyseus"
import { Encoder } from "../.full-upstream/node_modules/@colyseus/schema"
import { WebSocketTransport } from "../.full-upstream/node_modules/@colyseus/ws-transport"
import express, { type Request, type Response } from "../.full-upstream/node_modules/express"
import { randomBytes, timingSafeEqual } from "node:crypto"
import { resolve } from "node:path"
import { Readable } from "node:stream"
import { pipeline } from "node:stream/promises"
import { activeRooms, TrainingRoom } from "./room"
import { engineAdvice } from "./coach-decision"
import { publicRating } from "./rating"
import { reviewLadder } from "./ladder-review"

Encoder.BUFFER_SIZE = 512 * 1024
const port = Number(process.env.PAC_FULL_PORT ?? "47834")
if (!Number.isInteger(port) || port < 1024 || port > 65535) throw new Error("Choose a local port between 1024 and 65535.")
const build = resolve(".full-build")
const upstream = resolve(".full-upstream/app/public/dist/client")
const allowedHosts = ["127.0.0.1:" + port, "localhost:" + port]
const sleep = (ms: number) => new Promise(resolve => setTimeout(resolve, ms))

function getRoom(req: Request) {
  const room = activeRooms.get(String(req.params.id))
  const key = req.body?.key
  if (!room || typeof key !== "string" || key.length !== room.trainingKey.length
    || !timingSafeEqual(Buffer.from(key), Buffer.from(room.trainingKey))) {
    throw new Error("Local match unavailable. Start a new game to continue.")
  }
  return room
}

function route(handler: (req: Request, res: Response) => unknown) {
  return async (req: Request, res: Response) => {
    try { await handler(req, res) }
    catch (error) { res.status(400).json({ error: (error as Error).message }) }
  }
}

async function create(agents: boolean, headless: boolean) {
  const key = randomBytes(24).toString("hex")
  const { roomId } = await matchMaker.createRoom("training", { key, agents, headless })
  return { roomId, key, uid: "local-player" }
}

const server = new Server({
  transport: new WebSocketTransport({
    beforeUpgrade: request => {
      const host = request.headers.get("host") ?? ""
      const origin = request.headers.get("origin")
      if (!allowedHosts.includes(host) || (origin && !allowedHosts.includes(origin.replace(/^http:\/\//, "")))) {
        return new globalThis.Response(null, { status: 403 })
      }
    }
  }),
  greet: false,
  express: app => {
    app.use((req, res, next) => {
      const origin = req.headers.origin
      if (!allowedHosts.includes(req.headers.host ?? "") || (origin && !allowedHosts.includes(origin.replace(/^http:\/\//, "")))) {
        res.status(403).end()
      } else next()
    })
    app.use(express.json({ limit: "32kb" }))
    app.post("/training/ladder-review", express.raw({ type: "application/octet-stream", limit: "30mb" }), route(async (req, res) => {
      if (!Buffer.isBuffer(req.body) || !req.body.length) throw new Error("Choose a .colreplay file.")
      res.json(await reviewLadder(req.body))
    }))
    app.get("/training/rating", route((_req, res) => res.json(publicRating())))
    app.post("/training/new", route(async (req, res) => res.json(await create(false, false))))
    app.post("/training/reset", route(async (req, res) => {
      const session = await create(false, true)
      const room = activeRooms.get(session.roomId)!
      res.json({ ...session, observation: room.observe() })
    }))
    app.post("/training/status/:id", route((req, res) => {
      const room = getRoom(req)
      res.json({ policy: room.policy, pending: room.generating, rating: publicRating() })
    }))
    app.post("/training/observe/:id", route((req, res) => res.json(getRoom(req).observe())))
    app.post("/training/close/:id", route(async (req, res) => {
      await getRoom(req).disconnect()
      res.json({ closed: true })
    }))
    app.post("/training/step/:id", route(async (req, res) => {
      const room = getRoom(req)
      if (!room.headless) throw new Error("API actions require a headless episode.")
      if (!req.body.action || typeof req.body.action.type !== "string") throw new Error("Specify a game action.")
      const before = room.observe()
      const transition = room.transition
      const action = req.body.action
      room.perform(action)
      if (action.type === "advance" || action.type === "town" || action.type === "steer") {
        const end = Date.now() + 48_000
        const stageAction = action.type === "advance"
        while (Date.now() < end && !room.disposed && !room.state.gameFinished &&
          (stageAction ? room.transition === transition : room.townTicks > 0)) {
          await sleep(35)
        }
        // Let the next prep get its shop and opponent decisions before returning.
        if (stageAction && !room.state.gameFinished) await sleep(45)
        while (room.generating && Date.now() < end && !room.disposed) await sleep(75)
      }
      const observation = room.observe()
      const terminated = !observation.alive || observation.gameFinished
      res.json({
        observation, terminated,
        reward: terminated ? (5 - observation.player.rank) / 4 : 0,
        hpChange: observation.player.hp - before.player.hp
      })
    }))
    app.post("/training/coach/:id", route(async (req, res) => {
      const room = getRoom(req)
      if (room.advicePending) throw new Error("The engine is already reviewing this match.")
      room.advicePending = true
      try {
        const signature = () => {
          const { stage, phase, pending, player, town } = room.observe(false)
          return JSON.stringify({ stage, phase, pending, player, town: town && {
            itemId: town.avatar?.itemId, portalId: town.avatar?.portalId,
            items: town.items.map(item => [item.id, item.avatarId]), portals: town.portals.map(portal => [portal.id, portal.avatarId])
          } })
        }
        const before = signature()
        const advice = engineAdvice(room)
        if (room.disposed || signature() !== before) throw new Error("The board changed. Ask for a fresh move.")
        res.json(advice)
      } finally {
        room.advicePending = false
      }
    }))
    app.get("/leaderboards", (_req, res) => res.json({ leaderboard: [] }))
    app.get(["/", "/game"], (_req, res) => res.sendFile("index.html", { root: build }))
    app.use(express.static(build, { index: false }))
    app.use(express.static(upstream, { index: false }))
    const rawAssets = resolve(".full-upstream/app/public/src/assets")
    for (const dir of ["ui", "icons", "portraits", "types", "sounds", "ranks", "flags", "titles", "theme", "maps", "tilesets", "status"]) {
      app.use("/assets/" + dir, express.static(resolve(rawAssets, dir), { index: false, maxAge: "1d" }))
    }
    app.use("/assets/item", express.static(resolve(rawAssets, "item{tps}"), { index: false, maxAge: "1d" }))
    app.get(/^\/assets\/[A-Za-z0-9/_.,()@%+{}\-]+$/, async (req, res) => {
      try {
        const response = await fetch("https://pokemon-auto-chess.com" + req.path, {
          signal: AbortSignal.timeout(25_000),
          headers: req.headers.range ? { Range: req.headers.range } : {}
        })
        if (!response.ok || !response.body) {
          res.status(response.status).end()
          return
        }
        for (const header of ["content-type", "content-range", "accept-ranges"]) {
          const value = response.headers.get(header)
          if (value) res.setHeader(header, value)
        }
        res.status(response.status).setHeader("Cache-Control", "public, max-age=86400")
        await pipeline(Readable.fromWeb(response.body as any), res)
      } catch {
        if (!res.headersSent) res.status(502).end()
      }
    })

  }
})
server.define("training", TrainingRoom)
void server.listen(port, "127.0.0.1").then(() => {
  console.log("Full Match Practice · http://127.0.0.1:" + port)
  if (process.env.PAC_FULL_OPEN === "1" && process.platform === "darwin") {
    void import("node:child_process").then(({ execFile }) => execFile("open", ["http://127.0.0.1:" + port]))
  }
}).catch(error => { console.error(error); process.exitCode = 1 })
