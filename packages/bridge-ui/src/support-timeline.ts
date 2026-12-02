/** Preserve a visible message rather than a raw offset when history grows above it. */
export function supportViewport(messages: HTMLElement) {
  const win = messages.ownerDocument.defaultView!;
  type Position = {
    bottom: boolean;
    top: number;
    height: number;
    anchor?: HTMLElement;
    offset?: number;
    key?: string;
  };
  const capture = (): Position => {
    const viewport = messages.getBoundingClientRect();
    const anchor = [
      ...Array.from(
        messages.querySelectorAll<HTMLElement>("[data-support-row]"),
      ),
    ].find((row) => row.getBoundingClientRect().bottom > viewport.top);
    return {
      bottom:
        messages.clientHeight === 0 ||
        messages.scrollHeight - messages.scrollTop - messages.clientHeight < 24,
      top: messages.scrollTop,
      height: messages.scrollHeight,
      anchor,
      key: anchor?.dataset.supportRow,
      offset: anchor
        ? anchor.getBoundingClientRect().top - viewport.top
        : undefined,
    };
  };
  let position = capture();
  const restore = (saved: Position, prepend = false) => {
    const anchor = saved.anchor?.isConnected
      ? saved.anchor
      : Array.from(
          messages.querySelectorAll<HTMLElement>("[data-support-row]"),
        ).find((row) => row.dataset.supportRow === saved.key);
    if (saved.bottom && !prepend) messages.scrollTop = messages.scrollHeight;
    else if (anchor && saved.offset !== undefined) {
      messages.scrollTop +=
        anchor.getBoundingClientRect().top -
        messages.getBoundingClientRect().top -
        saved.offset;
    } else
      messages.scrollTop =
        saved.top + (prepend ? messages.scrollHeight - saved.height : 0);
    position = capture();
    observe();
  };
  const update = () => {
    position = capture();
  };
  // Images/video and panel expansion change geometry after rendering has finished.
  const observer = win.ResizeObserver
    ? new win.ResizeObserver(() => restore(position))
    : undefined;
  const observed = new Set<Element>();
  const observe = () => {
    const nodes = new Set<Element>([
      messages,
      ...Array.from(messages.children),
    ]);
    for (const node of observed)
      if (!nodes.has(node)) {
        observer?.unobserve(node);
        observed.delete(node);
      }
    for (const node of nodes)
      if (!observed.has(node)) {
        observer?.observe(node);
        observed.add(node);
      }
  };
  messages.addEventListener("scroll", update, { passive: true });
  observe();
  return {
    capture,
    restore,
    dispose() {
      observer?.disconnect();
      messages.removeEventListener("scroll", update);
    },
  };
}
