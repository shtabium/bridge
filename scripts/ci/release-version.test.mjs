import assert from "node:assert/strict";
import test from "node:test";
import { planRelease } from "./release-version.mjs";

const [older, previous, current, unrelated] = ["a", "b", "c", "d"].map((c) => c.repeat(40));
const chain = [older, previous, current];
const isAncestor = (a, b) => a === b ||
  (chain.includes(a) && chain.includes(b) && chain.indexOf(a) < chain.indexOf(b));
const release = (version, source, draft = false, prerelease = false) => ({
  tag_name: version, target_commitish: source, draft, prerelease,
});
const tag = (version, source) => ({ version, source });
const plan = (overrides = {}) => planRelease({
  baseline: "0.1.0", sha: current, releases: [], tags: [], isAncestor, ...overrides,
});

test("the historical preview does not consume the first stable number", () => {
  assert.deepEqual(plan({
    releases: [release("bridge-main-67", previous, false, true)],
    tags: [tag("bridge-main-67", previous)],
  }), { version: "0.1.0", previous: undefined });
});

test("the next version uses numeric ordering and supports a higher committed floor", () => {
  const releases = [release("0.1.9", older), release("0.1.10", previous)];
  assert.deepEqual(plan({ releases }), { version: "0.1.11", previous });
  assert.deepEqual(plan({ releases, baseline: "0.2.0" }), { version: "0.2.0", previous });
});

test("retries keep a reserved tag whether or not the draft was created", () => {
  const tags = [tag("0.1.1", current)];
  const releases = [release("0.1.0", previous)];
  assert.deepEqual(plan({ tags, releases }), { version: "0.1.1", previous });
  assert.deepEqual(plan({ tags, releases: [...releases, release("0.1.1", current, true)] }),
    { version: "0.1.1", previous });
});

test("a published source or an older queued run cannot publish again", () => {
  const releases = [release("0.1.1", current)];
  assert.equal(plan({ releases }), null);
  assert.equal(plan({ releases, sha: previous }), null);
});

test("a rewrite or disagreement about a released tag refuses to publish", () => {
  assert.throws(() => plan({ releases: [release("0.1.0", unrelated)] }), /no longer descends/);
  assert.throws(() => plan({
    releases: [release("0.1.0", previous)],
    tags: [tag("0.1.0", older)],
  }), /disagree/);
});
