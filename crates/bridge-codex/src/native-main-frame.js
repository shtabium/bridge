(raw) => {
  let url;
  try {
    url = new URL(raw);
  } catch {
    return false;
  }
  if (
    url.protocol !== "app:" ||
    url.hostname !== "-" ||
    url.pathname !== "/index.html" ||
    url.username ||
    url.password ||
    url.port ||
    url.hash
  )
    return false;
  const entries = [...url.searchParams];
  if (!entries.length) return !url.href.includes("?");
  if (entries.length !== 1 || entries[0][0] !== "initialRoute") return false;
  const route = entries[0][1];
  return (
    route === "/" ||
    route === "/local" ||
    /^\/(local|c|o|dots|space|spaces)\/[A-Za-z0-9_-]{1,248}$/.test(route)
  );
};
