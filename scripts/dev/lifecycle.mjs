import { readFile, mkdir, writeFile, unlink } from "node:fs/promises";
import { resolve, join } from "node:path";
import { randomUUID, randomBytes, createHash } from "node:crypto";

export function previewPort(args = process.argv) {
  const index = args.indexOf("--port");
  const port = Number(index < 0 ? 5173 : args[index + 1]);
  if (!Number.isInteger(port) || port < 1 || port > 65535)
    throw Error("Use --port <1-65535>.");
  return port;
}
export function ownerRecord(root, port) {
  return join(root, ".bridge-dev", port + ".json");
}
export function previewOwner(root, port) {
  return {
    product: "shtabium-bridge-preview",
    workspace: createHash("sha256").update(resolve(root)).digest("hex"),
    instance: randomUUID(),
    token: randomBytes(32).toString("hex"),
    port,
  };
}
export async function saveOwner(root, owner) {
  await mkdir(join(root, ".bridge-dev"), { recursive: true, mode: 0o700 });
  await writeFile(ownerRecord(root, owner.port), JSON.stringify(owner), {
    mode: 0o600,
  });
}
export async function removeOwner(root, owner) {
  try {
    const current = JSON.parse(
      await readFile(ownerRecord(root, owner.port), "utf8"),
    );
    if (current.instance === owner.instance)
      await unlink(ownerRecord(root, owner.port));
  } catch (error) {
    if (error.code !== "ENOENT") throw error;
  }
}
