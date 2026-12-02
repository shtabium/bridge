// Main-world, read-only native metadata discovery. No handlers, account data or content cross worlds.
(() => {
  globalThis.__shtabiumQuotaPresentation?.dispose();
  const rowAttribute = "data-shtabium-native-quota-actions";
  const bannerAttribute = "data-shtabium-native-quota-banner";
  const owned =
    "[data-shtabium-bridge],[data-shtabium-bridge-panel],[data-shtabium-quota-row]";
  const excluded =
    owned + ',pre,code,[data-message-id],[contenteditable="true"]';
  const marked = new Set();
  let stopped = false,
    timer;
  const controls = (node) =>
    [...node.querySelectorAll('button,a,[role="button"]')].filter(
      (n) => !n.closest(owned),
    );
  function isUsageBanner(node) {
    const key = Object.keys(node).find((k) => k.startsWith("__reactFiber$"));
    let fiber = key ? node[key] : null;
    for (let depth = 0; fiber && depth < 24; depth++, fiber = fiber.return) {
      const banner = fiber.memoizedProps?.banner;
      if (
        !banner ||
        typeof banner.banner_type !== "string" ||
        !Array.isArray(banner.ctas)
      )
        continue;
      // Deliberately exclude image-generation/model-specific and unrelated notices.
      if (
        !/^(?:free|plus|pro|team|business|enterprise|codex|work)_(?:rate_limit_reached|credits_depleted|usage_low)$/.test(
          banner.banner_type,
        )
      )
        return false;
      const actions = banner.ctas.map((cta) => cta?.action);
      return (
        actions.some((action) =>
          ["add_credits", "buy_credits", "reset_usage", "buy_reset"].includes(
            action,
          ),
        ) &&
        actions.some((action) =>
          [
            "open_pricing_dialog",
            "open_plus_pricing_web",
            "open_pro_pricing_web",
          ].includes(action),
        )
      );
    }
    return false;
  }
  function scan() {
    timer = undefined;
    if (stopped) return;
    const next = new Map();
    for (const banner of document.querySelectorAll("aside")) {
      if (banner.closest(excluded) || !isUsageBanner(banner)) continue;
      const native = controls(banner);
      if (native.length < 2 || native.length > 4) continue;
      let row = native[0].parentElement;
      while (
        row &&
        row !== banner &&
        !native.every((control) => row.contains(control))
      )
        row = row.parentElement;
      if (!row || row === banner) continue;
      next.set(banner, bannerAttribute);
      next.set(row, rowAttribute);
    }
    for (const node of marked) {
      if (!next.has(node)) {
        node.removeAttribute(rowAttribute);
        node.removeAttribute(bannerAttribute);
        marked.delete(node);
      }
    }
    for (const [node, attribute] of next) {
      if (node.getAttribute(attribute) !== "owned")
        node.setAttribute(attribute, "owned");
      marked.add(node);
    }
  }
  const observer = new MutationObserver((records) => {
    if (timer !== undefined || stopped) return;
    const affectsBanner = records.some(({target, addedNodes, removedNodes}) => {
      const element = target.nodeType === 1 ? target : target.parentElement;
      if (element?.closest(excluded)) return false;
      if (element?.closest("aside")) return true;
      return [...addedNodes, ...removedNodes].some(node =>
        node.matches?.("aside") || node.querySelector?.("aside"),
      );
    });
    if (affectsBanner) timer = setTimeout(scan, 0);
  });
  observer.observe(document.body, {
    childList: true,
    subtree: true,
    characterData: true,
  });
  globalThis.__shtabiumQuotaPresentation = {
    dispose() {
      stopped = true;
      clearTimeout(timer);
      observer.disconnect();
      for (const node of marked) {
        node.removeAttribute(rowAttribute);
        node.removeAttribute(bannerAttribute);
      }
      marked.clear();
      delete globalThis.__shtabiumQuotaPresentation;
    },
  };
  scan();
})();
