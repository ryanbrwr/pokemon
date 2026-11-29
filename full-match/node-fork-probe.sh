set -eu
mkdir probe && cd probe && npm init -y >/dev/null 2>&1 && npm install koffi >&2
cat > probe.cjs <<'JS'
const koffi = require("koffi"), fs = require("fs");
const libc = koffi.load("libc.so.6");
const fork = libc.func("int fork()"), waitpid = libc.func("int waitpid(int, _Out_ int *, int)"), exit = libc.func("void _exit(int)");
// A warm heap stands in for a mid-game simulator state.
const state = Array.from({ length: 200000 }, (_, i) => ({ id: i, value: Math.sin(i) }));
let seed = 12345; const random = () => (seed = (seed * 1103515245 + 12345) & 0x7fffffff) / 0x7fffffff;
for (let i = 0; i < 1000; i++) random();
const start = Date.now(); const children = [];
for (let branch = 0; branch < 16; branch++) {
  const pid = fork();
  if (pid === 0) {
    let total = 0; for (let i = 0; i < 3e7; i++) total += random() * state[i % state.length].value;
    for (let i = 0; i < 50; i++) { const junk = Array.from({ length: 100000 }, (_, k) => ({ k })); total += junk.length; }
    fs.writeFileSync("branch-" + branch + ".json", JSON.stringify({ branch, total, next: random() }));
    exit(0);
  }
  children.push(pid);
}
const status = [0]; for (const pid of children) waitpid(pid, status, 0);
const results = Array.from({ length: 16 }, (_, b) => JSON.parse(fs.readFileSync("branch-" + b + ".json")));
console.log("FORK_OK " + JSON.stringify({ branches: results.length, identical: new Set(results.map(r => r.total + ":" + r.next)).size === 1, ms: Date.now() - start }));
JS
node --single-threaded probe.cjs
