/** DOM placement only. Never reads drafts or supplies inference/thread authority. */
export const nativeModelSelector =
  '[data-codex-intelligence-trigger="true"][data-composer-navigation-target="reasoning"], button[data-composer-navigation-target="reasoning"], [data-bridge-preview-model]';
const composerSurfaceSelector =
  "[data-composer-layout][data-composer-surface-variant]";
const excluded =
  '[data-shtabium-bridge], [data-shtabium-bridge-panel], [hidden], [aria-hidden="true"], [role="dialog"], [aria-modal="true"], dialog';

export type ComposerPlacement = {
  editor: HTMLElement;
  surface: HTMLElement;
  scope: HTMLElement;
  modelTrigger: HTMLElement | null;
  modelTriggers: HTMLElement[];
  toolbarTarget: HTMLElement | null;
};

export function findComposer(
  document: Document,
  replacedModels?: ReadonlyMap<HTMLElement, unknown>,
): ComposerPlacement | null {
  const view = document.defaultView;
  if (!view) return null;
  const rendered = (node: HTMLElement) =>
    node.getClientRects().length > 0 &&
    !["hidden", "collapse"].includes(view.getComputedStyle(node).visibility) &&
    view.getComputedStyle(node).display !== "none";
  const renderedContainer = (node: HTMLElement | null) => {
    while (node && view.getComputedStyle(node).display === "contents")
      node = node.parentElement;
    return !!node && !node.closest(excluded) && rendered(node);
  };
  const candidates = Array.from(
    document.querySelectorAll<HTMLElement>(
      '[contenteditable="true"], [data-codex-composer][contenteditable="false"], textarea',
    ),
  )
    .filter(
      (node) =>
        !node.closest(excluded) &&
        node.getClientRects().length > 0 &&
        view.getComputedStyle(node).visibility !== "hidden" &&
        view.getComputedStyle(node).display !== "none",
    )
    .map((editor) => {
      const declared = editor.closest<HTMLElement>(composerSurfaceSelector);
      const form = editor.closest<HTMLElement>('form, [role="form"]');
      // ChatGPT also exposes reasoning controls and a ProseMirror editor.
      // Require the Codex surface relationship, not a model/reasoning button.
      if (
        !declared &&
        !editor.hasAttribute("data-codex-composer") &&
        !editor.closest("[data-bridge-preview-composer]")
      )
        return null;
      let surface = declared ?? form ?? editor.parentElement;
      if (!surface) return null;
      if (!declared && !form) {
        for (let i = 0; i < 3 && !surface.querySelector("button"); i++) {
          if (!surface.parentElement || surface.parentElement === document.body)
            break;
          surface = surface.parentElement;
        }
      }
      const score = editor.hasAttribute("data-codex-composer")
        ? 4
        : declared
          ? 3
          : form
            ? 2
            : editor.getAttribute("role") === "textbox"
              ? 1
              : 0;
      if (!score) return null;
      const scope = declared ? (surface.parentElement ?? surface) : surface;
      const inside = (node: HTMLElement) =>
        (node.closest(composerSurfaceSelector) ?? surface) === surface &&
        !node.closest(
          '[contenteditable="true"], [data-shtabium-bridge], [role="dialog"], [aria-modal="true"], dialog',
        );
      const models = Array.from(
        scope.querySelectorAll<HTMLElement>(nativeModelSelector),
      ).filter(inside);
      const surfaceModels = models.filter((node) => surface.contains(node));
      const modelTriggers = surfaceModels.length ? surfaceModels : models;
      const modelTrigger =
        modelTriggers.find(
          (node) =>
            replacedModels?.has(node) &&
            !node.hidden &&
            renderedContainer(node.parentElement),
        ) ??
        modelTriggers.find(
          (node) => !node.closest(excluded) && rendered(node),
        ) ??
        null;
      const controls = Array.from(
        scope.querySelectorAll<HTMLElement>(
          'button[aria-haspopup], [role="combobox"]',
        ),
      ).filter(
        (node) =>
          inside(node) &&
          !node.closest(excluded) &&
          node.getAttribute("data-composer-navigation-target") !==
            "permissions" &&
          node.getClientRects().length > 0,
      );
      controls.sort((a, b) => {
        const x = a.getBoundingClientRect(),
          y = b.getBoundingClientRect();
        return Math.abs(x.top - y.top) > 8 ? y.top - x.top : y.right - x.right;
      });
      return {
        editor,
        surface,
        scope,
        modelTrigger,
        modelTriggers,
        toolbarTarget: modelTrigger ?? controls[0] ?? null,
        score,
      };
    })
    .filter((value) => value !== null)
    .sort((a, b) => b.score - a.score);
  if (
    !candidates.length ||
    (candidates.length > 1 && candidates[0].score === candidates[1].score)
  )
    return null;
  return candidates[0];
}
