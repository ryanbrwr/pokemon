// Recreate the ambient season of the Linux recording for the unmodified upstream GameRoom.
// Explicit dates and Date.now retain their usual behavior, including the oracle's clock.
const recordedDay = new Date(2026, 10, 25, 12).getTime()
globalThis.Date = new Proxy(Date, {
  construct(target, args, subclass) {
    return Reflect.construct(target, args.length ? args : [recordedDay], subclass)
  },
})
