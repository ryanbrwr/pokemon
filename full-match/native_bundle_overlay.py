"""Compile checked native runner sources against a retained Boat workspace."""

import shutil


NATIVE_OVERLAY = r"""
pac_compile_overlay() {
  inputs=$1
  pending="$inputs/native-overlay.$$.cjs"
  node -e '
const fs = require("node:fs"), path = require("node:path"), esbuild = require("./.upstream/node_modules/esbuild");
const inputs = process.argv[1];
esbuild.build({entryPoints:["full-match/self-play.ts"],bundle:true,platform:"node",format:"cjs",
  packages:"external",tsconfig:"tsconfig.full.json",outfile:process.argv[2],logLevel:"warning",
  plugins:[{name:"native-overlay-sources",setup(build){
    build.onResolve({filter:/^\.\/(rust-game|rust-combat|formation-cache|search-tape|move-visit-history|stage20-town-economy|early-market)$/}, ({path:request,resolveDir}) => {
      const target=path.resolve("full-match",path.basename(request)+".ts");
      if (resolveDir === path.dirname(target) && fs.existsSync(path.join(inputs,path.basename(target)))) return {path:target};
    });
    build.onLoad({filter:/(full-match\/(self-play|reinforcement|option-residual|search-tape|move-visit-history|stage20-town-economy|early-market|room|formation|formation-cache|combat-lineup|rust-combat|rust-game)|engine)\.ts$/}, ({path:source}) => {
      if (path.basename(source) === "engine.ts" && source !== path.resolve("engine.ts")) return;
      const replacement=path.join(inputs,path.basename(source));
      if (fs.existsSync(replacement)) return {
        contents:fs.readFileSync(replacement,"utf8"), loader:"ts", resolveDir:path.dirname(source)
      };
    });
  }}],
}).catch(error => { console.error(error); process.exitCode=1; });
' "$inputs" "$pending"
  mv "$pending" "$inputs/native-overlay.cjs"
  export PAC_NATIVE_BUNDLE="$PWD/$inputs/native-overlay.cjs"
}
"""


def copy_overlay_sources(root, destination, include_lineup=False):
    shutil.copyfile(root / "engine.ts", destination / "engine.ts")
    filenames = ("self-play.ts", "search-tape.ts", "reinforcement.ts", "option-residual.ts", "move-visit-history.ts", "stage20-town-economy.ts", "early-market.ts",
                 "room.ts", "formation.ts", "formation-cache.ts", "rust-combat.ts", "rust-game.ts")
    if include_lineup:
        filenames += ("combat-lineup.ts",)
    for filename in filenames:
        shutil.copyfile(root / "full-match" / filename, destination / filename)
