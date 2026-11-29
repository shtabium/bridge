const composerBaseHeight = 34;
const composerVerticalPadding = 4;
const inputBaseHeight = composerBaseHeight - composerVerticalPadding;
const composerMaxHeight = 120;
const inputMaxHeight = composerMaxHeight - composerVerticalPadding;
const inputLineHeight = 18;

export function supportComposerSize(contentHeight: number) {
  const inputHeight = Math.min(
    inputMaxHeight,
    Math.max(inputBaseHeight, contentHeight),
  );
  return {
    inputHeight,
    surfaceHeight: inputHeight + composerVerticalPadding,
    scrollable: contentHeight > inputMaxHeight,
  };
}

/** Shared composer geometry and motion for the injected chat and Launcher. */
export const supportComposerStyles = `
#support-composer.support-composer-surface{--support-composer-height:${composerBaseHeight}px;--support-composer-input-height:${inputBaseHeight}px;position:relative!important;display:grid!important;grid-template-columns:minmax(0,1fr) auto!important;grid-template-rows:minmax(0,1fr)!important;align-items:stretch!important;box-sizing:border-box!important;flex:1 1 0!important;width:auto!important;min-width:0!important;max-width:100%!important;height:var(--support-composer-height)!important;min-height:${composerBaseHeight}px!important;max-height:${composerMaxHeight}px!important;margin:0!important;padding:2px 6px 2px 8px!important;overflow:visible!important;transition:none!important}
#support-composer.support-composer-surface>.support-composer-input{display:block!important;align-self:end!important;box-sizing:border-box!important;flex:none!important;width:100%!important;min-width:0!important;height:var(--support-composer-input-height)!important;min-height:${inputBaseHeight}px!important;max-height:${inputMaxHeight}px!important;margin:0!important;padding:5px 8px!important;border:0!important;outline:0!important;box-shadow:none!important;line-height:${inputLineHeight}px!important;resize:none!important;overflow-x:hidden!important;overflow-y:hidden!important;scrollbar-width:none!important;scrollbar-color:transparent transparent!important;transition:none!important}
#support-composer.support-composer-surface[data-composer-scrollable=true]>.support-composer-input{overflow-y:auto!important;scrollbar-width:auto!important;scrollbar-color:auto!important}
#support-composer.support-composer-surface>.support-composer-actions{display:flex!important;align-items:center!important;align-self:end!important;justify-self:end!important;gap:2px!important;box-sizing:border-box!important;width:max-content!important;height:30px!important;min-height:30px!important;margin:0!important;padding:0!important;overflow:visible!important}
#support-composer.support-composer-surface .support-emoji-anchor{display:inline-flex!important;align-items:center!important;justify-content:center!important;align-self:center!important;flex:0 0 30px!important;width:30px!important;height:30px!important}
#support-composer.support-composer-surface .support-icon-button,#support-composer.support-composer-surface .support-send-button{display:grid!important;place-items:center!important;align-self:center!important;box-sizing:border-box!important;flex:0 0 30px!important;width:30px!important;min-width:30px!important;max-width:30px!important;height:30px!important;min-height:30px!important;max-height:30px!important;margin:0!important;padding:6px!important}
#support-composer.support-composer-surface .support-icon-button:hover,#support-composer.support-composer-surface .support-icon-button:focus-visible{background:var(--bridge-hover,#464646)!important;color:var(--bridge-fg,#eee)!important}
#support-composer.support-composer-surface .support-composer-input::-webkit-scrollbar-thumb{min-height:20px!important;border:var(--bridge-scroll-thumb-inset,3.5px) solid transparent!important;border-radius:12px!important;background:var(--bridge-scroll-thumb-color,color-mix(in srgb,var(--bridge-muted) 40%,transparent))!important;background-clip:padding-box!important;transition:background .22s ease,border-width .24s cubic-bezier(.22,1,.36,1)!important}
#support-composer.support-composer-surface.support-launcher-composer{flex:0 0 auto!important;width:100%!important}
.support-modal .support-composer-nav{display:flex!important;flex:0 0 auto!important;flex-direction:column!important;justify-content:flex-end!important;align-items:stretch!important}
.overlay.support-mode .support-unread-divider{box-sizing:border-box!important;border:0!important;box-shadow:none!important}
.overlay.support-mode .support-unread-divider::before,.overlay.support-mode .support-unread-divider::after{box-sizing:border-box!important;height:0!important;min-height:0!important;max-height:0!important;border:0!important;border-top:1px solid var(--bridge-support-divider,var(--bridge-line))!important;background:transparent!important;box-shadow:none!important}
.overlay.support-mode #support-composer.support-composer-surface .support-send-button{flex-basis:26px!important;width:26px!important;min-width:26px!important;max-width:26px!important;height:26px!important;min-height:26px!important;max-height:26px!important;padding:5px!important}
.overlay.support-mode #support-composer.support-composer-surface .support-send-button svg{width:16px!important;height:16px!important}
.support-modal{padding-bottom:20px!important}
#support-composer.support-composer-surface .support-composer-input::-webkit-scrollbar{display:block!important;width:8px!important;height:8px!important}
.support-composer-input-measure{position:absolute!important;left:-10000px!important;top:0!important;width:var(--support-composer-measure-width)!important;height:0!important;min-height:0!important;max-height:none!important;visibility:hidden!important;pointer-events:none!important;overflow:hidden!important;resize:none!important;transition:none!important}
#support-composer.support-composer-surface[data-composer-ready=true]{transition:height 240ms cubic-bezier(.22,1,.36,1)!important}
#support-composer.support-composer-surface[data-composer-ready=true]>.support-composer-input{transition:height 240ms cubic-bezier(.22,1,.36,1)!important}
@media(prefers-reduced-motion:reduce){#support-composer.support-composer-surface,#support-composer.support-composer-surface>.support-composer-input{transition:none!important}}
`;

