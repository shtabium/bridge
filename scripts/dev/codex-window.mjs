import { execFile } from "node:child_process";
import { readFile } from "node:fs/promises";
import { promisify } from "node:util";
const exec = promisify(execFile);
let pending,
  cached,
  measuredAt = 0;
export async function codexWindowSize() {
  if (pending) return pending;
  if (cached && Date.now() - measuredAt < 2000) return cached;
  pending = (async () => {
    const powershell =
      process.platform === "win32"
        ? "powershell.exe"
        : process.platform === "linux" && process.env.WSL_DISTRO_NAME
          ? "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe"
          : null;
    if (!powershell)
      return {
        available: false,
        reason:
          "Like in Codex currently measures Windows / WSL hosts. Use manual viewport sizes on this OS.",
      };
    try {
      const script = await readFile(
        new URL("./measure-codex.ps1", import.meta.url),
        "utf8",
      );
      const { stdout } = await exec(
        powershell,
        [
          "-NoProfile",
          "-NonInteractive",
          "-EncodedCommand",
          Buffer.from(script, "utf16le").toString("base64"),
        ],
        { timeout: 8000, maxBuffer: 65536, windowsHide: true },
      );
      const data = JSON.parse(stdout.trim());
      if (
        !Number.isInteger(data.width) ||
        !Number.isInteger(data.height) ||
        data.width < 700 ||
        data.width > 16384 ||
        data.height < 400 ||
        data.height > 16384
      )
        throw Error("Invalid Codex window measurement.");
      return { available: true, ...data };
    } catch {
      return {
        available: false,
        reason:
          "Could not measure an official Codex main window. Open or restore Codex, then click Refresh size. No default size was guessed.",
      };
    }
  })();
  try {
    cached = await pending;
    measuredAt = Date.now();
    return cached;
  } finally {
    pending = undefined;
  }
}
