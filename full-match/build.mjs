import { readFile, writeFile, mkdir, copyFile } from 'node:fs/promises'
import { join } from 'node:path'
import { build } from '../.full-upstream/node_modules/esbuild/lib/main.js'

const root = process.cwd()
const upstream = join(root, '.full-upstream')
const src = join(upstream, 'app/public/src')
const out = join(root, '.full-build')
await mkdir(out, { recursive: true })
await copyFile(join(root, 'full-match/client.tsx'), join(src, 'training-entry.tsx'))
await copyFile(join(root, 'full-match/client.css'), join(out, 'training-client.css'))
const upstreamPage = join(src, 'pages/game.tsx')
const marker = '    const afterPlayers = new Array<IAfterGamePlayer>()'
const patch = `    if (window.location.port === "47834" || document.getElementById("training-client")) {
      sessionStorage.removeItem("pac-training")
      sessionStorage.removeItem("pac-training-reconnection")
      if (room?.connection.isOpen) await room.leave()
      window.location.assign("/")
      return
    }
`
const page = await readFile(upstreamPage, 'utf8')
const plugin = { name: 'local-game-link', setup(builder) {
  builder.onLoad({ filter: /[\\/]pages[\\/]game\.tsx$/ }, () => ({
    contents: page.replace(marker, patch + marker), loader: 'tsx', resolveDir: join(src, 'pages')
  }))
}}
if (!page.includes(marker)) throw new Error('The pinned client no longer matches the local leave hook')
const common = { absWorkingDir: upstream, bundle: true, minify: true, target: 'es2016', logLevel: 'warning' }
await Promise.all([
  build({ ...common, entryPoints: [join(src, 'training-entry.tsx')], outfile: join(out, 'training.js'),
    external: ['assets/*', '/assets/*'], plugins: [plugin], define: { 'process.env': '{}', 'process.env.NODE_ENV': '"production"' }
  }),
  build({ ...common, entryPoints: [join(src, 'game/recorder.worker.ts')], outfile: join(out, 'recorder.worker.js') })
])
let template = await readFile(join(upstream, 'app/views/index.html'), 'utf8')
template = template.replace(/<meta name="google-site-verification"[^>]*>/, '<meta id="training-client">')
  .replace('href="index.css"', 'href="/training.css"><link rel="stylesheet" href="/training-client.css"')
  .replace('src="index.js"', 'src="/training.js"').replace('<title>Pokemon: Auto Chess</title>', '<title>Auto Chess · Full Match Practice</title>')
await writeFile(join(out, 'index.html'), template)
