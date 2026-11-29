import { closeSync, mkdirSync, openSync } from "node:fs";
import { createHash } from "node:crypto";
import { dirname, join, resolve } from "node:path";
import { spawnSync } from "node:child_process";

const targetDirectory = resolve(
  process.env.CARGO_TARGET_DIR?.trim() || "target",
);
process.env.CARGO_TARGET_DIR = targetDirectory;
if (!process.env.NODE_OPTIONS?.trim())
  process.env.NODE_OPTIONS = "--max-old-space-size=4096";
const lockFile = join(targetDirectory, ".bridge-workspace-build.lock");
const lockKey = createHash("sha256")
  .update(targetDirectory.toLowerCase())
  .digest("hex")
  .slice(0, 16);
mkdirSync(dirname(lockFile), { recursive: true });
if (process.platform === "darwin") closeSync(openSync(lockFile, "a"));

let result;
if (process.platform === "win32") {
  const lockScript = String.raw`
$ErrorActionPreference = 'Stop'
$bridgeMutex = [Threading.Mutex]::new($false, 'Local\ShtabiumBridgeWorkspaceBuild_${lockKey}')
$bridgeOwnsMutex = $false
$bridgeExitCode = 1
try {
  try { $bridgeOwnsMutex = $bridgeMutex.WaitOne(0) } catch [Threading.AbandonedMutexException] { $bridgeOwnsMutex = $true }
  if (-not $bridgeOwnsMutex) {
    [Console]::Error.WriteLine('Another check or Windows build owns this Cargo target. Wait for its terminal to finish; do not start a duplicate.')
    $bridgeExitCode = 73
  } else {
    & npm.cmd run check:serial
    $bridgeExitCode = $LASTEXITCODE
  }
} finally {
  if ($bridgeOwnsMutex) { $bridgeMutex.ReleaseMutex() }
  $bridgeMutex.Dispose()
}
exit $bridgeExitCode
`;
  result = spawnSync(
    "powershell.exe",
    ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", lockScript],
    { stdio: "inherit" },
  );
} else {
  const lockCommand = process.platform === "darwin" ? "lockf" : "flock";
  const lockArguments =
    process.platform === "darwin"
      ? ["-n", lockFile, "npm", "run", "check:serial"]
      : ["-n", "-E", "73", lockFile, "npm", "run", "check:serial"];
  result = spawnSync(lockCommand, lockArguments, { stdio: "inherit" });
}

if (result.error) {
  throw new Error(
    `Could not acquire the workspace build lock with the platform lock utility: ${result.error.message}`,
  );
}
if (
  result.status === 73 ||
  (process.platform === "darwin" && result.status === 75)
) {
  console.error(
    "Another check or Windows build owns this Cargo target. Wait for its terminal to finish; do not start a duplicate.",
  );
}
process.exitCode = result.status ?? 1;
