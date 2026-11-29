import { readFileSync } from "node:fs"

import schema from "./benchmark/policy-schema.json"

type Key = keyof typeof schema
export type Policy = Record<Key, number>
const keys = Object.keys(schema) as Key[]
export const policyBounds = Object.fromEntries<readonly [number, number]>(
  keys.map(key => [key, [schema[key].min, schema[key].max]])
) as Record<Key, readonly [number, number]>
export const baselinePolicy: Readonly<Policy> = Object.fromEntries(
  keys.map(key => [key, schema[key].default])
) as Policy
const optionalSettings = Object.fromEntries(
  keys.filter(key => !schema[key].required).map(key => [key, schema[key].default])
)
const file = process.env.PAC_FULL_POLICY
export const deployedPolicy = file ? readPolicy(file) : baselinePolicy

export function readPolicy(path: string): Readonly<Policy> {
  const saved = JSON.parse(readFileSync(path, "utf8"))
  // Retain compatibility with profiles trained before the optional search settings.
  const policy = { ...optionalSettings, ...saved }
  for (const key of keys) {
    const [min, max] = policyBounds[key]
    if (!Number.isInteger(policy[key]) || policy[key] < min || policy[key] > max) {
      throw new Error("Invalid opponent policy setting " + key)
    }
  }
  return Object.freeze(policy)
}
