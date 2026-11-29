// One bounded, short request per top-level preview. Iframes reuse their parent's feed.
export function subscribePreview(view, callbacks) {
  const embedded = view.parent !== view;
  let stopped = false,
    timer,
    controller,
    previous = "",
    cached,
    failures = 0,
    unavailableNotified = false;
  const children = () => Array.from(view.document.querySelectorAll("iframe"));
  const deliver = (target, type, state) =>
    target?.postMessage({ type, state }, view.location.origin);
  function accept(state) {
    const serialized = JSON.stringify(state);
    const recovered = failures > 0 || unavailableNotified;
    failures = 0;
    unavailableNotified = false;
    if (serialized === previous && !recovered) return;
    previous = serialized;
    cached = state;
    callbacks.state?.(state);
    for (const frame of children())
      deliver(frame.contentWindow, "bridge-preview-state", state);
  }
  function close() {
    if (stopped) return;
    stopped = true;
    view.clearTimeout(timer);
    controller?.abort();
    view.removeEventListener("message", onMessage);
    view.removeEventListener("pagehide", close);
  }
  function unavailable() {
    if (unavailableNotified) return;
    unavailableNotified = true;
    callbacks.stopped?.();
    for (const frame of children())
      deliver(frame.contentWindow, "bridge-preview-stopped");
  }
  function onMessage(event) {
    if (event.origin !== view.location.origin) return;
    if (embedded && event.source === view.parent) {
      if (event.data?.type === "bridge-preview-state") accept(event.data.state);
      if (event.data?.type === "bridge-preview-stopped") unavailable();
    } else if (
      event.data?.type === "bridge-preview-ready" &&
      cached &&
      children().some((frame) => frame.contentWindow === event.source)
    ) {
      deliver(event.source, "bridge-preview-state", cached);
    }
  }
  async function poll() {
    controller = new view.AbortController();
    const timeout = view.setTimeout(() => controller.abort(), 2000);
    try {
      const response = await view.fetch("/__state", {
        cache: "no-store",
        signal: controller.signal,
      });
      if (!response.ok) throw Error("Preview state unavailable");
      const state = await response.json();
      if (stopped) return;
      accept(state);
    } catch {
      if (stopped) return;
      failures = Math.min(failures + 1, 8);
      if (failures < 3) callbacks.disconnected?.();
      else unavailable();
    } finally {
      view.clearTimeout(timeout);
    }
    if (!stopped)
      timer = view.setTimeout(
        poll,
        failures
          ? Math.min(10000, 500 * 2 ** (failures - 1))
          : view.document.hidden
            ? 2000
            : 500,
      );
  }
  view.addEventListener("message", onMessage);
  view.addEventListener("pagehide", close);
  if (embedded) deliver(view.parent, "bridge-preview-ready");
  else void poll();
  return close;
}
