import { execFileSync } from "node:child_process";
import { appendFileSync, readFileSync } from "node:fs";

const versionPattern = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
const commitPattern = /^[0-9a-f]{40}$/;

export function compareVersions(a, b) {
  const left = a.split(".").map(BigInt);
  const right = b.split(".").map(BigInt);
  for (const [index, value] of left.entries()) {
    if (value !== right[index]) return value > right[index] ? 1 : -1;
  }
  return 0;
}

export function planRelease({ baseline, sha, releases, tags, isAncestor }) {
  if (!versionPattern.test(baseline) || !commitPattern.test(sha))
    throw new Error("Invalid release baseline or source commit");
  const byVersion = new Map();
  for (const { tag_name: version, target_commitish: source, draft, prerelease } of releases) {
    if (!versionPattern.test(version)) continue;
    if (byVersion.has(version) || prerelease)
      throw new Error(`Unexpected release state for ${version}`);
    byVersion.set(version, { version, source, published: !draft });
  }
  for (const { version, source } of tags) {
    if (!versionPattern.test(version)) continue;
    const release = byVersion.get(version);
    if (release && commitPattern.test(release.source) && release.source !== source)
      throw new Error(`Release and tag disagree for ${version}`);
    byVersion.set(version, { ...release, version, source });
  }

  const used = [...byVersion.values()].sort((a, b) => compareVersions(b.version, a.version));
  const latest = used.find((entry) => entry.published);
  if (latest) {
    if (!commitPattern.test(latest.source))
      throw new Error(`Cannot identify source commit for ${latest.version}`);
    if (isAncestor(sha, latest.source)) return null;
    if (!isAncestor(latest.source, sha))
      throw new Error(`Main no longer descends from released version ${latest.version}`);
  }

  const [highest] = used;
  if (highest?.source === sha) return { version: highest.version, previous: latest?.source };
  if (!highest || compareVersions(baseline, highest.version) > 0)
    return { version: baseline, previous: latest?.source };
  const [major, minor, patch] = highest.version.split(".");
  return { version: `${major}.${minor}.${BigInt(patch) + 1n}`, previous: latest?.source };
}

const git = (...args) => execFileSync("git", args, { encoding: "utf8" }).trim();
function isAncestor(a, b) {
  try {
    git("merge-base", "--is-ancestor", a, b);
    return true;
  } catch (error) {
    if (error.status === 1) return false;
    throw error;
  }
}

export function loadReleasePlan() {
  const { GITHUB_REF: ref, GITHUB_SHA: sha, GITHUB_REPOSITORY: repo } = process.env;
  if (ref !== "refs/heads/main" || git("rev-parse", "HEAD") !== sha)
    throw new Error("Release requires a checkout of the triggering main commit");

  const gitTags = git("for-each-ref", "--format=%(refname:short)", "refs/tags");
  const tags = gitTags.split("\n").filter((version) => versionPattern.test(version)).map((version) => ({
    version,
    source: git("rev-parse", `refs/tags/${version}^{commit}`),
  }));
  const releases = JSON.parse(execFileSync("gh", [
    "api", "--paginate", "--slurp", `repos/${repo}/releases?per_page=100`,
  ], { encoding: "utf8" })).flat();
  const { version: baseline } = JSON.parse(readFileSync("package.json", "utf8"));
  return planRelease({ baseline, sha, tags, releases, isAncestor });
}

if (process.argv[2] === "plan") {
  const plan = loadReleasePlan();
  if (plan) {
    appendFileSync(process.env.GITHUB_OUTPUT,
      `version=${plan.version}\nprevious=${plan.previous ?? ""}\n`);
    console.log(`Release version: ${plan.version}`);
  } else {
    console.log("This source is already published or superseded.");
  }
}
