import type { ManagerTransport } from "./client.js";

export function fitContent(
  document: Document,
  surface: HTMLElement,
  transport?: ManagerTransport,
  reveal = false,
) {
  if (!transport) return () => {};
  const view = document.defaultView!;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let lastHeight = 0;
  let disposed = false;
  let fitting = false;
  let dirty = false;
  const measure = () => {
    const height = Math.ceil(surface.getBoundingClientRect().height);
    if (
      disposed ||
      fitting ||
      height < 160 ||
      Math.abs(height - lastHeight) < 2
    )
      return;
    fitting = true;
    lastHeight = height;
    void transport
      .invoke("fit_window", reveal ? { height, reveal } : { height })
      .then(() => {
        reveal = false;
      })
      .catch(() => {
        lastHeight = 0;
      })
      .finally(() => {
        fitting = false;
        if (dirty) {
          dirty = false;
          schedule();
        }
      });
  };
  const schedule = () => {
    if (disposed) return;
    if (fitting) {
      dirty = true;
      return;
    }
    if (timer) clearTimeout(timer);
    // Coalesce measurements after the initial fit and reveal.
    timer = setTimeout(measure, reveal ? 0 : 60);
  };
  const resize = view.ResizeObserver ? new view.ResizeObserver(schedule) : null;
  resize?.observe(surface);
  const mutation = new view.MutationObserver(schedule);
  mutation.observe(surface, {
    childList: true,
    subtree: true,
    characterData: true,
    attributes: true,
  });
  view.addEventListener("resize", schedule);
  view.addEventListener("focus", schedule);
  if (reveal) schedule();
  else measure();
  return () => {
    disposed = true;
    if (timer) clearTimeout(timer);
    resize?.disconnect();
    mutation.disconnect();
    view.removeEventListener("resize", schedule);
    view.removeEventListener("focus", schedule);
  };
}
