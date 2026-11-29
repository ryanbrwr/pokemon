#!/bin/zsh
cd -- "${0:A:h}" || exit 1
export PATH="$HOME/.local/node/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
if ! command -v codex >/dev/null 2>&1 && [[ -z "$PAC_COACH_CODEX" ]]; then
  bundled_codex="/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex"
  if [[ -x "$bundled_codex" ]]; then
    export PAC_COACH_CODEX="$bundled_codex"
  fi
fi
exec node server.mjs --open
