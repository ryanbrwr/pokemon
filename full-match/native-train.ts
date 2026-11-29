// Compatibility launcher for existing tsx training commands.
import { spawnSync } from "node:child_process"
import { existsSync } from "node:fs"
import { homedir } from "node:os"
import { join } from "node:path"

export function runNativeTrainer(command: string, args: string[]) {
  const projectCrate = join(process.cwd(), "sim-rs")
  const root = existsSync(join(projectCrate, "Cargo.toml")) ? projectCrate : join(__dirname, "..", "sim-rs")
  const binary = process.env.PAC_TRAIN_BIN || join(root, "target", "release", "pac-train")
  const installedCargo = join(homedir(), ".cargo", "bin", "cargo")
  const cargo = existsSync(installedCargo) ? installedCargo : "cargo"
  const result = existsSync(binary)
    ? spawnSync(binary, [command, ...args], { stdio: "inherit" })
    : spawnSync(cargo, ["run", "--quiet", "--release", "--manifest-path", join(root, "Cargo.toml"),
      "--bin", "pac-train", "--", command, ...args], { stdio: "inherit" })
  if (result.error) throw result.error
  process.exitCode = result.status ?? 1
}
