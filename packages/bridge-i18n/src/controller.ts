import {
  applyLanguage,
  bindDocumentLanguage,
  bindMarkup,
  validPreference,
  type LanguagePreference,
  type LanguageState,
} from "./index.js";
/** Native storage is authoritative. localStorage is only a startup/preview cache. */
export function languageController(
  document: Document,
  io?: {
    read(): Promise<LanguageState>;
    subscribe?(listener: (value: LanguageState) => void): () => void;
    write(
      preference: LanguagePreference,
      revision: number,
    ): Promise<LanguageState>;
  },
  standalone = true,
) {
  const view = document.defaultView!;
  const storageKey = "shtabium.language";
  let disposed = false,
    pending = false,
    reading = false,
    sequence = 0;
  let state: LanguageState = {
    preference: "system",
    revision: 0,
    system_languages: Array.from(
      view.navigator.languages ?? [view.navigator.language],
    ),
  };
  try {
    const saved = view.localStorage.getItem(storageKey);
    if (validPreference(saved)) state.preference = saved;
  } catch {
    /* Storage may be restricted. */
  }
  applyLanguage(state);
  if (standalone) bindMarkup(document);
  const unbind = standalone
    ? bindDocumentLanguage(document.documentElement)
    : () => {};
  function observe(value: LanguageState | null | undefined) {
    if (
      disposed ||
      !value ||
      !validPreference(value.preference) ||
      !Number.isSafeInteger(value.revision) ||
      value.revision < state.revision ||
      !Array.isArray(value.system_languages) ||
      !value.system_languages.every((v) => typeof v === "string")
    )
      return;
    state = structuredClone(value);
    applyLanguage(state);
    try {
      view.localStorage.setItem(storageKey, state.preference);
    } catch {
      /* Cache is optional. */
    }
  }
  async function refresh() {
    if (!io || disposed || pending || reading) return;
    reading = true;
    const captured = ++sequence;
    try {
      const value = await io.read();
      if (!disposed && captured === sequence) observe(value);
    } finally {
      reading = false;
    }
  }
  async function select(preference: LanguagePreference) {
    if (!validPreference(preference) || disposed || pending) return;
    pending = true;
    ++sequence;
    try {
      const value = io
        ? await io.write(preference, state.revision)
        : { ...state, preference, revision: state.revision + 1 };
      observe(value);
    } catch (error) {
      // A lost reply is resolved with a read, never by repeating a write.
      if (io) {
        try {
          observe(await io.read());
        } catch {
          /* Keep the last confirmed preference. */
        }
      }
      throw error;
    } finally {
      pending = false;
    }
  }
  // Preferences must never wait for status, hosted I/O or routing snapshots.
  const unsubscribe = io?.subscribe?.(observe);
  const timer =
    io && !io.subscribe
      ? view.setInterval(() => {
          void refresh().catch(() => {});
        }, 150)
      : undefined;
  const focused = () => {
    void refresh().catch(() => {});
  };
  if (io) view.addEventListener("focus", focused);
  return {
    observe,
    refresh,
    select,
    get state() {
      return state;
    },
    get pending() {
      return pending;
    },
    dispose() {
      disposed = true;
      ++sequence;
      unbind();
      unsubscribe?.();
      if (timer !== undefined) view.clearInterval(timer);
      view.removeEventListener("focus", focused);
    },
  };
}
