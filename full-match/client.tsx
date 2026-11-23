import React, { useState } from "react"
import { createRoot } from "react-dom/client"
import { Provider } from "react-redux"
import { BrowserRouter, Route, Routes } from "react-router"
import type GameState from "../../rooms/states/game-state"
import { installRecorder } from "./game/recorder"
import i18n from "./i18n"
import { client, joinGame, rooms } from "./network"
import Game from "./pages/game"
import store from "./stores"
import { logIn } from "./stores/NetworkStore"
import "./style/index.css"
import "./theme"

installRecorder()

type MatchResult = { id: string; place: number; change: number; rating: number; corrections?: Correction[] }
type Rating = { rating: number; games: number; provisional: boolean; opponentTarget: number; trainingTarget: number; last: MatchResult | null; recent: MatchResult[] }
type LadderReview = {
  rank: number | null
  biggest: { stage: number; lost: number; goldAtFightStart: number; level: number }[]
  advice: { summary: string; turningPoints: string[]; carryover: string; nextDrill: string } | null
  error?: string
}
type Correction = { stage: number; action: string; move: string; why: string }
const signed = (number: number) => number > 0 ? "+" + number : String(number)
type Session = { roomId: string; key: string; uid: string }
const saved = () => {
  try { return JSON.parse(sessionStorage.getItem("pac-training") || "null") as Session | null }
  catch { return null }
}

async function api(path: string, body?: unknown) {
  const response = await fetch("/training/" + path, body === undefined ? {} : {
    method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body)
  })
  const result = await response.json()
  if (!response.ok) throw new Error(result.error)
  return result
}

function Overlay({ session }: { session: Session }) {
  const [visible, show] = useState(false)
  const [busy, setBusy] = useState(false)
  const [advice, setAdvice] = useState<{ move: string; reason?: string; alternative?: string } | null>(null)
  const [status, setStatus] = useState("")
  const [rating, setRating] = useState<Rating | null>(null)
  const [correction, setCorrection] = useState<Correction | null>(null)
  const [mistakes, setMistakes] = useState(() => localStorage.getItem("pac-mistakes") !== "off")
  const send = (data: unknown) => rooms.game?.send("training-control", data)
  const [speed, setSpeed] = useState(3)
  const [manual, setManual] = useState(true)
  React.useEffect(() => {
    const update = () => api("status/" + session.roomId, { key: session.key }).then(s => {
      setStatus(s.policy)
      setRating(s.rating)
    }).catch(() => {})
    const room = rooms.game
    const unbindReview = room?.onMessage<Correction>("training-mistake", setCorrection)
    const unbindRating = room?.onMessage<Rating>("training-rating", setRating)
    send({ type: "mistakes", enabled: mistakes })
    update()
    const interval = window.setInterval(update, 3500)
    return () => {
      clearInterval(interval)
      unbindReview?.()
      unbindRating?.()
    }
  }, [session, mistakes])
  return <div className="training-overlay">
    <div className="training-controls">
      <strong>LOCAL PRACTICE</strong>
      <button title="End preparation or fast-forward the current fight" onClick={() => send({ type: "advance" })}>Ready / skip</button>
      <label>Speed <select value={speed} onChange={event => {
        const speed = Number(event.target.value); setSpeed(speed); send({ type: "speed", speed })
      }}>{[1, 2, 3, 5].map(speed => <option key={speed} value={speed}>{speed}×</option>)}</select></label>
      <label><input type="checkbox" checked={manual} onChange={event => {
        setManual(event.target.checked); send({ type: "manual", enabled: event.target.checked })
      }} /> Manual prep</label>
      <label><input type="checkbox" checked={mistakes} onChange={event => {
        const enabled = event.target.checked
        localStorage.setItem("pac-mistakes", enabled ? "on" : "off")
        setMistakes(enabled)
        if (!enabled) setCorrection(null)
      }} /> Mistake alerts</label>
      <button onClick={async () => {
        setCorrection(null); show(true); setBusy(true)
        try {
          const result = await api("coach/" + session.roomId, { key: session.key })
          setAdvice(result)
        } catch (error) {
          setAdvice({ move: (error as Error).message })
        } finally { setBusy(false) }
      }} disabled={busy}>Engine advice</button>
      <button onClick={() => {
        if (confirm("End this practice game and return to the launcher?")) {
          sessionStorage.removeItem("pac-training")
          void api("close/" + session.roomId, { key: session.key }).finally(() => location.assign("/"))
        }
      }}>New match</button>
    </div>
    <div className="training-status">
      {rating && <strong>Training Elo {rating.rating}{rating.provisional ? " · provisional" : ""}</strong>}
      {rating?.last && <span title={`Last finish: ${rating.last.place}/8`}>{signed(rating.last.change)}</span>}
      {status && <span>{status}</span>}
    </div>
    {correction && mistakes && <section className="training-advice training-correction" role="status">
      <button className="training-close" aria-label="Dismiss correction" onClick={() => setCorrection(null)}>×</button>
      <strong>{correction.move}</strong>
      <p>{correction.why}</p>
    </section>}
    {visible && !correction && <section className="training-advice">
      <button className="training-close" aria-label="Close advice" onClick={() => show(false)}>×</button>
      {busy ? <p>Reading the board…</p> : advice && <>
        <strong>{advice.move}</strong>
        {advice.reason && <p>{advice.reason}</p>}
        {advice.alternative && <p>Alternative · {advice.alternative}</p>}
      </>}
    </section>}
  </div>
}

