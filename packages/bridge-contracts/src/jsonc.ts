export function parseJsonc(value: string): unknown {
  // JSONC comments are removed without touching quoted strings. Trailing commas
  // are accepted because they are common in hand-maintained provider catalogs.
  let out = "",
    quote = false,
    escaped = false,
    line = false,
    block = false;
  for (let i = 0; i < value.length; i++) {
    const c = value[i],
      n = value[i + 1];
    if (line) {
      if (c === "\n") {
        line = false;
        out += c;
      }
      continue;
    }
    if (block) {
      if (c === "*" && n === "/") {
        block = false;
        i++;
      }
      continue;
    }
    if (!quote && c === "/" && n === "/") {
      line = true;
      i++;
      continue;
    }
    if (!quote && c === "/" && n === "*") {
      block = true;
      i++;
      continue;
    }
    out += c;
    if (c === "\\" && quote && !escaped) escaped = true;
    else {
      if (c === '"' && !escaped) quote = !quote;
      escaped = false;
    }
  }
  return JSON.parse(out.replace(/,\s*([}\]])/g, "$1"));
}
