import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { previewPort, ownerRecord, removeOwner } from "./lifecycle.mjs";

const root = fileURLToPath(new URL("../../", import.meta.url));
try {
  const port = previewPort();
  let owner;
  try {
    owner = JSON.parse(await readFile(ownerRecord(root, port), "utf8"));
  } catch (error) {
    if (error.code !== "ENOENT") throw error;
    console.log(
      "[preview] No recorded server for this project on port " +
        port +
        ". Already stopped, or an older server needs Ctrl+C in its original terminal.",
    );
    process.exit(0);
  }
  const base = "http://127.0.0.1:" + port;
  const identity = async () => {
    try {
      const response = await fetch(base + "/__identity", {
        signal: AbortSignal.timeout(1500),
      });
      if (!response.ok) return null;
      return await response.json();
    } catch {
      return null;
    }
  };
  const current = await identity();
  if (!current) {
    await removeOwner(root, owner);
    console.log(
      "[preview] This project's recorded server is no longer reachable. No process was killed.",
    );
  } else if (
    current.product !== owner.product ||
    current.workspace !== owner.workspace ||
    current.instance !== owner.instance
  ) {
    throw Error(
      "Port " + port + " belongs to a different server. It was left untouched.",
    );
  } else {
    const response = await fetch(base + "/__stop", {
      method: "POST",
      headers: { "X-Bridge-Dev-Token": owner.token },
      signal: AbortSignal.timeout(3000),
    });
    if (!response.ok)
      throw Error(
        "The server rejected shutdown (" +
          response.status +
          "). No process was killed.",
      );
    let stopped = false;
    for (let attempt = 0; attempt < 50; attempt++) {
      const next = await identity();
      if (!next || next.instance !== owner.instance) {
        stopped = true;
        break;
      }
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    if (!stopped)
      throw Error(
        "Shutdown was requested but is not confirmed. Check the original server terminal.",
      );
    await removeOwner(root, owner);
    console.log(
      "[preview] Development Studio stopped on port " +
        port +
        ". You can run npm run dev again.",
    );
  }
} catch (error) {
  console.error("[preview] Could not stop: " + error.message);
  process.exitCode = 1;
}
