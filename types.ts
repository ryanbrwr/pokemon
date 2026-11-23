export type Unit = {
  id: string
  name: string
  x: number
  y: number
  stars?: number
  items: string[]
  types?: string[]
  stats?: Record<string, number>
  skill?: string
  passive?: string
  dishes?: string[]
  values?: Record<string, number | string | boolean>
}

export type Side = {
  name: string
  elo?: number
  role?: string
  units: Unit[]
  items: string[]
  bonuses?: [string, number][]
  lightX?: number
  lightY?: number
  region?: string
  level?: number
  fairyWands?: string[]
}

export type Scenario = {
  id: string
  label: string
  stage: number
  hp: number
  hpAfter?: number
  gold: number
  shop: string[]
  xp: number
  freeRolls: number
  additions: string[]
  player: Side
  opponent: Side
  original: string
  weather: string
  rule: string | null
  playerWasRed: boolean
}

export type Bot = {
  id: string
  name: string
  author: string
  elo: number
  steps: { roundsRequired: number; board: { name: string; x: number; y: number; items?: string[] }[] }[]
}
