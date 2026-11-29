/** Shared 8 px native scrollbar hit testing for injection and launcher surfaces. */
export function mountScrollbarHover(
  scope: HTMLElement | ShadowRoot,
  selector: string,
) {
  const document = scope.ownerDocument;
  const view = document.defaultView;
  for (const property of [
    {
      name: "--bridge-scroll-thumb-inset",
      syntax: "<length>",
      initialValue: "3.5px",
    },
    {
      name: "--bridge-scroll-thumb-color",
      syntax: "<color>",
      initialValue: "transparent",
    },
  ]) {
    try {
      view?.CSS?.registerProperty?.({ ...property, inherits: true });
    } catch {
      /* Another Bridge root already registered the shared property. */
    }
  }
  let hoveredScrollbar: HTMLElement | null = null;
  function setHoveredScrollbar(node: HTMLElement | null) {
    if (node === hoveredScrollbar) return;
    hoveredScrollbar?.classList.remove("scrollbar-engaged");
    node?.classList.add("scrollbar-engaged");
    hoveredScrollbar = node;
  }
  const move = (event: Event) => {
    const pointer = event as PointerEvent;
    const surface = pointer
      .composedPath()
      .find(
        (node): node is HTMLElement =>
          node instanceof view!.HTMLElement && node.matches(selector),
      );
    if (!surface) return setHoveredScrollbar(null);
    const rect = surface.getBoundingClientRect();
    const style = view!.getComputedStyle(surface);
    const vertical =
      /auto|scroll/.test(style.overflowY) &&
      surface.scrollHeight > surface.clientHeight + 1 &&
      pointer.clientX >=
        rect.right - parseFloat(style.borderRightWidth || "0") - 8 &&
      pointer.clientX <= rect.right &&
      pointer.clientY >= rect.top &&
      pointer.clientY <= rect.bottom;
    const horizontal =
      /auto|scroll/.test(style.overflowX) &&
      surface.scrollWidth > surface.clientWidth + 1 &&
      pointer.clientY >=
        rect.bottom - parseFloat(style.borderBottomWidth || "0") - 8 &&
      pointer.clientY <= rect.bottom &&
      pointer.clientX >= rect.left &&
      pointer.clientX <= rect.right;
    setHoveredScrollbar(
      style.scrollbarWidth !== "none" && (vertical || horizontal)
        ? surface
        : null,
    );
  };
  const out = (event: Event) => {
    if (!scope.contains((event as PointerEvent).relatedTarget as Node | null))
      setHoveredScrollbar(null);
  };
  const clear = () => setHoveredScrollbar(null);
  scope.addEventListener("pointermove", move);
  scope.addEventListener("pointerout", out);
  view?.addEventListener("blur", clear);
  return () => {
    clear();
    scope.removeEventListener("pointermove", move);
    scope.removeEventListener("pointerout", out);
    view?.removeEventListener("blur", clear);
  };
}
