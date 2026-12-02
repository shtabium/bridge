/** Quota UI matching is presentation-only; it never changes native admission. */
const owned =
  "[data-shtabium-quota-row],[data-shtabium-bridge],[data-shtabium-bridge-panel]";
const content = "pre,code,[contenteditable='true'],[data-message-id]";
const actionMarker = '[data-shtabium-native-quota-actions="owned"]';

/** Main-world native adapter attests usage metadata; translated text is never authority. */
export function isQuotaActionAnchor(row: Element): boolean {
  return (
    row.isConnected &&
    row.matches(actionMarker) &&
    !row.closest(owned + "," + content)
  );
}
export function findQuotaActionAnchor(
  root: ParentNode,
): HTMLElement | undefined {
  return Array.from(root.querySelectorAll<HTMLElement>(actionMarker)).find(
    isQuotaActionAnchor,
  );
}

export function findQuotaBanner(
  row: HTMLElement,
  composer: Element,
): HTMLElement {
  let node: HTMLElement | null = row;
  for (let depth = 0; node && depth < 8; depth++, node = node.parentElement) {
    if (node === row.ownerDocument.body || node.contains(composer)) break;
    // Native shells use either utility classes or a versioned CSS module name.
    if (
      node.tagName === "ASIDE" &&
      (node.matches('[data-shtabium-native-quota-banner="owned"]') ||
        node.matches(".relative.isolate.flex.w-full.overflow-hidden") ||
        Array.from(node.classList).some((name) => /^_banner_/.test(name)))
    ) {
      const wrapper = node.parentElement;
      return wrapper?.classList.contains("@container") &&
        wrapper.children.length === 1
        ? wrapper
        : node;
    }
  }
  return (
    row.closest<HTMLElement>('[data-shtabium-native-quota-banner="owned"]') ??
    row
  );
}