function copyMeasurementStyles(
  source: CSSStyleDeclaration,
  target: HTMLTextAreaElement,
) {
  for (const property of [
    "box-sizing",
    "font-family",
    "font-size",
    "font-style",
    "font-weight",
    "font-stretch",
    "line-height",
    "letter-spacing",
    "word-spacing",
    "text-indent",
    "text-transform",
    "white-space",
    "word-break",
    "overflow-wrap",
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
    "border-top-width",
    "border-right-width",
    "border-bottom-width",
    "border-left-width",
    "direction",
    "tab-size",
  ]) {
    const value = source.getPropertyValue(property);
    if (value) target.style.setProperty(property, value, "important");
  }
}

/** Measure content independently of the animated textarea's current height. */
export function mountSupportComposer(
  input: HTMLTextAreaElement,
  surface: HTMLElement,
) {
  const document = input.ownerDocument;
  const view = document.defaultView;
  const measure = document.createElement("textarea");
  measure.className = `${input.className} support-composer-input-measure`;
  measure.tabIndex = -1;
  measure.setAttribute("aria-hidden", "true");
  for (const [property, value] of [
    ["position", "absolute"],
    ["left", "-10000px"],
    ["top", "0"],
    ["height", "0"],
    ["min-height", "0"],
    ["max-height", "none"],
    ["visibility", "hidden"],
    ["pointer-events", "none"],
    ["overflow", "hidden"],
    ["resize", "none"],
    ["transition", "none"],
  ])
    measure.style.setProperty(property, value, "important");
  // Keep the measuring clone out of the composer grid and its layout entirely.
  document.body.append(measure);

  let measuredWidth = -1;
  const resize = () => {
    surface.style.setProperty(
      "--support-composer-height",
      `${composerBaseHeight}px`,
    );
    input.style.setProperty(
      "--support-composer-input-height",
      `${inputBaseHeight}px`,
    );

    const styles = view?.getComputedStyle(input);
    const width = input.getBoundingClientRect().width;
    measuredWidth = width;
    measure.value = input.value;
    measure.style.setProperty("--support-composer-measure-width", `${width}px`);
    measure.style.setProperty("width", `${width}px`, "important");
    if (styles) copyMeasurementStyles(styles, measure);

    const contentHeight = measure.scrollHeight;
    const size = supportComposerSize(contentHeight);
    input.style.setProperty(
      "--support-composer-input-height",
      `${size.inputHeight}px`,
    );
    surface.style.setProperty(
      "--support-composer-height",
      `${size.surfaceHeight}px`,
    );
    surface.dataset.composerScrollable = String(size.scrollable);
    surface.dataset.composerReady = "true";
  };

  const observer = view?.ResizeObserver
    ? new view.ResizeObserver(() => {
        const width = input.getBoundingClientRect().width;
        if (Math.abs(width - measuredWidth) > 1) resize();
      })
    : undefined;
  observer?.observe(input);

  return {
    resize,
    dispose() {
      observer?.disconnect();
      measure.remove();
      delete surface.dataset.composerReady;
      delete surface.dataset.composerScrollable;
    },
  };
}
