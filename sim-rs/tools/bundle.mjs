// Bundles a lab entry point for node (esbuild --bundle --platform=node --format=cjs --packages=external),
// and also keeps imports written as paths into node_modules ("../.full-upstream/node_modules/colyseus")
// external, as bare package names. Bundling those copies would load a second colyseus/schema instance and,
// with colyseus 0.18, trip ERR_REQUIRE_ESM_RACE_CONDITION on @colyseus/redis-presence.
// Usage (from the lab root): node sim-rs/tools/bundle.mjs <entry.ts> <out.cjs>
import { build } from "../../.full-upstream/node_modules/esbuild/lib/main.js"

const [entry, outfile] = process.argv.slice(2)
if (!entry || !outfile) throw new Error("usage: bundle.mjs <entry.ts> <out.cjs>")
const nodeModulesPaths = {
  name: "node-modules-paths-external",
  setup(b) {
    b.onResolve({ filter: /node_modules\// }, args => ({ path: args.path.replace(/^.*node_modules\//, ""), external: true }))
  },
}
await build({
  entryPoints: [entry], outfile, bundle: true, platform: "node", format: "cjs", packages: "external",
  tsconfig: "tsconfig.full.json", logLevel: "warning", plugins: [nodeModulesPaths],
})
