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
    build.onLoad({filter:/full-match\/(self-play|reinforcement)\.ts$/}, ({path:source}) => ({
      contents:fs.readFileSync(path.join(inputs,path.basename(source)),"utf8"),
      loader:"ts",resolveDir:path.dirname(source),
    }));
  }}],
}).catch(error => { console.error(error); process.exitCode=1; });
' "$inputs" "$pending"
  mv "$pending" "$inputs/native-overlay.cjs"
  export PAC_NATIVE_BUNDLE="$PWD/$inputs/native-overlay.cjs"
}
"""


def copy_overlay_sources(root, destination):
    for filename in ("self-play.ts", "reinforcement.ts"):
        shutil.copyfile(root / "full-match" / filename, destination / filename)
