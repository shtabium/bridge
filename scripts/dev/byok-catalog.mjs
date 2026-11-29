import { readFile } from "node:fs/promises";
import { readFileSync } from "node:fs";
import { resolve, join } from "node:path";
import { homedir } from "node:os";
import { transform } from "esbuild";

export function configCandidates(root, env = process.env) {
  if (env.BRIDGE_DEV_BYOK_CONFIG)
    return [resolve(root, env.BRIDGE_DEV_BYOK_CONFIG)];
  const data =
    process.platform === "win32"
      ? env.LOCALAPPDATA
      : env.XDG_DATA_HOME || join(homedir(), ".local/share");
  return [
    resolve(root, ".bridge-dev/byok-config.jsonc"),
    ...(data ? [join(data, "ShtabiumBridge/byok-config.jsonc")] : []),
  ];
}

const metadataSchema = JSON.parse(
  readFileSync(
    new URL(
      "../../packages/bridge-contracts/src/byok-config.schema.json",
      import.meta.url,
    ),
    "utf8",
  ),
);
// Project the documented metadata contract; unknown fields (including credentials)
// never leave the local server. Bound strings/arrays even for malformed files.
function metadata(value, schema) {
  if (value == null) return null;
  if (schema.$ref)
    return metadata(value, metadataSchema.$defs[schema.$ref.split("/").at(-1)]);
  if (schema.anyOf)
    return metadata(
      value,
      schema.anyOf.find((s) => s.type !== "null"),
    );
  if (Array.isArray(value))
    return schema.items
      ? value.slice(0, 2000).map((v) => metadata(v, schema.items))
      : [];
  if (
    typeof value === "object" &&
    schema.additionalProperties &&
    typeof schema.additionalProperties === "object"
  )
    return Object.fromEntries(
      Object.entries(value)
        .slice(0, 128)
        .map(([key, v]) => [
          key.slice(0, 128),
          metadata(v, schema.additionalProperties),
        ]),
    );
  if (typeof value === "object")
    return Object.fromEntries(
      Object.entries(schema.properties ?? {})
        .filter(([key]) => Object.hasOwn(value, key))
        .map(([key, spec]) => [key, metadata(value[key], spec)]),
    );
  if (typeof value === "string") return value.slice(0, 4096);
  return typeof value === "boolean" ||
    (typeof value === "number" && Number.isFinite(value))
    ? value
    : null;
}

/** Only explicit public fields leave the dev server. It never reads a credential store. */
export function publicCatalog(value) {
  const text = (v) => (typeof v === "string" ? v.slice(0, 256) : "");
  const number = (v) => (Number.isSafeInteger(v) && v >= 0 ? v : 0);
  if (
    value?.version !== 1 ||
    !Array.isArray(value.providers) ||
    value.providers.length > 64
  )
    throw Error("Invalid BYOK configuration");
  const providers = value.providers.map((p) => {
    const url = new URL(p.baseUrl);
    if (
      url.username ||
      url.password ||
      url.search ||
      url.hash ||
      !["http:", "https:"].includes(url.protocol)
    )
      throw Error("Invalid provider endpoint");
    const models = (p.models ?? []).slice(0, 2000).map((m) => {
      const price = m.pricing;
      const amount = (v) =>
        typeof v === "string" && /^\d+(\.\d+)?$/.test(v) ? v : null;
      const caps = Object.fromEntries(
        [
          "streaming",
          "tools",
          "functionCalling",
          "structuredOutputs",
          "vision",
          "previousResponseId",
        ].map((k) => [k, m.capabilities?.[k] === true]),
      );
      return {
        id: text(m.id),
        label: text(m.label),
        enabled: m.enabled === true,
        lifecycle: text(m.lifecycle),
        catalogRevision: text(m.catalogRevision),
        reasoning: m.reasoning
          ? metadata(m.reasoning, metadataSchema.$defs.ReasoningConfig)
          : null,
        requestOptions: m.requestOptions
          ? metadata(m.requestOptions, metadataSchema.$defs.ByokRequestOptions)
          : null,
        modelParameters: Object.fromEntries(
          (m.reasoning?.parameters ?? [])
            .filter((p) => typeof m.modelParameters?.[p.key] === "string")
            .map((p) => [p.key, m.modelParameters[p.key].slice(0, 4096)]),
        ),
        capabilities: caps,
        limits: {
          contextTokens: number(m.limits?.contextTokens),
          maxOutputTokens: number(m.limits?.maxOutputTokens),
          requestBodyBytes: number(m.limits?.requestBodyBytes),
          maxImages: number(m.limits?.maxImages),
          maxInlineImageBytes:
            m.limits?.maxInlineImageBytes == null
              ? null
              : number(m.limits.maxInlineImageBytes),
          maxFileBytes:
            m.limits?.maxFileBytes == null
              ? null
              : number(m.limits.maxFileBytes),
          maxTotalFileBytes:
            m.limits?.maxTotalFileBytes == null
              ? null
              : number(m.limits.maxTotalFileBytes),
          fileInputs: m.limits?.fileInputs === true,
        },
        pricing:
          price &&
          amount(price.inputPer1M) &&
          amount(price.outputPer1M) &&
          /^[A-Z]{3}$/.test(price.currency)
            ? {
                currency: price.currency,
                inputPer1M: amount(price.inputPer1M),
                outputPer1M: amount(price.outputPer1M),
                cachedInputPer1M: amount(price.cachedInputPer1M),
                effectiveAt: text(price.effectiveAt),
                source: "local-configuration",
                policy: price.policy
                  ? metadata(price.policy, metadataSchema.$defs.ByokPricePolicy)
                  : null,
              }
            : null,
      };
    });
    return {
      id: text(p.id),
      name: text(p.name),
      baseUrl: url.toString().replace(/\/$/, ""),
      protocol: text(p.protocol),
      enabled: p.enabled === true,
      testOnStartup: p.testOnStartup === true,
      allowInsecureLoopback: p.transport?.allowInsecureLoopback === true,
      models,
    };
  });
  return {
    providers,
    display: {
      currency: /^[A-Z]{3}$/.test(value.display?.currency)
        ? value.display.currency
        : "USD",
      tokenUnit: value.display?.tokenUnit === 1000 ? 1000 : 1000000,
    },
  };
}

export async function createCatalogReader(root) {
  const source = await readFile(
    resolve(root, "packages/bridge-contracts/src/jsonc.ts"),
    "utf8",
  );
  const { code } = await transform(source, { loader: "ts", format: "esm" });
  const { parseJsonc } = await import(
    "data:text/javascript;base64," + Buffer.from(code).toString("base64")
  );
  return async () => {
    for (const path of configCandidates(root)) {
      try {
        const raw = await readFile(path, "utf8");
        if (Buffer.byteLength(raw) > 2_000_000)
          throw Error("Configuration too large");
        return { source: "local", ...publicCatalog(parseJsonc(raw)) };
      } catch (error) {
        if (error.code === "ENOENT") continue;
        return {
          source: "invalid",
          error:
            "BYOK configuration is invalid. Fix the local JSONC and save again.",
        };
      }
    }
    return { source: "bundled" };
  };
}
