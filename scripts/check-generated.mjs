import { readFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
const paths = [
  "packages/bridge-contracts/src/generated.ts",
  "packages/bridge-contracts/src/schema.json",
  "packages/bridge-contracts/src/byok-config.schema.json",
  "packages/bridge-contracts/src/request-fixture.json",
];
const before = paths.map((path) => readFileSync(path, "utf8"));
execFileSync(
  "cargo",
  ["run", "--locked", "-q", "-p", "bridge-core", "--bin", "generate-contracts"],
  { stdio: "inherit" },
);
if (paths.some((path, index) => readFileSync(path, "utf8") !== before[index])) {
  throw new Error(
    "Generated contracts drift; run npm run contracts:generate and review changes.",
  );
}
