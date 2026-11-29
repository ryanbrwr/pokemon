// The original calibration room allocates UUIDs before collect() starts.
// Use the recorder's ordered identifier stream from the seeded room boundary.
let counter = 0
Object.defineProperty(globalThis.crypto, "randomUUID", {
  value: () => "u" + String(++counter).padStart(5, "0")
})
process._resetPracticeUUID = () => { counter = 0 }