function TrainingProgress({ rating }: { rating: Rating }) {
  const last = rating.last
  const [review, setReview] = useState<LadderReview | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  return <section className="training-block">
    <header>
      <strong>Training Elo {rating.rating}</strong>
      <span>{Math.min(rating.games, rating.trainingTarget)} / {rating.trainingTarget} practice matches</span>
    </header>
    <progress max={rating.trainingTarget} value={Math.min(rating.games, rating.trainingTarget)} aria-label="Practice matches completed" />
    {last && <details>
      <summary>Last match · {last.place}/8 · {signed(last.change)} Elo · {last.corrections?.length ?? 0} corrections</summary>
      {last.corrections?.length ? <ul>{last.corrections.map((c, index) => <li key={index}>Stage {c.stage} · {c.move}</li>)}</ul> : <p>No high-confidence corrections were recorded.</p>}
    </details>}
    <p>{rating.games >= rating.trainingTarget
      ? "Practice block complete. Play one live ladder game, then import its replay."
      : "After ten practice matches, play one live ladder game and import its replay for review."}</p>
    <label className="training-import">Review ladder replay
      <input type="file" accept=".colreplay" disabled={busy} onChange={async event => {
        const file = event.target.files?.[0]
        event.target.value = ""
        if (!file) return
        setBusy(true); setError(""); setReview(null)
        try {
          const response = await fetch("/training/ladder-review", {
            method: "POST", headers: { "Content-Type": "application/octet-stream" }, body: file
          })
          const result = await response.json()
          if (!response.ok) throw new Error(result.error || "The replay could not be read.")
          setReview(result)
        } catch (failure) { setError((failure as Error).message) }
        finally { setBusy(false) }
      }} />
    </label>
    {busy && <p role="status">Reviewing the replay…</p>}
    {error && <p role="alert">{error}</p>}
    {review && <section className="training-review" aria-live="polite">
      <h2>Ladder review{review.rank ? ` · ${review.rank}/8` : ""}</h2>
      {review.advice && <>
        <p>{review.advice.summary}</p>
        <ul>{review.advice.turningPoints.map((point, index) => <li key={index}>{point}</li>)}</ul>
        <p>{review.advice.carryover}</p>
        <p><b>Next drill</b> {review.advice.nextDrill}</p>
      </>}
      {review.biggest.length > 0 && <details open={!review.advice}>
        <summary>Biggest fights by HP lost</summary>
        <ul>{review.biggest.map(round => <li key={round.stage}>
          Stage {round.stage} · −{round.lost} HP · {round.goldAtFightStart} gold at fight start · Level {round.level}
        </li>)}</ul>
      </details>}
      {review.error && <p>{review.error}. The recorded results are shown above.</p>}
    </section>}
  </section>
}

function Start() {
  const [error, setError] = useState("")
  const [busy, setBusy] = useState(false)
  const [rating, setRating] = useState<Rating | null>(null)
  React.useEffect(() => {
    void api("rating").then(setRating).catch(() => {})
  }, [])
  return <main className="training-start">
    <h1>Auto Chess Practice</h1>
    <p>Play a fresh eight-player game in the original match client.</p>
    {rating && <TrainingProgress rating={rating}/>}
    <button disabled={busy} onClick={async () => {
      setBusy(true); setError("")
      try {
        const session = await api("new", {})
        sessionStorage.setItem("pac-training", JSON.stringify(session))
        location.assign("/game")
      } catch (error) { setError((error as Error).message); setBusy(false) }
    }}>{busy ? "Creating match…" : "Start fresh match"}</button>
    {error && <p role="alert">{error}</p>}
  </main>
}

async function start() {
  await i18n.changeLanguage("en")
  const session = saved()
  const root = createRoot(document.getElementById("root")!)
  if (location.pathname === "/game" && session) {
    try {
      store.dispatch(logIn({ uid: session.uid, displayName: "You" } as Parameters<typeof logIn>[0]))
      const token = sessionStorage.getItem("pac-training-reconnection")
      let room
      if (token) {
        try { room = await client.reconnect<GameState>(token) } catch {}
      }
      room ??= await client.joinById<GameState>(session.roomId, { trainingKey: session.key })
      sessionStorage.setItem("pac-training-reconnection", room.reconnectionToken)
      joinGame(room, 3600)
      root.render(<Provider store={store}><BrowserRouter><Routes><Route path="/game" element={<><Game /><Overlay session={session}/></>} /></Routes></BrowserRouter></Provider>)
      return
    } catch (error) {
      sessionStorage.removeItem("pac-training")
      sessionStorage.removeItem("pac-training-reconnection")
      root.render(<><Start/><p role="alert" className="training-error">{(error as Error).message}</p></>)
      return
    }
  }
  sessionStorage.removeItem("pac-training-reconnection")
  root.render(<Start/>)
}
void start()
