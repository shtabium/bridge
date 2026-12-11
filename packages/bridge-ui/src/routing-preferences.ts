/** Saved route preferences, validated by the helper before a request is admitted. */
export type RoutingPreferences = {
  provider: string | null;
  model: string | null;
  route: string | null;
  unit: number;
  defaultRoute?: "native" | "development";
  /** Legacy field accepted so older saved routing preferences remain usable. */
  fallback?: boolean;
};
export function readRoutingPreferences(
  storage: Pick<Storage, "getItem"> | undefined,
  key: string,
): RoutingPreferences | null {
  try {
    const raw = storage?.getItem(key);
    if (!raw || raw.length > 8192) return null;
    const value = JSON.parse(raw);
    const id = (v: unknown) =>
      v === null || (typeof v === "string" && v.length > 0 && v.length <= 512);
    if (
      !value ||
      !id(value.provider) ||
      !id(value.model) ||
      !id(value.route) ||
      ![1000, 1000000].includes(value.unit) ||
      ("defaultRoute" in value &&
        value.defaultRoute !== "native" &&
        value.defaultRoute !== "development") ||
      ("fallback" in value && typeof value.fallback !== "boolean")
    )
      return null;
    return value;
  } catch {
    return null;
  }
}
