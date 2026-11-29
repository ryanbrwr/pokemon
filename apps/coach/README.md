# Pokémon Auto Chess Coach

A read-only coach for the browser game at [pokemon-auto-chess.com](https://pokemon-auto-chess.com/). It gives a suggested move, why it helps, and what would change the call.

## Play with the coach

1. Double-click **Start Coach.command** on this Mac. This opens the coach in desktop Chrome. Keep the launcher’s Terminal window running. You can also start it from this directory with `node server.mjs` and open `http://127.0.0.1:47831`.
2. Choose **Open game** to put Pokémon Auto Chess in its own Chrome tab. You can use an already-open game tab.
3. Select **Share game tab** and pick the game from Chrome’s tab sharing list. Choose **Analyze now** for one tip, or enable **Auto-coach** to analyze at most one changed frame every 18 seconds, with one request at a time.
4. Keep the coach in a separate visible Chrome window alongside the game for steady background updates. **Read tips aloud** speaks the action and its reason. You can also add a question, such as “Should I roll for a 2-star or level?”
5. Select **Stop sharing** to end live capture. **Use screenshot** analyzes a selected image without live sharing.

Requires Node.js 22 or later, desktop Chrome for tab sharing, and the Codex CLI signed in with ChatGPT. The launcher uses the bundled Codex CLI if it is unavailable on PATH. Run `codex login status` to check sign-in. Set `PAC_COACH_CODEX` if your executable is elsewhere. Each analyzed image is processed via your Codex session and can count toward your usage limit.

The local server only listens on the loopback address. Frames are sent to Codex for analysis and temporarily written locally for the CLI. The app removes those temporary files after each request and does not keep match history. Previewing a shared tab sends images only when you analyze manually or turn on Auto-coach.

The coach reads pixels from the selected tab. Small UI text, animations and busy fights can make a frame hard to interpret. It uses patch 6.11.2 strategy guidance and can take several seconds per tip. If a round changes before a tip arrives, use the displayed capture time to judge whether it still applies. A clearer screenshot or a question with the visible gold, level or units can help.

[Game source](https://github.com/keldaanCommunity/pokemonAutoChess) · [Shop odds](https://github.com/keldaanCommunity/pokemonAutoChess/blob/master/app/config/game/shop.ts)
