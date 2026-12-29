import {
  customerNotification,
  notificationTitle,
  notificationCopy,
} from "./notification-policy.js";
import { NotificationReads } from "./notification-reads.js";
import { AccountReads } from "./account-reads.js";
import { warmSupportHistory, clearSupportHistory } from "./support-history.js";
import { NotificationInbox } from "./notification-inbox.js";
import { errorText } from "../../bridge-i18n/src/errors.js";
import { readText, type TextValue } from "../../bridge-i18n/src/index.js";
import { languageController } from "../../bridge-i18n/src/controller.js";
import {
  languages,
  currentLocale,
  currentPreference,
  applyLanguage,
  onLanguageChange,
  bindDocumentLanguage,
  type LanguagePreference,
} from "../../bridge-i18n/src/index.js";
import {
  t,
  ownedLabel,
  bundledLabel,
  bindText,
  withText,
  bindAttribute,
  bindProperty,
  bindMarkup,
} from "../../bridge-i18n/src/index.js";
import {
  hostedDisplayRates,
  type HostedDisplayRates,
} from "./hosted-prices.js";
import { byokCatalog, byokBlockReason, byokStatusDescription } from "./byok.js";
import { mountByokModels } from "./byok-view.js";
import { createThinkingSelector, effortLabels } from "./thinking-selector.js";
import { providerLogo, providerForModel } from "./byok-logos.js";
import {
  defaultHostedModel,
  firstHostedModel,
  firstHostedRoute,
  hostedRouteMultiplier,
} from "./hosted-selection.js";
import {
  HostedFeedClient,
  mountHostedFeedHistory,
  observeFeed,
  unreadSummary,
} from "./hosted-feed.js";
import { loadHostedReferralPresentation } from "./hosted-referrals.js";
import {
  bindHostedSupport,
  bindSupportDatePill,
  mountSupportDeliveryTooltips,
  mountSupportEmojiPicker,
} from "./support.js";
import { supportViewport } from "./support-timeline.js";
import { mountSupportComposer } from "./support-composer.js";
import { clearSupportOutboxes } from "./support-outbox.js";
import {
  HostedCheckout,
  decimalAtoms,
  defaultUsdTopupOptions,
  exactCheckoutCents,
  formatCheckoutAmount,
} from "./checkout.js";
import { mountCheckoutView } from "./checkout-view.js";
import { mountCheckoutOrders } from "./checkout-orders.js";
import { mountScrollbarHover } from "./scrollbars.js";
import {
  findComposer,
  nativeModelSelector,
  type ComposerPlacement,
} from "./composer.js";
import {
  acceptEvent,
  sameContext,
  type BridgeClient,
  type Context,
  type Snapshot,
  type ReferralCopy,
  type Command,
  type OperationResult,
  type MutationEnvelope,
  type Destination,
  type ChannelPolicy,
  type Rates,
  type ForkCleanup,
  type HostedModel,
  type HostedRoute,
  type ReasoningConfig,
  type FeedResult,
  type FeedNotice,
  type FeedNews,
  type FeedTarget,
  type ReasoningEffort,
  type ModelId,
  type ModelParameter,
  type ByokModel,
  type ByokProvider,
  type TopupAmountOption,
  BYOK_OFFICIAL_PRICES,
  BYOK_PRESETS,
  SUPPORT_LIMITS,
  supportWidgetExtensions,
  validateSupportAttachment,
  validateSupportMessage,
} from "../../bridge-contracts/src/index.js";
import type { ReferralSnapshot } from "../../bridge-contracts/src/referrals.js";
import { MockReferralClient, referralQR } from "./referrals.js";
import { animateNumber, compactNumber, formatMoneyAmount } from "./numbers.js";
import { priceTooltip } from "./price-tooltip.js";
import { readRoutingPreferences } from "./routing-preferences.js";
import { styles, contextReviewStyles } from "./styles.js";
import { logo, colorLogo } from "./logo.js";

const SHTABIUM_API_URL = "https://api.shtabium.com/dashboard/overview";

type ReferralPresentation = Omit<ReferralSnapshot, "referrals"> & {
  referrals: {
    id: string;
    topUps: number | null;
    earnedCents: number | null;
  }[];
  invitedCount?: number;
};
export type SummaryPreviewClient = BridgeClient;
export type MountedUI = {
  dispose(): void;
  refresh(context?: Context): Promise<void>;
  /** Open the source-backed Models utility from an already-open Bridge popup. */
  openModels(): void;
};
export { findQuotaActionAnchor } from "./quota.js";
import {
  findQuotaActionAnchor,
  findQuotaBanner,
  isQuotaActionAnchor,
} from "./quota.js";
export function mountBridgeUI(
  anchor: Element,
  sourceClient: BridgeClient,
  initialContext: Context,
  quotaAnchor?: Element,
  presentation: {
    developmentLabels?: boolean;
    /** Render an isolated development catalog through the actual hosted controls. */
    hostedCatalog?: boolean;
    /** Isolated quote and payment fixtures for the development workbench. */
    previewCheckout?: {
      customerId: string;
      support: NonNullable<BridgeClient["support"]>;
    };
  } = {},
): MountedUI {
  const accountReads = new AccountReads(sourceClient);
  const client = accountReads.client;
  const developmentLabels = presentation.developmentLabels !== false;
  const document = anchor.ownerDocument;
  const language = languageController(document, client.language, false);
  if (client.language) void language.refresh().catch(() => {});
  let languageSaving = false;
  // Animate the inherited inset on real elements: Chromium does not reliably
  // interpolate transitions declared on native scrollbar pseudo-elements.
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
    {
      name: "--bridge-context-progress",
      syntax: "<percentage>",
      initialValue: "0%",
    },
  ]) {
    try {
      document.defaultView?.CSS?.registerProperty?.({
        ...property,
        inherits: true,
      });
    } catch {
      /* Another owned root may have registered it already. */
    }
  }
  const storedRoutePreference = (): "native" | "development" | null => {
    if (!routingPreferenceScope) return null;
    try {
      return (
        readRoutingPreferences(
          document.defaultView?.localStorage,
          routingPreferenceScope,
        )?.defaultRoute ?? null
      );
    } catch {
      return null;
    }
  };
  const saveRoutePreference = (route: "native" | "development") => {
    try {
      const storage = document.defaultView?.localStorage;
      const saved = readRoutingPreferences(storage, routingPreferenceScope);
      if (routingPreferenceScope)
        storage?.setItem(
          routingPreferenceScope,
          JSON.stringify({
            provider: null,
            model: null,
            route: null,
            unit: 1000000,
            ...saved,
            defaultRoute: route,
          }),
        );
    } catch {
      // Continue with per-chat state when renderer storage is unavailable.
    }
  };
  let navigationPending = false;
  let preservingSurface = false;
  let activeSurfaceOperation: string | null = null;
  let refreshModelsView: (() => void) | undefined;
  let navigationContext: Context | undefined;
  let navigationVersion = 0;
  let freshTransition = false;
  let routeTransition = false;
  let refreshSequence = 0;
  type AutomaticRoute = {
    composer: string;
    scope: string;
    attempts: number;
    waiting: boolean;
    failure?: OperationResult["error"];
  };
  let automaticRoute: AutomaticRoute | undefined;
  let automaticRouteTimer: ReturnType<typeof setTimeout> | undefined;
  const isFreshComposer = () =>
    snapshot?.visible.thread_id === null && !!snapshot.visible.composer_id;
  const externalMode = () =>
    document.documentElement.dataset.shtabiumRoute
      ? document.documentElement.dataset.shtabiumRoute === "external"
      : !!snapshot &&
        ((snapshot.selected.route !== "native" &&
          snapshot.engine_acknowledged) ||
          (isFreshComposer() && snapshot.selected.route !== "native"));
  const preparingExternalMode = () =>
    document.documentElement.dataset.shtabiumRoute === "pending" &&
    (document.documentElement.dataset.shtabiumRouteIntent === "external" ||
      (isFreshComposer() && storedRoutePreference() === "development"));
  const owned = document.createElement("div");
  owned.dataset.shtabiumBridge = "owned";
  let modelTrigger: HTMLElement | null = null;
  let modelTriggers: HTMLElement[] = [];
  const replacedModels = new Map<
    HTMLElement,
    { display: string; ariaHidden: string | null }
  >();
  let placementTarget: HTMLElement | null = null;
  let composerSurface: Element = anchor;
  const modelSelector = nativeModelSelector;
  let retainedPosition = false;
  let lastPosition: {
    left: number;
    top: number;
    width: number;
    height: number;
  } | null = null;
  let lastSurface: DOMRect | null = null;
  let composerAvailable = client.developmentMode || !!findComposer(document);
  let popupEntry: "composer" | "navigation" = "composer";
  const navigationEntry = document.createElement("div");
  navigationEntry.dataset.shtabiumBridgeNavigation = "owned";
  const navigationRoot = navigationEntry.attachShadow({ mode: "open" });
  const navigationStyle = document.createElement("style");
  bindText(
    navigationStyle,
    () =>
      `:host{display:flex;justify-content:center;align-self:stretch;flex-shrink:0;inline-size:100%;min-inline-size:0;max-inline-size:100%;contain:inline-size;box-sizing:border-box}button{display:grid;place-items:center;box-sizing:border-box;flex:0 1 40px;width:40px;min-width:0;max-width:100%;height:40px;padding:0;border:0;border-radius:12px;background:transparent;color:inherit;cursor:pointer}button:hover,button[aria-expanded=true]{background:color-mix(in srgb,currentColor 10%,transparent)}button:focus-visible{outline:2px solid currentColor;outline-offset:2px}svg{width:20px;height:20px;opacity:.55;transition:opacity 140ms ease}button:hover svg,button:focus-visible svg{opacity:1}svg+svg{display:none}`,
  );
  const navigationButton = document.createElement("button");
  navigationButton.type = "button";
  navigationButton.innerHTML = logo;
  bindAttribute(navigationButton, "aria-label", () => "Shtabium");
  navigationButton.setAttribute("aria-haspopup", "dialog");
  navigationButton.setAttribute("aria-controls", "shtabium-popup");
  navigationButton.onclick = () => togglePopup("navigation");
  navigationButton.addEventListener("contextmenu", (event) => {
    openContextMenu(event, navigationButton);
  });
  navigationRoot.append(navigationStyle, navigationButton);
  function reconcileNavigation() {
    const rail = document.querySelector<HTMLElement>(
      '[data-app-navigation-rail="true"]',
    );
    if (!rail) {
      navigationEntry.remove();
      return;
    }
    tooltip(navigationButton, "Shtabium");
    const destinations = rail.querySelectorAll<HTMLElement>(
      "[data-sidebar-destination]",
    );
    let group: HTMLElement = destinations.item(destinations.length - 1) ?? rail;
    while (
      group !== rail &&
      group.parentElement &&
      group.parentElement !== rail
    )
      group = group.parentElement;
    if (navigationEntry.parentElement !== group) group.append(navigationEntry);
    navigationButton.setAttribute(
      "aria-expanded",
      String(opened && popupEntry === "navigation"),
    );
  }
  function popupLauncher() {
    return popupEntry === "navigation"
      ? navigationButton
      : launcherRoot.querySelector<HTMLButtonElement>(".launcher");
  }
  function togglePopup(entry: "composer" | "navigation") {
    closeContextMenu();
    if (opened && popupEntry === entry) dismiss();
    else {
      popupEntry = entry;
      opened = true;
      render();
      root.querySelector<HTMLElement>(".popup")?.focus();
      void refresh();
    }
  }
  function rememberPlacement() {
    if (retainedPosition || !owned.isConnected) return;
    const rect = owned.getBoundingClientRect();
    const surface = composerSurface.getBoundingClientRect();
    if (rect.width > 0 && rect.height > 0) lastPosition = rect;
    if (surface.width > 0 && surface.height > 0) lastSurface = surface;
  }
  function retainPlacement(placement: ComposerPlacement | null) {
    if (disposed) return;
    // Native toolbar hydration may temporarily omit its selector even though
    // the existing composer and our slot remain on screen. Discovery losing
    // an anchor is not removal of that valid placement.
    if (
      owned.isConnected &&
      !owned.hidden &&
      composerSurface.isConnected &&
      !composerSurface.closest('[hidden], [aria-hidden="true"]') &&
      composerSurface.getClientRects().length > 0 &&
      placement?.surface === composerSurface
    )
      return;
    retainedPosition = true;
    if (!owned.isConnected) document.body.append(owned);
    owned.hidden = true;
    owned.style.display = "none";
  }
  function locate(scope: Element, placement?: ComposerPlacement) {
    const trigger =
      placement?.toolbarTarget ??
      scope.querySelector<HTMLElement>(modelSelector);
    if (!trigger) return false;
    placementTarget = trigger;
    modelTrigger = placement ? placement.modelTrigger : trigger;
    modelTriggers = placement?.modelTriggers ?? [trigger];
    composerSurface =
      placement?.surface ??
      scope.querySelector<HTMLElement>(
        "[data-composer-layout][data-composer-surface-variant]",
      ) ??
      trigger.closest(".composer") ??
      scope;
    let slot: Element = trigger;
    while (slot.parentElement && slot.parentElement !== scope) {
      const display = document.defaultView?.getComputedStyle(
        slot.parentElement,
      ).display;
      if (display === "flex" || display === "inline-flex") break;
      slot = slot.parentElement;
    }
    if (owned.nextElementSibling !== slot) slot.before(owned);
    if (retainedPosition) {
      retainedPosition = false;
      for (const property of [
        "position",
        "left",
        "top",
        "width",
        "height",
        "z-index",
      ])
        owned.style.removeProperty(property);
    }
    if (owned.hidden) owned.hidden = false;
    if (owned.style.display !== "inline-flex")
      owned.style.display = "inline-flex";
    return true;
  }
  const initialPlacement = findComposer(document);
  if (initialPlacement) {
    if (!locate(initialPlacement.scope, initialPlacement)) {
      // A newly mounted/changed composer can precede its toolbar. Retain one
      // owned root so the navigation entry and later placement can recover.
      document.body.append(owned);
      owned.hidden = true;
      owned.style.display = "none";
    }
  } else if (
    client.developmentMode ||
    anchor.querySelector("[data-bridge-preview-model]")
  ) {
    if (!locate(anchor)) anchor.append(owned);
  } else {
    document.body.append(owned);
    owned.hidden = true;
    owned.style.display = "none";
  }
  owned.style.display =
    composerAvailable && !owned.hidden ? "inline-flex" : "none";
  owned.style.alignItems = "center";
  owned.style.alignSelf = "center";
  owned.style.lineHeight = "0";
  owned.style.flexShrink = "0";
  let updateTheme: (() => void) | null = null;
  let nativeTheme: "light" | "dark" = "dark";
  const appearanceMedia = document.defaultView?.matchMedia?.(
    "(prefers-color-scheme: light)",
  );
  function syncAppearance() {
    const view = document.defaultView;
    if (!view) return;
    const nativeHeight = modelTrigger?.getBoundingClientRect().height;
    if (nativeHeight)
      owned.style.setProperty("--bridge-control-size", `${nativeHeight}px`);
    const html = document.documentElement;
    const declared = html.dataset.theme;
    const scheme = view
      .getComputedStyle(html)
      .colorScheme?.replace(/^only /, "");
    nativeTheme =
      declared === "light" || declared === "dark"
        ? declared
        : scheme === "light" || scheme === "dark"
          ? scheme
          : appearanceMedia?.matches
            ? "light"
            : "dark";
    updateTheme?.();
  }
  function syncNativeProviderControl() {
    const replace =
      !disposed && !owned.hidden && (externalMode() || preparingExternalMode());
    for (const [node, saved] of replacedModels) {
      if (replace && modelTriggers.includes(node)) continue;
      // Restore only the values Bridge still owns.
      if (node.style.display === "none") node.style.display = saved.display;
      if (node.getAttribute("aria-hidden") === "true") {
        if (saved.ariaHidden === null) node.removeAttribute("aria-hidden");
        else node.setAttribute("aria-hidden", saved.ariaHidden);
      }
      replacedModels.delete(node);
    }
    if (!replace) return;
    for (const node of modelTriggers) {
      const display = node.style.display;
      const ariaHidden = node.getAttribute("aria-hidden");
      const previous = replacedModels.get(node);
      if (
        !previous &&
        node !== modelTrigger &&
        (!node.getClientRects().length ||
          node.closest('[hidden], [aria-hidden="true"]'))
      )
        continue;
      const saved = previous ?? { display, ariaHidden };
      if (display !== "none") {
        saved.display = display;
        node.style.display = "none";
      }
      if (ariaHidden !== "true") {
        saved.ariaHidden = ariaHidden;
        node.setAttribute("aria-hidden", "true");
      }
      replacedModels.set(node, saved);
    }
  }
  syncAppearance();
  const themeObserver = new document.defaultView!.MutationObserver(
    syncAppearance,
  );
  themeObserver.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["class", "style", "data-theme"],
  });
  appearanceMedia?.addEventListener?.("change", syncAppearance);
  const resizeObserver = document.defaultView?.ResizeObserver
    ? new document.defaultView.ResizeObserver(() => {
        syncAppearance();
        positionPopup();
      })
    : null;
  if (modelTrigger) resizeObserver?.observe(modelTrigger);
  resizeObserver?.observe(composerSurface);
  const launcherRoot = owned.attachShadow({ mode: "open" });
  // A body-level portal avoids the composer's transformed containing blocks,
  // which otherwise displace fixed-position UI when Desktop zoom changes.
  const portal = document.createElement("div");
  portal.dataset.shtabiumBridgePanel = "owned";
  portal.style.cssText =
    "position:fixed;inset:0;pointer-events:none;z-index:2147483000";
  document.body.append(portal);
  const root = portal.attachShadow({ mode: "open" });
  // ShadowRoot does not provide an element for :scope. Own this stylesheet
  // for the root's lifetime instead of rediscovering it on every render.
  const rootStyle = document.createElement("style");
  rootStyle.textContent = styles + contextReviewStyles;
  root.append(rootStyle);
  const activeElement = (): HTMLElement | null => {
    // Focus can briefly point into a detached subtree during composer replacement.
    // Browsers return null; DOM adapters may throw while walking its former host.
    try {
      return (root.activeElement ??
        launcherRoot.activeElement) as HTMLElement | null;
    } catch {
      return null;
    }
  };
  const themeStorageKey = "shtabium.theme";
  const readThemePreference = (): "auto" | "dark" | "light" => {
    try {
      const stored =
        document.defaultView?.localStorage.getItem(themeStorageKey);
      return stored === "dark" || stored === "light" || stored === "auto"
        ? stored
        : "auto";
    } catch {
      return "auto";
    }
  };
  let context = structuredClone(initialContext),
    snapshot: Snapshot | null = null,
    disposed = false,
    theme: "auto" | "dark" | "light" = readThemePreference(),
    uiLanguage = currentPreference(),
    opened = false,
    busy = false,
    pending: string | null = null;
  const stopLanguage = onLanguageChange(() => {
    uiLanguage = currentPreference();
    owned.lang = currentLocale();
    portal.lang = currentLocale();
    navigationEntry.lang = currentLocale();
    syncUtilityNavigation();
    positionPopup();
  });
  owned.lang = currentLocale();
  portal.lang = currentLocale();
  navigationEntry.lang = currentLocale();
  async function selectLanguage(value: string) {
    if (languageSaving) return;
    languageSaving = true;
    try {
      if (client.language) {
        await language.select(value as LanguagePreference);
      } else {
        // Preview/older transports use the same command, without making a
        // preference failure into an uncertain route operation.
        const result = await client.invoke({
          api_version: 1,
          operation_id: `language-${crypto.randomUUID()}`,
          context: structuredClone(context),
          expected_revision: snapshot?.revision ?? 0,
          command: {
            command: "language_set",
            payload: {
              preference: value,
              expected_language_revision: language.state.revision,
            },
          },
        });
        if (result.snapshot?.language)
          language.observe(result.snapshot.language);
        if (result.state !== "committed")
          throw Error("Language preference not confirmed");
      }
      uiLanguage = currentPreference();
      // Bound labels update in place; retain drafts, focus and scroll.
    } catch {
      const feedback = dialog?.querySelector(".language-feedback");
      if (feedback) bindText(feedback, () => t("errors.languageSave"));
    } finally {
      languageSaving = false;
    }
  }
  let contextMenu: HTMLElement | null = null;
  let lastPublishedAppearance = "";
  let publishingAppearance = false;
  async function publishAppearance() {
    if (
      !snapshot ||
      disposed ||
      publishingAppearance ||
      client.nativeRouteAvailable === false
    )
      return;
    const resolved = theme === "auto" ? nativeTheme : theme;
    const signature = `${theme}:${resolved}`;
    if (signature === lastPublishedAppearance) return;
    publishingAppearance = true;
    try {
      const result = await client.invoke({
        api_version: 1,
        operation_id: `appearance-${crypto.randomUUID()}`,
        context: structuredClone(context),
        expected_revision: snapshot.revision,
        command: {
          command: "appearance_set",
          payload: { preference: theme, resolved },
        },
      });
      if (result.state === "committed") lastPublishedAppearance = signature;
    } catch {
      /* Keep local rendering available; a subsequent appearance sync can retry. */
    } finally {
      publishingAppearance = false;
    }
    if (
      !disposed &&
      lastPublishedAppearance === signature &&
      signature !== `${theme}:${theme === "auto" ? nativeTheme : theme}`
    )
      void publishAppearance();
  }
  updateTheme = () => {
    const resolved = theme === "auto" ? nativeTheme : theme;
    if (owned.dataset.theme !== resolved) owned.dataset.theme = resolved;
    if (portal.dataset.theme !== resolved) portal.dataset.theme = resolved;
    void publishAppearance();
  };
  const onThemeStorage = (event: StorageEvent) => {
    if (event.key !== themeStorageKey && event.key !== null) return;
    const next = readThemePreference();
    if (next === theme) return;
    theme = next;
    updateTheme?.();
  };
  document.defaultView?.addEventListener("storage", onThemeStorage);
  const persistThemePreference = () => {
    try {
      document.defaultView?.localStorage.setItem(themeStorageKey, theme);
    } catch {
      /* Restricted preview storage. */
    }
  };
  let model: ModelId = "gpt-6-astra",
    channel: "cheaper" | "balanced" | "reliable" = "cheaper",
    unit = 1000000;
  let shtabiumProviderId: string | null = null;
  let byokProviderId: string | null = null;
  let byokModelId: string | null = null;
  let hostedRouteId: string | null = null;
  let hostedModelId: string | null = null;
  let hostedProviderId: string | null = null;
  let routingPreferenceScope = "";
  function routingScope(value: Snapshot) {
    const mode =
      value.connection_profile === "byok" ||
      (value.connection_profile === undefined &&
        value.selected.route === "byok")
        ? "byok"
        : presentation.hostedCatalog !== true &&
            (client.developmentMode || value.demo_mode)
          ? "demo"
          : "hosted";
    // Account-scoped presentation identifiers contain no credentials or access grants.
    return `shtabium.routing.v1:${JSON.stringify([value.context.installation_id, mode, mode === "hosted" ? (value.hosted_customer_id ?? value.hosted_catalog?.customerId ?? "signed-out") : "local"])}`;
  }
  function restoreRoutingPreferences(value: Snapshot) {
    const scope = routingScope(value);
    if (scope === routingPreferenceScope) return false;
    routingPreferenceScope = scope;
    clearTimeout(automaticRouteTimer);
    automaticRoute = undefined;
    model = "gpt-6-astra";
    channel = "cheaper";
    document.documentElement.dataset.shtabiumRoutingScope = scope;
    unit = 1000000;
    hostedProviderId = hostedModelId = hostedRouteId = null;
    byokProviderId = byokModelId = shtabiumProviderId = null;
    let saved;
    try {
      saved = readRoutingPreferences(document.defaultView?.localStorage, scope);
    } catch {
      return true;
    }
    if (!saved) return true;
    unit = saved.unit;
    if (
      value.connection_profile === "byok" ||
      (value.connection_profile === undefined &&
        value.selected.route === "byok")
    ) {
      byokProviderId = saved.provider;
      byokModelId = saved.model;
    } else if (
      presentation.hostedCatalog === true ||
      (!client.developmentMode && !value.demo_mode)
    ) {
      hostedProviderId = saved.provider;
      hostedModelId = saved.model;
      hostedRouteId = saved.route;
    } else {
      shtabiumProviderId = saved.provider;
      if (saved.model) model = saved.model as ModelId;
      if (["cheaper", "balanced", "reliable"].includes(saved.route ?? ""))
        channel = saved.route as typeof channel;
    }
    return true;
  }
  function rememberRoutingPreferences() {
    if (!snapshot || !routingPreferenceScope) return;
    const hosted = hostedMode() ? hostedChoice() : null;
    const byok = byokEnabled() ? activeByokSelection() : null;
    const value = {
      provider: byok
        ? (byok.provider?.id ?? null)
        : hosted
          ? hosted.providerId
          : shtabiumProviderId,
      model: byok ? (byok.model?.id ?? null) : hosted ? hosted.model.id : model,
      route: byok ? null : hosted ? hosted.route.id : channel,
      unit,
      defaultRoute: storedRoutePreference() ?? undefined,
    };
    // A transient catalog outage must not overwrite the last hosted selection.
    if (hostedMode() && !hosted) return;
    try {
      document.defaultView?.localStorage.setItem(
        routingPreferenceScope,
        JSON.stringify(value),
      );
    } catch {
      /* Per-chat authoritative state remains usable. */
    }
  }
  function hostedChoice() {
    const catalog = snapshot?.hosted_catalog;
    if (!catalog?.usable || catalog.restriction) return null;
    const eligible = (
      model: NonNullable<
        Snapshot["hosted_catalog"]
      >["routes"][number]["models"][number],
    ) => model.protocols.includes("openai-response");
    const allRoutes = catalog.routes.filter((route) =>
      route.models.some(eligible),
    );
    const providerIds = [
      ...new Set(
        allRoutes.flatMap((route) =>
          route.models
            .filter(eligible)
            .map((model) => providerForModel(model.id) ?? "shtabium"),
        ),
      ),
    ];
    const preferredProvider = providerForModel(
      hostedModelId ?? firstHostedModel,
    );
    const providerId =
      hostedProviderId && providerIds.includes(hostedProviderId)
        ? hostedProviderId
        : preferredProvider && providerIds.includes(preferredProvider)
          ? preferredProvider
          : providerIds[0];
    if (!providerId) return null;
    const providerModel = (model: HostedModel) =>
      eligible(model) &&
      (providerForModel(model.id) ?? "shtabium") === providerId;
    const providerRoutes = allRoutes.filter((route) =>
      route.models.some(providerModel),
    );
    const modelMap = new Map(
      providerRoutes.flatMap((route) =>
        route.models
          .filter(providerModel)
          .map((model) => [model.id, model] as const),
      ),
    );
    const modelId =
      hostedModelId && modelMap.has(hostedModelId)
        ? hostedModelId
        : defaultHostedModel(providerId, modelMap);
    const routes = providerRoutes.filter((route) =>
      route.models.some(
        (model) => model.id === modelId && providerModel(model),
      ),
    );
    // NewAPI prices the same model from one base schedule scaled by group.
    const multiplier = (route: HostedRoute) =>
      hostedRouteMultiplier(route, modelId);
    const official = (route: HostedRoute) =>
      /(?:^|[\s:·/_-])official(?:$|[\s:·/_-])/i.test(route.displayName) ||
      /(?:^|:)official$/i.test(route.id);
    routes.sort(
      (a, b) =>
        Number(official(a)) - Number(official(b)) ||
        (multiplier(a) === multiplier(b) ? 0 : multiplier(a) - multiplier(b)),
    );
    const firstSelection =
      !hostedProviderId && !hostedModelId && !hostedRouteId;
    const cheapest = routes.reduce<HostedRoute | undefined>(
      (best, route) =>
        !best || multiplier(route) < multiplier(best) ? route : best,
      undefined,
    );
    const route =
      routes.find((route) => route.id === hostedRouteId) ??
      (firstSelection && modelId === firstHostedModel
        ? routes.find((route) => route.id === firstHostedRoute)
        : undefined) ??
      cheapest;
    const models = [...modelMap.values()].map(
      (model) =>
        route?.models.find(
          (candidate) => candidate.id === model.id && eligible(candidate),
        ) ?? model,
    );
    const model = models.find((model) => model.id === modelId);
    if (!route || !model) return null;
    return { catalog, routes, route, models, model, providerId, providerIds };
  }
  let modelHistory: ModelId[] = [];
  const knownModelIds = new Set<string>([
    "gpt-6-astra",
    "gpt-6.1-sol",
    "deepseek-flash",
    "gpt-6-luna",
    "claude-opus-5-5",
    "claude-sonnet-5-5",
    "claude-fable-5-1",
    "gemini-4-argon",
    "gemini-3.8-flash",
    "deepseek-v4-pro",
    "kimi-k3.1-pro",
    "kimi-k3.1-pro-highspeed",
    "kimi-k3",
    "kimi-k2.7-code",
    "kimi-k2.7-code-highspeed",
    "kimi-k2.6",
    "grok-4.7",
  ]);
  function modelLabel(id: string) {
    const labels: Record<string, string> = {
      "gpt-6-astra": "GPT-6 Astra",
      "gpt-6.1-sol": "GPT-6.1 Sol",
      "gpt-6.2-sol": "GPT-6.2 Sol",
      "gpt-6-luna": "GPT-6 Luna",
      "claude-opus-5-5": "Claude Opus 5.5",
      "claude-sonnet-5-5": "Claude Sonnet 5.5",
      "claude-fable-5-1": "Claude Fable 5.1",
      "claude-fable-5-2": "Claude Fable 5.2",
      "gemini-4-argon": "Gemini 4 Argon",
      "gemini-4-carbon": "Gemini 4 Carbon",
      "gemini-3.8-flash": "Gemini 3.8 Flash",
      "deepseek-v4-pro": "DeepSeek V4 Pro",
      "deepseek-flash": "DeepSeek V4.1 Flash",
      "kimi-k3.1-pro": "Kimi K3.1 Pro",
      "kimi-k3.1-pro-highspeed": "Kimi K3.1 Pro Highspeed",
      "kimi-k3": "Kimi K3",
      "kimi-k2.7-code": "Kimi K2.7 Code",
      "kimi-k2.7-code-highspeed": "Kimi K2.7 Code Highspeed",
      "kimi-k2.6": "Kimi K2.6",
      "grok-4.7": "Grok 4.7",
    };
    return labels[id] ?? id;
  }
  function rememberModel(next: ModelId) {
    model = next;
    modelHistory = [
      next,
      ...modelHistory.filter((entry) => entry !== next),
    ].slice(0, 256);
    try {
      document.defaultView?.localStorage.setItem(
        "shtabium.model-history",
        JSON.stringify(modelHistory),
      );
      document.defaultView?.localStorage.setItem("shtabium.model", next);
    } catch {
      /* Optional device preference. */
    }
  }
  try {
    const savedModel =
      document.defaultView?.localStorage.getItem("shtabium.model");
    if (savedModel && knownModelIds.has(savedModel as ModelId))
      model = savedModel as ModelId;
    const savedHistory = JSON.parse(
      document.defaultView?.localStorage.getItem("shtabium.model-history") ??
        "[]",
    );
    if (Array.isArray(savedHistory))
      modelHistory = [
        ...new Set(
          savedHistory.filter(
            (entry): entry is ModelId =>
              typeof entry === "string" &&
              entry.length > 0 &&
              entry.length <= 256,
          ),
        ),
      ].slice(0, 256);
  } catch {
    modelHistory = [];
  }
  const thinkingPreferences: Partial<Record<string, ReasoningEffort>> = {};
  try {
    Object.assign(
      thinkingPreferences,
      JSON.parse(
        document.defaultView?.localStorage.getItem("shtabium.thinking") ?? "{}",
      ),
    );
  } catch {
    /* Preferences are optional. */
  }
  const parameterPreferences: Partial<Record<string, Record<string, string>>> =
    {};
  try {
    Object.assign(
      parameterPreferences,
      JSON.parse(
        document.defaultView?.localStorage.getItem(
          "shtabium.modelParameters",
        ) ?? "{}",
      ),
    );
  } catch {
    /* Optional preferences. */
  }
  function activeByokSelection() {
    const providers = byokCatalog(snapshot?.byok?.providers);
    const provider =
      providers.find((p) => p.id === byokProviderId) ??
      providers.find((p) => !byokBlockReason(p)) ??
      providers[0];
    const selected =
      provider?.models.find((m) => m.id === byokModelId) ??
      provider?.models.find((m) => !byokBlockReason(provider!, m)) ??
      provider?.models[0];
    return { provider, model: selected };
  }
  function selectByok(providerId: string, modelId: string | null) {
    if (busy || pending || routeTransition) return;
    byokProviderId = providerId;
    byokModelId = modelId;
    const apply = externalMode();
    render();
    const target = destination();
    if (
      apply &&
      (snapshot?.selected.route !== "byok" ||
        snapshot.selected.model_ref?.provider_id !==
          target.model_ref?.provider_id ||
        snapshot.selected.model_ref?.model_id !== target.model_ref?.model_id)
    )
      void prepare();
  }
  function selectHosted(change: () => void) {
    if (busy || pending || routeTransition) return;
    const apply = externalMode();
    change();
    rememberRoutingPreferences();
    render();
    const target = destination();
    if (
      apply &&
      target.hosted_selection &&
      (snapshot?.selected.route !== "shtabium" ||
        snapshot.selected.model_ref?.model_id !== target.model_ref?.model_id ||
        snapshot.selected.hosted_selection?.routeId !==
          target.hosted_selection.routeId)
    )
      void prepare(target);
  }
  function hostedMode() {
    return (
      (presentation.hostedCatalog === true ||
        (!client.developmentMode && !snapshot?.demo_mode)) &&
      !byokEnabled()
    );
  }
  function activeModelKey() {
    if (hostedMode()) {
      const choice = hostedChoice();
      return `hosted/${choice?.route.id}/${choice?.model.id}`;
    }
    if (!byokEnabled()) return model;
    const selection = activeByokSelection();
    return `${selection.provider?.id ?? "byok"}/${selection.model?.id ?? "none"}`;
  }
  function modelParameters(): Record<string, string> {
    const supported = reasoningConfig()?.parameters ?? [];
    const saved = byokEnabled()
      ? (activeByokSelection().model?.parameters ?? {})
      : (parameterPreferences[activeModelKey()] ?? {});
    return Object.fromEntries(
      supported
        .filter(
          (p) =>
            typeof saved[p.key] === "string" &&
            validParameter(p, saved[p.key]!),
        )
        .map((p) => [p.key, saved[p.key]!]),
    );
  }
  function validParameter(parameter: ModelParameter, value: string): boolean {
    if (new TextEncoder().encode(value).length > (parameter.max_length ?? 64))
      return false;
    if (parameter.kind === "choice") return parameter.choices.includes(value);
    if (parameter.kind === "identifier") return /^[A-Za-z0-9_-]+$/.test(value);
    if (parameter.kind === "json") {
      try {
        const parsed: unknown = JSON.parse(value);
        return (
          parsed !== null &&
          typeof parsed === "object" &&
          !Array.isArray(parsed)
        );
      } catch {
        return false;
      }
    }
    const number = Number(value);
    return (
      value.trim() !== "" &&
      Number.isFinite(number) &&
      (parameter.kind !== "integer" || Number.isInteger(number)) &&
      (parameter.min == null || number >= Number(parameter.min)) &&
      (parameter.max == null || number <= Number(parameter.max))
    );
  }
  function parameterEnabled(
    parameter: ModelParameter,
    values: Record<string, string>,
    effort: ReasoningEffort | undefined,
  ) {
    return Object.entries(parameter.enabled_when ?? {}).every(
      ([key, allowed]) =>
        allowed?.includes(
          key === "reasoning.effort" ? (effort ?? "") : (values[key] ?? ""),
        ),
    );
  }
  function rememberParameters(parameters: Record<string, string>) {
    parameterPreferences[activeModelKey()] = structuredClone(parameters);
    try {
      document.defaultView?.localStorage.setItem(
        "shtabium.modelParameters",
        JSON.stringify(parameterPreferences),
      );
    } catch {
      /* Optional. */
    }
  }
  let applyingFreshPreferences = false;
  async function applyParameters(
    parameters: Record<string, string>,
    effort = thinkingEffort(),
  ): Promise<boolean> {
    if (byokEnabled()) {
      if (busy || pending || !snapshot) return false;
      const selection = activeByokSelection();
      if (!selection.provider || !selection.model?.reasoning) return false;
      const updated = structuredClone(selection.model);
      updated.parameters = parameters;
      if (updated.reasoning && effort) updated.reasoning.default = effort;
      if (updated.request_options) {
        if (updated.reasoning?.levels.length && effort)
          updated.request_options.reasoning_effort = effort;
        updated.request_options.cache_mode =
          parameters["cache.mode"] ?? updated.request_options.cache_mode;
      }
      if (updated.pricing?.byok_policy && updated.request_options)
        updated.pricing.byok_policy.cache_mode =
          updated.request_options.cache_mode;
      const result = await invoke(
        {
          command: "byok_model_update",
          payload: { provider_id: selection.provider.id, model: updated },
        },
        true,
      );
      return result?.state === "committed";
    }
    if (hostedMode()) {
      if (busy || pending || !snapshot) return false;
      const choice = hostedChoice();
      if (!choice) return false;
      const previous = modelParameters(),
        previousEffort = thinkingEffort();
      rememberParameters(parameters);
      if (effort) rememberThinking(effort);
      if (
        snapshot.selected.route === "shtabium" &&
        snapshot.selected.model_ref?.model_id === choice.model.id
      ) {
        if (isFreshComposer()) {
          await prepare();
          return !pending && !latest?.error;
        }
        const result = await invoke({
          command: "hosted_preferences_set",
          payload: {
            model_id: choice.model.id,
            parameters: hostedParameters(),
            thread_id: snapshot.visible.thread_id,
            composer_id: snapshot.visible.composer_id,
          },
        });
        if (result?.state !== "committed") {
          rememberParameters(previous);
          if (previousEffort) rememberThinking(previousEffort);
          return false;
        }
      }
      reasoningControls();
      return true;
    }
    if (busy || pending || !effort || !snapshot) return false;
    const previous = modelParameters(),
      previousEffort = thinkingEffort();
    rememberParameters(parameters);
    rememberThinking(effort);
    if (
      snapshot.selected.route !== "native" &&
      snapshot.selected.model === model
    ) {
      if (isFreshComposer()) {
        applyingFreshPreferences = true;
        try {
          await prepare();
        } finally {
          applyingFreshPreferences = false;
        }
        return !pending && !latest?.error;
      }
      const result = await invoke({
        command: "reasoning_set",
        payload: {
          model,
          effort,
          parameters,
          thread_id: snapshot.visible.thread_id,
          composer_id: snapshot.visible.composer_id,
        },
      });
      if (result?.error) {
        rememberParameters(previous);
        if (previousEffort) rememberThinking(previousEffort);
        reasoningControls();
        return false;
      }
      return result?.state === "committed";
    }
    reasoningControls();
    return true;
  }
  const numberNodes = new Map<string, HTMLElement>();
  let numberScope = "";
  function numberNode(key: string, value: string): HTMLElement {
    let node = numberNodes.get(key);
    if (!node) {
      node = el("strong");
      numberNodes.set(key, node);
    }
    animateNumber(node, value);
    return node;
  }
  let thinkingControl: ReturnType<typeof createThinkingSelector> | undefined;
  let thinkingSignature = "";
  let reasoningModeNode: HTMLElement | null = null;
  let reasoningModeSignature = "";
  function hostedParameters(): Record<string, string> {
    const choice = hostedChoice();
    const saved = parameterPreferences[activeModelKey()] ?? {};
    const effort = thinkingPreferences[activeModelKey()];
    return Object.fromEntries(
      (choice?.model.parameters ?? []).flatMap((p) => {
        const path = p.wirePaths["openai-response"];
        const value =
          path === "reasoning.effort" ? effort : path ? saved[path] : undefined;
        return value === undefined ? [] : [[p.id, value]];
      }),
    );
  }
  function reasoningConfig(): ReasoningConfig | null | undefined {
    if (hostedMode()) {
      const descriptors = hostedChoice()?.model.parameters ?? [];
      const allowed = new Set([
        "reasoning.effort",
        "reasoning.mode",
        "reasoning.summary",
        "text.verbosity",
        "temperature",
        "top_p",
        "max_output_tokens",
        "parallel_tool_calls",
        "service_tier",
        "truncation",
      ]);
      const effort = descriptors.find(
        (p) => p.wirePaths["openai-response"] === "reasoning.effort",
      );
      const levels = (effort?.values ?? []).filter((v): v is ReasoningEffort =>
        ["none", "minimal", "low", "medium", "high", "xhigh", "max"].includes(
          v,
        ),
      );
      return {
        levels,
        default: (effort?.defaultValue ??
          levels[0] ??
          "medium") as ReasoningEffort,
        parameters: descriptors.flatMap((p) => {
          const path = p.wirePaths["openai-response"];
          if (!path || !allowed.has(path) || path === "reasoning.effort")
            return [];
          return [
            {
              key: path,
              get label() {
                return (
                  (
                    {
                      temperature: t("parameter.temperature"),
                      top_p: t("parameter.topP"),
                      max_output_tokens: t("parameter.outputLimit"),
                      "text.verbosity": t("parameter.answerDetail"),
                      service_tier: t("parameter.tier"),
                      tool_choice: t("parameter.toolChoice"),
                    } as Record<string, string>
                  )[path] ?? p.displayName
                );
              },
              get description() {
                return this.label;
              },
              get group() {
                return t("message.model");
              },
              kind:
                p.kind === "enum" || p.kind === "boolean" ? "choice" : p.kind,
              choices: p.kind === "boolean" ? ["false", "true"] : p.values,
              default: p.defaultValue ?? "",
              min: p.minimum,
              max: p.maximum,
              step: p.step,
            },
          ];
        }),
      };
    }
    if (byokEnabled()) return activeByokSelection().model?.reasoning;
    const configured = snapshot?.catalog.find(
      (entry) => entry.model === model && entry.channel === channel,
    )?.reasoning;
    if (configured) return configured;
    // Shtabium preview/live catalogs can lag the bundled provider catalog;
    // preserve the same declared controls until a newer catalog arrives.
    return byokCatalog()
      .flatMap((provider) => provider.models)
      .find((entry) => entry.id === model)?.reasoning;
  }
  function thinkingEffort(): ReasoningEffort | undefined {
    const config = reasoningConfig();
    const selected = byokEnabled()
      ? (activeByokSelection().model?.request_options?.reasoning_effort as
          | ReasoningEffort
          | undefined)
      : thinkingPreferences[activeModelKey()];
    return config?.levels.includes(selected!) ? selected : config?.default;
  }
  function rememberThinking(effort: ReasoningEffort) {
    thinkingPreferences[activeModelKey()] = effort;
    try {
      document.defaultView?.localStorage.setItem(
        "shtabium.thinking",
        JSON.stringify(thinkingPreferences),
      );
    } catch {
      /* Current selection remains usable. */
    }
  }
  function thinkingSelector(config: ReasoningConfig): HTMLElement {
    const { levels } = config;
    const signature = JSON.stringify([
      activeModelKey(),
      levels,
      config.default,
    ]);
    if (!thinkingControl || thinkingSignature !== signature) {
      thinkingSignature = signature;
      thinkingControl = createThinkingSelector(
        document,
        levels,
        () => t("message.model.thinking.level"),
        (effort) => {
          if (!byokEnabled()) rememberThinking(effort);
        },
        (effort) => void applyParameters(modelParameters(), effort),
      );
      tooltip(thinkingControl.node, () =>
        t(
          "message.p0.is.recommended.for.most.tasks.higher.levels.allow.more.reasoning.and.can.ta",
          { p0: effortLabels[config.default] },
        ),
      );
    }
    thinkingControl.disable(
      !composerAvailable ||
        busy ||
        !!pending ||
        (byokEnabled() && !byokSelectionReady()),
    );
    const selected = thinkingEffort();
    if (selected) thinkingControl.set(selected);
    return thinkingControl.node;
  }

  let displayCurrency: "USD" | "RUB" = "USD";
  let contextPreparation: "automatic" | "manual" = "automatic";
  try {
    if (
      document.defaultView?.localStorage.getItem(
        "shtabium.contextPreparation",
      ) === "manual"
    )
      contextPreparation = "manual";
  } catch {
    /* Optional preferences. */
  }
  function saveContextPreparation(value: string) {
    contextPreparation = value === "manual" ? "manual" : "automatic";
    try {
      document.defaultView?.localStorage.setItem(
        "shtabium.contextPreparation",
        contextPreparation,
      );
    } catch {
      /* Session preference retained. */
    }
  }
  let forkCleanup: ForkCleanup = "archive";
  try {
    const preference = JSON.parse(
      document.defaultView?.localStorage.getItem("shtabium.forkCleanup") ??
        "null",
    );
    if (
      preference === "keep" ||
      preference === "archive" ||
      preference === "delete"
    )
      forkCleanup = preference;
  } catch {
    /* Isolated previews may deny storage. */
  }
  function saveForkPreference(value: ForkCleanup) {
    forkCleanup = value;
    try {
      document.defaultView?.localStorage.setItem(
        "shtabium.forkCleanup",
        JSON.stringify(value),
      );
    } catch {
      /* Settings remain session-scoped. */
    }
  }
  const displayPreferenceKey = "shtabium.currency-display";
  let displayMultiplier = 86;
  let customCurrencySymbol = "₽";
  try {
    const saved = JSON.parse(
      document.defaultView?.localStorage.getItem(displayPreferenceKey) ??
        "null",
    );
    if (
      saved &&
      typeof saved.symbol === "string" &&
      saved.symbol.trim() &&
      saved.symbol.length <= 12 &&
      Number.isFinite(Number(saved.multiplier)) &&
      Number(saved.multiplier) > 0
    ) {
      customCurrencySymbol = saved.symbol;
      displayMultiplier = Number(saved.multiplier);
      displayCurrency = saved.selected === "custom" ? "RUB" : "USD";
    }
  } catch {
    /* Optional display preference; no financial data is changed. */
  }
  function saveCurrencyDisplay() {
    try {
      document.defaultView?.localStorage.setItem(
        displayPreferenceKey,
        JSON.stringify({
          symbol: customCurrencySymbol,
          multiplier: String(displayMultiplier),
          selected: displayCurrency === "USD" ? "usd" : "custom",
        }),
      );
    } catch {
      /* Optional. */
    }
  }
  let latest: OperationResult | null = null,
    notice = t("message.connecting.to.bridge"),
    dialog: HTMLElement | null = null,
    returnFocus: HTMLElement | null = null;
  let utilities: HTMLElement | null = null;
  let utilityBack: HTMLButtonElement | null = null;
  let utilityProfile: boolean | undefined;
  let utilityView: string | null = null;
  let supportFullscreen = false;
  let settingsFullscreen = false;
  let checkoutFullscreen = false;
  const expansionKey = "shtabium.expanded-views";
  let expandedViews: Record<string, boolean> = {};
  try {
    expandedViews = JSON.parse(
      document.defaultView?.localStorage.getItem(expansionKey) ?? "{}",
    );
  } catch {
    /* Optional view preference. */
  }
  let finishViewTransition: (() => void) | null = null;
  let viewContentMotion: Animation | undefined;
  let finishNotificationsTransition: (() => void) | null = null;
  const expansionCleanups = new Set<() => void>();
  const utilityLabelResize = document.defaultView?.ResizeObserver
    ? new document.defaultView.ResizeObserver((entries) => {
        for (const entry of entries) {
          const caption = entry.target as HTMLElement;
          const button = caption.parentElement;
          if (!button?.isConnected) continue;
          const width = `${Math.ceil(caption.scrollWidth) + 24}px`;
          if (button.style.getPropertyValue("--nav-label") !== width)
            button.style.setProperty("--nav-label", width);
        }
        reserveUtilityNavigation();
      })
    : null;
  const scrollSurfaceSelector =
    ".menu-scroll,.notifications-panel,.notification-list,.notification-detail,.dialog,.picker-menu,.support-messages,.support-emoji-panel,.model-settings-form,.settings-content,.referral-content,textarea,pre";
  const observedScrollSurfaces = new Set<HTMLElement>();
  let scrollSurfaceFrame: number | null = null;
  const scrollSurfaceResize = document.defaultView?.ResizeObserver
    ? new document.defaultView.ResizeObserver(scheduleScrollSurfaces)
    : null;
  function updateScrollSurface(node: HTMLElement) {
    const below = node.scrollHeight - node.clientHeight - node.scrollTop;
    node.classList.toggle("scroll-fade", node.clientHeight > 0 && below > 1);
    node.classList.toggle("scroll-fade-top", node.scrollTop > 1);
    node.classList.toggle(
      "scroll-fade-bottom",
      node.clientHeight > 0 && below > 1,
    );
  }
  function scheduleScrollSurfaces() {
    if (disposed || scrollSurfaceFrame !== null) return;
    scrollSurfaceFrame = document.defaultView!.requestAnimationFrame(() => {
      scrollSurfaceFrame = null;
      if (popupEntry === "navigation" && dialog?.dataset.view === "Top up")
        positionPopup();
      const surfaces = new Set(
        Array.from(root.querySelectorAll<HTMLElement>(scrollSurfaceSelector)),
      );
      for (const node of observedScrollSurfaces) {
        if (!surfaces.has(node)) {
          scrollSurfaceResize?.unobserve(node);
          observedScrollSurfaces.delete(node);
        }
      }
      for (const node of surfaces) {
        node.classList.add("bridge-scroll-surface");
        if (!observedScrollSurfaces.has(node)) {
          scrollSurfaceResize?.observe(node);
          observedScrollSurfaces.add(node);
        }
        updateScrollSurface(node);
      }
    });
  }
  const scrollSurfaceObserver = new document.defaultView!.MutationObserver(
    scheduleScrollSurfaces,
  );
  scrollSurfaceObserver.observe(root, {
    childList: true,
    subtree: true,
    characterData: true,
  });
  root.addEventListener(
    "scroll",
    (event) => {
      const node = event.target as HTMLElement;
      if (node.matches?.(scrollSurfaceSelector)) updateScrollSurface(node);
    },
    true,
  );
  root.addEventListener("input", scheduleScrollSurfaces);
  const stopScrollbarHover = mountScrollbarHover(root, scrollSurfaceSelector);
  let notificationsOpen = false;
  let logoTipIndex = 0;
  const logoTips = [
    [t("message.yes.it.turns.green"), t("message.what.else.did.you.expect")],
    [t("message.yea.still.green"), t("message.click.it.again")],
    [t("message.hmmm.nothing.changes")],
    [t("message.try.harder.click.it")],
    [t("message.click.it.more")],
  ];
  let selectedNotification: NotificationItem | null = null;
  let hostedNotificationDetails:
    | { resource: "notifications"; value: FeedNotice }
    | { resource: "news"; value: FeedNews }
    | null = null;
  let hostedNotificationApi: HostedFeedClient | null = null;
  let hostedNotificationEpoch = 0;
  let hostedInbox = new NotificationInbox();
  let hostedInboxOwner = "";
  let appUpdateReadVersion = "";
  try {
    appUpdateReadVersion =
      document.defaultView?.localStorage.getItem("shtabium.update.read") ?? "";
  } catch {
    /* Restricted preview storage. */
  }
  const supportConversationReads = new Set<string>();
  const noticeUnread = (n: {
    id: string;
    readAt: string | null;
    type?: string;
    noticeType?: string;
  }) =>
    n.readAt === null &&
    ((n.type ?? n.noticeType) === "support.reply"
      ? !supportConversationReads.has(n.id)
      : !locallyRead("notifications", n.id));
  let notificationReads: NotificationReads | null = null;
  let notificationReadsOwner = "";
  function ensureNotificationReads() {
    const owner = snapshot?.hosted_feed?.customerId;
    if (!snapshot || !owner || client.developmentMode) return null;
    const context = structuredClone(snapshot.context);
    const key = JSON.stringify([owner, context]);
    if (notificationReadsOwner === key) return notificationReads;
    notificationReads?.dispose();
    notificationReadsOwner = key;
    notificationReads = new NotificationReads({
      client,
      context,
      customerId: owner,
      storage: document.defaultView!.localStorage,
      active: () =>
        !disposed &&
        notificationReadsOwner === key &&
        snapshot?.hosted_feed?.customerId === owner &&
        sameContext(context, snapshot.context),
      changed: () => {
        if (!disposed) {
          hostedFeedSignature = "";
          render(false);
        }
      },
      observe: (result) => observeHostedFeed(result),
    });
    return notificationReads;
  }
  const locallyRead = (resource: "notifications" | "news", id: string) =>
    notificationReads?.has(resource, id) ?? false;

  const hostedNews = new Map<string, FeedNews>();
  let hostedNotificationBusy = false;
  let hostedNotificationStatus = "";
  let notificationViewSignature = "";
  let notificationViewVersion = 0;
  function observeHostedFeed(result: FeedResult) {
    hostedInbox.acknowledge(result);
    if (snapshot?.hosted_feed) observeFeed(snapshot.hosted_feed, result);
  }
  async function refreshHostedInbox(invalidate = false) {
    const feed = snapshot?.hosted_feed;
    if (!feed || client.developmentMode || !snapshot) return;
    const owner = feed.customerId,
      context = structuredClone(snapshot.context),
      inbox = hostedInbox;
    const active = () =>
      !disposed &&
      snapshot?.hosted_feed?.customerId === owner &&
      sameContext(context, snapshot.context) &&
      inbox === hostedInbox;
    try {
      const api = await HostedFeedClient.create(
        client,
        context,
        owner,
        document.defaultView!.localStorage,
        active,
      );
      await Promise.allSettled([
        inbox.load(
          api,
          () => {
            if (active()) {
              hostedFeedSignature = "";
              render(false);
            }
          },
          invalidate,
        ),
        api.news().then((page) => {
          if (!active()) return;
          hostedNews.clear();
          for (const item of page.items) hostedNews.set(item.id, item);
          render(false);
        }),
        api.summary().then((summary) => {
          if (!active()) return;
          observeHostedFeed({ kind: "summary", value: summary });
          render(false);
        }),
      ]);
    } catch {
      if (active() && !selectedNotification) {
        hostedNotificationStatus = t(
          "message.notification.history.is.unavailable",
        );
        render(false);
      }
    }
  }
  let accountWarmTimer: ReturnType<typeof setTimeout> | undefined;
  let accountWarmOwner = "";
  function prepareAccountViews() {
    const customerId =
      snapshot?.hosted_customer_id ?? snapshot?.hosted_feed?.customerId;
    if (
      client.developmentMode ||
      !client.support ||
      !snapshot ||
      !customerId ||
      !["ready", "access_pending"].includes(snapshot.account)
    ) {
      if (accountWarmTimer) clearTimeout(accountWarmTimer);
      accountWarmTimer = undefined;
      accountWarmOwner = "";
      accountReads.clear();
      return;
    }
    const context = structuredClone(snapshot.context);
    const owner = JSON.stringify([context, customerId]);
    if (owner === accountWarmOwner) {
      if (snapshot.hosted_feed && !hostedInbox.complete)
        void refreshHostedInbox();
      return;
    }
    accountWarmOwner = owner;
    accountReads.scope(context, customerId);
    // Establish the inbox owner before async session reads capture its identity.
    syncHostedFeed();
    if (accountWarmTimer) clearTimeout(accountWarmTimer);
    const active = () =>
      !disposed &&
      accountWarmOwner === owner &&
      !!snapshot &&
      sameContext(context, snapshot.context) &&
      (snapshot.hosted_customer_id ?? snapshot.hosted_feed?.customerId) ===
        customerId;
    const warm = () => {
      if (!active()) return;
      // Each branch handles its own failure; no slow service gates another view.
      void refreshHostedInbox();
      void warmSupportHistory({
        client,
        context,
        customerId,
        document,
        active,
      }).catch(() => {});
      void loadHostedReferralPresentation({
        client,
        context,
        customerId,
        active,
      })
        .then((value) => {
          if (active()) receiveReferrals(value);
        })
        .catch(() => {});
      void client.support!({
        api_version: 1,
        context,
        customer_id: customerId,
        request_id: "topup-prefetch-" + crypto.randomUUID(),
        action: { action: "topup_policy" },
      }).catch(() => {});
      void client.support!({
        api_version: 1,
        context,
        customer_id: customerId,
        request_id: "support-policy-prefetch-" + crypto.randomUUID(),
        action: { action: "files", request: { action: "policy" } },
      }).catch(() => {});
      accountWarmTimer = setTimeout(warm, 15000);
      accountWarmTimer.unref?.();
    };
    warm();
  }
  function navigateFeedTarget(target: FeedTarget) {
    switch (target.screen) {
      case "support":
        switchUtility(() => supportTicket(target.ticketId));
        break;
      case "referrals":
        switchUtility(inviteAndEarn);
        break;
      case "access":
        switchUtility(modelsView);
        break;
      case "credits":
        switchUtility(() => topUp(true));
        break;
      case "notifications":
        switchUtility(notificationHistory);
        break;
    }
  }
  function notificationHistory() {
    const box = modal("Notification history");
    const customerId = snapshot?.hosted_feed?.customerId;
    if (!snapshot || !customerId || !client.support) {
      box.append(
        withText(
          el("p", () => t("message.notification.history.is.unavailable")),
          () => t("message.notification.history.is.unavailable"),
        ),
      );
      return;
    }
    const context = structuredClone(snapshot.context);
    const active = () =>
      !disposed &&
      box.isConnected &&
      !!snapshot &&
      sameContext(context, snapshot.context) &&
      snapshot.hosted_feed?.customerId === customerId;
    mountHostedFeedHistory({
      box,
      document,
      client,
      context,
      customerId,
      active,
      navigate: navigateFeedTarget,
      observe: (result) => {
        if (active()) observeHostedFeed(result);
      },
      read: (resource, ids) => {
        ensureNotificationReads()?.open(resource, ids);
      },
      locallyRead,
    });
  }
  async function openHostedNotification(item: NotificationItem) {
    selectedNotification = item;
    hostedNotificationDetails = null;
    hostedNotificationApi = null;
    hostedNotificationStatus = "";
    hostedNotificationBusy = true;
    const epoch = ++hostedNotificationEpoch;
    const customerId = snapshot?.hosted_feed?.customerId;
    const context = snapshot && structuredClone(snapshot.context);
    const active = () =>
      !disposed &&
      epoch === hostedNotificationEpoch &&
      notificationsOpen &&
      selectedNotification?.id === item.id &&
      !!snapshot &&
      !!context &&
      sameContext(context, snapshot.context) &&
      snapshot.hosted_feed?.customerId === customerId;
    const resource = item.id.startsWith("service:") ? "notifications" : "news";
    const represented =
      resource === "notifications" && item.noticeIds?.length
        ? [...item.noticeIds]
        : [item.id.slice(item.id.indexOf(":") + 1)];
    // A support notification previews a conversation; only messages actually
    // exposed in that conversation can consume its unread state.
    if (item.kind !== "support")
      ensureNotificationReads()?.open(resource, represented);
    const original =
      resource === "notifications"
        ? hostedInbox.notices.get(item.id.slice(item.id.indexOf(":") + 1))
        : undefined;
    const newsOriginal =
      resource === "news"
        ? hostedNews.get(item.id.slice(item.id.indexOf(":") + 1))
        : undefined;
    if (newsOriginal) {
      hostedNotificationDetails = { resource: "news", value: newsOriginal };
      hostedNotificationBusy = false;
      render();
      return;
    }
    if (original) {
      hostedNotificationDetails = {
        resource: "notifications",
        value: original,
      };
      hostedNotificationBusy = false;
      render();
      return;
    }
    render();
    try {
      if (!customerId || !context || !client.support)
        throw Error(t("message.notification.detail.transport.is.unavailable"));
      const api = await HostedFeedClient.create(
        client,
        context,
        customerId,
        document.defaultView!.localStorage,
        active,
      );
      const id = item.id.slice(item.id.indexOf(":") + 1);
      if (item.id.startsWith("service:")) {
        const value = hostedInbox.notices.get(id) ?? (await api.notice(id));
        if (!active()) return;
        hostedNotificationDetails = { resource: "notifications", value };
        observeHostedFeed({ kind: "notice", value });
      } else {
        const full = await api.newsItem(id);
        if (!active()) return;
        hostedNotificationDetails = { resource: "news", value: full };
        observeHostedFeed({ kind: "news_item", value: full });
      }
      hostedNotificationApi = api;
      hostedNotificationStatus = "";
    } catch (error) {
      if (active())
        hostedNotificationStatus = t("message.notification.detail.unavailable");
    } finally {
      if (active()) {
        hostedNotificationBusy = false;
        render(false);
      }
    }
  }

  const notificationsReady = () =>
    snapshot !== null &&
    (client.developmentMode || !!snapshot.hosted_feed || !!snapshot.app_update);
  type NotificationItem = {
    id: string;
    kind: "credit" | "support" | "model" | "referral" | "service" | "update";
    title: string;
    copy: string;
    time: string;
    createdAt?: string;
    topup?: boolean;
    unread?: boolean;
    noticeIds?: string[];
    version?: string;
  };
  const notifications: NotificationItem[] = client.developmentMode
    ? [
        {
          id: "credit-5",
          kind: "credit",
          get title() {
            return t("message.you.got.5");
          },
          copy: t(
            "message.a.welcome.credit.was.added.to.your.shtabium.balance",
          ),
          time: t("message.just.now"),
          unread: true,
        },
        {
          id: "support-reply",
          kind: "support",
          get title() {
            return t("message.support.replied");
          },
          copy: t(
            "message.your.conversation.with.the.shtabium.team.has.a.new.reply",
          ),
          time: t("message.2.hours.ago"),
          unread: true,
        },
        {
          id: "model-astra",
          kind: "model",
          get title() {
            return t("message.meet.gpt.6.astra");
          },
          copy: t(
            "message.a.new.reasoning.model.is.available.in.the.model.picker",
          ),
          time: t("message.yesterday"),
          unread: true,
        },
        {
          id: "security",
          kind: "support",
          get title() {
            return t("message.your.account.is.protected");
          },
          copy: t(
            "message.no.action.is.needed.we.refreshed.your.secure.session",
          ),
          time: t("message.3.days.ago"),
        },
        {
          id: "preview-prices",
          kind: "model",
          get title() {
            return t("message.choose.your.price.view");
          },
          copy: t(
            "message.preview.prices.per.thousand.or.million.tokens.from.the.model.picker",
          ),
          time: t("message.4.days.ago"),
        },
        {
          id: "preview-channel",
          kind: "model",
          get title() {
            return t("message.your.channel.your.choice");
          },
          copy: t(
            "message.compare.cheaper.and.reliable.before.your.next.request",
          ),
          time: t("message.5.days.ago"),
        },
        {
          id: "routing-tip",
          kind: "support",
          get title() {
            return t("message.a.safer.route.switch");
          },
          copy: t(
            "message.switches.are.confirmed.at.a.safe.boundary.and.never.replay.a.turn",
          ),
          time: t("message.last.week"),
        },
        {
          id: "managed-key",
          kind: "model",
          get title() {
            return t("message.shtabium.router.is.connected");
          },
          copy: t(
            "message.your.developer.credential.stays.in.the.windows.secure.vault",
          ),
          time: t("message.last.week"),
        },
      ]
    : [];
  let hostedFeedSignature = "";
  let hostedFeedCustomer: string | undefined;
  function syncHostedFeed() {
    if (client.developmentMode) return;
    const feed = snapshot?.hosted_feed;
    if (hostedInboxOwner !== (feed?.customerId ?? "")) {
      hostedInboxOwner = feed?.customerId ?? "";
      hostedInbox = new NotificationInbox();
      supportConversationReads.clear();
      hostedNews.clear();
      notificationReads?.dispose();
      notificationReads = null;
      notificationReadsOwner = "";
    }
    if (feed) {
      ensureNotificationReads();
      hostedInbox.observe(feed);
    }
    if (hostedFeedCustomer !== feed?.customerId) {
      hostedFeedCustomer = feed?.customerId;
      selectedNotification = null;
      hostedNotificationDetails = null;
      hostedNotificationApi = null;
      hostedNotificationEpoch++;
    }
    const signature = JSON.stringify({
      customerId: feed?.customerId,
      notices: feed?.notices,
      news: feed?.news,
      inbox: [...hostedInbox.notices.values()],
    });
    if (signature === hostedFeedSignature) return;
    hostedFeedSignature = signature;
    const items: NotificationItem[] = (feed ? hostedInbox.groups(feed) : [])
      .filter(
        ({ item, members }) =>
          item.type !== "support.reply" || members.some((n) => noticeUnread(n)),
      )
      .map(({ item, members }) => ({
        id: `service:${item.id}`,
        kind: item.type.startsWith("credit.")
          ? "credit"
          : item.type.startsWith("referral.") ||
              item.type.startsWith("withdrawal.")
            ? "referral"
            : item.type.startsWith("support.")
              ? "support"
              : "service",
        title: notificationTitle(item.type, item.credit),
        copy:
          item.type === "support.reply"
            ? t("notifications.supportReplies", {
                count: members.filter((n) => noticeUnread(n)).length,
              })
            : notificationCopy(item.type, item.credit),
        time: new Date(item.createdAt).toLocaleString(currentLocale(), {
          dateStyle: "medium",
          timeStyle: "medium",
        }),
        createdAt: item.createdAt,
        topup: item.credit?.topup,
        unread: members.some((n) => noticeUnread(n)),
        noticeIds: members.filter((n) => noticeUnread(n)).map((n) => n.id),
      }));
    items.push(
      ...(feed?.news ?? []).map(
        (item): NotificationItem => ({
          id: `news:${item.id}`,
          kind: "model",
          title: item.title,
          copy: item.text,
          time: new Date(item.publishedAt).toLocaleString(currentLocale()),
          unread: item.readAt === null && !locallyRead("news", item.id),
        }),
      ),
    );
    notifications.splice(0, notifications.length, ...items);
    if (selectedNotification) {
      if (
        (!feed && selectedNotification.kind !== "update") ||
        (selectedNotification.kind === "support" &&
          !!selectedNotification.noticeIds?.length &&
          selectedNotification.noticeIds.every((id) => {
            if (supportConversationReads.has(id)) return true;
            const notice =
              hostedInbox.notices.get(id) ??
              feed?.notices.find((n) => n.id === id);
            return !!notice && !noticeUnread(notice);
          }))
      ) {
        selectedNotification = null;
      } else {
        // A bounded feed refresh may omit an open historical item.
        selectedNotification =
          items.find((item) => item.id === selectedNotification!.id) ??
          selectedNotification;
      }
    }
  }
  function syncAppUpdateNotification() {
    const existing = notifications.findIndex((item) => item.kind === "update");
    if (existing >= 0) notifications.splice(existing, 1);
    const update = snapshot?.app_update;
    if (!update) return;
    const notes =
      update.notes?.trim() ||
      t("message.a.shtabium.service.update.is.available");
    const date = update.pubDate ? new Date(update.pubDate) : null;
    notifications.unshift({
      id: `app-update:${update.channel}:${update.version}`,
      kind: "update",
      version: update.version,
      title: t("message.product.update"),
      copy: t("message.bridge.update.available", {
        p0: update.version,
        p1: notes,
      }),
      time:
        date && !Number.isNaN(date.valueOf())
          ? date.toLocaleString(currentLocale(), { dateStyle: "medium" })
          : t("message.just.now"),
      unread: appUpdateReadVersion !== update.version,
    });
  }
  // Notification fixtures belong only to explicit demo mode.
  for (const item of notifications)
    item.time = `${developmentLabels ? t("message.preview") : ""}${item.time}`;
  if (client.developmentMode)
    notifications.push(
      ...Array.from({ length: 9 }, (_, index) => ({
        id: `preview-extra-${index}`,
        kind: "model" as const,
        get title() {
          return [
            t("message.model.availability"),
            t("message.a.new.price.view"),
            t("message.your.next.conversation"),
          ][index % 3];
        },
        copy: [
          t("message.compare.input.output.and.cache.rates.before.switching"),
          t("message.your.chosen.route.applies.to.this.chat.only"),
          t("message.notifications.and.chat.controls.scroll.independently"),
        ][index % 3],
        time:
          (developmentLabels ? t("message.preview") : "") +
          t("notifications.weeksAgo", { count: index + 2 }),
      })),
    );
  const quotaButton = document.createElement("button");
  const quotaActionLabel = () =>
    byokEnabled()
      ? t("message.switch.to.byok")
      : t("message.continue.with.shtabium");
  quotaButton.type = "button";
  quotaButton.dataset.shtabiumQuota = "owned";
  quotaButton.style.cssText =
    "font-family:Arial,sans-serif;font-size:13px;font-weight:500;line-height:1.4;padding:10px 14px;height:40px;min-height:0;min-width:0;max-width:100%;box-sizing:border-box;border-radius:999px;border:0;background:#fff;color:#171717;cursor:pointer;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;width:100%";
  const quotaRow = document.createElement("div");
  quotaRow.dataset.shtabiumQuotaRow = "owned";
  quotaRow.style.cssText =
    "flex:0 0 100%;width:100%;min-width:0;max-width:100%;box-sizing:border-box;margin-top:8px;display:flex";
  quotaRow.append(quotaButton);
  let currentQuotaAnchor: HTMLElement | null = null;
  let previousWrap = "";
  let hiddenQuotaBanner: { node: HTMLElement; display: string } | null = null;
  const quotaBanner = (row: HTMLElement): HTMLElement =>
    findQuotaBanner(row, composerSurface);
  let hiddenQuotaActions: {
    node: HTMLElement;
    display: string;
    ariaHidden: string | null;
  }[] = [];
  function sizeQuota() {
    if (!currentQuotaAnchor || !quotaRow.isConnected) return;
    const width = quotaBanner(currentQuotaAnchor).getBoundingClientRect().width;
    const nextWidth =
      width > 0 ? (width < 420 ? "100%" : `${width / 2}px`) : "50%";
    if (quotaRow.style.width !== nextWidth) quotaRow.style.width = nextWidth;
  }
  const quotaResize = document.defaultView?.ResizeObserver
    ? new document.defaultView.ResizeObserver(sizeQuota)
    : null;
  document.defaultView?.addEventListener("resize", sizeQuota);
  function releaseQuota() {
    quotaResize?.disconnect();
    quotaRow.remove();
    if (hiddenQuotaBanner?.node.style.display === "none")
      hiddenQuotaBanner.node.style.display = hiddenQuotaBanner.display;
    hiddenQuotaBanner = null;
    for (const saved of hiddenQuotaActions) {
      if (saved.node.style.display === "none")
        saved.node.style.display = saved.display;
      if (saved.node.getAttribute("aria-hidden") === "true") {
        if (saved.ariaHidden === null)
          saved.node.removeAttribute("aria-hidden");
        else saved.node.setAttribute("aria-hidden", saved.ariaHidden);
      }
    }
    hiddenQuotaActions = [];
    if (currentQuotaAnchor?.style.flexWrap === "wrap")
      currentQuotaAnchor.style.flexWrap = previousWrap;
    currentQuotaAnchor = null;
  }
  const nativeQuotaActions = (row: HTMLElement) =>
    Array.from(row.children).filter(
      (child): child is HTMLElement =>
        child.namespaceURI === "http://www.w3.org/1999/xhtml" &&
        child !== quotaRow &&
        (child.matches("button,a,[role=button]") ||
          child.querySelector("button,a,[role=button]") !== null),
    );
  function reconcileQuota() {
    const next = (
      quotaAnchor &&
      (client.developmentMode || isQuotaActionAnchor(quotaAnchor)) &&
      quotaAnchor.isConnected
        ? quotaAnchor
        : findQuotaActionAnchor(document)
    ) as HTMLElement | undefined;
    if (
      next === currentQuotaAnchor &&
      (externalMode()
        ? !!next &&
          hiddenQuotaBanner?.node.isConnected &&
          hiddenQuotaBanner.node === quotaBanner(next)
        : quotaRow.isConnected &&
          !!next &&
          nativeQuotaActions(next).length === hiddenQuotaActions.length &&
          hiddenQuotaActions.every(
            (saved) =>
              saved.node.parentElement === next &&
              saved.node.style.display === "none",
          ))
    )
      return;
    if (next) {
      const native = Array.from(
        next.querySelectorAll<HTMLButtonElement>("button"),
      ).find((b) => !b.dataset.shtabiumQuota);
      if (native) {
        const computed = document.defaultView?.getComputedStyle(native);
        const height = native.getBoundingClientRect().height;
        if (computed) {
          quotaButton.style.fontFamily = computed.fontFamily;
          quotaButton.style.fontSize = computed.fontSize;
          quotaButton.style.fontWeight = computed.fontWeight;
          quotaButton.style.lineHeight = computed.lineHeight;
        }
        if (height && height > 0) quotaButton.style.height = `${height}px`;
      }
      if (quotaButton.style.padding !== "0px 14px")
        quotaButton.style.padding = "0 14px";
    }
    releaseQuota();
    if (!next) return;
    currentQuotaAnchor = next;
    if (externalMode()) {
      const node = quotaBanner(next);
      hiddenQuotaBanner = { node, display: node.style.display };
      node.style.display = "none";
      return;
    }
    previousWrap = next.style.flexWrap;
    next.style.flexWrap = "wrap";
    // The quota card's content/action flex ratio must not shrink the CTA.
    // Use half of the entire banner, independent of the native action slot.
    const banner = quotaBanner(next);
    quotaRow.style.flex = "0 0 auto";
    quotaRow.style.width = "100%";
    quotaRow.style.marginTop = "0";
    const actions = nativeQuotaActions(next);
    hiddenQuotaActions = actions.map((node) => ({
      node,
      display: node.style.display,
      ariaHidden: node.getAttribute("aria-hidden"),
    }));
    for (const node of actions) {
      node.style.display = "none";
      node.setAttribute("aria-hidden", "true");
    }
    next.append(quotaRow);
    sizeQuota();
    quotaResize?.observe(banner);
  }
  quotaButton.onclick = async () => {
    if (dialog?.dataset.view === "Continue in a fork?") {
      dialog.querySelector<HTMLElement>(".dialog-title")?.focus();
      return;
    }
    opened = true;
    render();
    if (!snapshot) await refresh();
    if (pending) await reconcile();
    else await prepare();
  };
  reconcileQuota();
  function dismiss(restoreFocus = true) {
    closeContextMenu();
    opened = false;
    close();
    render();
    if (restoreFocus) popupLauncher()?.focus();
  }
  function closeContextMenu() {
    contextMenu?.remove();
    contextMenu = null;
  }
  function openContextMenu(event: MouseEvent, launcher: HTMLElement) {
    closeContextMenu();
    const menu = el("div");
    menu.className = "shtabium-context-menu";
    menu.setAttribute("role", "menu");
    const action = (
      label: string,
      description: string,
      command: "bridge_hide" | "bridge_quit",
    ) => {
      const item = button("", () => {
        if (item.disabled) return;
        item.disabled = true;
        void invokeLifecycle(command).finally(() => {
          item.disabled = false;
        });
      });
      item.className = "shtabium-context-item";
      if (command === "bridge_quit") item.classList.add("context-quit");
      item.setAttribute("role", "menuitem");
      const icon = el("span");
      icon.className = "context-icon";
      icon.innerHTML =
        command === "bridge_hide"
          ? '<svg viewBox="0 0 20 20" fill="none" aria-hidden="true"><path d="M3 3l14 14M8 4.5A9 9 0 0 1 18 10a12 12 0 0 1-3 3.8M5.6 5.6A12 12 0 0 0 2 10c3.5 6.5 9 6.5 12.4 3.6M8 8a2.8 2.8 0 0 0 4 4" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/></svg>'
          : '<svg viewBox="0 0 20 20" fill="none" aria-hidden="true"><path d="M10 2v7M5.4 4.7a7 7 0 1 0 9.2 0" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/></svg>';
      const copy = el("span");
      copy.append(
        withText(el("strong", label), () => label),
        withText(el("small", description), () => description),
      );
      item.append(icon, copy);
      menu.append(item);
    };
    action(t("message.hide.shtabium"), t("lifecycle.hideHelp"), "bridge_hide");
    action(t("message.quit.shtabium"), t("lifecycle.quitHelp"), "bridge_quit");
    // Render in the body-level portal. The launcher host can sit inside a
    // transformed composer, which makes `position:fixed` relative to the
    // wrong containing block and drops the menu below the icon.
    root.append(menu);
    const rect = launcher.getBoundingClientRect();
    const menuRect = menu.getBoundingClientRect();
    const viewportWidth =
      document.defaultView?.innerWidth ?? rect.right + menuRect.width;
    const viewportHeight =
      document.defaultView?.innerHeight ?? rect.bottom + menuRect.height;
    const left = Math.min(
      Math.max(8, rect.left),
      Math.max(8, viewportWidth - menuRect.width - 8),
    );
    const above = rect.top - menuRect.height - 6;
    const below = rect.bottom + 6;
    const top =
      above >= 8
        ? above
        : Math.min(below, viewportHeight - menuRect.height - 8);
    menu.style.left = `${left}px`;
    menu.style.top = `${Math.max(8, top)}px`;
    contextMenu = menu;
    event.preventDefault();
    event.stopPropagation();
    menu.onkeydown = (key) => {
      const items = Array.from(
        menu.querySelectorAll<HTMLButtonElement>("button:not(:disabled)"),
      );
      if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(key.key)) return;
      key.preventDefault();
      key.stopPropagation();
      const index = items.indexOf(activeElement() as HTMLButtonElement);
      items[
        key.key === "Home"
          ? 0
          : key.key === "End"
            ? items.length - 1
            : (index + (key.key === "ArrowDown" ? 1 : items.length - 1)) %
              items.length
      ]?.focus();
    };
    const first = menu.querySelector<HTMLButtonElement>("button");
    first?.focus();
  }
  let closePicker: ((gently?: boolean) => void) | null = null;
  let positionPicker: (() => void) | null = null;
  const pinnedTooltips = new Map<
    HTMLElement,
    { trigger: HTMLElement; close: () => void }
  >();
  const contextTooltips = new Map<
    HTMLElement,
    { trigger: HTMLElement; dismiss: () => void }
  >();
  const outsideContextTooltip = (event: Event) => {
    const path = event.composedPath();
    for (const [tip, state] of contextTooltips)
      if (!path.includes(tip) && !path.includes(state.trigger)) state.dismiss();
  };
  // Native composer handlers may stop bubbling. Dismiss before those handlers,
  // and latch dismissal so focus from the same click cannot reopen the popup.
  document.addEventListener("pointerdown", outsideContextTooltip, true);
  function outside(event: Event) {
    const path = event.composedPath();
    for (const [tip, pinned] of pinnedTooltips) {
      if (!path.includes(tip) && !path.includes(pinned.trigger)) pinned.close();
    }
    closePicker?.();
    if (contextMenu && !event.composedPath().includes(contextMenu))
      closeContextMenu();
    if (
      opened &&
      !event.composedPath().includes(owned) &&
      !event.composedPath().includes(navigationEntry) &&
      !event.composedPath().includes(portal)
    )
      dismiss(false);
  }
  function keyboard(event: KeyboardEvent) {
    if (cancelContextReview) return;
    if (event.key === "Escape" && pinnedTooltips.size) {
      event.preventDefault();
      for (const pinned of pinnedTooltips.values()) pinned.close();
      return;
    }
    if (event.key === "Escape" && contextMenu) {
      event.preventDefault();
      closeContextMenu();
      launcherRoot.querySelector<HTMLButtonElement>(".launcher")?.focus();
      return;
    }
    if (event.key === "Escape" && opened && !dialog) {
      event.preventDefault();
      dismiss();
      launcherRoot.querySelector<HTMLButtonElement>(".launcher")?.focus();
    }
  }
  document.addEventListener("pointerdown", outside);
  document.addEventListener("keydown", keyboard);
  const el = <K extends keyof HTMLElementTagNameMap>(
    tag: K,
    text?: TextValue,
  ) => {
    const node = document.createElement(tag);
    if (readText(text)) bindText(node, () => readText(text));
    return node;
  };
  function button(text: TextValue, action: () => void, disabled = false) {
    const b = withText(el("button", readText(text)), () => readText(text));
    b.type = "button";
    b.disabled = disabled;
    b.onclick = action;
    return b;
  }
  function chevron() {
    const icon = el("span");
    icon.className = "picker-chevron";
    icon.innerHTML =
      '<svg viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="m4 6 4 4 4-4" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>';
    return icon;
  }
  function notificationArrow(
    label: TextValue,
    action: () => void,
    long = false,
  ) {
    const control = button("", action);
    bindAttribute(control, "aria-label", () => readText(label));
    tooltip(control, label);
    control.className = long
      ? "notification-arrow notification-arrow-long"
      : "notification-arrow";
    control.innerHTML = long
      ? '<svg viewBox="0 0 40 20" fill="none" aria-hidden="true"><path d="M4 10h30m-6-6 6 6-6 6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>'
      : '<svg viewBox="0 0 20 20" fill="none" aria-hidden="true"><path d="M5 10h10m-5-5 5 5-5 5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>';
    return control;
  }
  function picker(
    name: TextValue,
    value: string,
    options: {
      value: string;
      label: string;
      detail: string;
      selectedDetail?: string;
      saving?: string | null;
      disabled?: boolean;
    }[],
    change: (value: string) => void,
    disabled = false,
    compact = false,
    canChange?: (value: string) => boolean,
  ) {
    const field = el("div");
    field.className = "picker";
    const caption = withText(el("span", ownedLabel(readText(name))), () =>
      ownedLabel(readText(name)),
    );
    caption.className = "field-label";
    let selected: (typeof options)[number] | undefined =
      readText(name) === "Language"
        ? {
            value,
            detail: "",
            get label() {
              return (
                options.find((o) => o.value === currentPreference())?.label ??
                ""
              );
            },
          }
        : options.find((o) => o.value === value);
    const trigger = button(
      "",
      () => {
        const opening = menu.hidden;
        closePicker?.();
        if (opening) {
          menu.hidden = false;
          root.append(menu);
          const place = () => {
            const rect = trigger.getBoundingClientRect();
            const composer = composerSurface.getBoundingClientRect();
            const view = document.defaultView!;
            const providerMenu = menu.classList.contains(
              "shtabium-provider-menu",
            );
            const menuWidth = providerMenu
              ? (trigger.closest(".popup")?.getBoundingClientRect().width ??
                  composer.width) / 4
              : rect.width;
            const menuLeft = rect.left;
            const footerTop = compact
              ? trigger
                  .closest(".overlay")
                  ?.querySelector(".view-navigation")
                  ?.getBoundingClientRect().top
              : undefined;
            const bottom = Math.min(
              view.innerHeight - 8,
              composer.bottom - 4,
              footerTop ? footerTop - 6 : Infinity,
            );
            const below = bottom - rect.bottom - 6;
            const above = rect.top - 14;
            const upward = compact && below < 170 && above > below;
            const height = Math.min(260, upward ? above : below);
            const top = upward
              ? rect.top - Math.min(menu.scrollHeight, height) - 6
              : rect.bottom + 6;
            menu.style.cssText = `position:fixed;left:${menuLeft}px;top:${top}px;width:${menuWidth}px;min-width:0;max-width:${menuWidth}px;max-height:${Math.max(0, compact ? height : bottom - top)}px;overflow-y:auto;z-index:2147483100;pointer-events:auto`;
            menu.classList.toggle(
              "has-scroll",
              menu.scrollHeight > menu.clientHeight,
            );
          };
          positionPicker = place;
          place();
          trigger.setAttribute("aria-expanded", "true");
          let closing = false;
          let dismissTimer: ReturnType<typeof setTimeout> | undefined;
          const finish = () => {
            clearTimeout(dismissTimer);
            menu.hidden = true;
            menu.inert = false;
            menu.classList.remove("is-dismissing");
            field.append(menu);
            if (closePicker === dismissPicker) closePicker = null;
          };
          const dismissPicker = (gently = false) => {
            positionPicker = null;
            trigger.setAttribute("aria-expanded", "false");
            if (
              gently &&
              !document.defaultView?.matchMedia(
                "(prefers-reduced-motion: reduce)",
              ).matches
            ) {
              if (closing) return;
              closing = true;
              if (menu.contains(activeElement())) trigger.focus();
              menu.inert = true;
              menu.classList.add("is-dismissing");
              dismissTimer = setTimeout(finish, 160);
            } else finish();
          };
          closePicker = dismissPicker;
          menu
            .querySelector<HTMLButtonElement>(
              '[aria-selected="true"]:not(:disabled)',
            )
            ?.focus();
        }
      },
      disabled || !options.length,
    );
    trigger.className = "picker-trigger";
    if (readText(name) === "Channel")
      bindAttribute(trigger, "aria-description", () => selected?.detail ?? "");
    trigger.setAttribute("role", "combobox");
    bindAttribute(trigger, "aria-label", () => ownedLabel(readText(name)));
    trigger.setAttribute("aria-haspopup", "listbox");
    trigger.setAttribute("aria-expanded", "false");
    trigger.setAttribute(
      "aria-controls",
      `choices-${readText(name).replaceAll(" ", "-")}`,
    );
    const selectedCopy = el("span");
    const selectedLabel = withText(
      el("span", () => selected?.label ?? t("message.unavailable")),
      () => selected?.label ?? t("message.unavailable"),
    );
    selectedCopy.append(selectedLabel);
    if (selected?.saving) {
      const pill = withText(
        el("span", selected.saving),
        () => selected?.saving,
      );
      pill.className = "savings-pill";
      selectedCopy.append(pill);
    }
    selectedCopy.className = "picker-selection";
    if (readText(name) === "Channel")
      selectedCopy.append(
        withText(
          el("small", selected?.selectedDetail ?? selected?.detail ?? ""),
          () => selected?.selectedDetail ?? selected?.detail ?? "",
        ),
      );
    trigger.append(selectedCopy, chevron());
    const menu = el("div");
    menu.className = "picker-menu";
    menu.id = trigger.getAttribute("aria-controls")!;
    menu.hidden = true;
    menu.setAttribute("role", "listbox");
    bindAttribute(menu, "aria-label", () => ownedLabel(readText(name)));
    const orderedOptions =
      readText(name) === "Model"
        ? [...options].sort((a, b) => {
            const rank = (id: string) => {
              const index = modelHistory.indexOf(id as ModelId);
              return index < 0 ? Infinity : index;
            };
            return rank(a.value) === rank(b.value)
              ? 0
              : rank(a.value) - rank(b.value);
          })
        : options;
    for (const option of orderedOptions) {
      const choice = button(
        "",
        () => {
          closePicker?.();
          trigger.focus();
          if (canChange && !canChange(option.value)) return;
          if (readText(name) !== "Language") {
            value = option.value;
            selected = option;
            bindText(selectedLabel, () => selected?.label);
            for (const item of Array.from(
              menu.querySelectorAll<HTMLElement>("[role=option]"),
            ))
              item.setAttribute(
                "aria-selected",
                String(item.dataset.value === value),
              );
          }
          if (readText(name) === "Model")
            rememberModel(option.value as ModelId);
          change(option.value);
          if (
            ["Provider", "Model", "Route", "Channel"].includes(
              readText(name) as string,
            )
          )
            rememberRoutingPreferences();
        },
        option.disabled,
      );
      choice.dataset.value = option.value;
      choice.setAttribute("role", "option");
      bindAttribute(choice, "aria-selected", () =>
        String(
          option.value ===
            (readText(name) === "Language" ? currentPreference() : value),
        ),
      );
      if (readText(name) === "Language" && option.value !== "system")
        choice.lang = option.value;
      const copy = el("span");
      const label = withText(el("strong", option.label), () => option.label);
      if (option.saving) {
        const pill = withText(el("span", option.saving), () => option.saving);
        pill.className = "savings-pill";
        label.append(pill);
      }
      copy.append(
        label,
        withText(el("small", option.detail), () => option.detail),
      );
      if (readText(name) === "Channel")
        bindAttribute(choice, "aria-description", () => option.detail);
      choice.append(copy);
      menu.append(choice);
    }
    field.onpointerdown = (e) => e.stopPropagation();
    menu.onpointerdown = (e) => e.stopPropagation();
    const pickerKeys = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !menu.hidden) {
        e.preventDefault();
        e.stopPropagation();
        closePicker?.();
        trigger.focus();
      } else if (["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) {
        e.preventDefault();
        if (menu.hidden) trigger.click();
        const choices = Array.from(
          menu.querySelectorAll<HTMLButtonElement>("button:not(:disabled)"),
        );
        const index = choices.indexOf(activeElement() as HTMLButtonElement);
        choices[
          e.key === "Home"
            ? 0
            : e.key === "End"
              ? choices.length - 1
              : (index + (e.key === "ArrowUp" ? -1 : 1) + choices.length) %
                choices.length
        ]?.focus();
      } else if (e.key === "Tab") {
        closePicker?.();
        if (compact && e.currentTarget === menu) {
          e.preventDefault();
          const overlay = trigger.closest(".overlay")!;
          const controls = Array.from(
            overlay.querySelectorAll<HTMLElement>(
              "button:not(:disabled),input:not(:disabled),[tabindex='0']",
            ),
          ).filter((node) => !node.closest("[hidden]"));
          const index = controls.indexOf(trigger);
          controls[
            (index + (e.shiftKey ? -1 : 1) + controls.length) % controls.length
          ]?.focus();
        }
      }
    };
    field.onkeydown = pickerKeys;
    menu.onkeydown = pickerKeys;
    field.append(caption, trigger, menu);
    return field;
  }
  function policy(): ChannelPolicy {
    return {
      primary: channel,
      fallback: "off",
      max_fallback_rates: null,
      expires_at: null,
    };
  }
  function byokSelectionReady() {
    const providers = byokCatalog(snapshot?.byok?.providers);
    const provider =
      providers.find((p) => p.id === byokProviderId) ??
      providers.find((p) => !byokBlockReason(p)) ??
      providers[0];
    const model =
      provider?.models.find((m) => m.id === byokModelId) ??
      provider?.models.find((m) => !byokBlockReason(provider!, m)) ??
      provider?.models[0];
    return !!provider && !!model && !byokBlockReason(provider, model);
  }
  function shtabiumDestination(): Destination {
    if (hostedMode()) {
      const choice = hostedChoice();
      return {
        route: "shtabium",
        model: null,
        policy: null,
        model_parameters: hostedParameters(),
        model_ref: choice
          ? { provider_id: "shtabium", model_id: choice.model.id }
          : undefined,
        hosted_selection: choice
          ? {
              accessId: choice.catalog.accessId,
              routeId: choice.route.id,
              catalogRevision: choice.catalog.catalogRevision,
            }
          : undefined,
      };
    }
    return {
      route: "shtabium",
      model: client.developmentMode ? model : null,
      policy: client.developmentMode ? policy() : null,
      reasoning_effort: client.developmentMode ? thinkingEffort() : undefined,
      model_parameters: client.developmentMode
        ? modelParameters()
        : hostedParameters(),
    };
  }
  function destination(): Destination {
    if (byokEnabled()) {
      const providers = byokCatalog(snapshot?.byok?.providers);
      const provider =
        providers.find((p) => p.id === byokProviderId) ??
        providers.find((p) => !byokBlockReason(p));
      const selected =
        provider?.models.find((m) => m.id === byokModelId) ??
        provider?.models.find((m) => !byokBlockReason(provider!, m));
      return {
        route: "byok",
        model: null,
        provider_id: provider?.id,
        model_ref:
          provider && selected
            ? { provider_id: provider.id, model_id: selected.id }
            : undefined,
        policy: null,
        reasoning_effort: undefined,
        model_parameters: {},
      };
    }
    if (client.developmentMode || !snapshot?.demo_mode)
      return shtabiumDestination();
    return {
      route: "development",
      model,
      policy: null,
      reasoning_effort: thinkingEffort(),
      model_parameters: modelParameters(),
    };
  }
  function displayAmount(
    value: NonNullable<Snapshot["usage"]["cost"]>,
    factor = 1,
    maximumFractionDigits = 9,
    compact = true,
  ) {
    const conversion =
      value.currency === "USD" && displayCurrency === "RUB"
        ? displayMultiplier
        : value.currency === "RUB" && displayCurrency === "USD"
          ? 1 / displayMultiplier
          : 1;
    const amount = Number(value.decimal) * factor * conversion;
    const currency =
      value.currency === "USD" || value.currency === "RUB"
        ? displayCurrency
        : value.currency;
    const formatted = compact
      ? formatMoneyAmount(amount, true)
      : amount.toLocaleString(currentLocale(), {
          maximumFractionDigits: Math.min(
            100,
            Math.max(maximumFractionDigits, value.scale),
          ),
        });
    return currency === "USD"
      ? `$${formatted}`
      : currency === "RUB"
        ? `${formatted} ${customCurrencySymbol}`
        : `${formatted} ${currency}`;
  }
  function money(m: Snapshot["usage"]["cost"]) {
    return m ? displayAmount(m) : t("message.unknown");
  }
  function developmentChannelSpend(current: Snapshot) {
    if (!client.developmentMode || current.metrics.chat_tokens === null)
      return current.usage.cost;
    const rates = current.catalog.find(
      (entry) => entry.model === model && entry.channel === channel,
    )?.rates;
    if (!rates) return current.usage.cost;
    // TEMPORARY FRONTEND TESTING: the mock has no input/output split, so use a
    // deterministic 60/40 estimate while keeping the selected channel price.
    const total = current.metrics.chat_tokens;
    const input = total * 0.6;
    const output = total * 0.4;
    const decimal = (
      (input * Number(rates.input.decimal) +
        output * Number(rates.output.decimal)) /
      rates.token_unit
    ).toFixed(6);
    return {
      decimal,
      currency: rates.input.currency,
      scale: 6,
      rounding: "half_even" as const,
    };
  }
  function missingRequests(count: number | null | undefined) {
    return count == null
      ? t("usage.requestsUnknown")
      : t("usage.requests", { count });
  }
  function recordedChatSpend(current: Snapshot | null) {
    const partial =
      !!current &&
      current.usage.cost === null &&
      (current.metrics.chat_unknown_cost_requests ?? 0) > 0 &&
      current.metrics.chat_known_cost != null;
    return {
      cost: partial ? current!.metrics.chat_known_cost! : current?.usage.cost,
      partial,
    };
  }
  /** The composer reads the same scoped telemetry as the overview, never chat_tokens. */
  function updateComposerStatus() {
    const launcher = launcherRoot.querySelector<HTMLButtonElement>(".launcher");
    if (!launcher) return;
    const preparing = preparingExternalMode();
    const active = externalMode() && !preparing;
    const routeFailure =
      preparing &&
      snapshot &&
      automaticRoute?.composer === snapshot.visible.composer_id
        ? automaticRoute?.failure
        : null;
    launcher.classList.toggle("is-shtabium-active", active);
    tooltip(launcher, () =>
      active
        ? t("message.shtabium.mode.is.on")
        : routeFailure
          ? errorText(routeFailure)
          : preparing
            ? t("message.preparing.shtabium.mode")
            : "Shtabium",
    );
    let pill = launcherRoot.querySelector<HTMLElement>(".shtabium-mode-label");
    if (!pill) {
      pill = el("span");
      pill.className = "shtabium-mode-label";
      pill.setAttribute("role", "button");
      pill.setAttribute("aria-expanded", "false");
      const ring = el("span");
      ring.className = "context-ring";
      ring.setAttribute("aria-hidden", "true");
      const details = el("span");
      details.className = "context-pill-details";
      const contextValue = el("span");
      contextValue.className = "context-pill-context";
      const spendValue = el("span");
      spendValue.className = "context-pill-spend";
      details.append(contextValue, spendValue);
      pill.append(ring, details);
      launcherRoot.append(pill);
    }
    pill.style.display = active || preparing ? "inline-flex" : "none";
    pill.setAttribute("aria-busy", String(preparing || freshTransition));
    const used = snapshot?.visible.context_tokens ?? null;
    const limit = snapshot?.visible.context_limit ?? null;
    const capacityKnown = used !== null && limit !== null && limit > 0;
    const fraction = capacityKnown
      ? Math.max(0, Math.min(1, used / limit))
      : null;
    pill.style.setProperty(
      "--bridge-context-progress",
      `${(fraction ?? 0) * 100}%`,
    );
    pill.dataset.contextLevel =
      fraction === null
        ? "unknown"
        : fraction >= 0.95
          ? "critical"
          : fraction >= 0.8
            ? "high"
            : "normal";
    const contextText = `${used === null ? "—" : compactNumber(used)} / ${limit && limit > 0 ? compactNumber(limit) : "—"}`;
    // Cost is already a conversation total, including inherited records. Never
    // recalculate it from the newly selected model/channel or cumulative tokens.
    const usage = snapshot?.usage;
    const { cost, partial } = recordedChatSpend(snapshot);
    const estimated =
      usage?.state === "estimated" ||
      usage?.authority === "direct_estimate" ||
      usage?.authority === "development_mock";
    let spendText = "—";
    if (cost && (partial || usage?.state !== "unavailable")) {
      const converted =
        cost.currency === "USD" && displayCurrency === "RUB"
          ? Number(cost.decimal) * displayMultiplier
          : cost.currency === "RUB" && displayCurrency === "USD"
            ? Number(cost.decimal) / displayMultiplier
            : Number(cost.decimal);
      const currency = ["USD", "RUB"].includes(cost.currency)
        ? displayCurrency
        : cost.currency;
      const amount = formatMoneyAmount(converted, true);
      const formatted =
        currency === "USD"
          ? `$${amount}`
          : currency === "RUB"
            ? `${amount} ${customCurrencySymbol}`
            : `${amount} ${currency}`;
      spendText = `${estimated ? "~" : ""}${formatted}${partial ? "+" : ""}`;
    } else if (usage?.state === "pending") spendText = t("message.pending");
    const scope = JSON.stringify([
      context,
      snapshot?.visible.thread_id,
      snapshot?.visible.composer_id,
    ]);
    const scopeChanged = pill.dataset.scope !== scope;
    if (scopeChanged || (!active && !preparing)) {
      for (const pinned of pinnedTooltips.values()) {
        if (pinned.trigger === pill) pinned.close();
      }
    }
    pill.dataset.scope = scope;
    pill.style.transition = scopeChanged ? "none" : "";
    for (const [selector, text] of [
      [".context-pill-context", contextText],
      [".context-pill-spend", spendText],
    ]) {
      const node = pill.querySelector<HTMLElement>(selector)!;
      if (scopeChanged) delete node.dataset.numberValue;
      animateNumber(node, text);
    }
    const contextDescription =
      used === null
        ? t("message.current.context.unavailable.until.codex.reports.it")
        : limit && limit > 0
          ? t("usage.contextKnown", {
              used: used.toLocaleString(currentLocale()),
              limit: limit.toLocaleString(currentLocale()),
              percent: Math.round((used / limit) * 100).toLocaleString(
                currentLocale(),
              ),
            })
          : t("usage.contextPartial", {
              used: used.toLocaleString(currentLocale()),
            });
    const spendDescription =
      usage?.state === "pending"
        ? t("usage.spendPending")
        : partial && cost
          ? t("usage.chatPartial", {
              p0: displayAmount(cost, 1, 9, false),
              p1: missingRequests(snapshot?.metrics.chat_unknown_cost_requests),
            })
          : cost && usage?.state !== "unavailable"
            ? `${estimated ? t("message.estimated.chat.spend") : t("message.chat.spend")}: ${displayAmount(cost, 1, 9, false)}${usage?.state === "reversed" ? t("message.reversed") : ""}`
            : t("message.chat.spend.unavailable");
    const tip = el("span");
    tip.className = "context-tooltip";
    const heading = el("span");
    heading.className = "context-tooltip-heading";
    const chatLabel = el("span");
    chatLabel.className = "context-tooltip-title";
    const brandIcon = el("span");
    brandIcon.innerHTML = logo;
    brandIcon.setAttribute("aria-hidden", "true");
    chatLabel.append(
      brandIcon,
      document.createTextNode(t("message.this.chat")),
    );
    const routeLabel = () =>
      routeFailure
        ? t("message.not.connected")
        : preparing
          ? t("message.connecting")
          : "Shtabium";
    const mode = withText(el("small", routeLabel), routeLabel);
    mode.className = "context-tooltip-mode";
    heading.append(chatLabel, mode);
    const contextSection = el("span");
    contextSection.className = "context-tooltip-section";
    const contextHeading = el("span");
    contextHeading.className = "context-tooltip-row";
    contextHeading.append(
      withText(
        el("small", () => t("message.context.window")),
        () => t("message.context.window"),
      ),
      withText(
        el("small", () =>
          fraction === null
            ? t("message.unknown")
            : t("message.p0.used", { p0: Math.round(fraction * 100) }),
        ),
        () =>
          fraction === null
            ? t("message.unknown")
            : t("message.p0.used", { p0: Math.round(fraction * 100) }),
      ),
    );
    const contextValue = withText(el("strong", contextText), () => contextText);
    const contextMeter = el("span");
    contextMeter.className = "context-tooltip-meter";
    contextMeter.dataset.level = pill.dataset.contextLevel;
    contextMeter.style.setProperty(
      "--context-progress",
      `${(fraction ?? 0) * 100}%`,
    );
    contextMeter.setAttribute("aria-hidden", "true");
    contextSection.append(
      contextHeading,
      contextValue,
      contextMeter,
      withText(el("small", contextDescription), () => contextDescription),
    );
    const spendSection = el("span");
    spendSection.className = "context-tooltip-section";
    const spendHeading = el("span");
    spendHeading.className = "context-tooltip-row";
    const spendState =
      usage?.state === "pending"
        ? t("message.pending")
        : partial
          ? t("message.partial.estimate")
          : cost
            ? estimated
              ? t("message.estimate")
              : t("message.recorded")
            : t("message.unavailable");
    const spendBadge = withText(el("small", spendState), () => spendState);
    spendBadge.className = "context-tooltip-state";
    spendBadge.dataset.state = partial
      ? "partial"
      : (usage?.state ?? "unavailable");
    spendHeading.append(
      withText(
        el("small", () => t("message.chat.spend")),
        () => t("message.chat.spend"),
      ),
      spendBadge,
    );
    spendSection.append(
      spendHeading,
      withText(el("strong", spendText), () => spendText),
      withText(el("small", spendDescription), () => spendDescription),
    );
    tip.append(heading, contextSection, spendSection);
    const notes = el("span");
    notes.className = "context-tooltip-notes";
    if (snapshot?.metrics.inherited)
      notes.append(
        withText(
          el("small", () => t("message.includes.inherited.fork.history")),
          () => t("message.includes.inherited.fork.history"),
        ),
      );
    if (
      cost &&
      cost.currency !== displayCurrency &&
      ["USD", "RUB"].includes(cost.currency)
    )
      notes.append(
        withText(
          el("small", () =>
            t("usage.displayConversion", {
              p0: displayMultiplier,
              p1: customCurrencySymbol,
            }),
          ),
          () =>
            t("usage.displayConversion", {
              p0: displayMultiplier,
              p1: customCurrencySymbol,
            }),
        ),
      );
    if (client.developmentMode && developmentLabels)
      notes.append(
        withText(
          el("small", () => t("message.synthetic.preview")),
          () => t("message.synthetic.preview"),
        ),
      );
    if (notes.childElementCount) tip.append(notes);
    bindAttribute(pill, "aria-label", () =>
      t("message.current.chat.context.and.spend"),
    );
    tooltip(pill, tip, true);
  }
  function channelDetail(id: "cheaper" | "balanced" | "reliable") {
    const pricing =
      id === "cheaper"
        ? t("message.85.off.official.pricing")
        : id === "balanced"
          ? t("message.50.off.official.pricing")
          : t("message.official.pricing");
    return pricing + " · " + channelDescription(id);
  }
  function channelDescription(id: "cheaper" | "balanced" | "reliable") {
    return id === "cheaper"
      ? t("message.lowest.cost.availability.varies")
      : id === "balanced"
        ? t("message.cost.and.reliability.in.balance")
        : t("message.reliability.first");
  }
  function channelSelectedDetail(id: "cheaper" | "balanced" | "reliable") {
    return id === "cheaper"
      ? "-85%"
      : id === "balanced"
        ? "-50%"
        : t("message.official");
  }
  function transitionView(
    after: () => void,
    pane?: { selector: string; direction: number },
  ) {
    const previousPopup = root.querySelector<HTMLElement>(".popup");
    const expandedOverlay = root.querySelector<HTMLElement>(
      ".overlay.support-fullscreen,.overlay.settings-fullscreen,.overlay.checkout-expand-mode",
    );
    // Capture the currently displayed frame before cancelling a rapid prior
    // navigation. Never queue a destination behind a collapse timer.
    const previousFrame = previousPopup?.getBoundingClientRect();
    viewContentMotion?.cancel();
    viewContentMotion = undefined;
    finishViewTransition?.();
    if (!previousPopup || disposed || !opened) {
      after();
      return;
    }
    let popup = previousPopup;
    let originalTransition = popup.style.getPropertyValue("transition");
    let originalTransitionPriority =
      popup.style.getPropertyPriority("transition");
    popup.style.setProperty("transition", "none", "important");
    supportFullscreen = false;
    settingsFullscreen = false;
    checkoutFullscreen = false;
    expandedOverlay?.classList.remove(
      "support-fullscreen",
      "settings-fullscreen",
      "checkout-expand-mode",
    );
    if (notificationsOpen || finishNotificationsTransition) {
      notificationsOpen = false;
      selectedNotification = null;
      // Utility navigation owns the height transition; do not start a second
      // pane/height animation underneath the destination overlay.
      render(false);
      popup = root.querySelector<HTMLElement>(".popup")!;
      originalTransition = popup.style.getPropertyValue("transition");
      originalTransitionPriority =
        popup.style.getPropertyPriority("transition");
      popup.style.setProperty("transition", "none", "important");
    }
    positionPopup();
    after();
    positionPopup();
    const targetHeight = popup.getBoundingClientRect().height;
    const targetInlineHeight = popup.style.getPropertyValue("height");
    const targetHeightPriority = popup.style.getPropertyPriority("height");
    const animateTop = popupEntry === "navigation";
    const targetTop = popup.style.getPropertyValue("top");
    const finish = () => {
      popup.style.setProperty("transition", "none", "important");
      popup.style.setProperty(
        "height",
        targetInlineHeight,
        targetHeightPriority,
      );
      if (finishViewTransition === finish) finishViewTransition = null;
      positionPopup();
      popup.getBoundingClientRect();
      popup.style.setProperty(
        "transition",
        originalTransition,
        originalTransitionPriority,
      );
    };
    const reduced = document.defaultView?.matchMedia?.(
      "(prefers-reduced-motion: reduce)",
    ).matches;
    const sizeChanged =
      previousFrame &&
      (Math.abs(previousFrame.height - targetHeight) > 0.5 ||
        (animateTop &&
          Math.abs(previousFrame.top - Number.parseFloat(targetTop)) > 0.5));
    if (reduced || !previousFrame?.height || !targetHeight || !sizeChanged) {
      finish();
    } else {
      popup.style.setProperty(
        "height",
        `${previousFrame.height}px`,
        "important",
      );
      if (animateTop) popup.style.setProperty("top", `${previousFrame.top}px`);
      popup.getBoundingClientRect();
      const sizeTransition = "240ms cubic-bezier(.22,1,.36,1)";
      popup.style.setProperty(
        "transition",
        `height ${sizeTransition}, ${animateTop ? `top ${sizeTransition}, ` : ""}border-radius 240ms ease`,
        "important",
      );
      popup.style.setProperty("height", `${targetHeight}px`, "important");
      if (animateTop) popup.style.setProperty("top", targetTop);
      popup.getBoundingClientRect();
      finishViewTransition = finish;
      const animations = popup.getAnimations?.() ?? [];
      if (!animations.length) finish();
      else
        void Promise.allSettled(
          animations.map((animation) => animation.finished),
        ).then(() => {
          if (finishViewTransition === finish) finish();
        });
    }
    if (reduced) return;
    // Reveal content while the container shrinks, keeping the persistent
    // navigation outside this small fade/translation.
    viewContentMotion = pane
      ? popup.querySelector<HTMLElement>(pane.selector)?.animate?.(
          [
            { opacity: 0, transform: `translateX(${pane.direction * 12}px)` },
            { opacity: 1, transform: "translateX(0)" },
          ],
          { duration: 190, easing: "cubic-bezier(.22,1,.36,1)" },
        )
      : (
          popup.querySelector<HTMLElement>(".overlay .dialog") ??
          popup.querySelector<HTMLElement>(".menu-body")
        )?.animate?.(
          [
            { opacity: 0, transform: "translateY(3px)" },
            { opacity: 1, transform: "translateY(0)" },
          ],
          { duration: 180, easing: "cubic-bezier(.22,1,.36,1)" },
        );
    // Rapid navigation intentionally cancels the prior slide.
    if (viewContentMotion)
      void viewContentMotion.finished.catch(() => undefined);
  }
  function intrinsicScrollHeight(scrollTarget: HTMLElement) {
    const style = document.defaultView!.getComputedStyle(scrollTarget);
    const children = Array.from(scrollTarget.children).filter((child) => {
      const childStyle = document.defaultView!.getComputedStyle(child);
      return (
        childStyle.display !== "none" &&
        childStyle.position !== "absolute" &&
        childStyle.position !== "fixed"
      );
    });
    const childHeight = children.reduce((sum, child) => {
      const childStyle = document.defaultView!.getComputedStyle(child);
      return (
        sum +
        child.getBoundingClientRect().height +
        (Number.parseFloat(childStyle.marginTop) || 0) +
        (Number.parseFloat(childStyle.marginBottom) || 0)
      );
    }, 0);
    const gap =
      style.display.includes("flex") || style.display.includes("grid")
        ? Number.parseFloat(style.rowGap || style.gap) || 0
        : 0;
    // Grid cells share rows; summing them overestimates the content height.
    const gridHeight =
      style.display.includes("grid") && children.length
        ? Math.max(
            ...children.map((child) => {
              const rect = child.getBoundingClientRect();
              const childStyle = document.defaultView!.getComputedStyle(child);
              return (
                rect.bottom + (Number.parseFloat(childStyle.marginBottom) || 0)
              );
            }),
          ) -
          Math.min(
            ...children.map((child) => {
              const rect = child.getBoundingClientRect();
              const childStyle = document.defaultView!.getComputedStyle(child);
              return rect.top - (Number.parseFloat(childStyle.marginTop) || 0);
            }),
          )
        : null;
    const intrinsic =
      (gridHeight ?? childHeight + gap * Math.max(0, children.length - 1)) +
      (Number.parseFloat(style.paddingTop) || 0) +
      (Number.parseFloat(style.paddingBottom) || 0);
    // scrollHeight is at least clientHeight, even when the content is shorter.
    // Feeding that stretched viewport back into hug sizing adds the rounding
    // allowance again on every dropdown/text mutation. Only real overflow is
    // independent evidence that the child sum under-reports content.
    return Math.max(
      intrinsic,
      scrollTarget.scrollHeight > scrollTarget.clientHeight + 1
        ? scrollTarget.scrollHeight
        : 0,
    );
  }
  function measureExpandedHeight(
    overlay: HTMLElement,
    scrollTarget: HTMLElement,
    fallbackChrome: number,
  ) {
    const owner = scrollTarget.classList.contains("dialog")
      ? scrollTarget
      : (scrollTarget.closest<HTMLElement>(".dialog") ?? scrollTarget);
    let height = intrinsicScrollHeight(scrollTarget);
    if (owner !== scrollTarget) {
      const ownerStyle = document.defaultView!.getComputedStyle(owner);
      const gap = Number.parseFloat(ownerStyle.rowGap || ownerStyle.gap) || 0;
      const fixedChildren = Array.from(owner.children)
        .filter((child) => child !== scrollTarget)
        .reduce(
          (sum, child) =>
            sum + (child as HTMLElement).getBoundingClientRect().height,
          0,
        );
      height += fixedChildren + gap * Math.max(0, owner.children.length - 1);
      height +=
        (Number.parseFloat(ownerStyle.paddingTop) || 0) +
        (Number.parseFloat(ownerStyle.paddingBottom) || 0);
    }
    const navigation = overlay.querySelector<HTMLElement>(".view-navigation");
    if (navigation) {
      const navigationStyle =
        document.defaultView!.getComputedStyle(navigation);
      height += navigation.getBoundingClientRect().height;
      height +=
        (Number.parseFloat(navigationStyle.marginTop) || 0) +
        (Number.parseFloat(navigationStyle.marginBottom) || 0);
    } else height += fallbackChrome;
    const overlayStyle = document.defaultView!.getComputedStyle(overlay);
    const overlayGap =
      Number.parseFloat(overlayStyle.rowGap || overlayStyle.gap) || 0;
    height +=
      (Number.parseFloat(overlayStyle.paddingTop) || 0) +
      (Number.parseFloat(overlayStyle.paddingBottom) || 0) +
      overlayGap * Math.max(0, overlay.children.length - 1);
    // Browser layout rounds flex tracks independently; keep a tiny safety
    // allowance so an exactly fitting scroll area does not expose a 1px bar.
    return Math.ceil(height + 2);
  }
  function observeExpandable(
    buttonNode: HTMLButtonElement,
    overlay: HTMLElement | null,
    scrollTarget: HTMLElement,
    isExpanded: () => boolean,
    collapse: () => void,
  ) {
    if (!overlay) return;
    const preferenceId = `${byokEnabled() ? "byok" : "shtabium"}:${overlay.dataset.view ?? "view"}`;
    let restoring = false;
    let predictedExpandedFit = false;
    let restorePending = expandedViews[preferenceId] === true;
    const rememberExpansion = () => {
      scrollTarget.classList.toggle(
        "expanded-scroll-fit",
        isExpanded() && predictedExpandedFit,
      );
      if (restoring) return;
      restorePending = false;
      expandedViews[preferenceId] = isExpanded();
      try {
        document.defaultView?.localStorage.setItem(
          expansionKey,
          JSON.stringify(expandedViews),
        );
      } catch {
        /* Optional view preference. */
      }
    };
    const finishNavigation = () => finishViewTransition?.();
    buttonNode.addEventListener("click", finishNavigation, true);
    buttonNode.addEventListener("click", rememberExpansion);
    let expandedMeasurementFrozen = false;
    const popup = overlay.closest<HTMLElement>(".popup");
    const syncExpandedScrollbar = () => {
      const animating =
        !!finishViewTransition ||
        popup
          ?.getAnimations?.()
          .some((animation) => animation.playState === "running");
      const fits = animating
        ? predictedExpandedFit
        : scrollTarget.scrollHeight - scrollTarget.clientHeight <= 4;
      scrollTarget.classList.toggle(
        "expanded-scroll-fit",
        isExpanded() && fits,
      );
    };
    const update = (forced = false) => {
      // Resizing the popup changes the flex track around the scroll area. Do
      // not feed that presentation resize back into the intrinsic hug size;
      // content mutations still call this with `forced` below.
      if (isExpanded() && expandedMeasurementFrozen && !forced) return;
      const mainHeight =
        Number.parseFloat(overlay.dataset.mainHeight ?? "480") || 480;
      const measuredHeight = measureExpandedHeight(overlay, scrollTarget, 0);
      const contentHeight = intrinsicScrollHeight(scrollTarget);
      const fixedChrome = Math.max(0, measuredHeight - contentHeight);
      const bounds = popupHeightBounds();
      const compactContentHeight = Math.max(
        0,
        Math.min(mainHeight, bounds.compactHeight) - fixedChrome,
      );
      const needsExpansion = contentHeight > compactContentHeight + 1;
      const expandedHeight = Math.min(
        Math.max(mainHeight, measuredHeight),
        bounds.expandedHeight,
      );
      predictedExpandedFit =
        contentHeight <= Math.max(0, expandedHeight - fixedChrome) + 4;
      scrollTarget.classList.toggle(
        "expanded-scroll-fit",
        isExpanded() && predictedExpandedFit,
      );
      buttonNode.classList.toggle("is-unavailable", !needsExpansion);
      buttonNode.setAttribute("aria-hidden", String(!needsExpansion));
      buttonNode.tabIndex = needsExpansion ? 0 : -1;
      if (needsExpansion) {
        overlay.dataset.expandedContentHeight = String(measuredHeight);
        if (restorePending && !isExpanded()) {
          restorePending = false;
          restoring = true;
          buttonNode.click();
          restoring = false;
        }
        expandedMeasurementFrozen = isExpanded();
      } else {
        delete overlay.dataset.expandedContentHeight;
        expandedMeasurementFrozen = false;
        if (isExpanded()) collapse();
      }
      positionPopup();
      if (isExpanded()) {
        document.defaultView?.requestAnimationFrame(syncExpandedScrollbar);
        document.defaultView?.setTimeout(syncExpandedScrollbar, 460);
      } else scrollTarget.classList.remove("expanded-scroll-fit");
    };
    const resize = document.defaultView?.ResizeObserver
      ? new document.defaultView.ResizeObserver(() => {
          if (!isExpanded()) update();
          else syncExpandedScrollbar();
        })
      : null;
    resize?.observe(scrollTarget);
    const onMutation = () => update(true);
    const mutations = new document.defaultView!.MutationObserver(onMutation);
    mutations.observe(scrollTarget, {
      childList: true,
      subtree: true,
      characterData: true,
      attributes: true,
      attributeFilter: ["open"],
    });
    const refreshGeometry = () => update(true);
    document.defaultView?.addEventListener("resize", refreshGeometry);
    document.defaultView?.visualViewport?.addEventListener(
      "resize",
      refreshGeometry,
    );
    popup?.addEventListener("transitionend", syncExpandedScrollbar);
    // Resolve remembered geometry before transitionView measures its destination.
    // A deferred first update produces two independent height transitions.
    update();
    const frame = document.defaultView?.requestAnimationFrame(
      syncExpandedScrollbar,
    );
    const cleanup = () => {
      buttonNode.removeEventListener("click", finishNavigation, true);
      buttonNode.removeEventListener("click", rememberExpansion);
      resize?.disconnect();
      mutations.disconnect();
      document.defaultView?.removeEventListener("resize", refreshGeometry);
      document.defaultView?.visualViewport?.removeEventListener(
        "resize",
        refreshGeometry,
      );
      popup?.removeEventListener("transitionend", syncExpandedScrollbar);
      scrollTarget.classList.remove("expanded-scroll-fit");
      if (frame != null) document.defaultView?.cancelAnimationFrame(frame);
      expansionCleanups.delete(cleanup);
    };
    expansionCleanups.add(cleanup);
  }
  function close() {
    transitionView(() => closeDialog(false));
  }
  function closeDialog(preserveNavigation: boolean) {
    closePicker?.();
    refreshModelsView = undefined;
    cleanupTooltips();
    for (const cleanup of [...expansionCleanups]) cleanup();
    supportFullscreen = false;
    settingsFullscreen = false;
    const navigationState = preserveNavigation ? null : captureNavigation();
    dialog?.remove();
    const popup = root.querySelector<HTMLElement>(".popup");
    popup?.removeAttribute("data-secondary-view");
    for (const property of [
      "height",
      "--bridge-main-height",
      "--bridge-expanded-height",
    ])
      popup?.style.removeProperty(property);
    dialog = null;
    if (!preserveNavigation) {
      utilityView = null;
      syncUtilityNavigation();
    }
    const footer = root.querySelector(".panel-footer");
    if (footer && utilities) footer.prepend(utilities);
    root.querySelectorAll<HTMLElement>(".popup > [inert]").forEach((n) => {
      n.inert = false;
    });
    if (!preserveNavigation) returnFocus?.focus();
    returnFocus = null;
    if (navigationState) animateNavigation(navigationState);
  }
  function modal(title: string, compact = false) {
    closePicker?.();
    // A late async reply must respect the user dismissing the popup.
    if (!opened) return el("div");
    const opener = activeElement();
    const navigationState = captureNavigation();
    const popup = root.querySelector<HTMLElement>(".popup");
    let mainHeight = dialog?.dataset.mainHeight;
    if (!mainHeight && popup) {
      const notice = popup.querySelector<HTMLElement>(".status");
      const hidden = notice?.hidden;
      if (notice) notice.hidden = true;
      const height = popup.style.getPropertyValue("height");
      const priority = popup.style.getPropertyPriority("height");
      popup.style.removeProperty("height");
      mainHeight = String(popup.getBoundingClientRect().height);
      if (height) popup.style.setProperty("height", height, priority);
      if (notice) notice.hidden = hidden ?? false;
    }
    mainHeight ??= "0";
    closeDialog(true);
    returnFocus = opener ?? (document.activeElement as HTMLElement | null);
    const overlay = el("div");
    overlay.className = "overlay";
    if (title === "Top up") overlay.classList.add("checkout-panel-mode");
    overlay.dataset.mainHeight = mainHeight;
    overlay.dataset.view = title;
    popup?.setAttribute("data-secondary-view", title);
    popup?.style.setProperty("--bridge-main-height", `${mainHeight}px`);
    const box = el("div");
    box.className = "dialog";
    overlay.setAttribute("role", "dialog");
    overlay.setAttribute("aria-modal", "true");
    bindAttribute(overlay, "aria-label", () => ownedLabel(title));
    bindAttribute(box, "aria-label", () => ownedLabel(title));
    const h = el("h2");
    h.className = "dialog-title";
    const back = button("", close);
    back.className = "dialog-back";
    bindAttribute(back, "aria-label", () => t("message.back.to.shtabium"));
    back.innerHTML =
      '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="M19 12H5m6-6-6 6 6 6" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>';
    if (
      ![
        t("message.settings"),
        t("message.top.up"),
        t("message.support"),
        t("message.how.can.we.help"),
        t("message.invite.earn"),
        t("message.models"),
      ]
        .map(ownedLabel)
        .includes(ownedLabel(title))
    )
      h.append(back);
    h.append(withText(el("span", ownedLabel(title)), () => ownedLabel(title)));
    h.tabIndex = -1;
    box.append(h);
    if (
      client.developmentMode &&
      developmentLabels &&
      title !== "Invite & Earn"
    ) {
      const badge = withText(
        el("span", () => t("message.development.preview")),
        () => t("message.development.preview"),
      );
      badge.className = "badge";
      h.append(badge);
    }
    overlay.append(box);
    utilityView =
      title === "How can we help?" || title === "Support" ? "Support" : title;
    const navigation = el("div");
    navigation.className = "view-navigation";
    navigation.append(utilityNavigation());
    if (!compact) overlay.append(navigation);
    syncUtilityNavigation();
    (root.querySelector(".popup") ?? root).append(overlay);
    root
      .querySelectorAll<HTMLElement>(".popup > :not(.overlay)")
      .forEach((n) => {
        n.inert = true;
      });
    dialog = overlay;
    animateNavigation(navigationState);
    overlay.onkeydown = (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        close();
        e.stopPropagation();
      }
      if (e.key === "Tab") {
        const nodes = Array.from(
          overlay.querySelectorAll<HTMLElement>(
            'button:not(:disabled),select,textarea,input,summary,[tabindex="0"]',
          ),
        ).filter(
          (node) =>
            node.getClientRects().length > 0 &&
            node.getAttribute("aria-hidden") !== "true",
        );
        if (!nodes.length) {
          e.preventDefault();
          h.focus();
          return;
        }
        const first = nodes[0],
          last = nodes.at(-1)!;
        if (
          e.shiftKey &&
          (activeElement() === first || activeElement() === h)
        ) {
          e.preventDefault();
          last.focus();
        } else if (
          !e.shiftKey &&
          (activeElement() === last || activeElement() === h)
        ) {
          e.preventDefault();
          first.focus();
        }
      }
    };
    h.focus();
    return box;
  }
  type PendingSwitch = {
    operation: string;
    retryUntil: number;
    target: Destination;
    composer?: string;
  };
  type OperationSource = {
    scope: string;
    savedChatScope: string | null;
    routingScope: string;
    thread: string | null;
  };
  let pendingCommand: Command | null = null;
  let pendingSwitch: PendingSwitch | null = null;
  let pendingSource: OperationSource | null = null;
  const forkTargets = new Map<string, Destination>();
  let pendingComposer: string | null = null;
  let pendingNavigation = 0;
  let pendingAbandonDeadline: number | undefined;
  let pendingAutomatic: AutomaticRoute | undefined;
  const deferredOperations = new Map<
    string,
    {
      operation: string;
      command: Command | null;
      composer: string | null;
      abandonDeadline?: number;
      automatic?: AutomaticRoute;
      source: OperationSource | null;
      manual: PendingSwitch | null;
    }
  >();
  const rendererScope = (value: Snapshot) => [
    value.context.installation_id,
    value.context.host_id,
    value.context.process_generation,
    value.context.target_id ?? null,
    value.context.renderer_generation ?? null,
  ];
  const operationScope = (value: Snapshot) =>
    JSON.stringify([
      ...rendererScope(value),
      value.context.session_id,
      value.context.thread_id,
      value.visible.thread_id,
      value.visible.composer_id,
    ]);
  // A saved chat can reopen with a different Bridge session and composer.
  const savedChatScope = (value: Snapshot) =>
    value.visible.thread_id
      ? JSON.stringify([...rendererScope(value), value.visible.thread_id])
      : null;
  function deferPendingOperation(previousScope: string | null) {
    const manual = pendingSwitch?.operation === pending ? pendingSwitch : null;
    const deferredScope =
      (manual && pendingSource?.savedChatScope) ||
      pendingSource?.scope ||
      previousScope;
    if (pending && deferredScope) {
      deferredOperations.set(deferredScope, {
        operation: pending,
        command: pendingCommand,
        composer: pendingComposer,
        abandonDeadline: pendingAbandonDeadline,
        automatic: pendingAutomatic,
        source: pendingSource,
        manual,
      });
    }
    pending = null;
    pendingCommand = null;
    pendingSwitch = null;
    pendingSource = null;
    pendingComposer = null;
    pendingAbandonDeadline = undefined;
    pendingAutomatic = undefined;
    latest = null;
    if (reconciliationTimer) clearTimeout(reconciliationTimer);
    reconciliationTimer = null;
  }
  function syncOperationScope(value: Snapshot) {
    const nextScope = operationScope(value);
    const nextSavedChat = savedChatScope(value);
    if (snapshot) {
      const previousScope = operationScope(snapshot);
      const manual =
        pendingSwitch?.operation === pending ? pendingSwitch : null;
      const independentChat =
        !!manual &&
        !!pendingSource &&
        (pendingSource.thread
          ? nextSavedChat !== pendingSource.savedChatScope &&
            !!(value.visible.thread_id || value.visible.composer_id)
          : pendingCommand?.command === "route_prepare" &&
            !!value.visible.thread_id);
      if (previousScope === nextScope && !independentChat) return;
      ++navigationVersion;
      if (dialog) closeDialog(false);
      // A replacement draft can still belong to the original action.
      if (manual && !independentChat) return;
      deferPendingOperation(previousScope);
    }
    const resumedScope =
      nextSavedChat && deferredOperations.has(nextSavedChat)
        ? nextSavedChat
        : nextScope;
    const resumed = deferredOperations.get(resumedScope);
    if (resumed) {
      deferredOperations.delete(resumedScope);
      pending = resumed.operation;
      pendingCommand = resumed.command;
      pendingSwitch = resumed.manual;
      pendingSource = resumed.source;
      pendingComposer = resumed.composer;
      pendingAbandonDeadline = resumed.abandonDeadline;
      pendingAutomatic = resumed.automatic;
      pendingNavigation = navigationVersion;
      reconciliationAttempts = 0;
      scheduleReconciliation();
    }
  }
  let reconciliationTimer: ReturnType<typeof setTimeout> | null = null;
  let reconciliationAttempts = 0;
  const requiresSwitchReview = () =>
    !!pending &&
    latest?.operation_id === pending &&
    latest.error?.code === "OPERATION_INDETERMINATE" &&
    latest.error.recovery.includes("review_conflict");
  const switchNeedsManualCheck = () =>
    requiresSwitchReview() ||
    (!!pending &&
      reconciliationAttempts >=
        (pendingCommand &&
        ["fork_prepare", "fork_commit"].includes(pendingCommand.command)
          ? 12
          : 5) &&
      !!pendingCommand &&
      [
        "route_prepare",
        "route_commit",
        "return_native",
        "fork_prepare",
        "fork_commit",
      ].includes(pendingCommand.command));
  const switchReviewMessage = () => {
    if (!requiresSwitchReview())
      return t("message.the.outcome.could.not.be.confirmed");
    return latest?.error?.recovery.includes("retry_read")
      ? t("errors.switchReceipt")
      : t("errors.switchPermissions");
  };
  let lifecyclePending = false;
  let logoutRequest: MutationEnvelope | null = null;
  let lifecycleEpoch = 0;
  function scheduleReconciliation() {
    if (!pending || disposed || reconciliationTimer || switchNeedsManualCheck())
      return;
    reconciliationTimer = setTimeout(() => {
      reconciliationTimer = null;
      if (!pending || disposed) return;
      if (busy || freshTransition || routeTransition) {
        scheduleReconciliation();
        return;
      }
      void reconcile();
    }, [150, 400, 800, 1500, 3000, 5000, 10000][Math.min(reconciliationAttempts, 6)]);
  }
  const unsettled = (result: OperationResult) =>
    [
      "preparing",
      "indeterminate",
      "applying",
      "verifying",
      "waiting_for_boundary",
    ].includes(result.state) && !result.preview;
  function flushNavigation() {
    if (!navigationPending || busy || freshTransition || routeTransition)
      return;
    navigationPending = false;
    const next = navigationContext;
    navigationContext = undefined;
    void refresh(next);
  }
  async function invokeLifecycle(
    command: "bridge_hide" | "bridge_quit" | "auth_sign_out",
  ) {
    if (disposed) return;
    lifecyclePending = true;
    lifecycleEpoch++;
    if (reconciliationTimer) {
      clearTimeout(reconciliationTimer);
      reconciliationTimer = null;
    }
    const captured = structuredClone(context);
    const freshLogout = command === "auth_sign_out" && !logoutRequest;
    try {
      // Lifecycle actions are independent of an unresolved chat switch.
      const request: MutationEnvelope = {
        api_version: 1,
        operation_id: `ui-${crypto.randomUUID()}`,
        context: captured,
        expected_revision: snapshot?.revision ?? 0,
        command: { command },
      };
      if (command === "auth_sign_out") {
        if (logoutRequest) {
          request.context = logoutRequest.context;
          request.command = {
            command: "operation_get",
            payload: { operation_id: logoutRequest.operation_id },
          };
        } else logoutRequest = request;
      }
      let timeout: ReturnType<typeof setTimeout> | undefined;
      const response = client.invoke(request);
      if (command === "auth_sign_out") {
        void response.then(
          (late) => {
            if (
              !disposed &&
              late.state === "committed" &&
              late.operation_id === logoutRequest?.operation_id
            )
              dispose();
          },
          () => {},
        );
      }
      const result = await (command === "auth_sign_out"
        ? Promise.race([
            response,
            new Promise<OperationResult>((_, reject) => {
              timeout = setTimeout(
                () =>
                  reject(Error(t("message.sign.out.confirmation.timed.out"))),
                8000,
              );
            }),
          ]).finally(() => {
            if (timeout) clearTimeout(timeout);
          })
        : response);
      if (command === "auth_sign_out" && result.state === "failed")
        logoutRequest = null;
      if (result.state === "committed") {
        if (command === "auth_sign_out") {
          clearSupportHistory(client, document);
          dispose();
        } else dismiss(false);
      } else if (result.error) {
        latest = result;
        notice = errorText(result.error);
        opened = true;
        closeContextMenu();
        render();
      }
      if (
        command === "auth_sign_out" &&
        result.state !== "committed" &&
        !result.error
      ) {
        notice = t(
          "message.sign.out.is.still.being.confirmed.check.its.status.before.trying.another.actio",
        );
        opened = true;
        render();
      }
    } catch (error) {
      if (freshLogout && /Invalid or unsupported request/.test(String(error)))
        logoutRequest = null;
      notice =
        command === "auth_sign_out"
          ? t("account.signoutUnknown")
          : t(
              "message.could.not.reach.bridge.you.can.still.quit.from.the.system.tray",
            );
      opened = true;
      closeContextMenu();
      render();
    } finally {
      lifecyclePending = false;
    }
  }
  async function invoke(
    command: Command,
    preserveSurface = false,
    automatic?: AutomaticRoute,
  ): Promise<OperationResult | null> {
    if (busy || disposed || (pending && command.command !== "operation_get"))
      return null;
    preservingSurface = preserveSurface;
    ++refreshSequence;
    busy = true;
    const lookup = command.command === "operation_get";
    const wasBlocked = switchNeedsManualCheck();
    const preferencesOnly =
      command.command === "reasoning_set" || applyingFreshPreferences;
    if (preferencesOnly) reasoningRow?.setAttribute("aria-busy", "true");
    else if (!lookup && !preserveSurface) render();
    let id = `ui-${crypto.randomUUID()}`;
    const requestLifecycleEpoch = lifecycleEpoch;
    if (lookup) reconciliationAttempts++;
    else reconciliationAttempts = 0;
    let operation = lookup ? command.payload.operation_id : id;
    if (preserveSurface) activeSurfaceOperation = operation;
    const originalCommand = lookup ? pendingCommand : command;
    const automaticAttempt = lookup ? pendingAutomatic : automatic;
    const abandonDeadline = lookup
      ? pendingAbandonDeadline
      : routeTransition &&
          ["route_prepare", "route_commit", "return_native"].includes(
            command.command,
          )
        ? Math.floor(Date.now() / 1000) + 3600
        : undefined;
    const navigation = lookup ? pendingNavigation : navigationVersion;
    const captured = structuredClone(context);
    const source = lookup
      ? pendingSource
      : snapshot && {
          scope: operationScope(snapshot),
          savedChatScope: savedChatScope(snapshot),
          routingScope: routingPreferenceScope,
          thread: snapshot.visible.thread_id,
        };
    const selectedThread = source?.thread ?? undefined;
    const composer = lookup
      ? pendingComposer
      : (snapshot?.visible.composer_id ?? null);
    const sameVisibleSelection = (value: Snapshot) =>
      sameContext(value.context, captured) &&
      (value.visible.thread_id ?? undefined) === selectedThread &&
      (selectedThread !== undefined ||
        value.visible.composer_id === composer) &&
      (!navigationContext || sameContext(navigationContext, captured));
    let requestRevision = snapshot?.revision ?? 0;
    let byokCatalogChanged = false;
    const send = (next: Command) =>
      client.invoke({
        api_version: 1,
        operation_id: next === command ? id : `ui-${crypto.randomUUID()}`,
        context: captured,
        expected_visible_thread: selectedThread,
        expected_visible_composer:
          selectedThread === undefined && !lookup
            ? (composer ?? undefined)
            : undefined,
        expected_revision: requestRevision,
        command: next,
      });
    try {
      let result: OperationResult | null = null;
      try {
        result = await send(command);
      } catch {
        /* Read the original operation below. */
      }
      if (
        !lookup &&
        result?.state === "failed" &&
        result.error?.code === "REVISION_CONFLICT" &&
        result.operation_id === operation &&
        result.snapshot &&
        sameContext(result.context, captured) &&
        sameContext(result.snapshot.context, captured) &&
        (command.command === "return_native"
          ? sameVisibleSelection(result.snapshot)
          : navigation === navigationVersion)
      ) {
        // The helper proved the first mutation never started. One new operation
        // may use the refreshed revision; uncertain writes are never repeated.
        requestRevision = result.snapshot.revision;
        id = `ui-${crypto.randomUUID()}`;
        operation = id;
        if (preserveSurface) activeSurfaceOperation = operation;
        result = null;
        try {
          result = await send(command);
        } catch {
          /* Reconcile the new ID below. */
        }
      }
      // Status reads use the original operation ID and renderer ownership.
      // They do not need a fresh chat revision, even if snapshots are offline.
      if (
        !lookup &&
        !lifecyclePending &&
        requestLifecycleEpoch === lifecycleEpoch &&
        (!result || unsettled(result))
      ) {
        try {
          result = await send({
            command: "operation_get",
            payload: {
              operation_id: operation,
              abandon_if_missing_before: abandonDeadline,
            },
          });
        } catch {
          /* Keep the original operation available for reconciliation. */
        }
      }
      // A BYOK batch is admitted immediately; only read its original operation
      // until terminal. Keep the Models surface and running feedback mounted.
      if (!lookup && originalCommand?.command === "byok_provider_validate") {
        const reconciliationStarted = Date.now();
        while (
          !disposed &&
          requestLifecycleEpoch === lifecycleEpoch &&
          sameContext(captured, context) &&
          (!result || unsettled(result)) &&
          Date.now() - reconciliationStarted < 60_000
        ) {
          await new Promise((resolve) => setTimeout(resolve, 350));
          try {
            result = await send({
              command: "operation_get",
              payload: { operation_id: operation },
            });
          } catch {
            // A missing reply is reconciled using the same ID, never a new probe.
          }
        }
      }
      if (disposed || !sameContext(captured, context)) return null;
      if (!result) {
        pending = operation;
        pendingCommand = originalCommand;
        pendingSource = source;
        pendingComposer = composer;
        pendingAbandonDeadline = abandonDeadline;
        pendingAutomatic = automaticAttempt;
        pendingNavigation = navigation;
        notice = switchNeedsManualCheck()
          ? switchReviewMessage()
          : t("message.checking.your.switch.your.draft.is.preserved");
        return null;
      }
      if (
        !sameContext(result.context, context) ||
        result.operation_id !== operation
      )
        throw Error(t("message.operation.identity.changed"));
      const routeSnapshot = result.snapshot;
      const isNativeReturn = originalCommand?.command === "return_native";
      const returnStillVisible =
        isNativeReturn &&
        !!routeSnapshot &&
        sameVisibleSelection(routeSnapshot) &&
        (navigation === navigationVersion ||
          (await preparedStillVisible(result, navigation)));
      if (disposed || !sameContext(captured, context)) return null;
      const replacement =
        selectedThread === undefined &&
        composer &&
        routeSnapshot?.visible.thread_id === null &&
        routeSnapshot.visible.composer_id !== composer &&
        routeSnapshot.visible.composer_id;
      if (
        replacement &&
        result.state === "failed" &&
        (result.error?.code === "CONTEXT_CHANGED" ||
          result.error?.code === "OPERATION_NOT_ACCEPTED") &&
        routeSnapshot &&
        sameContext(routeSnapshot.context, captured) &&
        (await preparedStillVisible(result, navigation))
      ) {
        // A terminal rejection can follow a recreated fresh composer. Its
        // identity must be checked again before sending a new operation.
        replacementComposers.set(result, replacement);
      }
      if (disposed || !sameContext(captured, context)) return null;
      latest = result;
      if (
        result.snapshot &&
        sameContext(result.snapshot.context, captured) &&
        (isNativeReturn
          ? returnStillVisible
          : navigation === navigationVersion) &&
        (snapshot === null || result.snapshot.revision >= snapshot.revision)
      ) {
        byokCatalogChanged = byokProvidersChanged(snapshot, result.snapshot);
        restoreRoutingPreferences(result.snapshot);
        snapshot = result.snapshot;
        if (byokCatalogChanged) refreshModelsView?.();
        language.observe(result.snapshot.language);
        void publishAppearance();
      }
      if (
        result.state === "committed" &&
        navigation === navigationVersion &&
        routeSnapshot?.visible.composer_id === composer &&
        routeSnapshot?.selected.route !== "native" &&
        routeSnapshot?.visible.thread_id === null &&
        !!routeSnapshot?.visible.composer_id &&
        (originalCommand?.command === "route_prepare" ||
          originalCommand?.command === "route_commit")
      ) {
        // The next fresh external route must immediately reclaim the selector
        // after a previous native return, before the native observer emits.
        document.documentElement.dataset.shtabiumRoute = "external";
        document.documentElement.dataset.shtabiumRouteIntent = "external";
      }
      if (
        result.state === "committed" &&
        !result.preview &&
        originalCommand &&
        [
          "route_prepare",
          "route_commit",
          "fork_commit",
          "return_native",
        ].includes(originalCommand.command)
      ) {
        const chosen = result.snapshot?.selected.route;
        const currentRoute = !isNativeReturn || returnStillVisible;
        if (
          chosen &&
          currentRoute &&
          !automaticAttempt &&
          source?.routingScope === routingPreferenceScope &&
          routeSnapshot &&
          routingScope(routeSnapshot) === routingPreferenceScope
        )
          saveRoutePreference(chosen === "native" ? "native" : "development");
        if (
          chosen === "native" &&
          originalCommand.command === "return_native" &&
          currentRoute
        ) {
          document.documentElement.dataset.shtabiumRoute = "native";
          delete document.documentElement.dataset.shtabiumRouteIntent;
        }
      }
      pending = unsettled(result) ? result.operation_id : null;
      pendingCommand = pending ? originalCommand : null;
      pendingSource = pending ? source : null;
      pendingComposer = pending ? composer : null;
      pendingAbandonDeadline = pending ? abandonDeadline : undefined;
      pendingAutomatic = pending ? automaticAttempt : undefined;
      pendingNavigation = navigation;
      const offeringFork =
        (originalCommand?.command === "route_prepare" ||
          originalCommand?.command === "return_native") &&
        canContinueInFork(result);
      notice =
        (switchNeedsManualCheck()
          ? switchReviewMessage()
          : offeringFork
            ? ""
            : (routeTransition ||
                  automaticAttempt ||
                  pendingSwitch?.operation === operation) &&
                retryableSwitchRejection(result)
              ? t("message.preparing.your.switch")
              : result.error
                ? errorText(result.error)
                : undefined) ??
        {
          preparing: t("message.preparing.your.switch"),
          waiting_for_boundary: t("message.stopping.the.current.response"),
          applying: t("message.switching"),
          verifying: t("message.checking.switch"),
          committed: "",
          failed: t("message.the.operation.failed"),
          indeterminate: t("message.checking.switch"),
          cancelled: t("message.switch.cancelled"),
        }[result.state];
      return result;
    } catch {
      pending = operation;
      pendingCommand = originalCommand;
      pendingSource = source;
      pendingComposer = composer;
      pendingAbandonDeadline = abandonDeadline;
      pendingAutomatic = automaticAttempt;
      pendingNavigation = navigation;
      notice = switchNeedsManualCheck()
        ? switchReviewMessage()
        : t("message.checking.your.switch.your.draft.is.preserved");
      return null;
    } finally {
      busy = false;
      preservingSurface = false;
      activeSurfaceOperation = null;
      reasoningRow?.removeAttribute("aria-busy");
      if (preserveSurface && !pending) {
        // render retains mounted dialogs while updating the chat pickers.
        if (byokCatalogChanged) render();
        else {
          if (reasoningRow) reasoningControls();
          updateComposerStatus();
        }
      } else if (preferencesOnly && !pending && !latest?.error) {
        reasoningControls();
      } else if (lookup && pending && wasBlocked === switchNeedsManualCheck()) {
        const status = root.querySelector<HTMLElement>(".status");
        if (status) bindText(status, () => notice);
        updateComposerStatus();
      } else render();
      flushNavigation();
      if (pending) scheduleReconciliation();
      else if (reconciliationTimer) {
        clearTimeout(reconciliationTimer);
        reconciliationTimer = null;
      }
    }
  }
  // Reads may time out. Never race a mutation against a local timer or
  // repeat a write whose result has not been reconciled.
  async function readSelection(captured: Context, remaining = 4000) {
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      return await Promise.race([
        client.snapshot(captured),
        new Promise<never>((_, reject) => {
          timer = setTimeout(
            () => reject(Error("Selection timeout")),
            Math.min(remaining, 4000),
          );
        }),
      ]);
    } finally {
      clearTimeout(timer);
    }
  }
  async function preparedStillVisible(
    result: OperationResult,
    navigation: number,
  ) {
    const observedNavigation = navigationVersion;
    if (
      result.snapshot &&
      routingScope(result.snapshot) !== routingPreferenceScope
    )
      return false;
    if (navigation === observedNavigation) return true;
    // Native navigation notifications also cover same-composer settings and
    // quota refreshes. Only an observed identity change invalidates preparation.
    const prepared = result.snapshot;
    if (!prepared) return false;
    try {
      const observed = await readSelection(structuredClone(context));
      return (
        observedNavigation === navigationVersion &&
        sameContext(observed.context, prepared.context) &&
        routingScope(observed) === routingScope(prepared) &&
        observed.visible.thread_id === prepared.visible.thread_id &&
        observed.visible.composer_id === prepared.visible.composer_id
      );
    } catch {
      return false;
    }
  }
  const recheckSelection = Symbol("recheck selection");
  const replacementComposers = new WeakMap<OperationResult, string>();
  const waitsForEarlierRequest = (result: OperationResult | null | undefined) =>
    result?.state === "failed" &&
    result.error?.code === "TURN_BUSY" &&
    result.error.retryable &&
    result.error.recovery.includes("retry_read");
  const retryableSwitchRejection = (
    result: OperationResult | null | undefined,
  ) => {
    const error = result?.error;
    return (
      result?.state === "failed" &&
      (waitsForEarlierRequest(result) ||
        (error &&
          (error.retryable || replacementComposers.has(result)) &&
          [
            "CONTEXT_CHANGED",
            "REVISION_CONFLICT",
            "OPERATION_NOT_ACCEPTED",
          ].includes(error.code)))
    );
  };

  async function followCurrentSelection(
    target: Destination,
    attempt: () => Promise<OperationResult | null | typeof recheckSelection>,
    refreshFirst = false,
    composer?: string,
    replacementComposer?: string,
    retryUntil = Date.now() + 8000,
  ) {
    const captured = structuredClone(context);
    const source = snapshot?.visible.thread_id;
    const preferenceScope = routingPreferenceScope;
    const epoch = lifecycleEpoch;
    let result: Awaited<ReturnType<typeof attempt>> = recheckSelection;
    if (!source && !snapshot?.visible.composer_id) {
      // No source was known at click time. A later selection could belong
      // to another window or chat. Refresh without authorizing a write.
      try {
        const observed = await readSelection(captured);
        if (
          !disposed &&
          epoch === lifecycleEpoch &&
          sameContext(observed.context, context) &&
          navigationContext === undefined &&
          routingScope(observed) === preferenceScope &&
          (!snapshot || observed.revision >= snapshot.revision)
        )
          snapshot = observed;
      } catch {
        /* Leave the picker available for an explicit retry. */
      }
      notice = t("errors.routeUnavailable");
      return null;
    }
    for (const delay of [0, 80, 160, 320, 640, 1000]) {
      if (delay) await new Promise((resolve) => setTimeout(resolve, delay));
      if (
        disposed ||
        pending ||
        epoch !== lifecycleEpoch ||
        routingPreferenceScope !== preferenceScope ||
        !sameContext(captured, context) ||
        (navigationContext && !sameContext(navigationContext, captured))
      )
        return null;
      const remaining = retryUntil - Date.now();
      if (remaining <= 0) break;
      if (delay || refreshFirst) {
        try {
          const current = await readSelection(captured, remaining);
          if (
            disposed ||
            epoch !== lifecycleEpoch ||
            (navigationContext && !sameContext(navigationContext, captured)) ||
            !sameContext(current.context, captured)
          )
            return null;
          if (
            !(current.visible.thread_id || current.visible.composer_id) ||
            (snapshot && current.revision < snapshot.revision)
          )
            continue;
          if (source && current.visible.thread_id !== source) {
            // A retry belongs to the source captured at click time.
            // Refresh the new selection without sending a switch to it.
            notice = "";
            navigationPending = true;
            return null;
          }
          if (routingScope(current) !== preferenceScope) {
            navigationPending = true;
            return null;
          }
          snapshot = current;
          if (
            replacementComposer &&
            (current.visible.thread_id !== null ||
              current.visible.composer_id !== replacementComposer)
          ) {
            return null;
          }
        } catch {
          break;
        }
      }
      if (Date.now() >= retryUntil) break;
      result = await attempt();
      if (pending)
        pendingSwitch = { operation: pending, target, composer, retryUntil };
      // Only a definite refusal before switching permits a new attempt.
      // A lost reply keeps its original operation under reconciliation.
      if (
        source &&
        result !== recheckSelection &&
        waitsForEarlierRequest(result)
      ) {
        navigationPending = true;
        return result;
      }
      if (result !== recheckSelection && !retryableSwitchRejection(result))
        return result;
      replacementComposer =
        result && result !== recheckSelection
          ? replacementComposers.get(result)
          : undefined;
      notice = t("message.preparing.your.switch");
      render();
    }
    notice =
      result !== recheckSelection &&
      result?.error &&
      waitsForEarlierRequest(result)
        ? errorText(result.error)
        : t("errors.routeUnavailable");
    return null;
  }

  let cancelContextReview: (() => void) | undefined;
  async function confirmPreparedContext(
    result: OperationResult,
    navigation: number,
  ): Promise<number | null> {
    const preview = result.preview;
    const id = preview?.summary_id;
    if (
      !preview ||
      !id ||
      !client.readSummaryPreview ||
      !client.editSummaryPreview
    )
      return null;
    let confirmed = false;
    let failed = false;
    try {
      notice = t("history.preparing");
      render();
      const summary = await client.readSummaryPreview(id, preview.source);
      if (!(await preparedStillVisible(result, navigation)) || disposed)
        return null;
      notice = t("history.waiting");
      render();
      const previous = activeElement();
      const review = el("dialog");
      review.className = "context-review";
      const title = bindText(el("h2"), () => t("history.reviewTitle"));
      title.id = `context-review-${crypto.randomUUID()}`;
      const detail = bindText(el("p"), () => t("history.reviewHelp"));
      detail.id = `${title.id}-detail`;
      review.setAttribute("aria-labelledby", title.id);
      review.setAttribute("aria-describedby", detail.id);
      review.setAttribute("aria-modal", "true");
      const destination = routeIdentity(preview.destination);
      const target = el("div", `${destination.name} · ${destination.model}`);
      target.className = "fork-destination";
      const editor = el("textarea");
      editor.value = summary.text;
      editor.maxLength = 49152;
      bindAttribute(editor, "aria-label", () => t("history.reviewTitle"));
      const actions = el("div");
      actions.className = "review-actions";
      const decision = await new Promise<string | null>((resolve) => {
        let settled = false;
        const finish = (text: string | null) => {
          if (settled) return;
          settled = true;
          clearTimeout(timer);
          cancelContextReview = undefined;
          review.close();
          review.remove();
          previous?.focus();
          resolve(text);
        };
        const timer = setTimeout(() => finish(null), 120000);
        cancelContextReview = () => finish(null);
        const cancel = button(
          () => t("message.cancel"),
          () => finish(null),
        );
        const accept = button(
          () => t("history.continue"),
          () => finish(editor.value.trim()),
        );
        accept.className = "primary-action";
        const validate = () => {
          accept.disabled =
            !editor.value.trim() ||
            new TextEncoder().encode(editor.value.trim()).length > 49152;
        };
        editor.oninput = validate;
        validate();
        actions.append(cancel, accept);
        review.append(title, detail, target, editor, actions);
        review.addEventListener("cancel", (event) => {
          event.preventDefault();
          finish(null);
        });
        review.addEventListener("keydown", (event) => {
          if (event.key === "Escape") {
            event.stopPropagation();
            event.preventDefault();
            finish(null);
          }
        });
        root.append(review);
        review.showModal();
        editor.focus();
      });
      if (!decision || !(await preparedStillVisible(result, navigation)))
        return null;
      if (decision === summary.text) {
        confirmed = true;
        return summary.version;
      }
      const updated = await client.editSummaryPreview(
        id,
        preview.source,
        summary.version,
        decision,
        `review-${crypto.randomUUID()}`,
      );
      confirmed = true;
      return updated.version;
    } catch {
      failed = true;
      cancelContextReview?.();
      return null;
    } finally {
      if (!confirmed) {
        if (
          !disposed &&
          snapshot?.visible.thread_id === preview.source.thread_id
        )
          await invoke({
            command: "context_review_cancel",
            payload: { prepared_operation_id: result.operation_id },
          });
        notice = failed ? t("history.prepareFailed") : "";
        if (!disposed) render();
      }
    }
  }
  async function prepare(
    targetOverride?: Destination,
    automatic?: AutomaticRoute,
    refreshFirst = false,
    replacementComposer?: string,
    retryUntil?: number,
    reviewCurrent = false,
  ) {
    if ((!snapshot && !refreshFirst) || busy || pending || routeTransition)
      return;
    routeTransition = true;
    const target = structuredClone(targetOverride ?? destination());
    const attempt = async () => {
      const fresh = isFreshComposer();
      // A saved native chat cannot be safely rebound in place on the current
      // Desktop engine. Moving to the Bridge adapter is an explicit
      // continuity change, so make the operation a native fork immediately
      // and keep the source.
      // This avoids the resume/history-confirmation path that can leave a
      // switch indeterminate after detaching the original chat.
      const directAdapterFork =
        !fresh &&
        snapshot?.visible.thread_id !== null &&
        snapshot?.selected.route === "native" &&
        target.route !== "native";
      const preferenceScope = routingPreferenceScope;
      const navigation = navigationVersion;
      notice = t("history.checking");
      const result = await invoke(
        directAdapterFork
          ? {
              command: "fork_prepare",
              payload: {
                destination: target,
                context_preparation: reviewCurrent
                  ? "review_current"
                  : contextPreparation,
                cleanup: "keep",
              },
            }
          : {
              command: "route_prepare",
              payload: {
                destination: target,
                context_preparation: reviewCurrent
                  ? "review_current"
                  : contextPreparation,
              },
            },
        false,
        automatic,
      );
      if (preferenceScope !== routingPreferenceScope) return null;
      if (!result || retryableSwitchRejection(result)) return result;
      const expectedThread = snapshot?.visible.thread_id ?? null;
      const expectedComposer = snapshot?.visible.composer_id ?? null;
      if (result.preview) {
        if (
          (fresh && result.snapshot?.visible.thread_id !== null) ||
          !(await preparedStillVisible(result, navigation)) ||
          (automatic && !automaticRouteIsCurrent(automatic))
        )
          return recheckSelection;
        if (result.snapshot) snapshot = result.snapshot;
        const contextVersion = result.preview.summary_id
          ? await confirmPreparedContext(result, navigation)
          : undefined;
        if (contextVersion === null) return null;
        if (directAdapterFork) forkTargets.set(result.operation_id, target);
        const committed = await invoke(
          {
            command: directAdapterFork ? "fork_commit" : "route_commit",
            payload: {
              prepared_operation_id: result.operation_id,
              ...(contextVersion !== undefined
                ? { context_version: contextVersion }
                : {}),
            },
          },
          false,
          automatic,
        );
        if (
          committed?.error &&
          (!retryableSwitchRejection(committed) ||
            !committed.snapshot ||
            (committed.snapshot.visible.thread_id === expectedThread &&
              committed.snapshot.visible.composer_id === expectedComposer)) &&
          !unsettled(committed) &&
          opened &&
          !automatic
        )
          showError(committed, true, target);
        return committed;
      }
      if (!fresh && (await offerSwitchFork(result, target, navigation)))
        return result;
      if (
        opened &&
        !automatic &&
        result.error &&
        !unsettled(result) &&
        (await preparedStillVisible(result, navigation))
      )
        showError(result, true, target);
      return result;
    };
    try {
      if (!automatic)
        return await followCurrentSelection(
          target,
          attempt,
          refreshFirst,
          undefined,
          replacementComposer,
          retryUntil,
        );
      const result = await attempt();
      return result === recheckSelection ? null : result;
    } finally {
      routeTransition = false;
      if (applyingFreshPreferences && !pending && !latest?.error)
        reasoningControls();
      else render();
      flushNavigation();
    }
  }
  async function returnToNative(
    refreshFirst = false,
    composer?: string,
    replacementComposer?: string,
    retryUntil?: number,
  ) {
    if (routeTransition) return;
    const target: Destination = { route: "native", model: null, policy: null };
    routeTransition = true;
    try {
      await followCurrentSelection(
        target,
        async () => {
          if (composer && snapshot?.visible.composer_id !== composer)
            return null;
          const navigation = navigationVersion;
          const result = await invoke({ command: "return_native" });
          if (
            !result ||
            retryableSwitchRejection(result) ||
            (!result.preview && !result.error)
          )
            return result;
          if (await offerSwitchFork(result, target, navigation)) return result;
          const visible = await preparedStillVisible(result, navigation);
          if (result.preview && !visible) return recheckSelection;
          if (opened && visible) {
            if (result.preview) showPreview(result, "fork_commit");
            else if (result.error && !unsettled(result))
              showError(result, true, target);
          }
          return result;
        },
        refreshFirst,
        composer,
        replacementComposer,
        retryUntil,
      );
    } finally {
      routeTransition = false;
      render();
      flushNavigation();
    }
  }
  function routeIdentity(target: Destination) {
    if (target.route === "native")
      return { name: "Codex", model: t("message.native.model") };
    const provider = snapshot?.byok?.providers.find(
      (p) => p.id === (target.provider_id ?? target.model_ref?.provider_id),
    );
    return {
      name: target.route === "byok" ? (provider?.name ?? "BYOK") : "Shtabium",
      model:
        target.model_ref?.model_id ??
        target.model ??
        t("message.selected.model"),
    };
  }
  async function offerSwitchFork(
    result: OperationResult,
    target: Destination,
    navigation: number,
  ) {
    const source = result.snapshot?.visible.thread_id;
    if (
      !canContinueInFork(result) ||
      !source ||
      snapshot?.visible.thread_id !== source ||
      !snapshot.capabilities.fork ||
      !(await preparedStillVisible(result, navigation))
    )
      return false;
    if (result.snapshot && result.snapshot.revision >= snapshot.revision)
      snapshot = result.snapshot;
    if (opened) forkOffer(target);
    return true;
  }
  function canContinueInFork(result: OperationResult) {
    return (
      result.state === "failed" &&
      (result.error?.code === "HISTORY_INCOMPATIBLE" ||
        (result.error?.code === "TURN_BUSY" &&
          result.snapshot?.visible.turn_active === true)) &&
      result.error.recovery.includes("offer_fork") &&
      !!result.snapshot?.visible.thread_id &&
      !!result.snapshot.capabilities.fork
    );
  }
  async function createFork(
    target: Destination,
    cleanup: ForkCleanup,
    source: string,
    navigation: number,
    stopResponse?: string,
  ) {
    if (snapshot?.visible.thread_id !== source) return;
    const prepared = await invoke({
      command: "fork_prepare",
      payload: {
        destination: target,
        cleanup,
        context_preparation: contextPreparation,
        ...(stopResponse ? { stop_response: stopResponse } : {}),
      },
    });
    if (
      !prepared ||
      unsettled(prepared) ||
      !(await preparedStillVisible(prepared, navigation)) ||
      snapshot?.visible.thread_id !== source
    )
      return;
    if (prepared.error) {
      showError(prepared, true, target, false);
      return;
    }
    if (!prepared.preview) return;
    if (prepared.snapshot && prepared.snapshot.revision >= snapshot.revision)
      snapshot = prepared.snapshot;
    const contextVersion = prepared.preview.summary_id
      ? await confirmPreparedContext(prepared, navigation)
      : undefined;
    if (contextVersion === null) return;
    forkTargets.set(prepared.operation_id, target);
    const committed = await invoke({
      command: "fork_commit",
      payload: {
        prepared_operation_id: prepared.operation_id,
        ...(contextVersion !== undefined
          ? { context_version: contextVersion }
          : {}),
      },
    });
    if (committed?.error && !unsettled(committed))
      showError(committed, true, target, false);
  }
  function forkCleanupChoices(
    value: ForkCleanup,
    onChange: (value: ForkCleanup) => void,
  ) {
    const field = el("fieldset");
    field.className = "fork-cleanup";
    field.append(bindText(el("legend"), () => t("message.original.chat")));
    const options = [
      {
        value: "keep",
        label: () => t("message.keep"),
        detail: () => t("message.leave.the.original.in.your.chat.list"),
      },
      {
        value: "archive",
        label: () => t("message.archive.after.creation"),
        detail: () => t("history.archiveHelp"),
      },
      {
        value: "delete",
        label: () => t("message.delete.after.creation"),
        detail: () =>
          t("message.permanently.remove.the.original.after.creation"),
      },
    ] as const;
    const name = `fork-cleanup-${crypto.randomUUID()}`;
    for (const option of options) {
      const label = el("label");
      label.className = "fork-cleanup-choice";
      const input = el("input");
      input.type = "radio";
      input.name = name;
      input.value = option.value;
      input.checked = option.value === value;
      input.onchange = () => {
        if (input.checked) onChange(option.value);
      };
      const copy = el("span");
      copy.className = "fork-cleanup-copy";
      copy.append(
        bindText(el("strong"), option.label),
        bindText(el("small"), option.detail),
      );
      label.append(input, copy);
      field.append(label);
    }
    return field;
  }
  function forkOffer(target: Destination, reason?: string) {
    const source = snapshot?.visible.thread_id;
    if (!opened || !source) return;
    const captured = structuredClone(target);
    const navigation = navigationVersion;
    const fromQuota = document.activeElement === quotaButton;
    const box = modal("Continue in a fork?", true);
    returnFocus = fromQuota
      ? quotaButton
      : (root.querySelector<HTMLElement>(".route-switch") ?? returnFocus);
    box.classList.add("fork-review");
    const body = el("div");
    body.className = "fork-review-body";
    const active = snapshot?.visible.turn_active === true;
    const response = snapshot?.visible.active_response;
    let stop = false;
    const intro = bindText(el("p"), () =>
      active ? t("fork.busyExplanation") : t("fork.switchExplanation"),
    );
    intro.id = `fork-intro-${crypto.randomUUID()}`;
    box.parentElement?.setAttribute("aria-describedby", intro.id);
    body.append(intro);
    const identity = routeIdentity(captured);
    const route = el("div");
    route.className = "fork-destination";
    route.append(
      el("strong", identity.name),
      bindText(el("span", identity.model), () => routeIdentity(captured).model),
    );
    body.append(route);
    let cleanupValue: ForkCleanup = active ? "keep" : forkCleanup;
    const warning = bindText(el("p"), () =>
      t(
        "message.permanently.deletes.the.original.chat.and.its.subagents.this.cannot.be.undone",
      ),
    );
    warning.className = "fork-delete-warning";
    warning.setAttribute("role", "status");
    const createLabel = () =>
      cleanupValue === "delete"
        ? t("fork.createAndDelete")
        : t("message.create.fork");
    const create = button(createLabel, () => {
      if (create.disabled || busy || pending || routeTransition) return;
      if (snapshot?.visible.thread_id !== source) {
        close();
        return;
      }
      create.disabled = true;
      if (!active) saveForkPreference(cleanupValue);
      close();
      void createFork(
        captured,
        cleanupValue,
        source,
        navigation,
        stop ? response : undefined,
      );
    });
    create.className = "primary-action";
    function updateCleanup() {
      warning.hidden = cleanupValue !== "delete";
      create.classList.toggle("danger-action", cleanupValue === "delete");
      bindText(create, createLabel);
    }
    if (active) {
      if (response) {
        const choices = el("fieldset");
        choices.className = "fork-cleanup";
        choices.append(
          bindText(el("legend"), () => t("message.original.chat")),
        );
        const name = crypto.randomUUID();
        for (const stopping of [false, true]) {
          const row = el("label");
          row.className = "fork-cleanup-choice";
          const radio = el("input");
          radio.name = name;
          radio.type = "radio";
          radio.value = stopping ? "stop" : "continue";
          radio.checked = !stopping;
          radio.onchange = () => {
            if (radio.checked) stop = stopping;
          };
          const copy = el("span");
          copy.className = "fork-cleanup-copy";
          copy.append(
            bindText(el("strong"), () =>
              stopping ? t("fork.stopResponse") : t("fork.continueResponse"),
            ),
          );
          if (stopping)
            copy.append(bindText(el("small"), () => t("fork.stopWarning")));
          row.append(radio, copy);
          choices.append(row);
        }
        body.append(choices);
      } else body.append(bindText(el("p"), () => t("fork.continueResponse")));
    } else
      body.append(
        forkCleanupChoices(cleanupValue, (value) => {
          cleanupValue = value;
          updateCleanup();
        }),
      );
    updateCleanup();
    if (captured.route === "native")
      body.append(
        bindText(el("p"), () => t("message.native.quota.may.still.be.limited")),
      );
    if (reason && !active) {
      const details = el("details");
      details.append(
        bindText(el("summary"), () => t("message.why.a.fork")),
        el("p", reason),
      );
      body.append(details);
    }
    const actions = el("div");
    actions.className = "review-actions";
    actions.append(
      button(() => t("message.cancel"), close),
      create,
    );
    const footer = el("div");
    footer.className = "fork-review-footer";
    footer.append(warning, actions);
    box.append(body, footer);
  }
  function showPreview(
    result: OperationResult,
    kind: "route_commit" | "fork_commit" | "restore_commit",
  ) {
    if (kind === "fork_commit" && result.preview) {
      forkOffer(result.preview.destination);
      return;
    }
    if (kind === "route_commit") return;
    const box = modal("Restore original Codex", true);
    box.append(
      withText(
        el("p", () =>
          t(
            "message.restore.bridge.owned.integration.settings.native.login.and.unrelated.settings.",
          ),
        ),
        () =>
          t(
            "message.restore.bridge.owned.integration.settings.native.login.and.unrelated.settings.",
          ),
      ),
    );
    const actions = el("div");
    actions.className = "review-actions";
    actions.append(
      withText(
        button(() => t("message.cancel"), close),
        () => t("message.cancel"),
      ),
      withText(
        button(
          () => t("message.restore"),
          () => {
            close();
            void invoke({
              command: "restore_commit",
              payload: { prepared_operation_id: result.operation_id },
            }).then((r) => {
              if (r?.error) showError(r);
            });
          },
        ),
        () => t("message.restore"),
      ),
    );
    box.append(actions);
  }
  function showError(
    result: OperationResult,
    continuation = false,
    target = destination(),
    offerFork = true,
  ) {
    if (
      unsettled(result) ||
      result.error?.code === "OPERATION_INDETERMINATE" ||
      (continuation &&
        result.error?.code === "UPSTREAM_UNAVAILABLE" &&
        result.error.recovery.includes("retry_read"))
    )
      return;
    if (
      continuation &&
      offerFork &&
      result.error?.recovery.includes("offer_fork") &&
      ["HISTORY_INCOMPATIBLE", "UNSUPPORTED_BUILD", "TURN_BUSY"].includes(
        result.error.code,
      ) &&
      snapshot?.capabilities.fork
    ) {
      forkOffer(target, errorText(result.error));
      return;
    }
    const forkReady = result.error?.message.startsWith("Fork ready");
    const box = modal(
      forkReady ? "Fork ready · Original kept" : "Couldn’t complete the switch",
      true,
    );
    box.append(
      withText(
        el(
          "p",
          () =>
            (result.error ? errorText(result.error) : undefined) ??
            t("message.the.outcome.could.not.be.confirmed"),
        ),
        () =>
          (result.error ? errorText(result.error) : undefined) ??
          t("message.the.outcome.could.not.be.confirmed"),
      ),
    );
    if (continuation && result.error?.code === "CONTEXT_PREPARATION_FAILED") {
      box.append(
        button(
          () => t("message.try.again"),
          () => {
            close();
            void prepare(target);
          },
        ),
      );
    }
    box.append(
      withText(
        button(() => t("message.close"), close),
        () => t("message.close"),
      ),
    );
  }
  async function reconcile() {
    if (!pending || busy) return;
    const original = pendingCommand;
    const automatic = pendingAutomatic;
    const navigation = pendingNavigation;
    const manual = pendingSwitch?.operation === pending ? pendingSwitch : null;
    const switchTarget = manual?.target;
    const result = await invoke({
      command: "operation_get",
      payload: {
        operation_id: pending,
        abandon_if_missing_before: pendingAbandonDeadline,
      },
    });
    if (pending || !result) return;
    if (switchTarget) pendingSwitch = null;
    const resumeSwitch = async (
      target: Destination,
      outcome: OperationResult,
    ) => {
      const replacement = replacementComposers.get(outcome);
      if (target.route === "native")
        await returnToNative(
          true,
          manual?.composer,
          replacement,
          manual?.retryUntil,
        );
      else
        await prepare(target, undefined, true, replacement, manual?.retryUntil);
    };
    const visiblePreview =
      result.preview && (await preparedStillVisible(result, navigation));
    if (automatic) {
      let outcome: OperationResult | null = result;
      if (result.preview) {
        outcome = null;
        if (
          visiblePreview &&
          original?.command === "route_prepare" &&
          !result.preview?.summary_id &&
          result.snapshot?.visible.composer_id === automatic.composer &&
          automaticRouteIsCurrent(automatic) &&
          !busy &&
          !pending &&
          !routeTransition
        ) {
          routeTransition = true;
          try {
            outcome = await invoke(
              {
                command: "route_commit",
                payload: { prepared_operation_id: result.operation_id },
              },
              false,
              automatic,
            );
          } finally {
            routeTransition = false;
            flushNavigation();
          }
        }
      }
      await finishAutomaticRoute(automatic, outcome);
      if (!pending) await refresh();
      return;
    }
    if (
      switchTarget &&
      (retryableSwitchRejection(result) || (result.preview && !visiblePreview))
    ) {
      await resumeSwitch(switchTarget, result);
      return;
    }
    if (visiblePreview && (opened || isFreshComposer() || switchTarget)) {
      if (
        original?.command === "route_prepare" ||
        original?.command === "fork_prepare"
      ) {
        freshTransition = true;
        if (switchTarget) routeTransition = true;
        try {
          const contextVersion = result.preview?.summary_id
            ? await confirmPreparedContext(result, navigation)
            : undefined;
          if (contextVersion === null) return;
          const committed = await invoke({
            command:
              original.command === "fork_prepare"
                ? "fork_commit"
                : "route_commit",
            payload: {
              prepared_operation_id: result.operation_id,
              ...(contextVersion !== undefined
                ? { context_version: contextVersion }
                : {}),
            },
          });
          if (pending && switchTarget)
            pendingSwitch = {
              operation: pending,
              target: switchTarget,
              retryUntil: manual!.retryUntil,
            };
          if (
            switchTarget &&
            committed &&
            retryableSwitchRejection(committed)
          ) {
            routeTransition = false;
            await resumeSwitch(switchTarget, committed);
          } else if (switchTarget && committed?.error && !pending && opened) {
            showError(committed, true, switchTarget);
          }
        } finally {
          freshTransition = false;
          if (switchTarget) routeTransition = false;
          flushNavigation();
        }
      } else
        showPreview(
          result,
          original?.command === "return_native"
            ? "fork_commit"
            : "route_commit",
        );
    }
    if (
      !pending &&
      result?.error &&
      (await preparedStillVisible(result, navigation))
    ) {
      const target =
        original?.command === "return_native"
          ? { route: "native" as const, model: null, policy: null }
          : original?.command === "route_prepare" ||
              original?.command === "fork_prepare"
            ? original.payload.destination
            : original?.command === "fork_commit"
              ? (forkTargets.get(original.payload.prepared_operation_id) ??
                destination())
              : destination();
      if (
        (original?.command === "return_native" ||
          original?.command === "route_prepare") &&
        (await offerSwitchFork(result, target, navigation))
      )
        return;
      if (opened)
        showError(
          result,
          true,
          target,
          original?.command !== "fork_prepare" &&
            original?.command !== "fork_commit",
        );
    }
    if (!pending) await refresh();
  }
  const icons = {
    server:
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 20v2"/><path d="M12 2v2"/><path d="M17 20v2"/><path d="M17 2v2"/><path d="M2 12h2"/><path d="M2 17h2"/><path d="M2 7h2"/><path d="M20 12h2"/><path d="M20 17h2"/><path d="M20 7h2"/><path d="M7 20v2"/><path d="M7 2v2"/><rect x="4" y="4" width="16" height="16" rx="2"/><rect x="8" y="8" width="8" height="8" rx="1"/></svg>',
    handshake:
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m11 17 2 2a1 1 0 1 0 3-3"/><path d="m14 14 2.5 2.5a1 1 0 1 0 3-3l-3.88-3.88a3 3 0 0 0-4.24 0l-.88.88a1 1 0 1 1-3-3l2.81-2.81a5.79 5.79 0 0 1 7.06-.87l.47.28a2 2 0 0 0 1.42.25L21 4"/><path d="m21 3 1 11h-2"/><path d="M3 3 2 14l6.5 6.5a1 1 0 1 0 3-3"/><path d="M3 4h8"/></svg>',
    help: '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><circle cx="12" cy="12" r="8.5" stroke="currentColor" stroke-width="1.6"/><path d="M9.7 9.3a2.45 2.45 0 1 1 3.93 1.96c-.96.7-1.63 1.13-1.63 2.42M12 16.7v.1" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>',
    bell: '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="M18 10.2a6 6 0 0 0-12 0c0 7-2.5 7-2.5 8.3h17C20.5 17.2 18 17.2 18 10.2Z" stroke="currentColor" stroke-width="1.55" stroke-linejoin="round"/><path d="M9.8 21h4.4" stroke="currentColor" stroke-width="1.55" stroke-linecap="round"/></svg>',
    gear: '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m9 3-.5 2-2 1-2-.5-2 3 1.5 1.5v3L2.5 15l2 3 2-.5 2 1L9 21h4l.5-2.5 2-1 2 .5 2-3-1.5-2v-3L20 8.5l-2-3-2 .5-2-1L13 3Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/><circle cx="11.25" cy="12" r="3" stroke="currentColor" stroke-width="1.5"/></svg>',
    dollar:
      '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="M12 3v18m4-14c-1-3-9-3-9 1s10 3 10 7-8 4-10 1" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>',
  };
  let reasoningRow: HTMLElement | null = null;
  let temperatureNode: HTMLElement | null = null;
  let temperatureSignature = "";
  function temperatureSelector(parameter: ModelParameter) {
    const signature = `${activeModelKey()}:${parameter.min}:${parameter.max}`;
    if (!temperatureNode || temperatureSignature !== signature) {
      temperatureSignature = signature;
      const node = el("div");
      node.className = "thinking-selector temperature-selector";
      const labels = el("span");
      labels.className = "thinking-labels";
      const label = el("span");
      label.className = "is-selected";
      labels.append(label);
      const rail = el("div");
      rail.className = "thinking-rail";
      const fill = el("span");
      fill.className = "thinking-fill";
      const stops = el("span");
      stops.className = "thinking-stops";
      for (let i = 0; i <= 20; i++) {
        const dot = el("span");
        dot.className = "thinking-dot";
        dot.style.left = `${i * 5}%`;
        stops.append(dot);
      }
      const input = el("input");
      input.type = "range";
      input.min = String(Math.max(0, Number(parameter.min ?? 0)));
      input.max = String(Math.min(2, Number(parameter.max ?? 2)));
      input.step = "0.1";
      bindAttribute(input, "aria-label", () => t("message.model.temperature"));
      const sync = () => {
        const value = Number(input.value);
        const fraction =
          (value - Number(input.min)) / (Number(input.max) - Number(input.min));
        bindText(label, () =>
          value.toLocaleString(currentLocale(), {
            minimumFractionDigits: 1,
            maximumFractionDigits: 1,
          }),
        );
        input.setAttribute(
          "aria-valuetext",
          t("message.temperature.p0", { p0: value.toFixed(1) }),
        );
        node.style.setProperty("--thinking-position", String(fraction));
        node.style.setProperty("--thinking-percent", `${fraction * 100}%`);
        node.style.setProperty(
          "--thinking-fill-width",
          `calc(${fraction * 100}% + ${12 - 24 * fraction}px)`,
        );
        Array.from(stops.children).forEach((dot, i) =>
          dot.classList.toggle("is-active", i / 20 <= fraction),
        );
      };
      input.oninput = sync;
      input.onchange = () => {
        void applyParameters({
          ...modelParameters(),
          temperature: Number(input.value).toFixed(1),
        });
      };
      rail.append(fill, stops, input);
      node.append(labels, rail);
      temperatureNode = node;
      tooltip(node, () => t("model.temperatureHelp"));
    }
    const input = temperatureNode.querySelector<HTMLInputElement>("input")!;
    input.value = modelParameters().temperature ?? parameter.default;
    input.disabled =
      busy || !!pending || (byokEnabled() && !byokSelectionReady());
    input.dispatchEvent(new document.defaultView!.Event("input"));
    return temperatureNode;
  }
  function byokGateHint(
    target: HTMLElement,
    reason: string | null,
    normal = "",
  ) {
    if (reason) {
      target.dataset.byokLocked = "true";
      if (!target.dataset.byokNormalHint)
        target.dataset.byokNormalHint =
          target.getAttribute("aria-description") ?? normal;
      tooltip(target, reason, true);
    } else if (target.dataset.byokLocked) {
      delete target.dataset.byokLocked;
      tooltip(target, target.dataset.byokNormalHint || normal);
    }
  }
  function reasoningControls() {
    const row = reasoningRow ?? el("div");
    row.className = "reasoning-controls";
    let gear = row.querySelector<HTMLButtonElement>(".model-settings-button");
    if (!gear) {
      gear = button("", () => switchUtility(modelSettings));
      gear.className = "model-settings-button";
      gear.innerHTML = icons.gear;
      bindAttribute(gear, "aria-label", () =>
        t("message.advanced.model.settings"),
      );
      tooltip(gear, () =>
        t(
          "message.advanced.model.settings.for.experienced.users.fine.tune.this.model.s.behavior",
        ),
      );
      row.append(gear);
    }
    gear.disabled =
      !composerAvailable ||
      busy ||
      !!pending ||
      (byokEnabled() && !byokSelectionReady());
    const config = reasoningConfig();
    const temperature = config?.parameters?.find(
      (p) => p.key === "temperature",
    );
    const thinking = config?.levels.length
      ? thinkingSelector(config)
      : temperature
        ? temperatureSelector(temperature)
        : null;
    if (thinking?.parentElement !== row) {
      row.querySelector(".thinking-selector")?.remove();
      if (thinking) gear.after(thinking);
    }
    const modeConfig = reasoningConfig()?.parameters?.find(
      (p) => p.key === "reasoning.mode",
    );
    if (modeConfig) {
      const signature = `${activeModelKey()}:${modeConfig.choices.join(",")}`;
      if (!reasoningModeNode || reasoningModeSignature !== signature) {
        row.querySelector(".reasoning-mode")?.remove();
        reasoningModeSignature = signature;
        const toggle = button("", () => {
          const current =
            modelParameters()[modeConfig.key] ?? modeConfig.default;
          const next =
            modeConfig.choices[
              (modeConfig.choices.indexOf(current) + 1) %
                modeConfig.choices.length
            ];
          void applyParameters({
            ...modelParameters(),
            [modeConfig.key]: next,
          });
        });
        reasoningModeNode = toggle;
        toggle.className = "reasoning-mode";
        toggle.setAttribute("role", "switch");
        bindAttribute(toggle, "aria-label", () => t("message.reasoning.mode"));
        tooltip(toggle, () =>
          t(
            "message.standard.is.recommended.for.most.tasks.pro.spends.more.time.and.tokens.on.diff",
          ),
        );
        const indicator = el("span");
        indicator.className = "reasoning-mode-indicator";
        indicator.setAttribute("aria-hidden", "true");
        toggle.append(indicator);
        for (const value of modeConfig.choices) {
          const label = withText(
            el("span", value === "standard" ? "Standard" : "Pro"),
            () => (value === "standard" ? "Standard" : "Pro"),
          );
          label.dataset.mode = value;
          toggle.append(label);
        }
      }
      const selected = modelParameters()[modeConfig.key] ?? modeConfig.default;
      const previous = reasoningModeNode.dataset.selected;
      reasoningModeNode.dataset.selected = selected;
      reasoningModeNode.setAttribute(
        "aria-checked",
        String(selected === "pro"),
      );
      (reasoningModeNode as HTMLButtonElement).disabled = gear.disabled;
      reasoningModeNode
        .querySelectorAll<HTMLElement>("[data-mode]")
        .forEach((label) => {
          label.classList.toggle(
            "is-selected",
            selected === label.dataset.mode,
          );
        });
      // Detached/reparented CSS transitions restart on unrelated panel renders.
      // Only an actual mode change creates an explicit indicator animation.
      if (previous && previous !== selected) {
        const node = reasoningModeNode;
        document.defaultView?.requestAnimationFrame(() => {
          if (
            !node.isConnected ||
            node.dataset.selected !== selected ||
            document.defaultView?.matchMedia("(prefers-reduced-motion: reduce)")
              .matches
          )
            return;
          const indicator = node.querySelector<HTMLElement>(
            ".reasoning-mode-indicator",
          )!;
          indicator.getAnimations().forEach((animation) => animation.cancel());
          const motion = indicator.animate(
            [
              {
                transform:
                  previous === "pro" ? "translateX(100%)" : "translateX(0)",
              },
              {
                transform:
                  selected === "pro" ? "translateX(100%)" : "translateX(0)",
              },
            ],
            { duration: 300, easing: "cubic-bezier(.22,1,.36,1)" },
          );
          void motion.finished.catch(() => {});
        });
      }
      if (reasoningModeNode.parentElement !== row)
        row.append(reasoningModeNode);
    } else row.querySelector(".reasoning-mode")?.remove();
    const blocked = byokEnabled()
      ? (() => {
          const { provider, model } = activeByokSelection();
          return provider
            ? byokBlockReason(provider, model)
            : t("message.add.an.api.key.in.models");
        })()
      : null;
    byokGateHint(gear, blocked);
    if (thinking) byokGateHint(thinking, blocked);
    if (reasoningModeNode?.parentElement === row)
      byokGateHint(reasoningModeNode, blocked);
    reasoningRow = row;
    return row;
  }
  function modelSettings() {
    const openedModel = activeModelKey(),
      openedContext = structuredClone(context);
    const config = reasoningConfig();
    const descriptors = config?.parameters ?? [];
    let draft = modelParameters();
    let effort = thinkingEffort();
    const box = modal("Model settings");
    box.classList.add("model-settings-view", "settings-view");
    const overlay = box.closest<HTMLElement>(".overlay");
    const title = box.querySelector<HTMLElement>(".dialog-title");
    const expand = button("", () => {
      settingsFullscreen = !settingsFullscreen;
      overlay?.classList.toggle("settings-fullscreen", settingsFullscreen);
      expand.setAttribute("aria-expanded", String(settingsFullscreen));
      bindAttribute(expand, "aria-label", () =>
        settingsFullscreen
          ? t("message.collapse.model.settings")
          : t("message.expand.model.settings"),
      );
      expand.innerHTML = settingsFullscreen
        ? '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>'
        : '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/></svg>';
      positionPopup();
    });
    expand.className = "support-fullscreen-button settings-fullscreen-button";
    bindAttribute(expand, "aria-label", () =>
      t("message.expand.model.settings"),
    );
    expand.setAttribute("aria-expanded", "false");
    expand.innerHTML =
      '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/></svg>';
    tooltip(expand, () => t("message.expand.model.settings"));
    title?.append(expand);
    overlay?.classList.add("settings-mode");
    box.addEventListener("scroll", () => closePicker?.(true));
    const intro = el("div");
    intro.className = "model-settings-intro";
    const modelName = byokEnabled()
      ? (activeByokSelection().model?.label ?? t("message.model"))
      : modelLabel(hostedMode() ? (hostedChoice()?.model.id ?? model) : model);
    const chip = withText(el("span", modelName), () => modelName);
    chip.className = "model-settings-chip";
    const introCopy = withText(
      el("p", () =>
        t(
          "message.fine.tune.how.this.model.thinks.and.responds.only.supported.parameters.are.sho",
        ),
      ),
      () =>
        t(
          "message.fine.tune.how.this.model.thinks.and.responds.only.supported.parameters.are.sho",
        ),
    );
    intro.append(chip);
    box.append(intro);
    if (config?.limits) {
      const limits = withText(
        el("small", () =>
          t("message.p0.context.p1.max.output.p2", {
            p0: config.limits!.context_tokens.toLocaleString(currentLocale()),
            p1: config.limits!.max_output_tokens.toLocaleString(
              currentLocale(),
            ),
            p2: config.limits!.file_inputs
              ? t("model.imagesFiles")
              : t("model.images"),
          }),
        ),
        () =>
          t("message.p0.context.p1.max.output.p2", {
            p0: config.limits!.context_tokens.toLocaleString(currentLocale()),
            p1: config.limits!.max_output_tokens.toLocaleString(
              currentLocale(),
            ),
            p2: config.limits!.file_inputs
              ? t("model.imagesFiles")
              : t("model.images"),
          }),
      );
      limits.className = "model-limits";
      intro.append(limits, introCopy);
    } else {
      intro.append(introCopy);
    }
    const form = el("form");
    form.className = "model-settings-form";
    form.addEventListener("scroll", () => closePicker?.(true));
    const feedback = el("p");
    feedback.className = "model-settings-feedback";
    feedback.setAttribute("role", "status");
    const inputs = new Map<
      string,
      { node: HTMLElement; reset: (value: string) => void }
    >();
    const labels: Record<string, string> = {
      standard: "Standard",
      pro: "Pro",
      get low() {
        return t("message.low");
      },
      get medium() {
        return t("message.medium");
      },
      get high() {
        return t("message.high");
      },
      get xhigh() {
        return t("message.extra.high");
      },
      get max() {
        return t("message.max");
      },
      get none() {
        return t("message.off.none");
      },
      get text() {
        return t("message.plain.text");
      },
      get json_object() {
        return t("message.json.object");
      },
      json_schema: "JSON Schema",
      get required() {
        return t("message.required");
      },
      get function() {
        return t("message.named.function");
      },
      get original() {
        return t("message.original");
      },
      get auto() {
        return t("message.auto");
      },
      get current_turn() {
        return t("message.current.turn");
      },
      get all_turns() {
        return t("message.all.turns");
      },
      get concise() {
        return t("message.concise");
      },
      get detailed() {
        return t("message.detailed");
      },
    };
    const sections = new Map<string, HTMLElement>();
    function section(name: string, label: () => string = () => name) {
      let node = sections.get(name);
      if (!node) {
        node = el("section");
        node.className = "model-settings-section";
        node.append(el("h3", label));
        sections.set(name, node);
        form.append(node);
      }
      return node;
    }
    function field(
      label: TextValue,
      description: TextValue,
      control: HTMLElement,
    ) {
      const row = el("div");
      row.className = "model-parameter";
      const copy = el("div");
      copy.className = "model-parameter-copy";
      copy.append(
        withText(el("strong", readText(label)), () => readText(label)),
      );
      const help = button("", () => {});
      help.className = "model-parameter-help";
      bindAttribute(help, "aria-label", () =>
        t("message.about.p0", { p0: readText(label).toLowerCase() }),
      );
      help.innerHTML =
        '<svg viewBox="0 0 16 16" fill="none" aria-hidden="true"><circle cx="8" cy="8" r="5.75" stroke="currentColor" stroke-width="1.2"/><path d="M8 7v4m0-6v.1" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/></svg>';
      tooltip(help, description);
      copy.append(help);
      row.append(copy, control);
      return row;
    }
    function choiceControl(
      label: TextValue,
      key: string,
      initial: string,
      choices: {
        value: string;
        label: string;
        detail: string;
        disabled?: boolean;
      }[],
      changed: (value: string) => void,
    ) {
      const field = picker(
        label,
        initial,
        choices,
        (value) => {
          set(value);
          changed(value);
        },
        false,
        true,
      );
      field.classList.add("parameter-picker");
      const trigger =
        field.querySelector<HTMLButtonElement>(".picker-trigger")!;
      trigger.dataset.parameter = key;
      const menu = field.querySelector<HTMLElement>(".picker-menu")!;
      menu.classList.add("parameter-menu");
      function set(value: string) {
        trigger.dataset.value = value;
        bindText(
          trigger.querySelector(".picker-selection > span")!,
          () =>
            choices.find((option) => option.value === value)?.label ??
            t("message.default"),
        );
        menu
          .querySelectorAll<HTMLButtonElement>("[role=option]")
          .forEach((option) =>
            bindAttribute(option, "aria-selected", () =>
              String(option.dataset.value === trigger.dataset.value),
            ),
          );
      }
      set(initial);
      return { field, node: trigger, reset: set };
    }
    let resetEffort: ((value: string) => void) | undefined;
    if (config?.levels.length) {
      const control = choiceControl(
        () => t("message.thinking.level"),
        "reasoning.effort",
        effort ?? config.default,
        config.levels.map((level) => ({
          value: level,
          get label() {
            return effortLabels[level];
          },
          get detail() {
            return level === config.default
              ? t("message.recommended.for.most.tasks")
              : "";
          },
        })),
        (value) => {
          effort = value as ReasoningEffort;
          syncAvailability();
        },
      );
      resetEffort = control.reset;
      section("reasoning", () => t("message.reasoning")).append(
        field(
          () => t("message.thinking.level"),
          () =>
            t(
              "message.p0.is.recommended.for.most.tasks.higher.levels.trade.time.and.token.usage.for.",
              { p0: effortLabels[config.default] },
            ),
          control.field,
        ),
      );
    }
    for (const parameter of descriptors) {
      const bundled =
        !hostedMode() &&
        byokCatalog().some((p) =>
          p.models.some((m) =>
            m.reasoning?.parameters?.some(
              (d) =>
                d.key === parameter.key &&
                d.label === parameter.label &&
                d.description === parameter.description &&
                d.group === parameter.group,
            ),
          ),
        );
      const parameterLabel = () =>
        bundled ? bundledLabel(parameter.label) : parameter.label;
      const parameterHelp = () =>
        bundled ? bundledLabel(parameter.description) : parameter.description;
      let control: HTMLElement;
      let node: HTMLElement;
      let reset: (value: string) => void;
      const changed = (value: string) => {
        if (value === "") delete draft[parameter.key];
        else draft[parameter.key] = value;
        bindText(feedback, () => "");
        node.removeAttribute("aria-invalid");
        syncAvailability();
      };
      if (parameter.kind === "choice") {
        const choices: {
          value: string;
          label: string;
          detail: string;
          disabled?: boolean;
        }[] = [
          {
            value: "",
            get label() {
              return parameter.default
                ? t("message.default.p0", {
                    p0: labels[parameter.default] ?? parameter.default,
                  })
                : t("message.provider.default");
            },
            detail: "",
          },
          ...parameter.choices.map((value) => ({
            value,
            get label() {
              return labels[value] ?? value;
            },
            detail: "",
          })),
        ];
        if (
          parameter.key === "reasoning.context" &&
          !parameter.choices.includes("all_turns")
        ) {
          choices.push({
            value: "all_turns",
            get label() {
              return t("message.all.turns");
            },
            get detail() {
              return t(
                "message.unavailable.for.this.model.in.the.current.catalog",
              );
            },
            disabled: true,
          });
        }
        const choice = choiceControl(
          parameterLabel,
          parameter.key,
          draft[parameter.key] ?? "",
          choices,
          changed,
        );
        control = choice.field;
        node = choice.node;
        reset = choice.reset;
      } else if (parameter.kind === "json" || parameter.kind === "identifier") {
        const input = parameter.kind === "json" ? el("textarea") : el("input");
        if (input instanceof document.defaultView!.HTMLTextAreaElement)
          input.rows = 5;
        input.className =
          parameter.kind === "json" ? "parameter-json" : "parameter-text";
        if (parameter.max_length != null)
          input.maxLength = parameter.max_length;
        bindProperty(input, "placeholder", () =>
          parameter.kind === "json"
            ? '{"type":"object","properties":{}}'
            : t("message.provider.default"),
        );
        bindAttribute(input, "aria-label", parameterLabel);
        input.dataset.parameter = parameter.key;
        input.value = draft[parameter.key] ?? "";
        input.oninput = input.onchange = () => changed(input.value);
        input.spellcheck = false;
        reset = (value) => {
          input.value = value;
        };
        control = node = input;
      } else {
        const number = el("input");
        number.type = "number";
        number.inputMode = parameter.kind === "integer" ? "numeric" : "decimal";
        if (parameter.min != null) number.min = parameter.min;
        if (parameter.max != null) number.max = parameter.max;
        number.step = parameter.step ?? "any";
        bindProperty(
          number,
          "placeholder",
          () => parameter.default || t("message.provider.default"),
        );
        bindAttribute(number, "aria-label", parameterLabel);
        number.dataset.parameter = parameter.key;
        number.value = draft[parameter.key] ?? "";
        number.oninput = number.onchange = () => changed(number.value);
        reset = (value) => {
          number.value = value;
        };
        control = node = number;
      }
      inputs.set(parameter.key, { node, reset });
      section(parameter.group, () =>
        bundled ? bundledLabel(parameter.group) : parameter.group,
      ).append(field(parameterLabel, parameterHelp, control));
    }
    function syncAvailability() {
      for (const parameter of descriptors) {
        const input = inputs.get(parameter.key);
        if (!input) continue;
        const enabled = parameterEnabled(parameter, draft, effort);
        input.node.toggleAttribute("disabled", !enabled);
        const row = input.node.closest<HTMLElement>(".model-parameter");
        row?.classList.toggle("is-inactive", !enabled);
        if (row)
          row.hidden =
            !enabled &&
            Object.keys(parameter.enabled_when ?? {}).some(
              (key) => key !== "reasoning.effort",
            );
      }
      for (const section of sections.values()) {
        const fields = Array.from(
          section.querySelectorAll<HTMLElement>(".model-parameter"),
        );
        section.hidden =
          fields.length > 0 && fields.every((field) => field.hidden);
      }
    }
    syncAvailability();
    if (!config?.levels.length && !descriptors.length)
      form.append(
        withText(
          el("p", () =>
            hostedMode() &&
            hostedChoice()?.model.limitations.includes(
              "parameter_metadata_not_configured",
            )
              ? t(
                  "message.model.settings.are.not.configured.by.the.service.for.this.model.and.route.choo",
                )
              : t(
                  "message.the.service.has.not.published.adjustable.parameters.for.this.model.and.route",
                ),
          ),
          () =>
            hostedMode() &&
            hostedChoice()?.model.limitations.includes(
              "parameter_metadata_not_configured",
            )
              ? t(
                  "message.model.settings.are.not.configured.by.the.service.for.this.model.and.route.choo",
                )
              : t(
                  "message.the.service.has.not.published.adjustable.parameters.for.this.model.and.route",
                ),
        ),
      );
    form.append(feedback);
    box.append(form);
    const actions = el("div");
    actions.className = "model-settings-actions";
    const reset = withText(
      button(
        () => t("message.reset.defaults"),
        () => {
          draft = {};
          effort = config?.default;
          for (const input of inputs.values()) {
            input.reset("");
            input.node.removeAttribute("aria-invalid");
          }
          if (effort) resetEffort?.(effort);
          syncAvailability();
          feedback.textContent = t(
            "message.defaults.restored.in.this.draft.apply.to.save",
          );
        },
      ),
      () => t("message.reset.defaults"),
    );
    const cancel = withText(
      button(() => t("message.cancel"), close),
      () => t("message.cancel"),
    );
    const apply = withText(
      button(
        () => t("message.apply.settings"),
        () => {
          void save();
        },
      ),
      () => t("message.apply.settings"),
    );
    apply.className = "primary-action";
    apply.disabled = reset.disabled =
      !config?.levels.length && !descriptors.length;
    actions.append(reset, cancel, apply);
    dialog?.querySelector(".view-navigation")?.replaceChildren(actions);
    observeExpandable(
      expand,
      overlay,
      form,
      () => settingsFullscreen,
      () => {
        settingsFullscreen = false;
        overlay?.classList.remove("settings-fullscreen");
        expand.setAttribute("aria-expanded", "false");
        bindAttribute(expand, "aria-label", () =>
          t("message.expand.model.settings"),
        );
        expand.innerHTML =
          '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/></svg>';
      },
    );
    async function save() {
      if (
        busy ||
        pending ||
        activeModelKey() !== openedModel ||
        !sameContext(context, openedContext)
      ) {
        bindText(feedback, () =>
          t(
            "message.the.conversation.changed.or.is.busy.reopen.settings.when.it.is.ready",
          ),
        );
        return;
      }
      for (const parameter of descriptors) {
        if (
          !parameterEnabled(parameter, draft, effort) &&
          draft[parameter.key] !== undefined &&
          !validParameter(parameter, draft[parameter.key])
        ) {
          delete draft[parameter.key];
          continue;
        }
        if (
          draft[parameter.key] !== undefined &&
          !validParameter(parameter, draft[parameter.key])
        ) {
          const input = inputs.get(parameter.key)!.node;
          input.setAttribute("aria-invalid", "true");
          input.focus();
          bindText(feedback, () =>
            parameter.kind === "json"
              ? t("message.enter.a.valid.json.schema.object")
              : parameter.kind === "identifier"
                ? t(
                    "message.use.letters.numbers.underscores.or.hyphens.for.p0",
                    { p0: parameter.label.toLowerCase() },
                  )
                : parameter.kind === "choice"
                  ? t("message.choose.a.supported.p0", {
                      p0: parameter.label.toLowerCase(),
                    })
                  : t("message.enter.p0.between.p1.and.p2p3", {
                      p0: parameter.label.toLowerCase(),
                      p1: parameter.min ?? t("validation.minimum"),
                      p2: parameter.max ?? t("validation.maximum"),
                      p3:
                        parameter.kind === "integer"
                          ? t("validation.wholeNumbers")
                          : "",
                    }),
          );
          return;
        }
      }
      for (const parameter of descriptors) {
        if (
          parameterEnabled(parameter, draft, effort) &&
          Object.keys(parameter.enabled_when ?? {}).some(
            (key) => key !== "reasoning.effort",
          ) &&
          draft[parameter.key] === undefined
        ) {
          const input = inputs.get(parameter.key)!.node;
          input.setAttribute("aria-invalid", "true");
          input.focus();
          bindText(feedback, () =>
            t("message.p0.is.required.for.the.selected.mode", {
              p0: parameter.label,
            }),
          );
          return;
        }
      }
      apply.disabled = reset.disabled = cancel.disabled = true;
      bindText(apply, () => t("message.applying"));
      const success = await applyParameters(draft, effort);
      if (!dialog?.contains(box)) return;
      if (success) {
        close();
        return;
      }
      bindText(
        feedback,
        () =>
          notice ||
          t(
            "message.settings.are.being.reconciled.check.the.connection.before.applying.again",
          ),
      );
      apply.disabled = reset.disabled = cancel.disabled = false;
      bindText(apply, () => t("message.apply.settings"));
    }
    form.onsubmit = (event) => {
      event.preventDefault();
      void save();
    };
  }
  function morphButton(
    text: TextValue,
    icon: "gear" | "dollar" | "help" | "handshake" | "server",
    action: () => void,
  ) {
    const b = button("", action);
    b.className = "morph-button";
    bindAttribute(b, "aria-label", () => readText(text));
    const image = el("span");
    image.className = "morph-icon";
    image.innerHTML = icons[icon];
    const caption = withText(el("span", readText(text)), () => readText(text));
    caption.className = "morph-label";
    b.append(image, caption);
    // The translated label determines its expanded width, including side padding.
    const measure = () => {
      const width = Math.ceil(caption.scrollWidth) + 24;
      b.style.setProperty("--nav-label", `${width}px`);
      reserveUtilityNavigation();
    };
    b.addEventListener("pointerenter", measure);
    b.addEventListener("focusin", measure);
    utilityLabelResize?.observe(caption);
    return b;
  }
  function reserveUtilityNavigation() {
    if (!utilities) return;
    const buttons = Array.from(
      utilities.querySelectorAll<HTMLElement>(".morph-button"),
    );
    if (!buttons.length) return;
    const circle = 34;
    const gap = 2;
    let activeWidth = circle;
    let widest = circle;
    for (const control of buttons) {
      const caption = control.querySelector<HTMLElement>(".morph-label");
      const width = Math.max(circle, (caption?.scrollWidth ?? 0) + 24);
      if (control.classList.contains("is-active")) activeWidth = width;
      else widest = Math.max(widest, width);
    }
    const back = utilityView === null ? 0 : circle + gap;
    const width =
      circle * buttons.length +
      gap * (buttons.length - 1) +
      widest +
      activeWidth -
      2 * circle +
      back;
    const reserved = `${Math.ceil(width)}px`;
    if (utilities.style.getPropertyValue("--nav-reserved") !== reserved)
      utilities.style.setProperty("--nav-reserved", reserved);
  }
  function utilityNavigation() {
    if (!utilities) {
      utilities = el("nav");
      utilities.className = "utilities";
      bindAttribute(utilities, "aria-label", () => t("message.shtabium.views"));
      utilityBack = button("", close);
      utilityBack.className = "utility-back";
      bindAttribute(utilityBack, "aria-label", () =>
        t("message.back.to.shtabium"),
      );
      tooltip(utilityBack, () => t("message.back"));
      utilityBack.innerHTML =
        '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m14 6-6 6 6 6" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>';
    }
    const profile = byokEnabled();
    if (utilityProfile !== profile || !utilities.childElementCount) {
      utilityProfile = profile;
      utilityLabelResize?.disconnect();
      utilities.replaceChildren(
        utilityBack!,
        morphButton(
          () => t("message.settings"),
          "gear",
          () => switchUtility(settings),
        ),
      );
      if (!profile)
        utilities.append(
          morphButton(
            () => t("message.top.up"),
            "dollar",
            () => switchUtility(topUp),
          ),
          morphButton(
            () => t("message.invite.earn"),
            "handshake",
            () => switchUtility(inviteAndEarn),
          ),
        );
      if (profile)
        utilities.append(
          morphButton(
            () => t("message.models"),
            "server",
            () => switchUtility(modelsView),
          ),
        );
      if (!profile)
        utilities.append(
          morphButton(
            () => t("message.support"),
            "help",
            () => switchUtility(support),
          ),
        );
    }
    return utilities;
  }
  function byokEnabled(value = snapshot) {
    // `byok` is the persisted provider configuration. The active connection
    // is selected independently and must remain stable while the current chat
    // keeps its own route.
    return (
      value?.connection_profile === "byok" ||
      (value?.connection_profile === undefined &&
        value?.selected.route === "byok")
    );
  }
  function byokProvidersChanged(previous: Snapshot | null, current: Snapshot) {
    // Credential and probe results can change without a config revision bump.
    return (
      JSON.stringify(previous?.byok?.providers) !==
      JSON.stringify(current.byok?.providers)
    );
  }
  function modelsView() {
    if (!byokEnabled()) return;
    const box = modal("Models");
    const overlay = box.closest<HTMLElement>(".overlay");
    overlay?.classList.add("settings-mode");
    box.classList.add("settings-view", "byok-models-view");
    const body = el("div");
    body.className = "settings-content byok-content";
    box.append(body);
    const expand = button("", () => {
      settingsFullscreen = !settingsFullscreen;
      syncExpansion();
      positionPopup();
    });
    expand.className = "support-fullscreen-button settings-fullscreen-button";
    function syncExpansion() {
      overlay?.classList.toggle("settings-fullscreen", settingsFullscreen);
      const label = settingsFullscreen
        ? t("message.collapse.models")
        : t("message.expand.models");
      bindAttribute(expand, "aria-label", () => label);
      expand.setAttribute("aria-expanded", String(settingsFullscreen));
      expand.innerHTML = settingsFullscreen
        ? '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>'
        : '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/></svg>';
      tooltip(expand, label);
    }
    syncExpansion();
    box.querySelector(".dialog-title")?.append(expand);
    refreshModelsView = mountByokModels(body, {
      document,
      formatMoney: (value) => displayAmount(value, 1, 4, false),
      currencyControl: (refresh) => currencyDisplaySwitch(refresh),
      hint: (target, text) => tooltip(target, text, true),
      providers: () => snapshot?.byok?.providers ?? [],
      mutate: async (command, preserveSurface) => {
        // Models is a long-lived workspace. Local BYOK operations update the
        // snapshot in place; rebuilding the injected panel collapses Expanded
        // mode and interrupts key/model editing.
        const result = await invoke(command, preserveSurface ?? true);
        if (!result || unsettled(result))
          throw Error(
            command.command === "byok_provider_validate"
              ? t("byok.testTimeout")
              : t(
                  "message.operation.is.still.being.reconciled.wait.before.retrying",
                ),
          );
        if (result.error) throw Error(result.error.message);
      },
      storeKey: client.storeByokCredential?.bind(client),
      select: (provider, model) => {
        close();
        selectByok(provider.id, model.id);
      },
      addCustom: () => switchUtility(addProviderView),
    });
    observeExpandable(
      expand,
      overlay,
      body,
      () => settingsFullscreen,
      () => {
        settingsFullscreen = false;
        syncExpansion();
      },
    );
  }
  function mountSettingsExpansion(
    box: HTMLElement,
    scrollTarget: HTMLElement,
    name: string,
  ) {
    const overlay = box.closest<HTMLElement>(".overlay");
    const expand = button("", () => {
      settingsFullscreen = !settingsFullscreen;
      sync();
      positionPopup();
    });
    expand.className = "support-fullscreen-button settings-fullscreen-button";
    function sync() {
      overlay?.classList.toggle("settings-fullscreen", settingsFullscreen);
      const label = `${settingsFullscreen ? t("message.collapse") : t("message.expand")} ${name}`;
      bindAttribute(expand, "aria-label", () => label);
      expand.setAttribute("aria-expanded", String(settingsFullscreen));
      expand.innerHTML = settingsFullscreen
        ? '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>'
        : '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/></svg>';
      tooltip(expand, label);
    }
    sync();
    box.querySelector(".dialog-title")?.append(expand);
    scrollTarget.addEventListener("scroll", () => closePicker?.(true));
    observeExpandable(
      expand,
      overlay,
      scrollTarget,
      () => settingsFullscreen,
      () => {
        settingsFullscreen = false;
        sync();
      },
    );
  }
  function addProviderView() {
    const box = modal("Add provider");
    const back = box.querySelector<HTMLButtonElement>(".dialog-back");
    if (back) {
      bindAttribute(back, "aria-label", () => t("message.back.to.models.2"));
      back.onclick = () => switchUtility(modelsView);
    }
    const form = el("form");
    const overlay = box.closest<HTMLElement>(".overlay");
    overlay?.classList.add("settings-mode");
    box.classList.add("settings-view");
    form.className = "settings-content byok-custom-form";
    form.id = "byok-add-provider-form";
    ((form.innerHTML =
      '<p class="settings-intro"><span data-i18n="message.connect.an.openai.compatible.endpoint.your.key.is.saved.in.the.os.vault">Connect an OpenAI-compatible endpoint. Your key is saved in the OS vault.</span></p><label class="field"><span data-i18n="message.name">Name</span><input name="name" required maxlength="100"></label><label class="field"><span data-i18n="message.endpoint">Endpoint</span><input name="baseUrl" required placeholder="https://api.example.com/v1"></label><label class="field"><span data-i18n="message.protocol">Protocol</span><select name="protocol"><option value="responses">Responses</option><option value="chat_completions">Chat Completions</option></select></label><label class="field"><span data-i18n="message.model.id">Model ID</span><input name="model" required maxlength="256"></label><label class="field"><span data-i18n="message.input.price.1m.tokens.optional">Input price / 1M tokens · optional</span><input name="input" inputmode="decimal" placeholder="—"></label><label class="field"><span data-i18n="message.output.price.1m.tokens.optional">Output price / 1M tokens · optional</span><input name="output" inputmode="decimal" placeholder="—"></label><label class="field"><span data-i18n="message.api.key">API key</span><input name="secret" type="password" autocomplete="new-password" required></label><button class="primary" type="submit"><span data-i18n="message.connect.provider">Connect provider</span></button><p class="settings-feedback" role="status"></p>'),
      bindMarkup(form));
    const fieldError = (
      field: HTMLInputElement | HTMLSelectElement,
      message: string,
    ) => {
      let error =
        field.parentElement?.querySelector<HTMLElement>(".byok-field-error");
      if (!error) {
        error = document.createElement("small");
        error.className = "byok-field-error";
        error.setAttribute("role", "alert");
        field.parentElement?.append(error);
      }
      bindText(error, () => message);
      field.setAttribute("aria-invalid", "true");
      const timer = (
        field as HTMLInputElement & {
          __errorTimer?: ReturnType<typeof setTimeout>;
        }
      ).__errorTimer;
      if (timer) clearTimeout(timer);
      (
        field as HTMLInputElement & {
          __errorTimer?: ReturnType<typeof setTimeout>;
        }
      ).__errorTimer = setTimeout(() => {
        error?.replaceChildren();
        field.removeAttribute("aria-invalid");
      }, 4800);
    };
    const validateProviderForm = () => {
      let first: HTMLInputElement | HTMLSelectElement | null = null;
      form
        .querySelectorAll<HTMLInputElement | HTMLSelectElement>("input,select")
        .forEach((field) => {
          if (field.type !== "hidden") {
            field.value = field.value.trim();
            field.removeAttribute("aria-invalid");
            field.parentElement?.querySelector(".byok-field-error")?.remove();
          }
          let message = "";
          if (field.required && !field.value)
            message = t("message.this.field.is.required");
          else if (
            field.type === "url" &&
            field.value &&
            !/^https?:\/\//i.test(field.value)
          )
            message = t("message.enter.a.valid.http.s.url");
          else if (
            field.type === "number" &&
            field.value &&
            !Number.isFinite(Number(field.value))
          )
            message = t("message.enter.a.valid.number");
          if (message) {
            fieldError(field, message);
            first ??= field;
          }
        });
      (first as HTMLElement | null)?.focus();
      return !first;
    };
    const protocolSelect = form.querySelector<HTMLSelectElement>(
      'select[name="protocol"]',
    )!;
    const protocolField = protocolSelect.closest<HTMLElement>(".field")!;
    const protocolValue = document.createElement("input");
    protocolValue.type = "hidden";
    protocolValue.name = "protocol";
    protocolValue.value = "responses";
    protocolField.replaceChildren(
      picker(
        t("message.protocol"),
        "responses",
        [
          {
            value: "responses",
            label: "Responses",
            detail: "OpenAI-compatible",
          },
          {
            value: "chat_completions",
            label: "Chat Completions",
            detail: "OpenAI-compatible",
          },
        ],
        (value) => {
          protocolValue.value = value;
        },
        false,
        true,
      ),
      protocolValue,
    );
    const submit = form.querySelector<HTMLButtonElement>(
      'button[type="submit"]',
    )!;
    submit.className = "view-action byok-connect-provider";
    submit.setAttribute("form", form.id);
    overlay?.querySelector(".view-navigation")?.append(submit);
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      if (!validateProviderForm()) return;
      const data = new FormData(form);
      let secret = String(data.get("secret") ?? "");
      data.delete("secret");
      (form.elements.namedItem("secret") as HTMLInputElement).value = "";
      const providerId = String(data.get("name"))
        .toLowerCase()
        .replace(/[^a-z0-9_.-]+/g, "-");
      const feedback = form.querySelector<HTMLElement>(".settings-feedback")!;
      bindText(feedback, () => t("message.validating.configuration"));
      submit.disabled = true;
      void invoke({
        command: "byok_provider_create",
        payload: {
          provider: {
            provider_id: providerId,
            name: String(data.get("name")),
            base_url: String(data.get("baseUrl")),
            protocol: data.get("protocol"),
            model_id: String(data.get("model")),
            input_price: String(data.get("input")),
            output_price: String(data.get("output")),
            secret_present: false,
          },
        },
      } as Command)
        .then(async (created) => {
          if (!created || created.error)
            throw Error(
              created?.error?.message ??
                t("message.provider.save.is.still.being.reconciled"),
            );
          if (!secret || !client.storeByokCredential)
            throw Error(t("message.secure.credential.channel.unavailable.2"));
          try {
            await client.storeByokCredential(providerId, secret);
          } finally {
            secret = "";
          }
          const stored = await invoke({
            command: "byok_credential_status",
            payload: { provider_id: providerId },
          } as Command);
          if (!stored || stored.error)
            throw Error(
              stored?.error?.message ??
                t("message.credential.status.is.unavailable"),
            );
          const validated = await invoke({
            command: "byok_provider_validate",
            payload: { provider_id: providerId },
          });
          if (!validated || unsettled(validated) || validated.error)
            throw Error(validated?.error?.message ?? t("byok.testTimeout"));
          bindText(feedback, () =>
            t(
              "message.provider.connected.desktop.compatibility.remains.unverified",
            ),
          );
          form.append(
            withText(
              button(
                () => t("message.view.models"),
                () => switchUtility(modelsView),
              ),
              () => t("message.view.models"),
            ),
          );
        })
        .catch((error) => {
          bindText(feedback, () =>
            error instanceof Error
              ? error.message
              : t("message.connection.unavailable"),
          );
        })
        .finally(() => {
          secret = "";
          submit.disabled = false;
        });
    });
    box.append(form);
    mountSettingsExpansion(box, form, t("message.add.provider"));
  }
  function switchUtility(open: () => void) {
    transitionView(open);
  }
  function syncUtilityNavigation() {
    if (!utilities) return;
    utilities.classList.toggle("is-secondary", utilityView !== null);
    utilityBack!.classList.toggle("is-visible", utilityView !== null);
    utilityBack!.tabIndex = utilityView === null ? -1 : 0;
    utilityBack!.setAttribute("aria-hidden", String(utilityView === null));
    for (const control of Array.from(
      utilities.querySelectorAll(".morph-button"),
    )) {
      const active =
        control.getAttribute("aria-label") === ownedLabel(utilityView ?? "");
      control.classList.toggle("is-active", active);
      if (active) control.setAttribute("aria-current", "page");
      else control.removeAttribute("aria-current");
    }
    reserveUtilityNavigation();
  }
  type NavigationFrame = {
    node: HTMLElement;
    width: string;
    flexBasis: string;
    marginRight: string;
    opacity: string;
    transform: string;
  };
  function captureNavigation(): NavigationFrame[] {
    if (!utilities || !document.defaultView) return [];
    if (
      !utilities.getClientRects().length ||
      utilities.closest<HTMLElement>(".popup")?.hidden
    ) {
      utilities.classList.add("is-transitioning");
      utilities
        .querySelectorAll<HTMLElement>("button,.morph-icon,.morph-label")
        .forEach((node) => node.getAnimations?.().forEach((a) => a.cancel()));
      return [];
    }
    const frames = Array.from(
      utilities.querySelectorAll<HTMLElement>(
        ".utility-back,.morph-button,.morph-icon,.morph-label",
      ),
    ).map((node) => {
      const style = document.defaultView!.getComputedStyle(node);
      return {
        node,
        width: style.width,
        flexBasis: style.flexBasis,
        marginRight: style.marginRight,
        opacity: style.opacity,
        transform: style.transform,
      };
    });
    utilities.classList.add("is-transitioning");
    for (const frame of frames)
      frame.node.getAnimations?.().forEach((a) => a.cancel());
    return frames;
  }
  let navigationAnimationRevision = 0;
  function animateNavigation(frames: NavigationFrame[]) {
    if (!utilities || !document.defaultView) return;
    const reduced = document.defaultView.matchMedia?.(
      "(prefers-reduced-motion: reduce)",
    ).matches;
    const animations: Animation[] = [];
    const revision = ++navigationAnimationRevision;
    if (!reduced) {
      for (const {
        node,
        width,
        flexBasis,
        marginRight,
        opacity,
        transform,
      } of frames) {
        if (!node.animate) continue;
        const target = document.defaultView.getComputedStyle(node);
        const sizing = node.matches(".utility-back,.morph-button");
        animations.push(
          node.animate(
            [
              {
                ...(sizing ? { width, flexBasis, marginRight } : {}),
                opacity,
                transform,
              },
              {
                ...(sizing
                  ? {
                      width: target.width,
                      flexBasis: target.flexBasis,
                      marginRight: target.marginRight,
                    }
                  : {}),
                opacity: target.opacity,
                transform: target.transform,
              },
            ],
            { duration: 380, easing: "cubic-bezier(.22,1,.36,1)" },
          ),
        );
      }
    }
    const navigation = utilities;
    if (!animations.length) {
      // Commit resting geometry while transitions are suppressed on first open.
      navigation.getBoundingClientRect();
      navigation.classList.remove("is-transitioning");
    } else
      void Promise.allSettled(animations.map((a) => a.finished)).then(() => {
        if (revision === navigationAnimationRevision)
          navigation.classList.remove("is-transitioning");
      });
  }
  function support() {
    supportTicket();
  }
  function supportTicket(initialTicketId?: string) {
    const box = modal("Support");
    box.classList.add("support-chat-view");
    const overlay = box.closest<HTMLElement>(".overlay");
    const supportPopup = overlay?.closest<HTMLElement>(".popup");
    supportPopup?.style.setProperty(
      "background",
      "var(--bridge-bg)",
      "important",
    );
    supportPopup?.style.setProperty("border", "0", "important");
    supportPopup?.style.setProperty("box-shadow", "none", "important");
    const title = box.querySelector<HTMLElement>(".dialog-title");
    const titleLabel = title?.querySelector<HTMLElement>("span");
    if (titleLabel) bindText(titleLabel, () => t("message.shtabium.support"));
    const fullscreen = button("", () => {
      supportFullscreen = !supportFullscreen;
      overlay?.classList.toggle("support-fullscreen", supportFullscreen);
      fullscreen.setAttribute("aria-expanded", String(supportFullscreen));
      bindAttribute(fullscreen, "aria-label", () =>
        supportFullscreen
          ? t("message.collapse.support.chat")
          : t("message.expand.support.chat"),
      );
      fullscreen.innerHTML = supportFullscreen
        ? '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>'
        : '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/></svg>';
      positionPopup();
    });
    fullscreen.className = "support-fullscreen-button";
    bindAttribute(fullscreen, "aria-label", () =>
      t("message.expand.support.chat"),
    );
    fullscreen.setAttribute("aria-expanded", "false");
    fullscreen.innerHTML =
      '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/></svg>';
    tooltip(fullscreen, () => t("message.expand.chat"));
    title?.append(fullscreen);

    const intro = withText(
      el("p", () => t("support.replyExpectation")),
      () => t("support.replyExpectation"),
    );
    intro.className = "support-intro";
    const messages = el("div");
    messages.className = "support-messages";
    bindAttribute(messages, "aria-label", () => t("message.support.messages"));
    const downloadNotice = el("small");
    downloadNotice.className = "support-download-notice";
    downloadNotice.setAttribute("role", "status");
    downloadNotice.hidden = true;
    messages.before(downloadNotice);
    let downloadNoticeTimer: ReturnType<typeof setTimeout> | undefined;
    const announceDownloadStarted = () => {
      bindText(downloadNotice, () => t("support.downloadStarted"));
      downloadNotice.hidden = false;
      if (downloadNoticeTimer) clearTimeout(downloadNoticeTimer);
      downloadNoticeTimer = setTimeout(() => {
        downloadNotice.hidden = true;
      }, 4500);
    };
    const datePill = withText(
      el("span", () => t("message.october.18")),
      () => t("message.october.18"),
    );
    datePill.className = "support-date-pill";
    datePill.setAttribute("aria-hidden", "true");
    const newDivider = withText(
      el("div", () => t("message.new.messages")),
      () => t("message.new.messages"),
    );
    newDivider.className = "support-unread-divider";
    const historyToggle = withText(
      button(
        () => t("message.show.history"),
        () => {
          if (olderLoaded) return;
          const position = demoViewport!.capture();
          olderLoaded = true;
          historyToggle.before(...olderMessages);
          bindText(historyToggle, () => t("message.previous.messages"));
          bindAttribute(historyToggle, "aria-label", () =>
            t("message.previous.messages"),
          );
          historyToggle.setAttribute("aria-expanded", "true");
          historyToggle.remove();
          demoViewport!.restore(position, true);
        },
      ),
      () => t("message.show.history"),
    );
    historyToggle.className = "support-history-divider";
    bindAttribute(historyToggle, "aria-label", () => t("message.show.history"));
    const message = (
      text: string,
      side: "user" | "operator" | "system",
      time: string,
      extra?: HTMLElement,
    ) => {
      const row = el("article");
      row.className = `support-message support-message-${side}`;
      const body = withText(el("div", text), () => text);
      body.className = "support-message-body";
      row.append(body);
      if (extra) row.append(extra);
      const footer = el("div");
      footer.className = "support-delivery-footer";
      const sentAt = withText(el("time", time), () => time);
      if (side === "user") sentAt.dataset.tooltip = "Delivered";
      footer.append(sentAt);
      if (side === "user") {
        row.dataset.deliveryState = "sent";
        const delivery = el("span");
        delivery.className = "support-delivery-indicator";
        delivery.dataset.appearance = "sent";
        delivery.dataset.tooltip = "Delivered";
        delivery.setAttribute("aria-label", "Delivered");
        const label = withText(el("span", "Delivered"), () => "Delivered");
        label.className = "support-delivery-label";
        label.setAttribute("role", "status");
        const glyph = el("span");
        glyph.className = "support-delivery-glyph";
        glyph.setAttribute("aria-hidden", "true");
        const icon = document.createElementNS(
          "http://www.w3.org/2000/svg",
          "svg",
        );
        icon.setAttribute("viewBox", "0 0 14 14");
        icon.setAttribute("aria-hidden", "true");
        const path = document.createElementNS(icon.namespaceURI, "path");
        path.setAttribute("d", "m2.5 7 3 3 6-6");
        icon.append(path);
        glyph.append(icon);
        delivery.append(label, glyph);
        footer.append(delivery);
      }
      row.append(footer);
      return row;
    };
    const imageCard = (label: string, sourceUrl?: string) => {
      // Demo attachments must work under the packaged landing's offline CSP.
      // Keep both the preview and its open action local, with no third-party request.
      const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
      svg.setAttribute("viewBox", "0 0 640 360");
      const background = document.createElementNS(svg.namespaceURI, "rect");
      background.setAttribute("width", "640");
      background.setAttribute("height", "360");
      background.setAttribute("fill", "#454545");
      const caption = document.createElementNS(svg.namespaceURI, "text");
      caption.setAttribute("x", "320");
      caption.setAttribute("y", "185");
      caption.setAttribute("text-anchor", "middle");
      caption.setAttribute("fill", "#f4f4f4");
      caption.setAttribute("font-family", "sans-serif");
      caption.setAttribute("font-size", "28");
      caption.textContent = label;
      svg.append(background, caption);
      const url =
        sourceUrl ??
        "data:image/svg+xml," +
          encodeURIComponent(
            new document.defaultView!.XMLSerializer().serializeToString(svg),
          );
      const card = el("a");
      card.className = "support-file-card support-image-card";
      card.href = url;
      card.target = "_blank";
      card.rel = "noreferrer";
      const image = el("img") as HTMLImageElement;
      image.src = url;
      image.alt = label;
      image.loading = "lazy";
      card.append(
        image,
        withText(el("span", label), () => label),
      );
      return card;
    };
    const fileCard = (name: string, meta: string) => {
      const card = el("div");
      card.className = "support-file-card";
      card.append(
        withText(el("strong", name), () => name),
        withText(el("small", meta), () => meta),
      );
      return card;
    };
    const currentMessages = client.developmentMode
      ? [
          message(
            "Hi! Thanks for reaching out. What can we help with today?",
            "operator",
            "18:16",
          ),
          message(
            "I’m setting up a workspace, but a couple of launcher settings aren’t behaving as expected.",
            "user",
            "18:17",
          ),
          message(
            "I can help with that. Could you share a screenshot and the latest diagnostic log?",
            "operator",
            "18:18",
          ),
          message(
            "Here’s the launcher settings screen and the log from the same attempt.",
            "user",
            "18:20",
            imageCard("launcher-settings.png"),
          ),
          message(
            "Thanks, I’ve got both. I’ll check the settings flow and the log together.",
            "operator",
            "18:22",
            fileCard("launcher-diagnostics.log", t("message.text.log.24.kb")),
          ),
        ]
      : [];
    const olderMessages = client.developmentMode
      ? [
          message(
            "I’m setting up my workspace and can’t tell which launcher options apply to this session.",
            "user",
            "17:24",
          ),
          message(
            "No problem. Share what you’re seeing and we’ll walk through it together.",
            "operator",
            "17:26",
          ),
          message(
            "Here’s a screenshot of the settings panel I’m looking at.",
            "user",
            "17:28",
            imageCard("workspace.png"),
          ),
        ]
      : [];
    if (client.developmentMode)
      olderMessages.push(
        message(
          "This is the screen I see after choosing the launch option.",
          "user",
          "17:30",
          imageCard("launch-options.png"),
        ),
        message(
          "I’ve added the diagnostic excerpt from the same attempt.",
          "user",
          "17:32",
          fileCard("launcher-diagnostics.log", t("message.text.log.24.kb")),
        ),
        ...Array.from({ length: 10 }, (_, index) =>
          message(
            index % 2
              ? "That fixed it. I’ll keep the conversation open in case anything else comes up."
              : "One more detail: the same behavior happens after a fresh restart.",
            index % 2 ? "operator" : "user",
            `17:${String(34 + index).padStart(2, "0")}`,
          ),
        ),
      );
    if (client.developmentMode)
      messages.append(
        historyToggle,
        datePill,
        currentMessages[0],
        currentMessages[1],
        currentMessages[2],
        newDivider,
        currentMessages[3],
        currentMessages[4],
      );
    const demoViewport = client.developmentMode
      ? supportViewport(messages)
      : undefined;
    if (demoViewport)
      expansionCleanups.add(mountSupportDeliveryTooltips(messages));
    if (demoViewport) {
      messages
        .querySelectorAll<HTMLElement>(".support-message")
        .forEach((row, index) => {
          row.dataset.supportRow = String(index);
        });
      expansionCleanups.add(demoViewport.dispose);
      document.defaultView!.requestAnimationFrame(() => {
        if (messages.isConnected)
          demoViewport.restore({ ...demoViewport.capture(), bottom: true });
      });
    }
    let olderLoaded = false;
    const disposeDatePill = bindSupportDatePill(messages, datePill);
    expansionCleanups.add(disposeDatePill);

    const form = el("form");
    form.id = "support-composer";
    form.className = "support-composer support-form support-composer-surface";
    const messageInput = el("textarea");
    messageInput.className = "support-composer-input";
    messageInput.classList.add("bridge-scroll-surface");
    let resizeSupportInput = () => {};
    bindProperty(messageInput, "placeholder", () =>
      t("message.please.write.down.your.problem.or.feature.suggestion"),
    );
    bindAttribute(messageInput, "aria-label", () => t("message.message"));
    messageInput.rows = 1;
    messageInput.required = true;
    messageInput.maxLength = SUPPORT_LIMITS.maxMessageCharacters;
    const files = el("input");
    files.type = "file";
    files.multiple = true;
    files.accept = supportWidgetExtensions
      .map((extension) => "." + extension)
      .join(",");
    files.hidden = true;
    const attachmentNames = el("div");
    attachmentNames.className = "attachment-names";
    const error = el("small");
    error.className = "support-limit-error";
    error.hidden = true;
    let selectedFiles: File[] = [];
    const showError = (text: string) => {
      bindText(error, () => text);
      error.hidden = !text;
    };
    const updateFiles = (
      list: FileList | File[] | null = files.files,
      includeInput = true,
    ) => {
      const accepted: File[] = [];
      const errors: string[] = [];
      const incoming = includeInput ? Array.from(list ?? []) : [];
      for (const file of [...selectedFiles, ...incoming]) {
        if (
          accepted.some(
            (other) => other.name === file.name && other.size === file.size,
          )
        )
          continue;
        const problem = validateSupportAttachment(file);
        if (problem) errors.push(`${file.name}: ${problem}`);
        else accepted.push(file);
      }
      if (accepted.length > SUPPORT_LIMITS.maxAttachmentsPerMessage) {
        errors.push(
          t("message.you.can.attach.up.to.p0.files", {
            p0: SUPPORT_LIMITS.maxAttachmentsPerMessage,
          }),
        );
        accepted.splice(SUPPORT_LIMITS.maxAttachmentsPerMessage);
      }
      selectedFiles = accepted;
      attachmentNames.replaceChildren(
        ...selectedFiles.map((file, index) => {
          const chip = el("div");
          chip.className = "attachment-chip";
          chip.setAttribute("data-file-index", String(index));
          chip.append(
            withText(el("strong", file.name), () => file.name),
            withText(
              el("small", () =>
                t("message.p0.kb", {
                  p0: Math.max(1, Math.round(file.size / 1024)),
                }),
              ),
              () =>
                t("message.p0.kb", {
                  p0: Math.max(1, Math.round(file.size / 1024)),
                }),
            ),
          );
          if (file.type.startsWith("image/")) {
            const image = el("img") as HTMLImageElement;
            image.src = URL.createObjectURL(file);
            image.alt = file.name;
            image.onload = () => URL.revokeObjectURL(image.src);
            chip.prepend(image);
          }
          const remove = button("", () => {
            selectedFiles = selectedFiles.filter(
              (_, fileIndex) => fileIndex !== index,
            );
            updateFiles(null, false);
          });
          remove.type = "button";
          remove.className = "attachment-remove";
          bindAttribute(remove, "aria-label", () =>
            t("message.remove.p0", { p0: file.name }),
          );
          remove.innerHTML =
            '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m7 7 10 10M17 7 7 17" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>';
          chip.append(remove);
          return chip;
        }),
      );
      showError(errors.join(" "));
    };
    const actions = el("div");
    actions.className = "support-composer-actions";
    const attach = button("", () => files.click());
    attach.className = "support-icon-button";
    bindAttribute(attach, "aria-label", () =>
      t("message.attach.files.or.images"),
    );
    attach.innerHTML =
      '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m8.5 12.8 6.7-6.7a3.2 3.2 0 0 1 4.5 4.5l-7.9 7.9a5 5 0 0 1-7.1-7.1l7.6-7.6" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/></svg>';
    const emojiPanel = el("div");
    const emoji = button("", () => {});
    emoji.className = "support-icon-button";
    bindAttribute(emoji, "aria-label", () => t("message.add.emoji"));
    emoji.setAttribute("aria-expanded", "false");
    emoji.innerHTML =
      '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><circle cx="12" cy="12" r="8.5" stroke="currentColor" stroke-width="1.6"/><path d="M8.5 14.2c1 1.2 2.2 1.8 3.5 1.8s2.5-.6 3.5-1.8M8.8 9.6h.1m6.2 0h.1" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>';
    emoji.addEventListener("pointerdown", (event) => event.stopPropagation());
    const emojiPicker = mountSupportEmojiPicker({
      document,
      host: root,
      panel: emojiPanel,
      trigger: emoji,
      input: messageInput,
      boundary: supportPopup ?? undefined,
    });
    expansionCleanups.add(() => emojiPicker.dispose());
    let sendHosted: (() => Promise<void>) | undefined;
    const emojiAnchor = el("span");
    emojiAnchor.className = "support-emoji-anchor";
    const send = button("", () => {
      if (!client.developmentMode) {
        void sendHosted?.();
        return;
      }
      const text = messageInput.value.trim();
      const problem = validateSupportMessage(messageInput.value);
      if (!text || problem) {
        if (problem) showError(problem);
        messageInput.focus();
        return;
      }
      const attachments = selectedFiles.map((file) => {
        if (file.type.startsWith("image/")) {
          return imageCard(file.name, URL.createObjectURL(file));
        }
        return fileCard(
          file.name,
          t("message.p0.p1.kb", {
            p0: file.type || t("common.file"),
            p1: Math.max(1, Math.round(file.size / 1024)),
          }),
        );
      });
      const bubble = message(text, "user", t("message.now"), attachments[0]);
      if (attachments.length > 1) bubble.append(...attachments.slice(1));
      bubble.classList.add("is-sending");
      messages.append(bubble);
      send.classList.add("is-sending");
      messageInput.value = "";
      resizeSupportInput();
      selectedFiles = [];
      files.value = "";
      attachmentNames.replaceChildren();
      showError("");
      messages.scrollTo({ top: messages.scrollHeight, behavior: "smooth" });
      setTimeout(() => {
        bubble.classList.remove("is-sending");
        send.classList.remove("is-sending");
      }, 260);
    });
    send.className = "support-send-button";
    bindAttribute(send, "aria-label", () => t("message.send.message"));
    send.innerHTML =
      '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m4 5 16 7-16 7 3-7-3-7Z" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><path d="M7 12h13" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/></svg>';
    emojiAnchor.append(emoji);
    actions.append(attach, emojiAnchor, send);
    form.append(messageInput, actions, files, attachmentNames, error);
    const utilityNav = overlay?.querySelector<HTMLElement>(".view-navigation");
    const supportButton = utilityNav?.querySelector<HTMLButtonElement>(
      '[aria-label="Support"]',
    );
    utilityNav?.classList.add("support-composer-nav");
    utilityNav
      ?.querySelectorAll<HTMLElement>(".morph-button")
      .forEach((node) => {
        if (node !== supportButton) node.classList.add("support-nav-hidden");
      });
    supportButton?.classList.add("support-nav-transformed");
    form.classList.add("support-nav-composer");
    supportButton?.setAttribute("aria-hidden", "true");
    supportButton?.setAttribute("tabindex", "-1");
    utilityNav?.append(form);
    const supportOverlay = overlay;
    supportOverlay?.classList.add("support-mode");
    const supportComposer = mountSupportComposer(messageInput, form);
    resizeSupportInput = supportComposer.resize;
    expansionCleanups.add(supportComposer.dispose);
    resizeSupportInput();
    // Keep the picker outside the transformed composer/overlay clipping chain.
    // It remains in the same shadow root, so styling and lifecycle stay owned
    // by Bridge while its fixed layer can never be clipped by the chat card.
    positionPopup();
    supportOverlay?.addEventListener("pointerdown", (event) => {
      const target = event.target as Node;
      if (!emojiPanel.contains(target) && target !== emoji) {
        emojiPicker.close();
      }
    });
    files.onchange = () => updateFiles();
    form.onsubmit = (event) => {
      event.preventDefault();
      send.click();
    };
    messageInput.addEventListener("input", () => {
      resizeSupportInput();
      if (messageInput.value.length > SUPPORT_LIMITS.maxMessageCharacters)
        showError(
          t("message.messages.must.be.p0.characters.or.shorter", {
            p0: SUPPORT_LIMITS.maxMessageCharacters.toLocaleString(
              currentLocale(),
            ),
          }),
        );
    });
    messageInput.addEventListener("keydown", (event) => {
      if (
        event.key === "Escape" &&
        emojiPanel.classList.contains("is-visible")
      ) {
        emojiPicker.close(true);
        return;
      }
      if (event.key === "Enter" && !event.shiftKey) {
        event.preventDefault();
        send.click();
      }
    });
    messageInput.addEventListener("paste", (event) => {
      const pasted = Array.from(event.clipboardData?.files ?? []);
      if (pasted.length) {
        event.preventDefault();
        updateFiles(pasted);
      }
    });
    attach.ondragover = (event) => {
      event.preventDefault();
      attach.classList.add("is-dragging");
    };
    attach.ondragleave = () => attach.classList.remove("is-dragging");
    attach.ondrop = (event) => {
      event.preventDefault();
      attach.classList.remove("is-dragging");
      updateFiles(event.dataTransfer?.files ?? null);
    };
    box.append(intro, messages);
    observeExpandable(
      fullscreen,
      overlay,
      messages,
      () => supportFullscreen,
      () => {
        supportFullscreen = false;
        overlay?.classList.remove("support-fullscreen");
        fullscreen.setAttribute("aria-expanded", "false");
        bindAttribute(fullscreen, "aria-label", () => t("message.expand.chat"));
        fullscreen.innerHTML =
          '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/></svg>';
      },
    );
    if (!client.developmentMode) {
      messages.replaceChildren();
      const customerId =
        snapshot?.hosted_customer_id ?? snapshot?.hosted_catalog?.customerId;
      const context = snapshot && structuredClone(snapshot.context);
      const sessionActive = () =>
        !disposed &&
        !!snapshot &&
        !!context &&
        sameContext(context, snapshot.context) &&
        (snapshot.hosted_customer_id ?? snapshot.hosted_catalog?.customerId) ===
          customerId;
      const active = () => opened && box.isConnected && sessionActive();
      const bindSupport = (ownerId: string) => {
        if (!context || !active()) return;
        try {
          const binding = bindHostedSupport({
            readMessages: async (ids) => {
              if (!customerId || !sessionActive()) return;
              const seen = new Set(ids);
              const notices = [
                ...hostedInbox.notices.values(),
                ...(snapshot?.hosted_feed?.notices ?? []).map((n) => ({
                  ...n,
                  type: n.noticeType,
                })),
              ].filter(
                (n) =>
                  n.type === "support.reply" &&
                  n.readAt === null &&
                  seen.has(
                    n.sourceOutcome.replace(
                      /^support(?:\.widget)?\.reply:/,
                      "",
                    ),
                  ),
              );
              if (!notices.length) return;
              const readAt = new Date().toISOString();
              for (const notice of notices)
                supportConversationReads.add(notice.id);
              // The successful conversation read already owns the canonical
              // acknowledgement. A second generic notification mutation would
              // reintroduce independent support read state.
              observeHostedFeed({
                kind: "notice_states",
                items: notices.map((n) => ({ id: n.id, readAt })),
              });
              hostedFeedSignature = "";
              render(false);
            },
            client,
            context,
            customerId: ownerId,
            document,
            active,
            sessionActive,
            initialTicketId,
            messages,
            input: messageInput,
            send,
            showError,
            downloadStarted: announceDownloadStarted,
            message,
            fileCard,
            historyToggle,
            datePill,
            newDivider,
            selectedFiles: () => selectedFiles,
            clearDraft: () => {
              messageInput.value = "";
              resizeSupportInput();
              selectedFiles = [];
              files.value = "";
              attachmentNames.replaceChildren();
            },
          });
          sendHosted = binding.send;
          expansionCleanups.add(binding.dispose);
        } catch {
          send.disabled = true;
          showError(
            t(
              "message.support.recovery.storage.is.unavailable.reopen.support.to.retry",
            ),
          );
        }
      };
      if (client.support && context) {
        if (customerId) bindSupport(customerId);
        else {
          send.disabled = true;
          void client
            .support({
              api_version: 1,
              context,
              customer_id: "guest",
              request_id: "support-session-" + crypto.randomUUID(),
              action: { action: "widget_session" },
            })
            .then((reply) => {
              if (reply.result.kind !== "widget_session")
                throw Error("Invalid support session");
              bindSupport(reply.result.owner_id);
            })
            .catch(() => {
              if (active())
                showError(
                  t(
                    "message.support.is.temporarily.unavailable.try.again.shortly",
                  ),
                );
            });
        }
      } else {
        send.disabled = true;
        showError(
          t("message.support.is.temporarily.unavailable.try.again.shortly"),
        );
      }
    }
    messageInput.focus({ preventScroll: true });
  }
  const tooltipNodes = new WeakMap<HTMLElement, HTMLElement>();
  const activeTooltips = new Map<HTMLElement, () => void>();
  function cleanupTooltips(preservePinned = false) {
    for (const [tip, cleanup] of activeTooltips) {
      if (!preservePinned || !pinnedTooltips.has(tip)) cleanup();
    }
  }
  function tooltip(
    trigger: HTMLElement,
    content: TextValue | HTMLElement,
    above = false,
  ) {
    const initial = readText(content);
    const contextual =
      typeof initial !== "string" &&
      initial.classList.contains("context-tooltip");
    const pricing =
      typeof initial !== "string" &&
      initial.classList.contains("price-tooltip");
    const existing = tooltipNodes.get(trigger);
    const tip = existing ?? el("span");
    // A telemetry update refreshes content, not the open/pinned interaction state.
    tip.classList.add("hover-box");
    tip.classList.toggle("context-hover", contextual);
    tip.classList.toggle("price-hover", pricing);
    if (typeof initial === "string") {
      bindText(tip, () => readText(content) as string);
    } else {
      // Retain the actual bound subtree; cloning drops locale bindings.
      tip.replaceChildren(initial);
    }
    bindAttribute(trigger, "aria-description", () => {
      const value = readText(content);
      return typeof value === "string" ? value : (value.textContent ?? "");
    });
    if (existing) return;
    tooltipNodes.set(trigger, tip);
    tip.setAttribute("role", "tooltip");
    trigger.removeAttribute("title");
    if (!trigger.matches("button,input,textarea,a,[tabindex]"))
      trigger.tabIndex = 0;
    floatingHover(
      trigger,
      tip,
      above || trigger.classList.contains("launcher"),
      undefined,
      contextual || pricing,
    );
  }
  // Price controls are recreated by render(); retain their interaction latch.
  const keyedHoverStates = new Map<
    string,
    { dismissed: boolean; hovered: boolean }
  >();
  function floatingHover(
    trigger: HTMLElement,
    tip: HTMLElement,
    above = false,
    interactionKey?: string,
    pinnable = false,
  ) {
    const state = (interactionKey && keyedHoverStates.get(interactionKey)) || {
      dismissed: false,
      hovered: false,
    };
    if (interactionKey) keyedHoverStates.set(interactionKey, state);
    tip.classList.add("floating-hover");
    let removal: ReturnType<typeof setTimeout> | null = null;
    let pinned = false;
    const cleanup = () => {
      pinned = false;
      pinnedTooltips.delete(tip);
      tip.classList.remove("is-pinned");
      if (pinnable) trigger.setAttribute("aria-expanded", "false");
      if (removal) clearTimeout(removal);
      removal = null;
      tip.classList.remove("is-visible");
      tip.remove();
      activeTooltips.delete(tip);
      contextTooltips.delete(tip);
    };
    const show = () => {
      if (
        state.dismissed ||
        disposed ||
        !trigger.isConnected ||
        (trigger.matches(":disabled") &&
          !trigger.dataset.byokLocked &&
          !trigger.dataset.composerLocked) ||
        trigger.closest("[hidden],[inert],[aria-hidden=true]") ||
        document.defaultView?.getComputedStyle(trigger).visibility === "hidden"
      )
        return;
      if (removal) clearTimeout(removal);
      removal = null;
      for (const [other, remove] of activeTooltips)
        if (other !== tip && !pinnedTooltips.has(other)) remove();
      activeTooltips.set(tip, cleanup);
      if (pinnable) contextTooltips.set(tip, { trigger, dismiss });
      root.append(tip);
      let rect =
        (trigger.dataset.byokRouteHint
          ? trigger.querySelector<HTMLElement>(".route-switch")
          : null
        )?.getBoundingClientRect() ?? trigger.getBoundingClientRect();
      if (tip.classList.contains("price-hover")) {
        const anchor = trigger.closest<HTMLElement>(
          ".picker-menu, .picker-trigger",
        );
        if (anchor) rect = anchor.getBoundingClientRect();
        tip.style.width = `${Math.min(rect.width, document.defaultView!.innerWidth - 16)}px`;
        tip.style.maxWidth = "calc(100vw - 16px)";
      }
      if (trigger.dataset.byokRouteHint) {
        tip.classList.add("byok-route-tooltip");
        tip.style.width = `${rect.width}px`;
        if (rect.width < 190) bindText(tip, () => t("message.connect.a.model"));
        else if (rect.width < 310)
          bindText(tip, () => t("message.add.a.key.and.verify.a.model"));
      }
      const viewport = document.defaultView!;
      tip.style.left = `${Math.max(8, Math.min(rect.left, viewport.innerWidth - tip.offsetWidth - 8))}px`;
      tip.style.top = `${Math.max(8, Math.min(above ? rect.top - tip.offsetHeight - 8 : rect.bottom + 8, viewport.innerHeight - tip.offsetHeight - 8))}px`;
      // Geometry reads above establish the initial style. No animation frame
      // dependency: Electron can throttle frames while its window is restoring.
      tip.classList.add("is-visible");
    };
    const hide = () => {
      if (pinned) return;
      tip.classList.remove("is-visible");
      if (removal) clearTimeout(removal);
      if (!tip.isConnected) cleanup();
      else removal = setTimeout(cleanup, 200);
    };
    const dismiss = () => {
      state.dismissed = true;
      cleanup();
    };
    if (tip.classList.contains("price-hover")) {
      tip.addEventListener("pointerenter", () => {
        if (removal) clearTimeout(removal);
        removal = null;
        tip.classList.add("is-visible");
      });
      tip.addEventListener("pointerleave", hide);
    }
    trigger.addEventListener("pointerenter", () => {
      state.hovered = true;
      show();
    });
    trigger.addEventListener("pointerleave", () => {
      // A removed control can emit leave during render, without mouse movement.
      if (trigger.isConnected) {
        state.hovered = false;
        state.dismissed = false;
      }
      hide();
    });
    trigger.addEventListener("focus", show);
    trigger.addEventListener("blur", () => {
      if (!state.hovered) state.dismissed = false;
      hide();
    });
    // Capture also covers children whose click handler stops propagation.
    if (pinnable) {
      const togglePinned = () => {
        if (pinned) {
          dismiss();
          return;
        }
        state.dismissed = false;
        show();
        if (!tip.isConnected) return;
        pinned = true;
        tip.classList.add("is-pinned");
        trigger.setAttribute("aria-expanded", "true");
        pinnedTooltips.set(tip, { trigger, close: dismiss });
      };
      trigger.addEventListener("click", (event) => {
        event.stopPropagation();
        togglePinned();
      });
      trigger.addEventListener("keydown", (event) => {
        if (!event.repeat && (event.key === "Enter" || event.key === " ")) {
          event.preventDefault();
          event.stopPropagation();
          togglePinned();
        }
      });
    } else {
      trigger.addEventListener("pointerdown", dismiss, true);
      trigger.addEventListener("click", dismiss, true);
    }
    trigger.addEventListener(
      "keydown",
      (event) => {
        if (!pinnable && event.key !== "Tab") dismiss();
      },
      true,
    );
    trigger.addEventListener("input", dismiss, true);
    trigger.addEventListener("change", dismiss, true);
  }
  const hideBackgroundTooltips = () => {
    if (document.visibilityState === "hidden") cleanupTooltips();
  };
  const blurTooltips = () => cleanupTooltips();
  document.defaultView?.addEventListener("blur", blurTooltips);
  document.addEventListener("visibilitychange", hideBackgroundTooltips);
  function byokSaving(providerId: string, candidate: ByokModel): string | null {
    const official = (
      BYOK_OFFICIAL_PRICES as unknown as Record<string, Record<string, Rates>>
    )[providerId]?.[candidate.id];
    if (!official || !candidate.pricing) return null;
    const discounts: number[] = [];
    for (const component of ["input", "output", "cached_input"] as const) {
      const local = candidate.pricing[component],
        reference = official[component];
      if (!local || !reference) continue;
      if (
        local.currency !== reference.currency ||
        !(Number(reference.decimal) > 0)
      )
        return null;
      discounts.push(
        (1 -
          Number(local.decimal) /
            candidate.pricing.token_unit /
            (Number(reference.decimal) / official.token_unit)) *
          100,
      );
    }
    const discount = Math.round(Math.min(...discounts));
    return discounts.length && discount > 0 ? `−${discount}%` : null;
  }
  function decorateModelPicker(
    field: HTMLElement,
    value: string,
    entries: {
      id: string;
      label: string;
      pricing: HostedDisplayRates | null;
      saving: string | null;
      note?: string;
    }[],
  ) {
    const selected = entries.find((entry) => entry.id === value);
    const heading = (entry: (typeof entries)[number]) => {
      const h = el("span");
      h.className = "model-heading";
      const provider = providerForModel(entry.id);
      const title = withText(el("span", entry.label), () => entry.label);
      title.className = "model-heading-title";
      if (provider && byokEnabled())
        h.append(providerLogo(document, provider, "mark"));
      h.append(title);
      if (entry.saving) {
        const pill = withText(el("span", entry.saving), () => entry.saving);
        pill.className = "savings-pill";
        h.append(pill);
        tooltip(pill, () =>
          t(
            "message.at.least.this.much.below.official.input.output.and.configured.cache.rates.roun",
          ),
        );
      }
      return h;
    };
    const copy = field.querySelector(
      ":scope > .picker-trigger > .picker-selection",
    );
    if (copy && selected)
      copy.replaceChildren(
        heading(selected),
        ...(selected.pricing ? [priceBlock(selected.pricing)] : []),
        ...(selected.note
          ? [withText(el("small", selected.note), () => selected.note)]
          : []),
      );
    const choices = Array.from(
      field.querySelectorAll<HTMLElement>(
        ":scope > .picker-menu [role=option]",
      ),
    );
    choices.forEach((choice) => {
      const entry = entries.find((entry) => entry.id === choice.dataset.value);
      if (!entry) return;
      const copy = choice.querySelector(":scope > span");
      if (!copy) return;
      const name = el("strong");
      name.append(heading(entry));
      copy.replaceChildren(
        name,
        ...(entry.pricing ? [priceBlock(entry.pricing)] : []),
        ...(entry.note
          ? [withText(el("small", entry.note), () => entry.note)]
          : []),
      );
    });
  }
  function currencyDisplaySwitch(changed: () => void = render) {
    const currencySwitch = el("div");
    currencySwitch.className = "segmented-switch currency-switch";
    currencySwitch.setAttribute("role", "switch");
    currencySwitch.tabIndex = 0;
    bindAttribute(currencySwitch, "aria-label", () =>
      t("message.display.currency"),
    );
    currencySwitch.setAttribute(
      "aria-checked",
      String(displayCurrency === "RUB"),
    );
    const currencyTip = withText(
      el("span", `$1 = ${displayMultiplier} ${customCurrencySymbol}`),
      () => `$1 = ${displayMultiplier} ${customCurrencySymbol}`,
    );
    currencyTip.className = "hover-box";
    floatingHover(currencySwitch, currencyTip, false, "display-currency");
    const sync = () => {
      currencySwitch.setAttribute(
        "aria-checked",
        String(displayCurrency === "RUB"),
      );
      for (const control of Array.from(
        currencySwitch.querySelectorAll<HTMLElement>("[data-currency]"),
      ))
        control.setAttribute(
          "aria-pressed",
          String(control.dataset.currency === displayCurrency),
        );
    };
    currencySwitch.onclick = () => {
      displayCurrency = displayCurrency === "USD" ? "RUB" : "USD";
      saveCurrencyDisplay();
      sync();
      changed();
    };
    currencySwitch.onkeydown = (event) => {
      if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        currencySwitch.click();
      }
    };
    for (const currency of ["USD", "RUB"] as const) {
      const control = withText(
        el("span", currency === "USD" ? "$" : customCurrencySymbol),
        () => (currency === "USD" ? "$" : customCurrencySymbol),
      );
      control.className = "switcher-option";
      control.dataset.currency = currency;
      control.onclick = (event) => {
        event.stopPropagation();
        displayCurrency = currency;
        saveCurrencyDisplay();
        sync();
        changed();
      };
      bindAttribute(control, "aria-label", () =>
        currency === "USD"
          ? t("message.show.prices.in.dollars")
          : t("message.show.prices.in.your.display.currency"),
      );
      control.setAttribute(
        "aria-pressed",
        String(displayCurrency === currency),
      );
      currencySwitch.append(control);
    }
    return currencySwitch;
  }
  function hostedRates(item: HostedModel): HostedDisplayRates | null {
    return hostedDisplayRates(
      item,
      snapshot!.hosted_catalog!.catalogRevision,
      snapshot!.hosted_catalog!.observedAt,
    );
  }
  function hostedSavings(item: HostedModel): string | null {
    const multiplier = Number(item.price.groupMultiplier);
    if (!Number.isFinite(multiplier) || multiplier < 0 || multiplier >= 1)
      return null;
    return `−${Math.round((1 - multiplier) * 100)}%`;
  }
  function priceBlock(r: HostedDisplayRates | null) {
    const block = el("span");
    block.className = "price-breakdown";
    if (!r) {
      for (const [label, value] of [
        [t("message.input"), "—"],
        [t("message.output"), "—"],
        [t("message.cache"), "—"],
      ]) {
        const item = el("span");
        item.append(
          withText(el("small", label), () => label),
          withText(el("strong", value), () => value),
        );
        block.append(item);
      }
      return block;
    }
    const f = (
      value: Rates["input"] | null,
      maximum?: Rates["input"] | null,
    ) => {
      const amount = el("strong");
      if (!value) {
        amount.textContent = "—";
        return amount;
      }
      const lower = displayAmount(value, unit / r.token_unit);
      amount.append(el("span", lower));
      if (maximum && maximum.decimal !== value.decimal) {
        amount.classList.add("price-range");
        amount.append(
          el("span", `–${displayAmount(maximum, unit / r.token_unit)}`),
        );
      }
      return amount;
    };
    for (const [label, value] of [
      [t("message.input"), f(r.input, r.maximum?.input)],
      [t("message.output"), f(r.output, r.maximum?.output)],
      [t("message.cache"), f(r.cached_input, r.maximum?.cached_input)],
    ] as const) {
      const item = el("span");
      item.append(
        withText(el("small", label), () => label),
        value,
      );
      block.append(item);
    }
    if (r.tiers?.length) {
      // The row lives inside a model button; use a separate keyboard target
      // without nesting another native button or opening the model selector.
      const info = el("span");
      info.className = "price-info";
      info.setAttribute("role", "button");
      info.tabIndex = 0;
      info.setAttribute("aria-expanded", "false");
      bindAttribute(info, "aria-label", () => t("pricing.title"));
      info.innerHTML =
        '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/></svg>';
      block.append(info);
      tooltip(
        info,
        priceTooltip(document, r, unit, (value) =>
          displayAmount(value, unit / r.token_unit),
        ),
        true,
      );
    }
    return block;
  }
  function savingsLabel(id: string, providerId?: string) {
    if (channel === "reliable") return null;
    const cheaper = snapshot?.catalog.find(
      (e) =>
        e.model === id &&
        e.channel === "cheaper" &&
        (!providerId ||
          (e.provider_id ?? providerForModel(e.model)) === providerId),
    )?.rates;
    const reliable = snapshot?.catalog.find(
      (e) =>
        e.model === id &&
        e.channel === "reliable" &&
        (!providerId ||
          (e.provider_id ?? providerForModel(e.model)) === providerId),
    )?.rates;
    if (channel === "balanced") return "−50%";
    if (!cheaper || !reliable) return null;
    const percentages: number[] = [];
    for (const component of ["input", "output", "cached_input"] as const) {
      const lower = cheaper[component],
        higher = reliable[component];
      if (!lower || !higher || lower.currency !== higher.currency) return null;
      const baseline = Number(higher.decimal) / reliable.token_unit;
      const price = Number(lower.decimal) / cheaper.token_unit;
      if (
        !Number.isFinite(price) ||
        !Number.isFinite(baseline) ||
        baseline <= 0 ||
        price >= baseline
      )
        return null;
      percentages.push(Math.round((1 - price / baseline) * 100));
    }
    return new Set(percentages).size === 1 && percentages[0] > 0
      ? `−${percentages[0]}%`
      : t("message.lower.price");
  }
  // Demo cents and synthetic invitees stay exclusively in explicit fixture mode.
  const referralClient = client.developmentMode
    ? (client.referrals ?? new MockReferralClient())
    : {
        async load(): Promise<ReferralSnapshot> {
          throw Error(t("message.hosted.referrals.use.core"));
        },
        subscribe(_receive: (value: ReferralSnapshot) => void) {
          return () => {};
        },
      };
  let referralSnapshot: ReferralPresentation | null = null;
  const referralCopy = new WeakMap<HTMLElement, ReferralCopy>();
  const referralSeenEarnings = new Set<string>();
  let referralRequest = 0;
  let referralCopyTimer: ReturnType<typeof setTimeout> | undefined;
  // The launcher fixture is authenticated with AccessPending: hosted access is
  // unavailable, but that is not a signed-out session. This read-only gate never
  // changes account readiness or grants inference/payment entitlements.
  function referralSessionAvailable() {
    return (
      snapshot?.account === "ready" || snapshot?.account === "access_pending"
    );
  }
  function referralMoney(cents: number | null) {
    if (cents === null) return "—";
    const amount =
      (cents / 100) * (displayCurrency === "RUB" ? displayMultiplier : 1);
    const formatted = new Intl.NumberFormat(currentLocale(), {
      minimumFractionDigits: 2,
      maximumFractionDigits: 2,
    }).format(amount);
    return displayCurrency === "RUB"
      ? `${formatted} ${customCurrencySymbol}`
      : `$${formatted}`;
  }
  function updateReferralMoney(scope: ParentNode) {
    for (const node of Array.from(
      scope.querySelectorAll<HTMLElement>("[data-referral-cents]"),
    ))
      bindText(node, () => referralMoney(Number(node.dataset.referralCents)));
  }
  function receiveReferrals(value: ReferralPresentation) {
    if (
      disposed ||
      !referralSessionAvailable() ||
      (referralSnapshot && value.revision <= referralSnapshot.revision)
    )
      return;
    // Render only server totals. Events never increment money in the UI.
    referralSnapshot = structuredClone(value);
    for (const earning of value.earnings) {
      if (referralSeenEarnings.has(earning.id)) continue;
      referralSeenEarnings.add(earning.id);
      notifications.unshift({
        id: earning.id,
        kind: "referral",
        get title() {
          return t("message.referral.reward");
        },
        copy: t("message.you.earned.p0.from.a.referral.s.top.up", {
          p0: (earning.amountCents / 100).toFixed(2),
        }),
        time: new Date(earning.creditedAt).toLocaleString(currentLocale()),
        unread: true,
      });
    }
    // The list is retained across ordinary renders; invalidate it only on new data.
    render(false);
    const box = dialog?.querySelector<HTMLElement>(".referral-view");
    if (box) paintReferrals(box, referralSnapshot);
  }
  const unsubscribeReferrals = referralClient.subscribe(receiveReferrals);
  function referralText(box: HTMLElement, field: keyof ReferralCopy) {
    const translations = referralCopy.get(box)?.[field];
    return translations?.[currentLocale()] ?? translations?.en ?? "";
  }
  async function loadReferralCopy(box: HTMLElement) {
    if (client.developmentMode || !client.support || !snapshot) return;
    const requestContext = structuredClone(snapshot.context);
    const requestId = "referral-copy-" + crypto.randomUUID();
    try {
      const reply = await client.support({
        api_version: 1,
        context: requestContext,
        customer_id: "public",
        request_id: requestId,
        action: { action: "referral_copy" },
      });
      if (
        disposed ||
        !dialog?.contains(box) ||
        !snapshot ||
        !sameContext(requestContext, snapshot.context) ||
        reply.customer_id !== "public" ||
        reply.request_id !== requestId ||
        reply.result.kind !== "referral_copy"
      )
        return;
      referralCopy.set(box, reply.result.value);
      for (const field of ["description", "rules"] as const) {
        const node = box.querySelector(".referral-" + field);
        if (node) bindText(node, () => referralText(box, field));
      }
    } catch {
      // Copy is optional and independent from the account's referral data.
    }
  }
  function inviteAndEarn() {
    const box = modal("Invite & Earn");
    box.classList.add("referral-view");
    const overlay = box.closest<HTMLElement>(".overlay");
    overlay?.classList.add("settings-mode");
    const expand = button("", () => {
      settingsFullscreen = !settingsFullscreen;
      syncExpansion();
      positionPopup();
    });
    expand.className = "support-fullscreen-button settings-fullscreen-button";
    function syncExpansion() {
      overlay?.classList.toggle("settings-fullscreen", settingsFullscreen);
      const label = settingsFullscreen
        ? t("message.collapse.invite.earn")
        : t("message.expand.invite.earn");
      bindAttribute(expand, "aria-label", () => label);
      expand.setAttribute("aria-expanded", String(settingsFullscreen));
      expand.innerHTML = settingsFullscreen
        ? '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>'
        : '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/></svg>';
      tooltip(expand, label);
    }
    syncExpansion();
    box.querySelector(".dialog-title")?.append(expand);
    const description = bindText(el("p"), () =>
      referralText(box, "description"),
    );
    description.className = "referral-description";
    const body = el("div");
    body.className = "referral-content";
    const data = el("div");
    data.className = "referral-data";
    body.append(description, data);
    box.append(body);
    observeExpandable(
      expand,
      overlay,
      body,
      () => settingsFullscreen,
      () => {
        settingsFullscreen = false;
        syncExpansion();
      },
    );
    void loadReferralCopy(box);
    if (!referralSessionAvailable()) {
      signedOutReferrals(box);
      return;
    }
    if (referralSnapshot) paintReferrals(box, referralSnapshot);
    if (client.developmentMode || !referralSnapshot) void loadReferrals(box);
  }
  function signedOutReferrals(box: HTMLElement) {
    const body = box.querySelector<HTMLElement>(".referral-data")!;
    body.removeAttribute("aria-busy");
    body.replaceChildren(
      withText(
        el("p", () =>
          t("message.sign.in.to.view.your.referral.link.and.rewards"),
        ),
        () => t("message.sign.in.to.view.your.referral.link.and.rewards"),
      ),
      withText(
        button(
          () => t("message.sign.in"),
          () => {
            void invoke({ command: "auth_begin" }).then(() => {
              if (dialog?.dataset.view === "Invite & Earn") inviteAndEarn();
            });
          },
        ),
        () => t("message.sign.in"),
      ),
    );
  }
  async function loadReferrals(box: HTMLElement) {
    const request = ++referralRequest;
    const body = box.querySelector<HTMLElement>(".referral-data")!;
    if (!referralSnapshot) {
      body.replaceChildren(withText(el("p", "—"), () => "—"));
      body.setAttribute("role", "status");
      body.setAttribute("aria-busy", "true");
    }
    try {
      const customerId =
        snapshot?.hosted_customer_id ?? snapshot?.hosted_catalog?.customerId;
      const context = snapshot && structuredClone(snapshot.context);
      const value = client.developmentMode
        ? await referralClient.load()
        : await loadHostedReferralPresentation({
            client,
            context: context!,
            customerId: customerId!,
            active: () =>
              !disposed &&
              request === referralRequest &&
              !!snapshot &&
              !!context &&
              sameContext(context, snapshot.context) &&
              dialog?.contains(box) === true &&
              (snapshot.hosted_customer_id ??
                snapshot.hosted_catalog?.customerId) === customerId,
          });
      if (
        disposed ||
        request !== referralRequest ||
        !dialog?.contains(box) ||
        !referralSessionAvailable()
      )
        return;
      body.removeAttribute("aria-busy");
      body.removeAttribute("role");
      receiveReferrals(value);
      if (referralSnapshot) paintReferrals(box, referralSnapshot);
    } catch {
      if (disposed || request !== referralRequest || !dialog?.contains(box))
        return;
      body.removeAttribute("aria-busy");
      body.setAttribute("role", "status");
      body.replaceChildren(
        withText(
          el("p", () =>
            t("message.couldn.t.load.your.referrals.please.try.again"),
          ),
          () => t("message.couldn.t.load.your.referrals.please.try.again"),
        ),
        withText(
          button(
            () => t("message.retry"),
            () => {
              if (client.developmentMode || !referralSnapshot)
                void loadReferrals(box);
            },
          ),
          () => t("message.retry"),
        ),
      );
    }
  }
  function paintReferrals(box: HTMLElement, value: ReferralPresentation) {
    const body = box.querySelector<HTMLElement>(".referral-data")!;
    const viewport = box.querySelector<HTMLElement>(".referral-content")!;
    const scroll = viewport.scrollTop;
    body.removeAttribute("aria-busy");
    body.removeAttribute("role");
    if (accountWarmTimer) clearTimeout(accountWarmTimer);
    accountWarmOwner = "";
    accountReads.clear();
    if (referralCopyTimer) clearTimeout(referralCopyTimer);
    const linkCard = el("section");
    linkCard.className = "referral-card referral-share";
    linkCard.append(
      withText(
        el("h3", () => t("message.your.invite.link")),
        () => t("message.your.invite.link"),
      ),
    );
    const linkRow = el("div");
    linkRow.className = "referral-link-row";
    const link = el("input");
    link.readOnly = true;
    link.value = value.link;
    if (!value.link)
      bindProperty(link, "placeholder", () =>
        t("message.your.invite.link.is.not.available.yet"),
      );
    bindAttribute(link, "aria-label", () => t("message.your.referral.link"));
    const copyStatus = el("span");
    copyStatus.className = "referral-action-status";
    copyStatus.setAttribute("role", "status");
    const copy = withText(
      button(
        () => t("message.copy.link"),
        () => {
          copy.disabled = true;
          void Promise.resolve()
            .then(() =>
              document.defaultView!.navigator.clipboard.writeText(value.link),
            )
            .then(() => {
              if (!copy.isConnected) return;
              copy.textContent = t("message.copied");
              copyStatus.textContent = t("message.link.copied");
              referralCopyTimer = setTimeout(() => {
                copy.textContent = t("message.copy.link");
                copyStatus.textContent = "";
              }, 1800);
            })
            .catch(() => {
              if (copy.isConnected)
                copyStatus.textContent = t(
                  "message.couldn.t.copy.select.and.copy.the.link.above",
                );
            })
            .finally(() => {
              copy.disabled = false;
            });
        },
      ),
      () => t("message.copy.link"),
    );
    copy.className = "referral-copy";
    copy.disabled = !value.link;
    linkRow.append(link, copy);
    linkCard.append(linkRow);
    const qrCard = el("div");
    qrCard.className = "referral-qr";
    try {
      if (!value.link) throw Error(t("message.invite.link.unavailable"));
      const qr = referralQR(value.link);
      const image = el("img");
      image.src = qr.svgURL;
      image.width = image.height = qr.pixels;
      image.alt = t("message.referral.link.qr.code");
      const download = withText(
        button(
          () => t("message.download.qr"),
          () => {
            try {
              const file = el("a");
              file.href = qr.png(document);
              file.download = "shtabium-invite.png";
              body.append(file);
              file.click();
              file.remove();
            } catch {
              copyStatus.textContent = t(
                "message.couldn.t.download.the.qr.code.please.try.again",
              );
            }
          },
        ),
        () => t("message.download.qr"),
      );
      qrCard.append(
        image,
        withText(
          el("small", () => t("message.scan.to.join")),
          () => t("message.scan.to.join"),
        ),
        download,
      );
    } catch {
      qrCard.append(
        withText(
          el("p", () =>
            t("message.qr.code.unavailable.use.your.invite.link.instead"),
          ),
          () => t("message.qr.code.unavailable.use.your.invite.link.instead"),
        ),
      );
    }
    linkCard.append(qrCard, copyStatus);
    const balance = el("section");
    balance.className = "referral-card referral-balance";
    const amount = (
      cents: number | null,
      tag: "strong" | "span" = "strong",
    ) => {
      const node = withText(el(tag, referralMoney(cents)), () =>
        referralMoney(cents),
      );
      if (cents !== null) node.dataset.referralCents = String(cents);
      return node;
    };
    balance.append(
      withText(
        el("h3", () => t("message.referral.balance")),
        () => t("message.referral.balance"),
      ),
      amount(value.balanceCents),
      withText(
        el("small", () => t("message.available.rewards")),
        () => t("message.available.rewards"),
      ),
    );
    const metrics = el("div");
    metrics.className = "referral-metrics";
    const earned = el("div"),
      invited = el("div");
    earned.append(
      withText(
        el("small", () => t("message.total.earned")),
        () => t("message.total.earned"),
      ),
      amount(value.totalEarnedCents),
    );
    invited.append(
      withText(
        el("small", () => t("message.invited.users")),
        () => t("message.invited.users"),
      ),
      withText(
        el("strong", String(value.invitedCount ?? value.referrals.length)),
        () => String(value.invitedCount ?? value.referrals.length),
      ),
    );
    metrics.append(earned, invited);
    balance.append(metrics);
    const list = el("section");
    list.className = "referral-card";
    list.append(
      withText(
        el("h3", () => t("message.your.referrals")),
        () => t("message.your.referrals"),
      ),
    );
    const users = el("ul");
    users.className = "referral-users";
    for (const referral of value.referrals) {
      const row = el("li");
      const identity = el("div");
      identity.append(
        withText(el("strong", referral.id), () => referral.id),
        withText(
          el("small", () =>
            t("message.p0.p1.top.ups", {
              p0: referral.topUps ?? "—",
              p1: value.paidTopupCap,
            }),
          ),
          () =>
            t("message.p0.p1.top.ups", {
              p0: referral.topUps ?? "—",
              p1: value.paidTopupCap,
            }),
        ),
      );
      const reward = el("div");
      reward.append(amount(referral.earnedCents, "span"));
      if (referral.topUps !== null && referral.topUps >= value.paidTopupCap)
        reward.append(
          withText(
            el("small", () => t("message.completed")),
            () => t("message.completed"),
          ),
        );
      row.append(identity, reward);
      users.append(row);
    }
    list.append(
      value.referrals.length
        ? users
        : withText(
            el("p", () =>
              t("message.no.referrals.yet.share.your.link.to.invite.someone"),
            ),
            () =>
              t("message.no.referrals.yet.share.your.link.to.invite.someone"),
          ),
    );
    const how = el("details");
    how.className = "referral-how";
    how.append(
      withText(
        el("summary", () => t("message.how.it.works")),
        () => t("message.how.it.works"),
      ),
    );
    const steps = el("ol");
    for (const key of [
      "message.share.your.invite.link",
      "message.your.friend.signs.up.using.your.link",
    ] as const)
      steps.append(bindText(el("li"), () => t(key)));
    const rules = bindText(el("p"), () => referralText(box, "rules"));
    rules.className = "referral-rules";
    how.append(steps, rules);
    body.replaceChildren(linkCard, balance, list, how);
    viewport.scrollTop = scroll;
  }
  const previewCheckout = client.developmentMode
    ? presentation.previewCheckout
    : undefined;
  const checkoutClient = previewCheckout ?? client;
  const checkoutEnabled = !!previewCheckout || !client.developmentMode;
  const checkoutCustomerId = () =>
    previewCheckout?.customerId ??
    snapshot?.hosted_customer_id ??
    snapshot?.hosted_catalog?.customerId;
  let backgroundTopupTimer: ReturnType<typeof setTimeout> | undefined;
  let backgroundTopupRevision = 0;
  function stopBackgroundTopup() {
    backgroundTopupRevision++;
    clearTimeout(backgroundTopupTimer);
  }
  function watchBackgroundTopup(
    context: Context,
    customerId: string,
    orderId: string,
  ) {
    stopBackgroundTopup();
    const revision = backgroundTopupRevision;
    const ownsOrder = () =>
      !disposed &&
      revision === backgroundTopupRevision &&
      !!snapshot &&
      sameContext(context, snapshot.context) &&
      checkoutCustomerId() === customerId;
    async function read() {
      if (!ownsOrder() || !checkoutClient.support) return;
      const requestId = "topup-background-" + crypto.randomUUID();
      try {
        const reply = await checkoutClient.support({
          api_version: 1,
          context,
          customer_id: customerId,
          request_id: requestId,
          action: { action: "topup_read", order_id: orderId },
        });
        if (!ownsOrder()) return;
        if (
          reply.customer_id === customerId &&
          reply.request_id === requestId &&
          reply.result.kind === "topup_attempt" &&
          reply.result.order_id === orderId
        ) {
          if (reply.result.state === "credited") {
            notice = t("checkout.success");
            void refresh();
            return;
          }
          if (
            ["cancelled", "expired", "needs_review"].includes(
              reply.result.state,
            )
          )
            return;
        }
      } catch {
        /* Keep watching the original order after a temporary read failure. */
      }
      if (ownsOrder())
        backgroundTopupTimer = setTimeout(() => void read(), 15000);
    }
    backgroundTopupTimer = setTimeout(() => void read(), 5000);
  }
  function topUp(openHistory = false) {
    const box = modal("Top up");
    let topUpAmount = "20";
    // Local country hint only. Never restrict payment methods by time zone.
    const russianZones = new Set([
      "Europe/Kaliningrad",
      "Europe/Moscow",
      "Europe/Kirov",
      "Europe/Volgograd",
      "Europe/Astrakhan",
      "Europe/Saratov",
      "Europe/Ulyanovsk",
      "Europe/Samara",
      "Asia/Yekaterinburg",
      "Asia/Omsk",
      "Asia/Novosibirsk",
      "Asia/Barnaul",
      "Asia/Tomsk",
      "Asia/Novokuznetsk",
      "Asia/Krasnoyarsk",
      "Asia/Irkutsk",
      "Asia/Chita",
      "Asia/Yakutsk",
      "Asia/Khandyga",
      "Asia/Vladivostok",
      "Asia/Ust-Nera",
      "Asia/Magadan",
      "Asia/Sakhalin",
      "Asia/Srednekolymsk",
      "Asia/Kamchatka",
      "Asia/Anadyr",
    ]);
    function preferRub() {
      const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
      return russianZones.has(zone);
    }

    let manualRail = false;
    let rail: "RUB" | "USD" = "USD";
    let hosted: HostedCheckout | undefined;
    const method = el("div");
    method.className = "topup-method";
    method.hidden = true;
    let rubPresets: { amountUsd: string }[] = [];
    let usdEnabled: boolean | undefined;
    let usdLimits: { min: string; max: string } | undefined;
    let usdOptions: readonly TopupAmountOption[] | undefined;
    let section: "amount" | "orders" | "history" = "amount";
    let orderCount: number | undefined;
    let ordersUnavailable = false;
    let historyLoading = false;
    let historyError = false;
    let historyLoaded = false;
    let historyRetryAfter: string | null = null;
    let historyCheckout: HostedCheckout | undefined;
    const historyContext = snapshot && structuredClone(snapshot.context);
    const historyCustomerId = checkoutCustomerId();
    const historyByok = byokEnabled();
    let policyPending = false;
    let policyFailed = false;
    const indicativePresets = client.developmentMode || snapshot?.demo_mode;
    const historyActive = () =>
      !disposed &&
      box.isConnected &&
      !!snapshot &&
      !!historyContext &&
      sameContext(historyContext, snapshot.context) &&
      byokEnabled() === historyByok &&
      checkoutCustomerId() === historyCustomerId;
    let policyError = () => t("checkout.policyChecking");
    const checkoutNotice = el("p");
    checkoutNotice.setAttribute("role", "status");
    const policyRetry = button(
      () => t("topup.historyRetry"),
      () => void loadPolicy(),
    );
    policyRetry.className = "topup-policy-retry";
    const policyNotice = el("div");
    policyNotice.className = "topup-policy-notice";
    policyNotice.append(checkoutNotice, policyRetry);
    box.classList.add("topup-view");
    const title = box.querySelector<HTMLHeadingElement>(".dialog-title")!;
    const header = el("div");
    header.className = "topup-header";
    title.replaceWith(header);
    const titleText = title.querySelector("span")!;
    const historyToggle = button("", () => {
      const previous = section;
      const next = previous === "history" ? "amount" : "history";
      transitionView(
        () => setSection(next),
        next === "amount"
          ? undefined
          : {
              selector: ".topup-history",
              direction: previous === "orders" ? 1 : -1,
            },
      );
    });
    historyToggle.className = "topup-history-toggle";
    const toggleIcon = el("span");
    toggleIcon.setAttribute("aria-hidden", "true");
    const historyIcon =
      '<svg viewBox="0 0 20 20" fill="none"><path d="M3.6 9a6.5 6.5 0 1 1 1.1 4.9M3.6 5.7V9H7m3-2.3V10l2.1 1.4" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>';
    const backIcon =
      '<svg viewBox="0 0 20 20" fill="none"><path d="M14.5 10h-9m3.5-3.5L5.5 10 9 13.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>';
    const toggleLabel = el("span");
    historyToggle.append(toggleIcon, toggleLabel);
    historyToggle.setAttribute("aria-controls", "topup-history");
    const ordersToggle = button(
      "",
      () => {
        const previous = section;
        const next = previous === "orders" ? "amount" : "orders";
        transitionView(
          () => setSection(next),
          next === "amount"
            ? undefined
            : {
                selector: ".topup-orders",
                direction: previous === "history" ? -1 : 1,
              },
        );
      },
      true,
    );
    ordersToggle.setAttribute("aria-controls", "topup-orders");
    ordersToggle.className = "topup-history-toggle";
    const ordersIcon = el("span");
    ordersIcon.setAttribute("aria-hidden", "true");
    const receiptIcon =
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M12 17V7"/><path d="M16 8h-6a2 2 0 0 0 0 4h4a2 2 0 0 1 0 4H8"/><path d="M4 3a1 1 0 0 1 1-1 1.3 1.3 0 0 1 .7.2l.933.6a1.3 1.3 0 0 0 1.4 0l.934-.6a1.3 1.3 0 0 1 1.4 0l.933.6a1.3 1.3 0 0 0 1.4 0l.933-.6a1.3 1.3 0 0 1 1.4 0l.934.6a1.3 1.3 0 0 0 1.4 0l.933-.6A1.3 1.3 0 0 1 19 2a1 1 0 0 1 1 1v18a1 1 0 0 1-1 1 1.3 1.3 0 0 1-.7-.2l-.933-.6a1.3 1.3 0 0 0-1.4 0l-.934.6a1.3 1.3 0 0 1-1.4 0l-.933-.6a1.3 1.3 0 0 0-1.4 0l-.933.6a1.3 1.3 0 0 1-1.4 0l-.934-.6a1.3 1.3 0 0 0-1.4 0l-.933.6a1.3 1.3 0 0 1-.7.2 1 1 0 0 1-1-1z"/></svg>';
    const ordersLabel = el("span");
    ordersToggle.append(ordersIcon, ordersLabel);
    const ordersControl = el("span");
    ordersControl.className = "topup-orders-control";
    const ordersHint = el("span");
    ordersHint.className = "topup-orders-hint";
    bindAttribute(ordersHint, "aria-label", () => t("topup.orders"));
    ordersControl.append(ordersToggle, ordersHint);
    const headerActions = el("div");
    headerActions.className = "topup-header-actions";
    const sectionExpand = button("", () => {
      const popup = box.closest<HTMLElement>(".popup");
      const before = popup?.getBoundingClientRect();
      if (popup) popup.style.setProperty("transition", "none", "important");
      checkoutFullscreen = !checkoutFullscreen;
      sectionExpand.setAttribute("aria-expanded", String(checkoutFullscreen));
      sectionExpand.setAttribute(
        "aria-label",
        t(checkoutFullscreen ? "message.collapse" : "message.expand"),
      );
      sectionExpand.innerHTML =
        '<svg viewBox="0 0 20 20" fill="none" aria-hidden="true"><path d="m5 7.5 5 5 5-5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>';
      tooltip(sectionExpand, () =>
        t(checkoutFullscreen ? "message.collapse" : "message.expand"),
      );
      positionPopup();
      if (popup && before) {
        popup.getBoundingClientRect();
        const height = popup.style.getPropertyValue("height");
        const top = popup.style.getPropertyValue("top");
        popup.style.setProperty("height", `${before.height}px`, "important");
        if (popupEntry === "navigation")
          popup.style.setProperty("top", `${before.top}px`);
        popup.getBoundingClientRect();
        popup.style.setProperty(
          "transition",
          document.defaultView?.matchMedia?.("(prefers-reduced-motion: reduce)")
            .matches
            ? "none"
            : "height 240ms cubic-bezier(.22,1,.36,1), top 240ms cubic-bezier(.22,1,.36,1)",
          "important",
        );
        popup.style.setProperty("height", height, "important");
        if (popupEntry === "navigation") popup.style.setProperty("top", top);
        const animation = popup.getAnimations?.().at(-1);
        if (animation)
          void animation.finished.then(
            () => {
              positionPopup();
              popup.style.removeProperty("transition");
            },
            () => popup.style.removeProperty("transition"),
          );
        else popup.style.removeProperty("transition");
      }
    });
    sectionExpand.className = "topup-section-expander";
    sectionExpand.setAttribute("aria-expanded", "false");
    sectionExpand.setAttribute("aria-label", t("message.expand"));
    headerActions.append(ordersControl, historyToggle, sectionExpand);
    const updateHeader = () => {
      ordersToggle.disabled = !orderCount;
      ordersHint.hidden = !ordersToggle.disabled;
      tooltip(
        ordersHint,
        () =>
          t(
            ordersUnavailable
              ? "topup.ordersUnavailable"
              : orderCount === 0
                ? "topup.ordersEmpty"
                : "topup.ordersLoading",
          ),
        true,
      );
      ordersToggle.setAttribute("aria-expanded", String(section === "orders"));
      historyToggle.setAttribute(
        "aria-expanded",
        String(section === "history"),
      );
      bindText(ordersLabel, () =>
        section === "orders" && orderCount
          ? t("message.back")
          : orderCount
            ? t("topup.ordersCount", {
                count: new Intl.NumberFormat(currentLocale()).format(
                  orderCount,
                ),
              })
            : t("topup.orders"),
      );
      ordersIcon.innerHTML =
        section === "orders" && orderCount ? backIcon : receiptIcon;
      bindText(titleText, () =>
        section === "orders"
          ? t("topup.ordersTitle") +
            " · " +
            new Intl.NumberFormat(currentLocale()).format(orderCount ?? 0)
          : t(section === "history" ? "topup.historyTitle" : "message.top.up"),
      );
      bindText(toggleLabel, () =>
        t(section === "history" ? "message.back" : "topup.history"),
      );
      toggleIcon.innerHTML = section === "history" ? backIcon : historyIcon;
    };
    updateHeader();
    header.append(title, headerActions);
    title.focus({ preventScroll: true });
    const newPanel = el("section");
    newPanel.className = "topup-new-panel";
    const testPayment = el("p");
    testPayment.className = "topup-notice";
    testPayment.hidden = true;
    const amountField = el("label");
    amountField.className = "topup-amount-field";
    const amountLabel = el("span");
    const projectedCredit = el("small");
    projectedCredit.id = "topup-projected-credit";
    projectedCredit.hidden = true;
    amountLabel.append(
      bindText(el("span"), () => t("topup.amount")),
      projectedCredit,
    );
    const amountControl = el("span");
    amountControl.className = "topup-amount-control";
    const input = el("input");
    input.type = "text";
    input.inputMode = "decimal";
    input.autocomplete = "off";
    input.spellcheck = false;
    input.setAttribute(
      "aria-describedby",
      "topup-projected-credit topup-validation",
    );
    const suffix = el("span");
    suffix.setAttribute("aria-hidden", "true");
    amountControl.append(input, suffix);
    amountField.append(amountLabel, amountControl);
    const grid = el("div");
    grid.className = "topup-presets";
    grid.setAttribute("role", "group");
    bindAttribute(grid, "aria-label", () => t("topup.presets"));
    const gridHeading = el("div");
    gridHeading.className = "topup-preset-heading";
    const presetHeading = el("span");
    const fallbackLabel = bindText(el("span"), () => t("topup.fallback"));
    gridHeading.append(presetHeading, fallbackLabel);
    const quickAmounts = el("div");
    quickAmounts.className = "topup-quick-amounts";
    quickAmounts.append(gridHeading, grid);
    const validation = el("p");
    validation.id = "topup-validation";
    validation.className = "topup-notice";
    validation.setAttribute("role", "status");
    checkoutNotice.className = "topup-notice";
    newPanel.append(
      method,
      testPayment,
      amountField,
      validation,
      quickAmounts,
      policyNotice,
    );
    box.append(newPanel);

    let checkout: ReturnType<typeof mountCheckoutView> | undefined;
    const historyPanel = el("section");
    historyPanel.className = "topup-history";
    historyPanel.id = "topup-history";
    historyPanel.hidden = true;
    const historyMessage = el("p");
    historyMessage.className = "topup-history-message";
    historyMessage.setAttribute("role", "status");
    const historyItems = el("div");
    historyItems.className = "topup-history-list";
    const historyMore = button(
      () => t(historyError ? "topup.historyRetry" : "topup.historyMore"),
      () => void loadHistory(historyError ? historyRetryAfter !== null : true),
    );
    historyMore.className = "topup-history-more";
    historyPanel.append(historyMessage, historyItems, historyMore);
    box.append(historyPanel);
    function dateLabel(value: string) {
      const date = new Date(value);
      return Number.isNaN(date.valueOf())
        ? ""
        : date.toLocaleString(currentLocale(), {
            dateStyle: "medium",
            timeStyle: "short",
          });
    }
    function renderHistory() {
      historyItems.replaceChildren();
      const rows = (historyCheckout?.history ?? []).filter(
        (item) => item.source === "paid_topup" || item.source === "beta_credit",
      );
      for (const item of rows) {
        const row = el("article");
        row.className = "topup-history-item";
        const stateKey =
          item.state === "applied"
            ? "topup.stateApplied"
            : item.state === "pending"
              ? "topup.statePending"
              : item.state === "unknown"
                ? "topup.stateUnknown"
                : "topup.stateRejected";
        const meta = el("div");
        meta.className = "topup-history-meta";
        const state = bindText(el("span"), () => t(stateKey));
        state.className = `topup-history-state is-${item.state}`;
        const timestamp = item.appliedAt ?? item.createdAt;
        const date = bindText(el("time"), () => dateLabel(timestamp));
        date.dateTime = timestamp;
        meta.append(state, date);

        const amounts = el("dl");
        amounts.className = "topup-history-amounts";
        const addAmount = (
          label: "topup.historyPaid" | "checkout.creditAmount",
          value: string,
        ) => {
          const group = el("div");
          group.append(
            bindText(el("dt"), () => t(label)),
            el("dd", value),
          );
          amounts.append(group);
        };
        const payment = item.payment;
        if (payment)
          addAmount(
            "topup.historyPaid",
            `${payment.amount} ${payment.currency}`,
          );
        addAmount("checkout.creditAmount", `${item.amountUsd} USD`);
        row.append(meta, amounts);
        if (!payment && item.source === "paid_topup")
          row.append(
            bindText(el("p"), () => t("topup.historyPaymentUnavailable")),
          );
        historyItems.append(row);
      }
      bindText(historyMessage, () =>
        t(
          historyError
            ? "topup.historyUnavailable"
            : historyLoading
              ? "topup.historyLoading"
              : "topup.historyEmpty",
        ),
      );
      historyMessage.hidden = !!rows.length && !historyError && !historyLoading;
      bindText(historyMore, () =>
        t(historyError ? "topup.historyRetry" : "topup.historyMore"),
      );
      historyMore.hidden =
        historyLoading || (!historyError && !historyCheckout?.historyCursor);
      historyMore.disabled = historyLoading;
    }
    async function loadHistory(more = false) {
      if (historyLoading || !box.isConnected) return;
      if (!historyCustomerId || !checkoutClient.support || !snapshot) {
        historyError = true;
        renderHistory();
        return;
      }
      if (!historyActive()) return;
      historyLoading = true;
      historyError = false;
      const after = more ? (historyCheckout?.historyCursor ?? null) : null;
      historyRetryAfter = after;
      if (!historyCheckout) {
        let storage: Storage | undefined;
        try {
          storage = document.defaultView?.localStorage;
        } catch {
          /* Recovery remains helper-owned. */
        }
        historyCheckout = new HostedCheckout(
          checkoutClient,
          historyContext!,
          historyCustomerId,
          "USD",
          storage,
          historyActive,
        );
      }
      renderHistory();
      try {
        await historyCheckout.loadHistory(after);
        historyLoaded = true;
      } catch {
        historyError = true;
      } finally {
        historyLoading = false;
        if (historyActive()) renderHistory();
      }
    }
    const orders = mountCheckoutOrders({
      document,
      checkout:
        checkoutEnabled &&
        checkoutClient.support &&
        historyContext &&
        historyCustomerId
          ? new HostedCheckout(
              checkoutClient,
              historyContext,
              historyCustomerId,
              "USD",
              undefined,
              historyActive,
            )
          : undefined,
      active: historyActive,
      countChanged(count, unavailable) {
        if (orderCount === count && ordersUnavailable === unavailable) return;
        orderCount = count;
        ordersUnavailable = unavailable;
        updateHeader();
        document.defaultView?.requestAnimationFrame(syncTopupSectionHeight);
      },
      dateLabel,
      back: () => transitionView(() => setSection("amount")),
      async resume(id) {
        transitionView(() => setSection("amount"));
        await checkout?.resumeOrder(id);
      },
      support: () => switchUtility(support),
    });
    box.append(orders.panel);
    const disposeOrders = () => {
      orders.dispose();
      expansionCleanups.delete(disposeOrders);
    };
    expansionCleanups.add(disposeOrders);
    function syncTopupSectionHeight() {
      if (section === "amount") return;
      const overlay = box.closest<HTMLElement>(".overlay");
      const target = section === "orders" ? orders.panel : historyPanel;
      const mainHeight =
        Number.parseFloat(overlay?.dataset.mainHeight ?? "0") || 0;
      const contentHeight = Math.ceil(
        target.scrollHeight + header.getBoundingClientRect().height + 60,
      );
      const needsExpand = contentHeight > mainHeight + 4;
      sectionExpand.classList.toggle("is-available", needsExpand);
      sectionExpand.hidden = !needsExpand;
      overlay?.setAttribute(
        "data-expanded-content-height",
        String(contentHeight),
      );
      if (!needsExpand) checkoutFullscreen = false;
      sectionExpand.setAttribute("aria-expanded", String(checkoutFullscreen));
      positionPopup();
    }
    const sectionResizeObserver = document.defaultView?.ResizeObserver
      ? new document.defaultView.ResizeObserver(() => syncTopupSectionHeight())
      : undefined;
    sectionResizeObserver?.observe(orders.panel);
    sectionResizeObserver?.observe(historyPanel);
    const sectionMutationObserver = new document.defaultView!.MutationObserver(
      () => syncTopupSectionHeight(),
    );
    sectionMutationObserver.observe(orders.panel, {
      childList: true,
      subtree: true,
      characterData: true,
    });
    sectionMutationObserver.observe(historyPanel, {
      childList: true,
      subtree: true,
      characterData: true,
    });
    const cleanupSectionObservers = () => {
      sectionResizeObserver?.disconnect();
      sectionMutationObserver.disconnect();
      expansionCleanups.delete(cleanupSectionObservers);
    };
    expansionCleanups.add(cleanupSectionObservers);
    function setSection(value: typeof section) {
      section = value;
      updateHeader();
      if (value === "amount" && !checkout) mountTopUpCheckout();
      if (checkout) checkout.setHidden(value !== "amount");
      else newPanel.hidden = value !== "amount";
      historyPanel.hidden = value !== "history";
      orders.setVisible(value === "orders");
      const overlay = box.closest<HTMLElement>(".overlay");
      const popup = box.closest<HTMLElement>(".popup");
      if (popup)
        popup.classList.toggle("topup-section-fixed", value !== "amount");
      if (value === "amount") {
        checkoutFullscreen = false;
        overlay?.classList.remove("checkout-expand-mode");
        overlay?.removeAttribute("data-expanded-content-height");
        // Amount entry is the one Top up section that hugs its own content.
        // Clear the height imposed by the previous Orders/History view before
        // measuring the transition destination.
        popup?.style.removeProperty("height");
        sectionExpand.classList.remove("is-available");
        sectionExpand.setAttribute("aria-expanded", "false");
      } else {
        overlay?.classList.add("checkout-expand-mode");
        syncTopupSectionHeight();
      }
      positionPopup();
      title.focus({ preventScroll: true });
      if (value === "history" && !historyLoaded) void loadHistory();
      if (value === "amount") orders.refresh();
    }
    const presets = new Map<
      HTMLButtonElement,
      { amount: string; credit?: string | undefined }
    >();
    function renderAmounts() {
      const fallback = rail === "USD" && usdOptions === undefined;
      const options =
        rail === "RUB"
          ? rubPresets
          : (usdOptions ??
            defaultUsdTopupOptions.map((option) =>
              indicativePresets ? option : { amountUsd: option.amountUsd },
            ));
      const focused = presets.get(activeElement() as HTMLButtonElement);
      presets.clear();
      grid.replaceChildren();
      input.value = topUpAmount;
      bindAttribute(input, "aria-label", () =>
        t("message.top.up.amount.in.p0", { p0: rail }),
      );
      suffix.textContent = rail === "RUB" ? "₽" : usdEnabled ? "USDT" : "USD";
      input.oninput = () => {
        manualRail = true;
        topUpAmount = input.value;
        updateQuote();
      };
      const seen = new Set<string>();
      let nextFocus: HTMLButtonElement | undefined;
      let showsBonus = false;
      for (const option of options) {
        const amount = option.amountUsd;
        const credit = "creditUsd" in option ? option.creditUsd : undefined;
        const bonus = "bonusUsd" in option ? option.bonusUsd : undefined;
        const exact = exactCheckoutCents(amount.replace(/(\.\d{2})0+$/, "$1"));
        if (!exact || seen.has(exact)) continue;
        if (fallback && usdLimits) {
          const atoms = decimalAtoms(exact);
          if (
            atoms < decimalAtoms(usdLimits.min) ||
            atoms > decimalAtoms(usdLimits.max)
          )
            continue;
        }
        seen.add(exact);
        const value = exact.replace(/\.00$/, "");
        const preset = button("", () => {
          input.value = value;
          manualRail = true;
          topUpAmount = value;
          updateQuote();
        });
        const paidLabel = () =>
          formatCheckoutAmount(value) +
          (rail === "RUB" ? " ₽" : usdEnabled ? " USDT" : " USD");
        if (credit) {
          const values = el("span");
          values.className = "topup-preset-values";
          const arrow = el("span", "→");
          arrow.className = "topup-preset-arrow";
          arrow.setAttribute("aria-hidden", "true");
          const creditLabel = () => "$" + formatCheckoutAmount(credit);
          values.append(
            bindText(el("span"), paidLabel),
            arrow,
            bindText(el("strong"), creditLabel),
          );
          preset.append(values);
          if (bonus && /[1-9]/.test(bonus)) {
            showsBonus = true;
            const bonusLabel = () => "$" + formatCheckoutAmount(bonus);
            const badge = bindText(el("small"), () =>
              t("topup.presetBadge", { bonus: bonusLabel() }),
            );
            badge.className = "topup-bonus";
            preset.append(badge);
            bindAttribute(preset, "aria-label", () =>
              t("topup.presetBonus", {
                amount: paidLabel(),
                credit: creditLabel(),
                bonus: bonusLabel(),
              }),
            );
          } else {
            bindAttribute(preset, "aria-label", () =>
              t("topup.presetCredit", {
                amount: paidLabel(),
                credit: creditLabel(),
              }),
            );
          }
        } else {
          preset.append(bindText(el("strong"), paidLabel));
        }
        presets.set(preset, { amount: exact, credit });
        grid.append(preset);
        if (focused?.amount === exact) nextFocus = preset;
        if (presets.size === 8) break;
      }
      quickAmounts.hidden = grid.childElementCount === 0;
      bindText(presetHeading, () =>
        t(showsBonus ? "topup.presetValuesWithBonus" : "topup.presetValues"),
      );
      fallbackLabel.hidden = !fallback || !indicativePresets;
      if (focused) (nextFocus ?? input).focus({ preventScroll: true });
      updateQuote();
    }
    function updateQuote() {
      const exactAmount = exactCheckoutCents(
        input.value.trim().replace(",", "."),
      );
      const atoms = exactAmount ? decimalAtoms(exactAmount) : 0n;
      const limits = rail === "RUB" ? undefined : usdLimits;
      const inRange = limits
        ? atoms >= decimalAtoms(limits.min) && atoms <= decimalAtoms(limits.max)
        : atoms <= decimalAtoms("1000000");
      const valid = !!exactAmount && inRange;
      checkout?.setAmount(valid ? exactAmount : undefined, usdEnabled === true);
      input.setAttribute("aria-invalid", String(!valid));
      let credit: string | undefined;
      for (const [preset, option] of presets) {
        const selected = option.amount === exactAmount;
        preset.setAttribute("aria-pressed", String(selected));
        if (selected) credit = option.credit;
      }
      projectedCredit.hidden =
        !valid ||
        (!credit && usdEnabled !== true) ||
        newPanel.dataset.checkoutSummary === "true";
      bindText(projectedCredit, () =>
        credit
          ? t("checkout.creditAmount") + " ≈ $" + formatCheckoutAmount(credit)
          : "",
      );
      policyRetry.hidden = !policyFailed;
      bindText(checkoutNotice, () =>
        !checkoutEnabled
          ? ""
          : usdEnabled === undefined
            ? policyPending
              ? ""
              : policyError()
            : usdEnabled
              ? ""
              : t("checkout.railUnavailable", { currency: "USD" }),
      );
      bindText(validation, () =>
        !exactAmount
          ? t("topup.amountInvalid")
          : !inRange && limits
            ? t("message.enter.an.exact.cent.amount.between.p0.and.p1", {
                p0: limits.min,
                p1: limits.max,
              })
            : !valid
              ? t("message.enter.an.amount.from.0.01.to.1.000.000")
              : "",
      );
      validation.hidden = valid;
    }
    async function loadPolicy() {
      if (
        policyPending ||
        !checkoutClient.support ||
        !historyContext ||
        !historyCustomerId ||
        !historyActive()
      )
        return;
      policyPending = true;
      policyFailed = false;
      policyError = () => t("checkout.policyChecking");
      updateQuote();
      const requestId = `topup-policy-${crypto.randomUUID()}`;
      try {
        const reply = await checkoutClient.support({
          api_version: 1,
          context: historyContext,
          customer_id: historyCustomerId,
          request_id: requestId,
          action: { action: "topup_policy" },
        });
        if (!historyActive()) return;
        if (
          reply.customer_id !== historyCustomerId ||
          reply.request_id !== requestId ||
          reply.result.kind !== "topup_policy"
        )
          throw Error("Core payment policy could not be validated.");
        const policy = reply.result;
        const enabled =
          policy.usd_enabled || policy.beta_payment_enabled === true;
        if (enabled) {
          const min = policy.min_paid_usd;
          const max = policy.max_paid_usd;
          if (
            !min ||
            !max ||
            decimalAtoms(min) <= 0n ||
            decimalAtoms(max) < decimalAtoms(min)
          )
            throw Error("Core payment policy could not be validated.");
          usdLimits = { min, max };
        }
        usdEnabled = enabled || policy.rub_enabled;
        rubPresets = (policy.rub_amount_options ?? []).map((o) => ({
          amountUsd: o.amountRub,
        }));
        const beforeRail = rail;
        if (!manualRail)
          rail = (policy.prefer_rub ?? preferRub()) ? "RUB" : "USD";
        method.hidden = !policy.rub_enabled || !enabled;
        rail =
          hosted?.journal?.currency ??
          (!policy.rub_enabled ? "USD" : !enabled ? "RUB" : rail);
        if (rail !== beforeRail)
          topUpAmount =
            hosted?.journal?.amount ??
            rubPresets.find(
              (_, i) => policy.rub_amount_options?.[i]?.basedOnUsd === "20",
            )?.amountUsd ??
            "";
        if (hosted && !hosted.journal) hosted.currency = rail;
        closePicker?.();
        method.replaceChildren(
          picker(
            () => t("checkout.method"),
            rail,
            [
              {
                value: "RUB",
                get label() {
                  return t("checkout.rubMethod");
                },
                detail: "",
                disabled: !policy.rub_enabled,
              },
              {
                value: "USD",
                get label() {
                  return t("checkout.usdtMethod");
                },
                detail: "",
                disabled: !enabled,
              },
            ],
            (value) => {
              manualRail = true;
              rail = value === "RUB" ? "RUB" : "USD";
              topUpAmount = "";
              testPayment.hidden =
                rail === "RUB" || policy.beta_payment_enabled !== true;
              renderAmounts();
            },
            false,
            true,
            (value) =>
              value !== rail &&
              checkout?.changeCurrency(value === "RUB" ? "RUB" : "USD") ===
                true,
          ),
        );
        testPayment.hidden =
          rail === "RUB" || policy.beta_payment_enabled !== true;
        bindText(testPayment, () =>
          testPayment.hidden ? "" : t("checkout.testPayment"),
        );
        usdOptions = policy.amount_options;
        checkout?.setTermsUrl(policy.tos_url);
      } catch (error) {
        policyFailed = true;
        const message = error instanceof Error ? error.message : undefined;
        policyError = () =>
          message ===
          "Top-ups are disabled in Core. The checkout cannot start until a payment method is enabled."
            ? t("checkout.policyDisabled")
            : message === "Core payment policy could not be validated."
              ? t("checkout.policyInvalid")
              : t("checkout.policyUnavailable");
      } finally {
        policyPending = false;
        if (historyActive()) renderAmounts();
      }
    }
    function mountTopUpCheckout() {
      if (!checkoutEnabled) return;
      if (!checkoutClient.support || !historyContext || !historyCustomerId) {
        policyError = () => t("checkout.policySignIn");
        return;
      }
      stopBackgroundTopup();
      let storage: Storage | undefined;
      try {
        storage = document.defaultView?.localStorage;
      } catch {
        /* Helper owns recovery. */
      }
      const hostedCheckout = new HostedCheckout(
        checkoutClient,
        historyContext,
        historyCustomerId,
        rail,
        storage,
        historyActive,
      );
      hosted = hostedCheckout;
      checkout = mountCheckoutView({
        box,
        checkout: hostedCheckout,
        active: historyActive,
        draft: newPanel,
        transition: transitionView,
        edit: () => switchUtility(topUp),
        done: close,
        support: () => switchUtility(support),
        credited: () => {
          void refresh();
        },
        orderChanged: () => orders.refresh(),
        amountFocused: () => input.focus({ preventScroll: true }),
      });
      const view = checkout;
      const cleanup = () => {
        view.dispose();
        const orderId = hostedCheckout.journal?.orderId;
        const state = hostedCheckout.order?.state;
        if (
          !disposed &&
          orderId &&
          (!state ||
            ["awaiting_payment", "invoice_pending", "credit_pending"].includes(
              state,
            ))
        )
          watchBackgroundTopup(historyContext, historyCustomerId, orderId);
        expansionCleanups.delete(cleanup);
      };
      expansionCleanups.add(cleanup);
      void loadPolicy();
    }
    if (openHistory) setSection("history");
    else mountTopUpCheckout();
    orders.refresh();
    renderAmounts();
  }
  function settings() {
    const box = modal("Settings");
    const overlay = box.closest<HTMLElement>(".overlay");
    const title = box.querySelector<HTMLElement>(".dialog-title");
    const titleLabel = title?.querySelector<HTMLElement>("span");
    if (titleLabel) bindText(titleLabel, () => t("message.settings"));
    const expand = button("", () => {
      settingsFullscreen = !settingsFullscreen;
      overlay?.classList.toggle("settings-fullscreen", settingsFullscreen);
      expand.setAttribute("aria-expanded", String(settingsFullscreen));
      bindAttribute(expand, "aria-label", () =>
        settingsFullscreen
          ? t("message.collapse.settings")
          : t("message.expand.settings"),
      );
      expand.innerHTML = settingsFullscreen
        ? '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>'
        : '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/></svg>';
      positionPopup();
    });
    expand.className = "support-fullscreen-button settings-fullscreen-button";
    bindAttribute(expand, "aria-label", () => t("message.expand.settings"));
    expand.setAttribute("aria-expanded", "false");
    expand.innerHTML =
      '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/></svg>';
    tooltip(expand, () => t("message.expand.settings"));
    title?.append(expand);
    overlay?.classList.add("settings-mode");
    const connection = el("section");
    connection.className = "settings-card settings-connection";
    connection.append(
      withText(
        el("h3", () => t("message.connection")),
        () => t("message.connection"),
      ),
      withText(
        el("p", () =>
          t(
            "message.choose.how.to.connect.the.current.chat.keeps.its.route.until.you.switch.it",
          ),
        ),
        () =>
          t(
            "message.choose.how.to.connect.the.current.chat.keeps.its.route.until.you.switch.it",
          ),
      ),
    );
    if (client.nativeRouteAvailable === false)
      connection.append(
        bindText(el("p"), () =>
          t(
            "message.native.routing.is.unavailable.for.this.codex.build.your.codex.chat.remains.unc",
          ),
        ),
      );
    const connectionChoices = el("div");
    connectionChoices.className = "connection-profile-options";
    const connectionFeedback = el("small");
    connectionFeedback.setAttribute("role", "status");
    for (const profile of ["shtabium", "byok"] as const) {
      const selected = byokEnabled() === (profile === "byok");
      const choice = withText(
        button(
          profile === "byok" ? "BYOK" : "Shtabium",
          () => {
            if (selected) return;
            choice.disabled = true;
            connectionFeedback.textContent = t("message.switching.connection");
            let nextRoute: Destination | null = null;
            void invoke({ command: "profile_set", payload: { profile } })
              .then((result) => {
                if (result?.error?.code === "AUTH_REQUIRED") {
                  connectionFeedback.textContent = t(
                    "message.sign.in.in.the.launcher.to.use.shtabium",
                  );
                  return;
                }
                if (!result || result.error) {
                  connectionFeedback.textContent =
                    result?.error?.message ??
                    t("message.checking.the.connection.change");
                  return;
                }
                const target =
                  profile === "shtabium"
                    ? shtabiumDestination()
                    : destination();
                const routeNeedsSwitch =
                  snapshot?.selected.route !== target.route;
                nextRoute = routeNeedsSwitch ? target : null;
                transitionView(() => {
                  closeDialog(false);
                  utilities?.remove();
                  utilities = null;
                  utilityBack = null;
                  utilityProfile = undefined;
                  render();
                  settings();
                });
                // Profile access is independent from catalog readiness. If a
                // hosted model is not available yet, keep the current chat
                // route and let the user switch it once the catalog arrives.
                // `invoke` keeps `busy` set until its finally handler. Queue the
                // route mutation for that boundary; calling prepare inline is
                // rejected by the busy guard and leaves the chat on its old
                // route while the profile indicator has already changed.
              })
              .finally(() => {
                choice.disabled = false;
                const target = nextRoute;
                nextRoute = null;
                if (
                  target &&
                  client.nativeRouteAvailable !== false &&
                  (target.route !== "shtabium" ||
                    client.developmentMode ||
                    snapshot?.demo_mode === true ||
                    target.hosted_selection !== undefined)
                )
                  void prepare(target);
              });
          },
          busy || selected,
        ),
        () => (profile === "byok" ? "BYOK" : "Shtabium"),
      );
      choice.setAttribute("aria-pressed", String(selected));
      connectionChoices.append(choice);
    }
    connection.append(connectionChoices, connectionFeedback);
    const byokSettings = el("section");
    byokSettings.className = "settings-card settings-byok";
    if (byokEnabled()) {
      byokSettings.append(
        withText(
          el("h3", () => t("message.byok.profile")),
          () => t("message.byok.profile"),
        ),
        withText(
          el("p", () =>
            t(
              "message.p0.provider.s.configuration.revision.p1.keys.remain.in.the.os.vault",
              {
                p0: snapshot?.byok?.providers.length ?? 0,
                p1: snapshot?.byok?.revision ?? "—",
              },
            ),
          ),
          () =>
            t(
              "message.p0.provider.s.configuration.revision.p1.keys.remain.in.the.os.vault",
              {
                p0: snapshot?.byok?.providers.length ?? 0,
                p1: snapshot?.byok?.revision ?? "—",
              },
            ),
        ),
      );
      const profileActions = el("div");
      profileActions.className = "byok-config-actions";
      profileActions.append(
        withText(
          button(
            () => t("message.open.models"),
            () => switchUtility(modelsView),
          ),
          () => t("message.open.models"),
        ),
        withText(
          button(
            () => t("message.reload.configuration"),
            () =>
              void invoke({
                command: "byok_config_reload",
                payload: {},
              } as Command).catch((error) => showError(error)),
          ),
          () => t("message.reload.configuration"),
        ),
      );
      byokSettings.append(profileActions);
    } else {
      byokSettings.hidden = true;
    }
    const forkSettings = el("section");
    forkSettings.className = "settings-card settings-fork";
    forkSettings.append(
      withText(
        el("h3", () => t("message.conversation.continuity")),
        () => t("message.conversation.continuity"),
      ),
      withText(
        el("p", () =>
          t(
            "message.choose.what.happens.to.the.original.chat.after.a.successful.fork",
          ),
        ),
        () =>
          t(
            "message.choose.what.happens.to.the.original.chat.after.a.successful.fork",
          ),
      ),
    );
    forkSettings.append(
      picker(
        () => t("history.preparation"),
        contextPreparation,
        [
          {
            value: "automatic",
            get label() {
              return t("history.automatic");
            },
            get detail() {
              return t("history.automaticHelp");
            },
          },
          {
            value: "manual",
            get label() {
              return t("history.manual");
            },
            get detail() {
              return t("history.manualHelp");
            },
          },
        ],
        saveContextPreparation,
        false,
        true,
      ),
      forkCleanupChoices(forkCleanup, saveForkPreference),
      withText(
        el("small", () =>
          t(
            "message.the.original.stays.untouched.if.the.fork.fails.archiving.is.reversible",
          ),
        ),
        () =>
          t(
            "message.the.original.stays.untouched.if.the.fork.fails.archiving.is.reversible",
          ),
      ),
    );
    const account = el("div");
    account.className = "settings-card settings-account";
    account.append(
      withText(
        el("h3", () => t("message.account")),
        () => t("message.account"),
      ),
      withText(
        el("p", () =>
          snapshot?.account === "access_pending" && !client.developmentMode
            ? snapshot?.demo_mode
              ? t("message.login.local.development.account")
              : t("message.signed.in.preparing.shtabium.access")
            : snapshot?.account === "ready"
              ? t("message.signed.in.to.shtabium")
              : {
                  signed_out: t("message.signed.out"),
                  expired: t(
                    "message.your.shtabium.session.expired.sign.in.again",
                  ),
                  revoked: t("message.shtabium.access.was.revoked"),
                  provisioning: t(
                    "message.signed.in.preparing.shtabium.access",
                  ),
                  access_pending: t(
                    "message.signed.in.preparing.shtabium.access",
                  ),
                  ready: t("message.signed.in.to.shtabium"),
                }[snapshot?.account ?? "signed_out"],
        ),
        () =>
          snapshot?.account === "access_pending" && !client.developmentMode
            ? snapshot?.demo_mode
              ? t("message.login.local.development.account")
              : t("message.signed.in.preparing.shtabium.access")
            : snapshot?.account === "ready"
              ? t("message.signed.in.to.shtabium")
              : {
                  signed_out: t("message.signed.out"),
                  expired: t(
                    "message.your.shtabium.session.expired.sign.in.again",
                  ),
                  revoked: t("message.shtabium.access.was.revoked"),
                  provisioning: t(
                    "message.signed.in.preparing.shtabium.access",
                  ),
                  access_pending: t(
                    "message.signed.in.preparing.shtabium.access",
                  ),
                  ready: t("message.signed.in.to.shtabium"),
                }[snapshot?.account ?? "signed_out"],
      ),
    );
    const signedOut =
      snapshot?.account === "signed_out" ||
      snapshot?.account === "expired" ||
      snapshot?.account === "revoked";
    const accountAction = withText(
      button(
        () =>
          signedOut ? t("message.sign.in.to.shtabium") : t("message.log.out"),
        () => {
          accountAction.textContent = signedOut
            ? t("message.opening.sign.in")
            : t("message.signing.out");
          accountAction.disabled = true;
          account.classList.add("is-signing-out");
          accountAction.setAttribute("aria-busy", "true");
          if (!signedOut) {
            void invokeLifecycle("auth_sign_out").finally(() => {
              // A failed/rejected lifecycle request must not freeze a retained dialog.
              if (disposed || !accountAction.isConnected) return;
              accountAction.textContent = logoutRequest
                ? t("message.check.sign.out")
                : t("message.log.out");
              accountAction.disabled = false;
              accountAction.removeAttribute("aria-busy");
              account.classList.remove("is-signing-out");
            });
            return;
          }
          void invoke({ command: "auth_begin" }).then((result) => {
            if (result?.state === "committed" && !signedOut) {
              accountAction.textContent = t("message.signed.out");
            } else if (opened && dialog) settings();
          });
        },
        busy,
      ),
      () =>
        signedOut ? t("message.sign.in.to.shtabium") : t("message.log.out"),
    );
    const accountActions = el("div");
    accountActions.className = "settings-account-actions";
    accountActions.append(accountAction);
    if (!signedOut && !snapshot?.demo_mode && !byokEnabled()) {
      accountActions.append(
        withText(
          button(
            () => t("message.manage.sessions"),
            () => {
              void invoke({ command: "auth_manage_sessions" });
            },
            busy,
          ),
          () => t("message.manage.sessions"),
        ),
      );
    }
    account.append(accountActions);
    const appearance = el("div");
    appearance.className = "settings-grid";
    appearance.append(
      picker(
        "Theme",
        theme,
        [
          {
            value: "auto",
            get label() {
              return t("message.match.codex");
            },
            get detail() {
              return t("message.use.native.appearance");
            },
          },
          {
            value: "dark",
            get label() {
              return t("message.dark");
            },
            get detail() {
              return t("message.charcoal.surfaces");
            },
          },
          {
            value: "light",
            get label() {
              return t("message.light");
            },
            get detail() {
              return t("message.light.surfaces");
            },
          },
        ],
        (value) => {
          theme = value as typeof theme;
          persistThemePreference();
          updateTheme?.();
          settings();
        },
      ),
      picker(
        "Language",
        currentPreference(),
        [
          {
            value: "system",
            get label() {
              return t("language.system");
            },
            get detail() {
              return t("language.systemHelp");
            },
          },
          ...languages.map((item) => ({
            value: item.id,
            label: item.name,
            detail: "",
          })),
        ],
        (value) => {
          void selectLanguage(value);
        },
        languageSaving,
      ),
    );
    const appearanceCard = el("section");
    appearanceCard.className = "settings-card settings-appearance";
    appearanceCard.append(
      withText(
        el("h3", () => t("message.appearance")),
        () => t("message.appearance"),
      ),
      withText(
        el("p", () => t("message.make.bridge.feel.at.home.in.codex")),
        () => t("message.make.bridge.feel.at.home.in.codex"),
      ),
      appearance,
    );
    const languageFeedback = el("p");
    languageFeedback.className = "language-feedback";
    languageFeedback.setAttribute("role", "status");
    appearanceCard.append(languageFeedback);
    const currencyCard = el("section");
    currencyCard.className = "settings-card settings-currency";
    currencyCard.append(
      withText(
        el("h3", () => t("message.currency.display")),
        () => t("message.currency.display"),
      ),
      withText(
        el("p", () =>
          t(
            "message.your.display.preference.is.shared.by.shtabium.and.byok.provider.prices.and.rec",
          ),
        ),
        () =>
          t(
            "message.your.display.preference.is.shared.by.shtabium.and.byok.provider.prices.and.rec",
          ),
      ),
    );
    const currencyForm = el("form");
    currencyForm.className = "byok-currency-form";
    const symbolLabel = withText(
      el("label", () => t("message.currency.symbol")),
      () => t("message.currency.symbol"),
    );
    const symbolInput = el("input");
    symbolInput.value = customCurrencySymbol;
    symbolInput.maxLength = 12;
    symbolInput.required = true;
    bindAttribute(symbolInput, "aria-label", () =>
      t("message.currency.symbol"),
    );
    const rateLabel = withText(
      el("label", () => t("message.units.per.1")),
      () => t("message.units.per.1"),
    );
    const rateInput = el("input");
    rateInput.value = String(displayMultiplier);
    rateInput.inputMode = "decimal";
    rateInput.required = true;
    bindAttribute(rateInput, "aria-label", () =>
      t("message.display.currency.multiplier"),
    );
    symbolLabel.append(symbolInput);
    rateLabel.append(rateInput);
    const currencyPreview = el("small");
    currencyPreview.className = "currency-preview";
    currencyPreview.setAttribute("role", "status");
    const updateCurrencyPreview = () => {
      const value = Number(rateInput.value.replace(",", "."));
      bindText(currencyPreview, () =>
        Number.isFinite(value) && value > 0
          ? `$1 → ${value.toLocaleString(currentLocale(), { maximumFractionDigits: 8 })} ${symbolInput.value.trim()}`
          : t("message.enter.a.positive.conversion.multiplier"),
      );
    };
    symbolInput.oninput = updateCurrencyPreview;
    rateInput.oninput = updateCurrencyPreview;
    const currencySave = withText(
      el("button", () => t("message.save.display")),
      () => t("message.save.display"),
    );
    currencySave.type = "submit";
    currencySave.className = "byok-save-display";
    currencyForm.append(symbolLabel, rateLabel, currencyPreview, currencySave);
    currencyForm.onsubmit = (event) => {
      event.preventDefault();
      const value = Number(rateInput.value.replace(",", "."));
      symbolInput.value = symbolInput.value.trim();
      rateInput.value = rateInput.value.trim();
      symbolInput.removeAttribute("aria-invalid");
      rateInput.removeAttribute("aria-invalid");
      currencyForm.querySelector(".byok-field-error")?.remove();
      let message = "";
      if (!symbolInput.value || /[\u0000-\u001f\u007f]/.test(symbolInput.value))
        message = t("message.enter.a.valid.currency.symbol");
      else if (!Number.isFinite(value) || value <= 0)
        message = t("message.enter.a.positive.conversion.multiplier");
      if (message) {
        const field = !symbolInput.value ? symbolInput : rateInput;
        field.setAttribute("aria-invalid", "true");
        const error = withText(el("small", message), () => message);
        error.className = "byok-field-error";
        currencyForm.append(error);
        setTimeout(() => {
          error.remove();
          field.removeAttribute("aria-invalid");
        }, 4800);
        updateCurrencyPreview();
        return;
      }
      customCurrencySymbol = symbolInput.value.trim();
      displayMultiplier = value;
      displayCurrency = "RUB";
      saveCurrencyDisplay();
      updateComposerStatus();
      render();
      bindText(currencyPreview, () =>
        t("message.saved.display.conversion.only"),
      );
    };
    updateCurrencyPreview();
    currencyCard.append(currencyForm);
    box.classList.add("settings-view");
    const content = el("div");
    content.className = "settings-content";
    content.append(
      connection,
      ...(byokEnabled() ? [byokSettings] : []),
      account,
      appearanceCard,
      currencyCard,
      forkSettings,
    );
    if (byokEnabled()) {
      const advanced = el("section");
      advanced.className = "settings-card byok-advanced-configuration";
      advanced.append(
        withText(
          el("h3", () => t("message.advanced.configuration")),
          () => t("message.advanced.configuration"),
        ),
        withText(
          el("p", () =>
            t(
              "message.for.advanced.users.the.saved.byok.config.jsonc.file.defines.provider.endpoints",
            ),
          ),
          () =>
            t(
              "message.for.advanced.users.the.saved.byok.config.jsonc.file.defines.provider.endpoints",
            ),
        ),
      );
      const info = withText(
        el("small", () =>
          t("message.p0.providers.p1.models.prices.in.usd.per.1m.tokens", {
            p0: snapshot?.byok?.providers.length ?? 0,
            p1:
              snapshot?.byok?.providers.reduce(
                (n, p) => n + p.models.length,
                0,
              ) ?? 0,
          }),
        ),
        () =>
          t("message.p0.providers.p1.models.prices.in.usd.per.1m.tokens", {
            p0: snapshot?.byok?.providers.length ?? 0,
            p1:
              snapshot?.byok?.providers.reduce(
                (n, p) => n + p.models.length,
                0,
              ) ?? 0,
          }),
      );
      advanced.append(info);
      const actions = el("div");
      actions.className = "byok-config-actions";
      const feedback = el("small");
      feedback.className = "byok-config-feedback";
      feedback.setAttribute("role", "status");
      const reload = withText(
        button(
          () => t("message.reload.from.file"),
          async () => {
            reload.disabled = restore.disabled = true;
            feedback.textContent = t("message.reading.configuration");
            try {
              const result = await invoke({ command: "byok_config_reload" });
              feedback.textContent =
                result?.error?.message ??
                (result
                  ? t(
                      "message.configuration.reloaded.test.connections.to.unlock.models",
                    )
                  : t("message.waiting.for.operation.confirmation"));
            } finally {
              reload.disabled = restore.disabled = false;
            }
          },
        ),
        () => t("message.reload.from.file"),
      );
      tooltip(reload, () =>
        t(
          "message.read.changes.saved.externally.in.byok.config.jsonc.this.does.not.fetch.models.",
        ),
      );
      let confirming = false;
      const restore = withText(
        button(
          () => t("message.restore.defaults"),
          async () => {
            if (!confirming) {
              confirming = true;
              restore.textContent = t("message.confirm.restore");
              feedback.textContent = t(
                "message.replace.providers.models.prices.and.limits.with.the.bundled.preset.a.backup.is",
              );
              return;
            }
            reload.disabled = restore.disabled = true;
            feedback.textContent = t("message.restoring.bundled.preset");
            try {
              const result = await invoke({ command: "byok_config_reset" });
              feedback.textContent =
                result?.error?.message ??
                (result
                  ? t("byok.resetDone")
                  : t("message.waiting.for.operation.confirmation"));
            } finally {
              confirming = false;
              restore.textContent = t("message.restore.defaults");
              reload.disabled = restore.disabled = false;
            }
          },
        ),
        () => t("message.restore.defaults"),
      );
      tooltip(restore, () =>
        t(
          "message.restore.the.separate.built.in.provider.model.preset.back.up.the.current.file.a",
        ),
      );
      actions.append(reload, restore);
      advanced.append(actions, feedback);
      content.append(advanced);
    }
    box.append(content);
    observeExpandable(
      expand,
      overlay,
      content,
      () => settingsFullscreen,
      () => {
        settingsFullscreen = false;
        overlay?.classList.remove("settings-fullscreen");
        expand.setAttribute("aria-expanded", "false");
        bindAttribute(expand, "aria-label", () => t("message.expand.settings"));
        expand.innerHTML =
          '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/></svg>';
      },
    );
  }
  function usageOverview(): HTMLElement {
    const current = snapshot!;
    const overview = el("div");
    overview.className = "overview";
    const byok = byokEnabled();
    const balance = byok ? el("div") : button("", () => switchUtility(topUp));
    balance.className = "balance-action";
    if (byok) {
      const amount = current.metrics.byok_total_spent;
      const unknownRequests = current.metrics.byok_unknown_cost_requests ?? 0;
      const partial = amount != null && unknownRequests > 0;
      bindAttribute(balance, "aria-label", () => t("message.total.spent"));
      balance.append(
        withText(
          el("small", () => t("message.total.spent")),
          () => t("message.total.spent"),
        ),
        numberNode(
          "byok-spent",
          amount ? `${displayAmount(amount, 1, 2)}${partial ? "+" : ""}` : "—",
        ),
        withText(
          el("small", () => t("message.estimated.all.byok.chats")),
          () => t("message.estimated.all.byok.chats"),
        ),
      );
      tooltip(balance, () =>
        amount
          ? partial
            ? t("usage.byokPartial", {
                p0: displayAmount(amount, 1, 9, false),
                p1: missingRequests(unknownRequests),
              })
            : t(
                "message.recorded.byok.usage.estimates.on.this.device.missing.cache.details.use.regular",
              )
          : t(
              "message.total.spend.is.unavailable.until.at.least.one.byok.request.has.known.usage.and",
            ),
      );
    } else {
      if (client.developmentMode && developmentLabels)
        balance.classList.add("is-preview-account");
      bindAttribute(balance, "aria-label", () => t("message.balance.top.up"));
      tooltip(
        balance,
        () =>
          `${money(current.balance.amount)}${current.balance.authority === "direct_estimate" ? t("message.developer.estimate") : ""}`,
      );
      balance.append(
        withText(
          el("small", () => t("message.balance")),
          () => t("message.balance"),
        ),
        numberNode(
          "balance",
          current.balance.amount
            ? displayAmount(current.balance.amount, 1, 2)
            : t("message.unknown"),
        ),
        withText(
          el("small", () =>
            current.balance.stale
              ? t("message.last.known.stale")
              : client.developmentMode && developmentLabels
                ? t("message.synthetic.preview.2")
                : current.balance.authority === "direct_estimate"
                  ? ""
                  : t("message.last.reported"),
          ),
          () =>
            current.balance.stale
              ? t("message.last.known.stale")
              : client.developmentMode && developmentLabels
                ? t("message.synthetic.preview.2")
                : current.balance.authority === "direct_estimate"
                  ? ""
                  : t("message.last.reported"),
        ),
      );
    }
    const count = (value: number | null): string =>
      value === null ? t("message.unavailable") : compactNumber(value);
    const lifetime = el("div");
    lifetime.className = "lifetime-usage";
    const partialLifetime =
      current.metrics.lifetime_tokens === null &&
      (current.metrics.lifetime_known_tokens ?? 0) > 0;
    const lifetimeAmount = numberNode(
      "lifetime",
      partialLifetime
        ? `${count(current.metrics.lifetime_known_tokens!)}+`
        : count(current.metrics.lifetime_tokens),
    );
    lifetimeAmount.classList.toggle(
      "is-unavailable",
      current.metrics.lifetime_tokens === null && !partialLifetime,
    );
    lifetime.append(
      withText(
        el("small", () => t("message.all.time.tokens")),
        () => t("message.all.time.tokens"),
      ),
      lifetimeAmount,
    );
    tooltip(lifetime, () =>
      current.metrics.lifetime_tokens === null
        ? partialLifetime
          ? t("usage.tokensPartial", {
              p0: current.metrics.lifetime_known_tokens!.toLocaleString(
                currentLocale(),
              ),
              p1: missingRequests(current.metrics.lifetime_unknown_requests),
            })
          : t("message.some.request.counters.are.unavailable")
        : t("usage.tokensComplete", {
            p0: current.metrics.lifetime_tokens.toLocaleString(currentLocale()),
          }),
    );
    overview.append(balance, lifetime);
    const chat = el("div");
    chat.className = "chat-usage";
    const heading = el("div");
    heading.className = "chat-usage-heading";
    tooltip(heading, () =>
      current.metrics.inherited
        ? t("message.includes.fork.history")
        : t("message.recorded.shtabium.usage"),
    );
    heading.append(
      withText(
        el("strong", () => t("message.this.chat")),
        () => t("message.this.chat"),
      ),
    );
    const metrics = el("div");
    metrics.className = "chat-metrics";
    const metric = (label: TextValue, value: string, hint: TextValue) => {
      const item = el("div");
      const amount = numberNode(`chat-${readText(label)}`, value);
      amount.classList.toggle(
        "is-unavailable",
        value === t("message.unavailable"),
      );
      item.append(
        withText(el("small", readText(label)), () => readText(label)),
        amount,
      );
      tooltip(item, hint);
      return item;
    };
    const used = current.visible.context_tokens,
      limit = current.visible.context_limit;
    const partialTokens =
      current.metrics.chat_tokens === null &&
      (current.metrics.chat_known_tokens ?? 0) > 0;
    const recordedSpend = recordedChatSpend(current);
    const contextMetric = metric(
      () => t("message.context"),
      used === null ? "—" : count(used),
      () =>
        used === null
          ? t("usage.contextUnknown")
          : limit
            ? t("message.p0.of.p1.tokens.in.the.current.model.context", {
                p0: count(used),
                p1: count(limit),
              })
            : t(
                "message.current.context.reported.by.codex.capacity.is.unavailable.until.the.engine.rep",
              ),
    );
    if (used !== null && limit !== null && limit > 0) {
      const meter = el("progress");
      meter.max = limit;
      meter.value = Math.min(used, limit);
      bindAttribute(meter, "aria-label", () => t("message.context.used"));
      contextMetric.append(meter);
      contextMetric.append(
        withText(
          el("small", () =>
            t("message.p0.of.p1", {
              p0: Math.min(100, Math.round((used / limit) * 100)),
              p1: count(limit),
            }),
          ),
          () =>
            t("message.p0.of.p1", {
              p0: Math.min(100, Math.round((used / limit) * 100)),
              p1: count(limit),
            }),
        ),
      );
    }
    metrics.append(
      contextMetric,
      metric(
        () => t("message.tokens"),
        partialTokens
          ? `${count(current.metrics.chat_known_tokens!)}+`
          : current.metrics.chat_tokens === null
            ? "—"
            : count(current.metrics.chat_tokens),
        () =>
          current.metrics.chat_tokens === null
            ? partialTokens
              ? t("usage.tokensPartial", {
                  p0: current.metrics.chat_known_tokens!.toLocaleString(
                    currentLocale(),
                  ),
                  p1: missingRequests(current.metrics.chat_unknown_requests),
                })
              : t("usage.tokensUnknown")
            : t(
                "message.cumulative.shtabium.input.output.across.this.chat.s.requests.including.tool.fo",
              ),
      ),
      metric(
        () => t("message.spend"),
        (() => {
          const estimate = recordedSpend.partial
            ? recordedSpend.cost
            : developmentChannelSpend(current);
          const approximate =
            current.usage.state === "estimated" ||
            current.usage.authority === "direct_estimate" ||
            current.usage.authority === "development_mock";
          return estimate
            ? `${approximate ? "~" : ""}${displayAmount(estimate, 1, 4)}${recordedSpend.partial ? "+" : ""}`
            : "—";
        })(),
        () =>
          recordedSpend.partial
            ? t("usage.chatPartial", {
                p0: displayAmount(recordedSpend.cost!, 1, 9, false),
                p1: missingRequests(current.metrics.chat_unknown_cost_requests),
              })
            : current.usage.cost === null
              ? t("usage.costUnknown")
              : client.developmentMode
                ? t("usage.mockPricing", { p0: channel })
                : byok
                  ? t(
                      "message.recorded.byok.usage.estimates.on.this.device.missing.cache.details.use.regular",
                    )
                  : t("usage.costAuthority"),
      ),
    );
    chat.append(heading, metrics);
    overview.append(chat);
    return overview;
  }
  function render(animateNotifications = true) {
    if (disposed) return;
    syncHostedFeed();
    syncAppUpdateNotification();
    if ((byokEnabled() && !snapshot?.app_update) || !notificationsReady()) {
      notificationsOpen = false;
      selectedNotification = null;
    }
    const navigationState = captureNavigation();
    const previousNotifications = root.querySelector<HTMLElement>(
      ".notifications-panel",
    );
    const notificationSignature = JSON.stringify({
      customerId: snapshot?.hosted_feed?.customerId,
      view: selectedNotification
        ? {
            id: selectedNotification.id,
            title: selectedNotification!.title,
            copy: selectedNotification!.copy,
            time: selectedNotification!.time,
            detail: hostedNotificationDetails,
            status: hostedNotificationStatus,
            busy: hostedNotificationBusy,
          }
        : notifications,
    });
    if (notificationSignature !== notificationViewSignature) {
      notificationViewSignature = notificationSignature;
      notificationViewVersion++;
    }
    // Keep content out of DOM identity attributes, especially full news text.
    const notificationKey = String(notificationViewVersion);
    const sameNotification =
      !!selectedNotification &&
      previousNotifications?.dataset.item === selectedNotification.id;
    const retainNotifications =
      notificationsOpen &&
      previousNotifications?.dataset.view === notificationKey;
    const notificationScroll =
      previousNotifications?.querySelector<HTMLElement>(
        ".notification-list,.notification-detail",
      )?.scrollTop ?? 0;
    const leftScroll =
      root.querySelector<HTMLElement>(".menu-scroll")?.scrollTop ?? 0;

    const previousBody = root.querySelector<HTMLElement>(".menu-body");
    const previousBodyHeight = previousBody?.getBoundingClientRect().height;
    const previousGap =
      previousBody &&
      document.defaultView?.getComputedStyle(previousBody).columnGap;
    const previousPopupHeight = root
      .querySelector(".popup")
      ?.getBoundingClientRect().height;
    const previousLeftWidth = root
      .querySelector(".menu-scroll")
      ?.getBoundingClientRect().width;
    const previousAsideWidth =
      previousNotifications?.getBoundingClientRect().width;
    const wasNotificationsOpen = root
      .querySelector(".popup")
      ?.classList.contains("notifications-open");
    // Preserve the displayed frame above, then release notification-owned
    // animations before measuring a replacement view's natural height.
    finishNotificationsTransition?.();
    const focused = activeElement();
    const focusName =
      focused?.getAttribute("aria-label") ?? focused?.textContent;
    closePicker?.();
    const saved = dialog;
    // Detaching the retained dialog resets browser-owned scroll positions.
    const savedScroll = Array.from(
      saved?.querySelectorAll<HTMLElement>(scrollSurfaceSelector) ?? [],
      (node) => ({ node, top: node.scrollTop, left: node.scrollLeft }),
    );
    if (!referralSessionAvailable()) {
      referralSnapshot = null;
      referralRequest++;
      referralSeenEarnings.clear();
      for (let index = notifications.length - 1; index >= 0; index--)
        if (notifications[index].kind === "referral")
          notifications.splice(index, 1);
      const box = saved?.querySelector<HTMLElement>(".referral-view");
      if (box) signedOutReferrals(box);
    } else if (saved?.dataset.view === "Invite & Earn")
      updateReferralMoney(saved);
    if (focused && !saved?.contains(focused)) focused.blur();
    cleanupTooltips(true);
    // Keep the popup node mounted across ordinary state renders. Replacing the
    // fixed-position root subtree made Chromium tear down layout, focus and
    // scroll state on every picker/control interaction, which was the source
    // of the visible whole-panel "shake". Only transient auxiliary nodes are
    // refreshed here; the existing popup is retained until the new frame is
    // ready below.
    const mountedPopup = root.querySelector<HTMLElement>(".popup");
    for (const tip of pinnedTooltips.keys())
      if (!tip.isConnected) root.append(tip);
    if (contextMenu && !contextMenu.isConnected) root.append(contextMenu);
    // Composer controls keep their identity across panel-only renders.
    let launcher = launcherRoot.querySelector<HTMLButtonElement>(".launcher");
    if (!launcher) {
      launcherRoot.append(withText(el("style", styles), () => styles));
      launcher = button("", () => togglePopup("composer"));
      launcher.className = "launcher";
      launcher.innerHTML = logo + colorLogo;
      bindAttribute(launcher, "aria-label", () => "Shtabium");
      launcher.setAttribute("aria-controls", "shtabium-popup");
      launcher.setAttribute("aria-haspopup", "dialog");
      launcher.addEventListener("contextmenu", (event) => {
        openContextMenu(event, launcher!);
      });
      launcherRoot.append(launcher);
    }
    if (launcher.getAttribute("aria-expanded") !== String(opened))
      launcher.setAttribute("aria-expanded", String(opened));
    updateComposerStatus();
    reconcileNavigation();
    reconcileQuota();
    let section = el("section");
    section.className = "popup";
    section.dataset.entry = popupEntry;
    section.id = "shtabium-popup";
    section.hidden = !opened;
    section.tabIndex = -1;
    section.setAttribute("role", "dialog");
    bindAttribute(section, "aria-label", () => "Shtabium");
    section.onkeydown = (event) => {
      if (event.key !== "Tab" || dialog) return;
      const controls = Array.from(
        section.querySelectorAll<HTMLElement>(
          "button:not(:disabled),select:not(:disabled),input:not(:disabled),textarea:not(:disabled)",
        ),
      ).filter(
        (node) =>
          node.getClientRects().length > 0 &&
          node.getAttribute("aria-hidden") !== "true",
      );
      const first = controls[0],
        last = controls.at(-1);
      if (
        event.shiftKey &&
        (activeElement() === first || activeElement() === section)
      ) {
        event.preventDefault();
        last?.focus();
      } else if (
        !event.shiftKey &&
        (activeElement() === last || activeElement() === section)
      ) {
        event.preventDefault();
        first?.focus();
      }
    };
    const header = el("header");
    const brand = el("div");
    brand.className = "brand";
    const titleLogo = el("button");
    titleLogo.type = "button";
    bindAttribute(titleLogo, "aria-label", () =>
      t("message.shtabium.logo.surprise"),
    );
    titleLogo.className = "title-logo";
    titleLogo.innerHTML = logo + colorLogo;
    const joke = el("span");
    joke.className = "logo-joke";
    joke.append(
      ...logoTips[logoTipIndex].map((line) =>
        withText(el("span", line), () => line),
      ),
    );
    titleLogo.onclick = () => {
      logoTipIndex = (logoTipIndex + 1) % logoTips.length;
      joke.replaceChildren(
        ...logoTips[logoTipIndex].map((line) =>
          withText(el("span", line), () => line),
        ),
      );
      if (
        !document.defaultView?.matchMedia?.("(prefers-reduced-motion: reduce)")
          .matches
      ) {
        joke.getAnimations?.().forEach((animation) => animation.cancel());
        const animation = joke.animate?.(
          [
            { opacity: 0.3, transform: "translateY(2px)" },
            { opacity: 1, transform: "translateY(0)" },
          ],
          { duration: 180, easing: "ease-out" },
        );
        void animation?.finished.catch(() => {});
      }
    };
    titleLogo.append(joke);
    brand.append(titleLogo);
    const brandLabel = withText(el("strong", "Shtabium"), () => "Shtabium");
    brandLabel.className = "brand-label";
    brand.append(brandLabel);
    const notificationButton = button("", () => {
      if (!notificationsReady()) return;
      notificationsOpen = !notificationsOpen;
      selectedNotification = null;
      render();
      if (notificationsOpen) void refreshHostedInbox();
    });
    notificationButton.innerHTML = icons.bell;
    notificationButton.className = "icon-button notification-button";
    bindAttribute(notificationButton, "aria-label", () =>
      notificationsOpen
        ? t("message.close.notifications")
        : t("message.open.notifications"),
    );
    notificationButton.setAttribute("aria-expanded", String(notificationsOpen));
    notificationButton.disabled = !notificationsReady();
    notificationButton.setAttribute(
      "aria-disabled",
      String(!notificationsReady()),
    );
    const feed = snapshot?.hosted_feed;
    const localService = new Set([
      ...(feed?.notices ?? [])
        .filter(
          (n) =>
            locallyRead("notifications", n.id) ||
            !customerNotification(n.noticeType),
        )
        .map((n) => n.id),
      ...[...hostedInbox.notices.values()]
        .filter(
          (n) =>
            locallyRead("notifications", n.id) || !customerNotification(n.type),
        )
        .map((n) => n.id),
    ]).size;
    const localNews = (feed?.news ?? []).filter((n) =>
      locallyRead("news", n.id),
    ).length;
    const visibleServiceUnread = notifications.some(
      (item) => item.kind !== "model" && item.unread,
    );
    const visibleNewsUnread = notifications.some(
      (item) => item.kind === "model" && item.unread,
    );
    const unread =
      !client.developmentMode && feed?.summary
        ? visibleServiceUnread ||
          visibleNewsUnread ||
          (!hostedInbox.complete &&
            BigInt(feed.summary.serviceUnread) > BigInt(localService)) ||
          ((feed.moreNews || feed.newsStale) &&
            feed.summary.newsUnread !== null &&
            BigInt(feed.summary.newsUnread) > BigInt(localNews))
        : notifications.some((item) => item.unread);
    if (unread) {
      const dot = el("span");
      dot.className = "notification-dot";
      bindAttribute(dot, "aria-label", () => t("message.new.notifications"));
      notificationButton.append(dot);
    }
    header.append(brand);
    if (notificationsOpen) {
      const notificationTitle = withText(
        el("strong", () => t("message.notifications")),
        () => t("message.notifications"),
      );
      notificationTitle.className = "notification-title";
      // The header survives detail navigation visually; only opening the pane
      // should introduce its title, not every snapshot/control redraw.
      if (wasNotificationsOpen) notificationTitle.classList.add("is-stable");
      header.append(notificationTitle);
    }
    if (!byokEnabled() || snapshot?.app_update)
      header.append(notificationButton);
    if (notificationsOpen) section.classList.add("notifications-open");
    if (selectedNotification) section.classList.add("notification-detail-open");
    section.append(header);
    if (client.developmentMode && developmentLabels) {
      const badge = withText(
        el("span", () => t("message.development.preview")),
        () => t("message.development.preview"),
      );
      badge.className = "badge";
      header.append(badge);
    }
    const status = withText(el("p", notice), () => notice);
    status.className = "status";
    status.setAttribute("role", "status");
    if (notice) section.append(status);
    if (snapshot) {
      if (client.nativeRouteAvailable === false)
        section.append(
          withText(
            el("p", () =>
              t(
                "message.native.routing.is.unavailable.for.this.codex.build.your.codex.chat.remains.unc",
              ),
            ),
            () =>
              t(
                "message.native.routing.is.unavailable.for.this.codex.build.your.codex.chat.remains.unc",
              ),
          ),
        );
      const controls = el("div");
      controls.className = "route-actions";
      const nativeSelected = !externalMode();
      const routeAvailable = client.nativeRouteAvailable !== false;
      const chatBusy =
        !!snapshot.visible.thread_id &&
        (snapshot.visible.switch_ready === false ||
          Object.values(snapshot.boundary).some(Boolean));
      const busyFork =
        chatBusy &&
        snapshot.visible.turn_active === true &&
        snapshot.capabilities.fork;
      const needsRead =
        chatBusy &&
        snapshot.visible.turn_active === false &&
        !Object.values(snapshot.boundary).some(Boolean);
      const routeButtonLabel = () =>
        !composerAvailable
          ? t("message.composer.unavailable")
          : pending
            ? switchNeedsManualCheck()
              ? t("message.check.switch.again")
              : t("message.checking.switch")
            : busy
              ? t("message.switching")
              : needsRead
                ? t("message.check.switch.again")
                : busyFork
                  ? t("fork.busyAction")
                  : chatBusy
                    ? t("message.chat.busy")
                    : nativeSelected
                      ? byokEnabled()
                        ? t("message.switch.to.byok")
                        : t("message.switch.to.shtabium")
                      : t("message.switch.to.codex");
      const routeButton = withText(
        button(
          routeButtonLabel,
          () => {
            if (pending) {
              void reconcile();
              return;
            }
            if (needsRead) {
              void refresh();
              return;
            }
            if (busyFork) {
              forkOffer(
                nativeSelected
                  ? destination()
                  : { route: "native", model: null, policy: null },
              );
              return;
            }
            if (nativeSelected) {
              void prepare();
              return;
            }
            void returnToNative();
          },
          busy ||
            !!pending ||
            (chatBusy && !busyFork && !needsRead) ||
            !routeAvailable ||
            !composerAvailable,
        ),
        routeButtonLabel,
      );
      routeButton.className = nativeSelected
        ? byokEnabled()
          ? "route-switch route-switch-to-byok"
          : "route-switch route-switch-to-shtabium"
        : "route-switch route-switch-to-codex";
      bindAttribute(routeButton, "aria-label", routeButtonLabel);
      controls.append(routeButton);
      if (!nativeSelected && snapshot.visible.thread_id && routeAvailable) {
        const current = structuredClone(snapshot.selected);
        const review = button(
          () => t("history.reviewCurrent"),
          () => {
            if (!pending && !busy && !routeTransition)
              void prepare(
                current,
                undefined,
                false,
                undefined,
                undefined,
                true,
              );
          },
          busy ||
            !!pending ||
            chatBusy ||
            !composerAvailable ||
            routeTransition,
        );
        review.className = "review-context";
        controls.append(review);
      }
      if (chatBusy && !busyFork && !needsRead && !pending && routeAvailable) {
        const help = el("span", "?");
        help.className = "route-busy-help";
        help.setAttribute("aria-label", t("message.chat.busy"));
        tooltip(
          help,
          () => t("message.stop.current.turn.before.switching"),
          true,
        );
        controls.append(help);
      }
      const routing = el("div");
      routing.className = "routing-grid";
      const catalog = snapshot.catalog;
      const providerInfo = new Map<
        string,
        { id: string; name: string; entries: typeof catalog }
      >();
      for (const entry of catalog) {
        const id =
          entry.provider_id ?? providerForModel(entry.model) ?? "shtabium";
        const existing = providerInfo.get(id);
        if (existing) existing.entries.push(entry);
        else
          providerInfo.set(id, {
            id,
            name: entry.provider_name ?? (id === "shtabium" ? "Shtabium" : id),
            entries: [entry],
          });
      }
      const providers = [...providerInfo.values()];
      const selectedProvider =
        providers.find((entry) => entry.id === shtabiumProviderId) ??
        providers[0];
      if (client.developmentMode || snapshot.demo_mode)
        shtabiumProviderId = selectedProvider?.id ?? null;
      const providerEntries = selectedProvider?.entries ?? [];
      const models = [
        ...new Set(providerEntries.map((entry) => entry.model)),
      ].sort(
        (a, b) =>
          (modelHistory.indexOf(a) < 0
            ? Number.MAX_SAFE_INTEGER
            : modelHistory.indexOf(a)) -
          (modelHistory.indexOf(b) < 0
            ? Number.MAX_SAFE_INTEGER
            : modelHistory.indexOf(b)),
      );
      if (models.length && !models.includes(model)) {
        model = models[0];
        // Automatic compatibility selection is not a recent user choice.
      }
      const providerField = picker(
        "Provider",
        selectedProvider?.id ?? "",
        providers.map((entry) => ({
          value: entry.id,
          label: entry.name,
          get detail() {
            return t("message.p0.models.p1.channels", {
              p0: new Set(entry.entries.map((item) => item.model)).size,
              p1: new Set(entry.entries.map((item) => item.channel)).size,
            });
          },
        })),
        (value) => {
          shtabiumProviderId = value;
          const next = providerInfo.get(value)?.entries[0]?.model;
          if (next) model = next;
          render();
        },
        !providers.length,
      );
      providerField.classList.add("shtabium-provider-column");
      providerField
        .querySelector(".picker-menu")
        ?.classList.add("shtabium-provider-menu");
      const decorateProviderPicker = () => {
        const selected = providers.find(
          (entry) => entry.id === shtabiumProviderId,
        );
        const copy = providerField.querySelector<HTMLElement>(
          ".picker-trigger>.picker-selection",
        );
        if (selected && copy) {
          copy.replaceChildren(
            providerLogo(document, selected.id, "mark"),
            withText(el("span", selected.name), () => selected.name),
          );
          copy.classList.add("provider-selection");
        }
        for (const option of Array.from(
          providerField.querySelectorAll<HTMLElement>("[role=option]"),
        )) {
          const entry = providers.find(
            (item) => item.id === option.dataset.value,
          );
          const target = option.querySelector<HTMLElement>(":scope > span");
          if (entry && target) {
            target.classList.add("shtabium-provider-option");
            const text = el("span");
            text.className = "shtabium-provider-option-text";
            text.append(
              withText(el("strong", entry.name), () => entry.name),
              withText(
                el("small", () =>
                  t("message.p0.models", {
                    p0: new Set(entry.entries.map((item) => item.model)).size,
                  }),
                ),
                () =>
                  t("message.p0.models", {
                    p0: new Set(entry.entries.map((item) => item.model)).size,
                  }),
              ),
            );
            target.replaceChildren(
              providerLogo(document, entry.id, "mark"),
              text,
            );
          }
        }
      };
      decorateProviderPicker();
      const modelField = picker(
        "Model",
        model,
        models.map((m) => ({ value: m, label: modelLabel(m), detail: m })),
        (value) => {
          rememberModel(value as ModelId);
          render();
        },
      );
      const priceEntry = (id: string) =>
        providerEntries.find(
          (entry) => entry.model === id && entry.channel === channel,
        );
      decorateModelPicker(
        modelField,
        model,
        models.map((id) => ({
          id,
          label: modelLabel(id),
          pricing: priceEntry(id)?.rates ?? null,
          saving: savingsLabel(id, shtabiumProviderId ?? undefined),
        })),
      );
      const units = el("div");
      units.className = "price-unit";
      units.append(currencyDisplaySwitch());
      const unitSwitch = el("div");
      unitSwitch.className = "segmented-switch unit-switch";
      const unitTip = withText(
        el("span", () => t("message.prices.per.1.000.or.1.000.000.tokens")),
        () => t("message.prices.per.1.000.or.1.000.000.tokens"),
      );
      unitTip.className = "hover-box";
      floatingHover(unitSwitch, unitTip, false, "price-unit");
      unitSwitch.setAttribute("role", "switch");
      unitSwitch.tabIndex = 0;
      bindAttribute(unitSwitch, "aria-label", () => t("message.price.unit"));
      unitSwitch.setAttribute("aria-checked", String(unit === 1000000));
      unitSwitch.onclick = () => {
        unit = unit === 1000 ? 1000000 : 1000;
        rememberRoutingPreferences();
        render();
      };
      unitSwitch.onkeydown = (event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          unitSwitch.click();
        }
      };
      for (const count of [1000, 1000000]) {
        const unitButton = withText(
          el("span", count === 1000 ? "1K" : "1M"),
          () => (count === 1000 ? "1K" : "1M"),
        );
        unitButton.className = "switcher-option";
        unitButton.onclick = (event) => {
          event.stopPropagation();
          unit = count;
          rememberRoutingPreferences();
          render();
        };
        unitButton.setAttribute("aria-pressed", String(unit === count));
        unitSwitch.append(unitButton);
      }
      units.append(unitSwitch);
      modelField.classList.add("model-field", "model-column");
      modelField.append(reasoningControls());
      modelField.querySelector(".field-label")?.append(units);
      if (!byokEnabled()) {
        providerField.querySelector(".field-label")?.remove();
        modelField
          .querySelector(".field-label")
          ?.replaceChildren(providerField, units);
        tooltip(
          modelField.querySelector<HTMLElement>(":scope > .picker-trigger")!,
          () => t("message.selected.model"),
        );
      }
      const availableChannels = [
        ...new Set(providerEntries.map((entry) => entry.channel)),
      ];
      if (!availableChannels.includes(channel))
        channel = (availableChannels[0] ?? "cheaper") as typeof channel;
      const channelField = picker(
        "Channel",
        channel,
        availableChannels.map((value) => ({
          value,
          get label() {
            return value === "reliable"
              ? t("message.official")
              : value[0].toUpperCase() + value.slice(1);
          },
          detail: channelDetail(value),
          selectedDetail: channelSelectedDetail(value),
        })),
        (value) => {
          channel = value as typeof channel;
          render();
        },
        snapshot.selected.route === "development",
      );
      channelField.classList.add("channel-column");
      const apiField = el("div");
      apiField.className = "shtabium-api-field";
      const apiLink = el("a");
      apiLink.className = "shtabium-api-link";
      apiLink.href = SHTABIUM_API_URL;
      apiLink.target = "_blank";
      apiLink.rel = "noopener noreferrer";
      const apiCopy = el("span");
      apiCopy.className = "shtabium-api-copy";
      apiCopy.append(
        withText(
          el("strong", () => t("message.shtabium.api")),
          () => t("message.shtabium.api"),
        ),
        withText(
          el("small", () => t("message.shtabium.api.description")),
          () => t("message.shtabium.api.description"),
        ),
      );
      const apiAction = el("span");
      apiAction.className = "shtabium-api-action";
      const apiActionLabel = withText(
        el("span", () => t("message.open.dashboard")),
        () => t("message.open.dashboard"),
      );
      apiActionLabel.className = "shtabium-api-action-label";
      const apiArrow = el("span");
      apiArrow.className = "shtabium-api-arrow";
      apiArrow.innerHTML =
        '<svg viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="M4 12 12 4m-6 0h6v6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>';
      apiAction.append(apiActionLabel, apiArrow);
      apiLink.append(apiCopy, apiAction);
      apiField.append(apiLink);
      tooltip(apiLink, () => t("message.shtabium.api.tooltip"));
      const routeSide = el("div");
      routeSide.className = "shtabium-route-side";
      const routeHint = withText(el("small", channelDescription(channel)), () =>
        channelDescription(channel),
      );
      routeHint.className = "shtabium-route-hint";
      const channelTrigger =
        channelField.querySelector<HTMLElement>(".picker-trigger")!;
      const routeCaption =
        channelField.querySelector<HTMLElement>(".field-label")!;
      bindText(routeCaption, () => t("message.route"));
      bindAttribute(channelTrigger, "aria-label", () => t("message.route"));
      bindAttribute(
        channelField.querySelector(".picker-menu")!,
        "aria-label",
        () => t("message.route"),
      );
      channelTrigger.append(routeHint);
      tooltip(channelTrigger, () => t("message.selected.provider.route"));
      routeSide.append(routeCaption, channelField, apiField);
      // The commercial route rail never belongs to the BYOK surface.
      if (!byokEnabled()) routing.append(modelField, routeSide);
      if (hostedMode()) {
        const choice = hostedChoice();
        const hostedModel = picker(
          "Model",
          choice?.model.id ?? "",
          (choice?.models ?? []).map((item) => ({
            value: item.id,
            label: modelLabel(item.id),
            detail: item.id,
          })),
          (value) =>
            selectHosted(() => {
              hostedRouteId = choice?.route.id ?? null;
              hostedModelId = value;
              hostedRouteId = hostedChoice()?.route.id ?? null;
            }),
          !choice,
        );
        hostedModel.classList.add("model-field", "model-column");
        const providerIds = choice?.providerIds ?? [];
        const currentProvider = choice?.providerId ?? "shtabium";
        const hostedProvider = picker(
          "Provider",
          currentProvider,
          providerIds.map((id) => ({
            value: id,
            label: id === "shtabium" ? "Shtabium" : id,
            detail: "",
          })),
          (id) =>
            selectHosted(() => {
              if (id === hostedChoice()?.providerId) return;
              hostedProviderId = id;
              hostedRouteId = null;
              hostedModelId = null;
            }),
          !choice,
        );
        hostedProvider.classList.add("shtabium-provider-column");
        hostedProvider.querySelector(".field-label")?.remove();
        hostedProvider
          .querySelector(".picker-menu")
          ?.classList.add("shtabium-provider-menu");
        const providerLabel = hostedProvider.querySelector<HTMLElement>(
          ".picker-trigger>.picker-selection",
        );
        providerLabel?.classList.add("provider-selection");
        providerLabel?.replaceChildren(
          providerLogo(document, currentProvider, "mark"),
          withText(
            el(
              "span",
              currentProvider === "shtabium" ? "Shtabium" : currentProvider,
            ),
            () =>
              currentProvider === "shtabium" ? "Shtabium" : currentProvider,
          ),
        );
        for (const option of Array.from(
          hostedProvider.querySelectorAll<HTMLElement>("[role=option]"),
        )) {
          const copy = option.querySelector<HTMLElement>(":scope > span");
          if (!copy) continue;
          copy.classList.add("shtabium-provider-option");
          const text = el("span");
          text.className = "shtabium-provider-option-text";
          text.append(...Array.from(copy.childNodes));
          copy.replaceChildren(
            providerLogo(document, option.dataset.value!, "mark"),
            text,
          );
        }
        hostedModel
          .querySelector(".field-label")
          ?.replaceChildren(hostedProvider, units);
        decorateModelPicker(
          hostedModel,
          choice?.model.id ?? "",
          (choice?.models ?? []).map((item) => {
            const current = choice?.route.models.find(
              (model) =>
                model.id === item.id &&
                model.protocols.includes("openai-response"),
            );
            const alternate = current
              ? undefined
              : choice?.catalog.routes.find((route) =>
                  route.models.some(
                    (model) =>
                      model.id === item.id &&
                      model.protocols.includes("openai-response"),
                  ),
                );
            const pricing = current ? hostedRates(current) : null;
            return {
              id: item.id,
              label: modelLabel(item.id),
              pricing,
              saving: current ? hostedSavings(current) : null,
              note: alternate
                ? t("message.route.p0", { p0: alternate.displayName })
                : !pricing
                  ? current?.price.unit === "expression"
                    ? t("message.conditional.pricing")
                    : t("message.price.unavailable")
                  : undefined,
            };
          }),
        );
        hostedModel.append(reasoningControls());
        tooltip(
          hostedModel.querySelector<HTMLElement>(":scope > .picker-trigger")!,
          () => t("message.selected.model"),
        );
        const hostedRoute = picker(
          t("message.route"),
          choice?.route.id ?? "",
          (choice?.routes ?? []).map((route) => ({
            value: route.id,
            label: route.displayName,
            detail: route.description,
            saving: (() => {
              const selected = route.models.find(
                (item) =>
                  item.id === choice?.model.id &&
                  item.protocols.includes("openai-response"),
              );
              return selected ? hostedSavings(selected) : null;
            })(),
          })),
          (value) =>
            selectHosted(() => {
              hostedRouteId = value;
              hostedModelId = choice?.model.id ?? null;
            }),
          !choice,
        );
        hostedRoute.classList.add("channel-column");
        hostedRoute.querySelector(".field-label")?.remove();
        tooltip(
          hostedRoute.querySelector<HTMLElement>(".picker-trigger")!,
          () => t("message.selected.provider.route"),
        );
        // Stock NewAPI owns retries. Link to the Shtabium API for independent setup.
        routeSide.replaceChildren(routeCaption, hostedRoute, apiField);
        modelField.replaceWith(hostedModel);
        if (
          choice?.model.limitations.includes(
            "parameter_metadata_not_configured",
          )
        ) {
          const configuration = withText(
            el("p", () =>
              t(
                "message.model.settings.are.not.configured.by.the.service.for.this.model.and.route.choo",
              ),
            ),
            () =>
              t(
                "message.model.settings.are.not.configured.by.the.service.for.this.model.and.route.choo",
              ),
          );
          configuration.className = "model-configuration-status";
          configuration.setAttribute("role", "status");
          hostedModel.append(configuration);
          if (nativeSelected) routeButton.disabled = true;
        }
        if (nativeSelected && !choice) routeButton.disabled = true;
      }
      if (byokEnabled()) {
        modelField.hidden = true;
        channelField.hidden = true;
        const providers = byokCatalog(snapshot.byok?.providers);
        const provider =
          providers.find((p) => p.id === byokProviderId) ??
          providers.find((p) => !byokBlockReason(p)) ??
          providers[0];
        byokProviderId = provider?.id ?? null;
        const providerField = picker(
          "Provider",
          byokProviderId ?? "",
          providers.map((p) => ({
            value: p.id,
            label: p.name,
            detail: byokStatusDescription(p),
          })),
          (value) => {
            if (value !== byokProviderId) selectByok(value, null);
          },
          !providers.length,
        );
        providerField.classList.add("byok-provider-picker");
        providerField
          .querySelector(".picker-menu")
          ?.classList.add("byok-provider-menu");
        const providerStatus = (target: HTMLElement, entry: ByokProvider) => {
          const line = el("span");
          line.className = "byok-provider-status-line";
          const lamp = el("span");
          lamp.className = `byok-status-dot is-${entry.credential_status}`;
          lamp.setAttribute("aria-hidden", "true");
          line.append(
            lamp,
            withText(el("small", byokStatusDescription(entry)), () =>
              byokStatusDescription(entry),
            ),
          );
          target.append(line);
        };
        const providerName = (entry: ByokProvider) => {
          const name = el("span");
          name.className = "byok-provider-name-row";
          const title = withText(el("span", entry.name), () => entry.name);
          title.className = "byok-provider-selected-name";
          name.append(providerLogo(document, entry.id, "mark"), title);
          return name;
        };
        const providerTriggerCopy = providerField.querySelector<HTMLElement>(
          ".picker-trigger>span:first-child",
        );
        if (providerTriggerCopy && provider) {
          providerTriggerCopy.replaceChildren(providerName(provider));
          providerStatus(providerTriggerCopy, provider);
        }
        for (const option of Array.from(
          providerField.querySelectorAll<HTMLElement>("[role=option]"),
        )) {
          const entry = providers.find((p) => p.id === option.dataset.value);
          const copy = option.querySelector<HTMLElement>("span");
          if (entry && copy) {
            copy.replaceChildren(providerName(entry));
            providerStatus(copy, entry);
          }
        }
        const modelOptions = provider?.models ?? [];
        const selectedByok =
          modelOptions.find((m) => m.id === byokModelId) ??
          modelOptions.find((m) => !byokBlockReason(provider!, m)) ??
          modelOptions[0];
        byokModelId = selectedByok?.id ?? null;
        const byokModelField = picker(
          "Model",
          byokModelId ?? "",
          modelOptions.map((m) => ({
            value: m.id,
            label: m.label,
            get detail() {
              return `${byokBlockReason(provider!, m) ? `${byokBlockReason(provider!, m)} · ` : ""}${m.pricing ? t("message.p0.p1.per.1m.tokens", { p0: displayAmount(m.pricing.input, 1, 4, false), p1: displayAmount(m.pricing.output, 1, 4, false) }) : t("message.price.unavailable")}`;
            },
            disabled: !!byokBlockReason(provider!, m),
          })),
          (value) => {
            if (provider) selectByok(provider.id, value);
          },
          !modelOptions.length || !provider || !!byokBlockReason(provider),
        );
        byokModelField.classList.add("model-field", "model-column");
        const modelTrigger =
          byokModelField.querySelector<HTMLElement>(".picker-trigger");
        if (modelTrigger)
          byokGateHint(
            modelTrigger,
            provider
              ? byokBlockReason(provider, selectedByok)
              : t("message.add.an.api.key.in.models"),
          );
        providerField.classList.add("channel-column");
        decorateModelPicker(
          byokModelField,
          byokModelId ?? "",
          modelOptions.map((entry) => ({
            id: entry.id,
            label: entry.label,
            pricing: entry.pricing,
            saving: byokSaving(provider?.id ?? "", entry),
          })),
        );
        if (selectedByok?.pricing)
          byokModelField.querySelector(".field-label")?.append(units);
        byokModelField.append(reasoningControls());
        const manageRow = el("div");
        manageRow.className = "byok-provider-footer";
        const manage = withText(
          button(
            () => t("message.manage.models"),
            () => switchUtility(modelsView),
          ),
          () => t("message.manage.models"),
        );
        manage.className = "byok-manage-link";
        const arrow = el("span");
        arrow.innerHTML =
          '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M18 8L22 12L18 16"/><path d="M2 12H22"/></svg>';
        manage.append(arrow);
        manageRow.append(manage);
        providerField.append(manageRow);
        routing.prepend(byokModelField, providerField);
      }
      section.append(routing);
      section.append(usageOverview());
      // The development endpoint notice belongs to the managed Shtabium
      // surface. BYOK may retain the previous route in the shared snapshot,
      // but must never expose hosted/API messaging.
      if (!byokEnabled() && snapshot.selected.route === "development")
        section.append(
          withText(
            el("p", () =>
              t(
                "message.single.shtabium.router.development.endpoint.hosted.channels.are.unavailable.in.this.m",
              ),
            ),
            () =>
              t(
                "message.single.shtabium.router.development.endpoint.hosted.channels.are.unavailable.in.this.m",
              ),
          ),
        );
      if (latest?.payment === "received_credit_pending")
        section.append(
          withText(
            el("p", () => t("message.payment.received.updating.your.balance")),
            () => t("message.payment.received.updating.your.balance"),
          ),
          withText(
            button(
              () => t("message.check.existing.payment"),
              () =>
                void invoke({
                  command: "checkout_get",
                  payload: { checkout_id: latest!.checkout_id! },
                }),
            ),
            () => t("message.check.existing.payment"),
          ),
        );
      const footer = el("div");
      footer.className = "panel-footer";
      footer.append(utilityNavigation(), controls);
      syncUtilityNavigation();
      section.append(footer);
    }
    if (notificationsOpen) {
      const aside = el("aside");
      aside.className = "notifications-panel";
      bindAttribute(aside, "aria-label", () => t("message.notifications"));
      const panelHeader = el("div");
      panelHeader.className = "notifications-header";
      if (selectedNotification) {
        const back = notificationArrow(
          () => t("message.back"),
          () => {
            selectedNotification = null;
            render();
          },
        );

        panelHeader.append(back);
      }
      aside.append(panelHeader);
      if (selectedNotification) {
        const shownNotification = selectedNotification;
        const shownDetails = hostedNotificationDetails;
        const detail = el("article");
        detail.className = "notification-detail";
        const noticeValue =
          !client.developmentMode && shownDetails?.resource === "notifications"
            ? shownDetails.value
            : null;
        const category = withText(
          el("span", () =>
            shownNotification.kind === "credit"
              ? t("message.credit")
              : shownNotification.kind === "model" ||
                  shownNotification.kind === "update"
                ? t("message.product.update")
                : shownNotification.kind === "support"
                  ? t("message.support")
                  : shownNotification.kind === "referral"
                    ? t("message.referral")
                    : t("message.service.update"),
          ),
          () =>
            shownNotification.kind === "credit"
              ? t("message.credit")
              : shownNotification.kind === "model" ||
                  shownNotification.kind === "update"
                ? t("message.product.update")
                : shownNotification.kind === "support"
                  ? t("message.support")
                  : shownNotification.kind === "referral"
                    ? t("message.referral")
                    : t("message.service.update"),
        );
        category.className = "notification-category";
        const metadata = el("div");
        metadata.className = "notification-metadata";
        const date = withText(
          el("time", shownNotification.time),
          () => shownNotification.time,
        );
        if (shownNotification.createdAt)
          date.dateTime = shownNotification.createdAt;
        metadata.append(category, date);
        detail.append(metadata);
        detail.append(
          withText(
            el(
              "h2",
              !client.developmentMode && shownDetails?.resource === "news"
                ? shownDetails.value.title
                : noticeValue
                  ? notificationTitle(noticeValue.type, noticeValue.credit)
                  : shownNotification.title,
            ),
            () =>
              !client.developmentMode && shownDetails?.resource === "news"
                ? shownDetails.value.title
                : noticeValue
                  ? notificationTitle(noticeValue.type, noticeValue.credit)
                  : shownNotification.title,
          ),
          withText(
            el(
              "p",
              !client.developmentMode && shownDetails?.resource === "news"
                ? shownDetails.value.text
                : noticeValue
                  ? noticeValue.type === "support.reply"
                    ? shownNotification.copy
                    : notificationCopy(noticeValue.type, noticeValue.credit)
                  : shownNotification.copy,
            ),
            () =>
              !client.developmentMode && shownDetails?.resource === "news"
                ? shownDetails.value.text
                : noticeValue
                  ? noticeValue.type === "support.reply"
                    ? shownNotification.copy
                    : notificationCopy(noticeValue.type, noticeValue.credit)
                  : shownNotification.copy,
          ),
        );
        if (
          hostedNotificationStatus &&
          (shownNotification.kind === "update" ||
            (!client.developmentMode && shownDetails?.value.readAt == null))
        ) {
          const status = withText(
            el("small", hostedNotificationStatus),
            () => hostedNotificationStatus,
          );
          status.setAttribute("role", "status");
          detail.append(status);
        }
        const actions = el("div");
        actions.className = "notification-actions";
        if (shownNotification.kind === "update" && shownNotification.version) {
          const updateVersion = shownNotification.version;
          actions.append(
            bindText(
              button("", async () => {
                hostedNotificationStatus = t("message.update.installing");
                render(false);
                await invoke(
                  {
                    command: "update_install",
                    payload: { version: updateVersion },
                  },
                  true,
                );
              }),
              () => t("message.install.update"),
            ),
          );
        }
        if (shownNotification.topup || noticeValue?.credit?.topup)
          actions.append(
            bindText(
              button("", () => switchUtility(() => topUp(true))),
              () => t("topup.historyTitle"),
            ),
          );
        if (shownNotification.kind === "support")
          actions.append(
            withText(
              button(
                () => t("message.open.support.chat"),
                () => {
                  if (
                    !client.developmentMode &&
                    shownDetails?.resource === "notifications" &&
                    shownDetails.value.target.screen === "support"
                  )
                    navigateFeedTarget(shownDetails.value.target);
                  else switchUtility(support);
                },
              ),
              () => t("message.open.support.chat"),
            ),
          );
        if (
          !client.developmentMode &&
          shownDetails?.resource === "news" &&
          shownDetails.value.link
        ) {
          const link = withText(
            el("a", () => t("message.open.announcement.link")),
            () => t("message.open.announcement.link"),
          );
          link.href = shownDetails.value.link;
          link.target = "_blank";
          link.rel = "noopener noreferrer";
          actions.append(link);
        }
        const closeNotification = withText(
          button(
            () => t("message.close"),
            () => {
              selectedNotification = null;
              render();
            },
          ),
          () => t("message.close"),
        );
        closeNotification.className = "notification-close";
        bindAttribute(closeNotification, "aria-label", () =>
          t("message.close.notification"),
        );
        actions.append(closeNotification);
        detail.append(actions);
        aside.append(detail);
      } else {
        const list = el("div");
        list.className = "notification-list";
        for (const item of notifications) {
          const row = button("", () => {
            if (client.developmentMode) item.unread = false;
            if (item.kind === "update") {
              item.unread = false;
              appUpdateReadVersion = item.version ?? "";
              try {
                document.defaultView?.localStorage.setItem(
                  "shtabium.update.read",
                  appUpdateReadVersion,
                );
              } catch {
                /* Restricted preview storage. */
              }
              selectedNotification = item;
              render();
            } else if (item.kind === "referral" && client.developmentMode) {
              selectedNotification = null;
              switchUtility(inviteAndEarn);
            } else if (!client.developmentMode) {
              void openHostedNotification(item);
            } else {
              selectedNotification = item;
              render();
            }
          });
          row.className = `notification-item${item.unread ? " is-unread" : ""}`;
          const glyph = withText(
            el(
              "span",
              item.kind === "credit" || item.kind === "referral"
                ? "$"
                : item.kind === "model" || item.kind === "update"
                  ? "✦"
                  : "?",
            ),
            () =>
              item.kind === "credit" || item.kind === "referral"
                ? "$"
                : item.kind === "model" || item.kind === "update"
                  ? "✦"
                  : "?",
          );
          glyph.className = `notification-glyph notification-${item.kind}`;
          const copy = el("span");
          const date = withText(el("time", item.time), () => item.time);
          if (item.createdAt) date.dateTime = item.createdAt;
          copy.append(
            withText(el("strong", item.title), () => item.title),
            withText(el("small", item.copy), () => item.copy),
            date,
          );
          row.append(glyph, copy);
          list.append(row);
        }
        aside.append(list);
      }
      aside.dataset.view = notificationKey;
      if (
        previousNotifications &&
        selectedNotification &&
        previousNotifications.dataset.item === selectedNotification.id
      )
        aside.classList.add("is-stable");
      if (selectedNotification) aside.dataset.item = selectedNotification.id;
      if (retainNotifications && previousNotifications) {
        previousNotifications.classList.add("is-stable");
      }
      // The retained pane stays in its mounted body until reconciliation below.
      section.append(aside);
    }
    const routing = section.querySelector<HTMLElement>(".routing-grid");
    const footer = section.querySelector<HTMLElement>(".panel-footer");
    if (routing && footer) {
      const body = el("div");
      body.className = "menu-body";
      if (selectedNotification && previousBodyHeight)
        body.style.height = `${previousBodyHeight}px`;
      const scroll = el("div");
      scroll.className = "menu-scroll";
      scroll.addEventListener("scroll", () => closePicker?.(true));
      for (const node of Array.from(section.children)) {
        if (
          node !== header &&
          node !== footer &&
          !node.classList.contains("overview") &&
          !node.classList.contains("notifications-panel")
        )
          scroll.append(node);
      }
      body.append(scroll);
      const aside = section.querySelector(".notifications-panel");
      if (aside) body.append(aside);
      section.insertBefore(body, section.querySelector(".overview") ?? footer);
    }
    for (const control of Array.from(
      section.querySelectorAll<HTMLButtonElement>(
        ".route-switch,.routing-grid .picker-trigger,.routing-grid .model-settings-button",
      ),
    )) {
      if (!composerAvailable) {
        if (!control.dataset.composerLocked)
          control.dataset.composerNormalHint =
            control.getAttribute("aria-description") ?? "";
        control.dataset.composerLocked = "true";
        control.disabled = true;
        tooltip(control, () => t("message.open.a.codex.chat.to.continue"));
      } else if (control.dataset.composerLocked) {
        delete control.dataset.composerLocked;
        tooltip(control, control.dataset.composerNormalHint ?? "");
        delete control.dataset.composerNormalHint;
      }
      if (
        control.matches(".route-switch") &&
        pending &&
        switchNeedsManualCheck()
      )
        control.disabled =
          busy || !composerAvailable || client.nativeRouteAvailable === false;
      else if (routeTransition || pending) control.disabled = true;
    }
    // Capability errors are handled by prepare() with a modal. Keep the CTA
    // available to reconcile a previous switch for this chat.
    bindText(quotaButton, quotaActionLabel);
    bindAttribute(quotaButton, "aria-label", quotaActionLabel);
    quotaButton.disabled = busy || client.nativeRouteAvailable === false;
    // Reuse the mounted popup element whenever the outer surface remains the
    // same. Its fixed geometry and focus owner then survive local updates;
    // only the newly generated content below it is replaced.
    if (mountedPopup && mountedPopup !== section) {
      const attributes = Array.from(section.attributes);
      for (const attribute of Array.from(mountedPopup.attributes))
        if (
          !section.hasAttribute(attribute.name) &&
          attribute.name !== "style" &&
          (attribute.name !== "data-secondary-view" || !saved)
        )
          mountedPopup.removeAttribute(attribute.name);
      for (const attribute of attributes)
        mountedPopup.setAttribute(attribute.name, attribute.value);
      mountedPopup.hidden = section.hidden;
      mountedPopup.tabIndex = section.tabIndex;
      mountedPopup.onkeydown = section.onkeydown;
      const nextBody = section.querySelector<HTMLElement>(".menu-body");
      if (retainNotifications && previousBody && nextBody) {
        const nextLeft = nextBody.querySelector(".menu-scroll");
        const oldLeft = previousBody.querySelector(".menu-scroll");
        if (nextLeft && oldLeft) oldLeft.replaceWith(nextLeft);
        previousBody.style.cssText = nextBody.style.cssText;
      }
      // Reconcile direct children without disconnecting retained subtrees.
      // Moving the old pane into a detached replacement resets scroll, focus,
      // text selection and CSS animation state even if its node identity survives.
      const children = Array.from(section.childNodes).map((node) =>
        node === nextBody && retainNotifications && previousBody
          ? previousBody
          : node,
      );
      if (saved) children.push(saved);
      for (const child of Array.from(mountedPopup.childNodes))
        if (!children.includes(child)) child.remove();
      children.forEach((node, index) => {
        if (mountedPopup.childNodes[index] !== node)
          mountedPopup.insertBefore(
            node,
            mountedPopup.childNodes[index] ?? null,
          );
      });
      while (mountedPopup.childNodes.length > children.length)
        mountedPopup.lastChild!.remove();
      section = mountedPopup;
    } else if (!section.isConnected) root.append(section);
    for (const pinned of pinnedTooltips.values())
      if (!pinned.trigger.isConnected) pinned.close();
    syncNativeProviderControl();
    syncAppearance();
    positionPopup();
    if (
      opened &&
      animateNotifications &&
      wasNotificationsOpen !== undefined &&
      wasNotificationsOpen !== notificationsOpen &&
      !document.defaultView?.matchMedia("(prefers-reduced-motion: reduce)")
        .matches
    ) {
      const motions: Animation[] = [];
      // Keep two tracks throughout, including the zero-width closing pane.
      // Use actual gaps and final geometry so removing the animation cannot snap.
      const body = section.querySelector<HTMLElement>(".menu-body");
      const left = section.querySelector<HTMLElement>(".menu-scroll");
      const aside = section.querySelector<HTMLElement>(".notifications-panel");
      if (body && left && previousBody && previousLeftWidth) {
        const leftWidth = left.getBoundingClientRect().width;
        const asideWidth = aside?.getBoundingClientRect().width ?? 0;
        const gap = document.defaultView!.getComputedStyle(body).columnGap;
        const finalHeight = section.getBoundingClientRect().height;
        // Retain the real closing pane until it fades inside its shrinking track.
        const exiting = !notificationsOpen ? previousNotifications : null;
        if (exiting) {
          exiting.inert = true;
          exiting.setAttribute("aria-hidden", "true");
          exiting.classList.add("is-stable");
          body.append(exiting);
          const fade = exiting.animate?.([{ opacity: 1 }, { opacity: 0 }], {
            duration: 200,
            fill: "forwards",
          });
          if (fade) motions.push(fade);
        }
        const motion = body.animate?.(
          [
            {
              gridTemplateColumns: `${previousLeftWidth}px ${previousAsideWidth ?? 0}px`,
              columnGap:
                !previousGap || previousGap === "normal" ? "0px" : previousGap,
            },
            {
              gridTemplateColumns: `${leftWidth}px ${asideWidth}px`,
              columnGap: gap === "normal" ? "0px" : gap,
            },
          ],
          { duration: 300, easing: "cubic-bezier(.22,1,.36,1)" },
        );
        if (motion) motions.push(motion);
        if (previousPopupHeight) {
          const heightMotion = section.animate?.(
            [
              { height: `${previousPopupHeight}px` },
              { height: `${finalHeight}px` },
            ],
            { duration: 300, easing: "cubic-bezier(.22,1,.36,1)" },
          );
          if (heightMotion) motions.push(heightMotion);
        }
        const finish = () => {
          for (const animation of motions) animation.cancel();
          exiting?.remove();
          if (finishNotificationsTransition === finish)
            finishNotificationsTransition = null;
        };
        if (motions.length) {
          finishNotificationsTransition = finish;
          void Promise.allSettled(
            motions.map((animation) => animation.finished),
          ).then(() => {
            if (finishNotificationsTransition === finish) finish();
          });
        } else finish();
      }
      // Every animated node stays inside menu-body/menu-scroll clipping.
      const content = section.querySelector<HTMLElement>(".routing-grid");
      content?.animate?.(
        [
          { opacity: 0, transform: "translateY(6px)" },
          { opacity: 1, transform: "translateY(0)" },
        ],
        { duration: 260, easing: "cubic-bezier(.22,1,.36,1)" },
      );
    }
    if (saved) {
      if (saved.parentElement !== section) section.append(saved);
      section.dataset.secondaryView = saved.dataset.view;
      section.style.setProperty(
        "--bridge-main-height",
        `${saved.dataset.mainHeight}px`,
      );
      saved.querySelector(".view-navigation")?.prepend(utilityNavigation());
      syncUtilityNavigation();
      section
        .querySelectorAll<HTMLElement>(":scope > :not(.overlay)")
        .forEach((n) => {
          n.inert = true;
        });
      dialog = saved;
      if (focused && saved.contains(focused))
        focused.focus({ preventScroll: true });
      positionPopup();
      for (const { node, top, left } of savedScroll) {
        node.scrollTop = top;
        node.scrollLeft = left;
      }
    }
    if (focused && !saved && focusName) {
      const replacement = Array.from([
        ...Array.from(
          root.querySelectorAll<HTMLElement>("button,select,input"),
        ),
        ...Array.from(launcherRoot.querySelectorAll<HTMLElement>("button")),
      ]).find(
        (n) => (n.getAttribute("aria-label") ?? n.textContent) === focusName,
      );
      replacement?.focus();
    }
    const scroll = section.querySelector<HTMLElement>(".menu-scroll");
    if (scroll) scroll.scrollTop = leftScroll;
    if (retainNotifications || sameNotification) {
      const list = section.querySelector<HTMLElement>(
        ".notifications-panel .notification-list,.notifications-panel .notification-detail",
      );
      if (list) list.scrollTop = notificationScroll;
    }
    animateNavigation(navigationState);
    scheduleScrollSurfaces();
  }
  function popupHeightBounds(
    triggerTop = popupEntry === "navigation"
      ? navigationEntry.getBoundingClientRect().top
      : (retainedPosition && lastSurface
          ? lastSurface
          : composerSurface.getBoundingClientRect()
        ).top,
  ) {
    const view = document.defaultView!;
    const viewport = view.visualViewport;
    const offset = viewport?.offsetTop ?? 0;
    if (popupEntry === "navigation") {
      const margin = 8;
      const top = offset + margin;
      const bottom = Math.max(
        top,
        offset + (viewport?.height ?? view.innerHeight) - margin,
      );
      const anchorTop = Math.min(bottom, Math.max(top, triggerTop));
      return {
        anchorTop,
        compactHeight: bottom - anchorTop,
        expandedHeight: bottom - top,
      };
    }
    const height = Math.max(0, triggerTop - offset - 20);
    return { anchorTop: null, compactHeight: height, expandedHeight: height };
  }
  function positionPopup() {
    rememberPlacement();
    const popup = root.querySelector<HTMLElement>(".popup");
    const trigger = popupLauncher();
    const view = document.defaultView;
    if (!popup || !trigger || !view || !opened) return;
    const sidebarRect = navigationEntry.getBoundingClientRect();
    const sidebarLeft = Math.min(
      sidebarRect.right + 12,
      Math.max(8, view.innerWidth - 320),
    );
    const rect =
      popupEntry === "navigation"
        ? new view.DOMRect(
            sidebarLeft,
            sidebarRect.top,
            Math.max(0, Math.min(780, view.innerWidth - sidebarLeft - 16)),
            0,
          )
        : retainedPosition && lastSurface
          ? lastSurface
          : composerSurface.getBoundingClientRect();
    const viewport = view.visualViewport;
    const height = view.innerHeight;
    const offsetLeft = viewport?.offsetLeft ?? 0;
    const bounds = popupHeightBounds(rect.top);
    const setPopupStyle = (name: string, value: string) => {
      if (popup.style.getPropertyValue(name) !== value)
        popup.style.setProperty(name, value);
    };
    const bottom =
      bounds.anchorTop === null
        ? `${Math.max(8, height - rect.top + 8)}px`
        : "auto";
    const supportMode = popup.querySelector<HTMLElement>(
      ".overlay.support-mode",
    );
    const settingsMode = popup.querySelector<HTMLElement>(
      ".overlay.settings-mode",
    );
    const checkoutMode = popup.querySelector<HTMLElement>(
      ".overlay.checkout-expand-mode",
    );
    const expandedMode = supportMode ?? settingsMode ?? checkoutMode;
    if (expandedMode) {
      const supportWidth = rect.width;
      const mainHeight =
        Number.parseFloat(
          expandedMode.dataset.mainHeight ||
            popup.style.getPropertyValue("--bridge-main-height") ||
            "480",
        ) || 480;
      const expandedContentHeight =
        Number.parseFloat(expandedMode.dataset.expandedContentHeight ?? "") ||
        (() => {
          const target =
            expandedMode.querySelector<HTMLElement>(
              ".support-messages,.model-settings-form,.settings-content,.referral-content",
            ) ?? expandedMode.querySelector<HTMLElement>(".dialog");
          return target
            ? measureExpandedHeight(expandedMode, target, 0)
            : bounds.expandedHeight;
        })();
      const expanded =
        supportFullscreen || settingsFullscreen || checkoutFullscreen;
      const availableHeight = expanded
        ? bounds.expandedHeight
        : bounds.compactHeight;
      const targetHeight = Math.min(
        expanded ? Math.max(mainHeight, expandedContentHeight) : mainHeight,
        availableHeight,
      );
      // Keep the top at the sidebar while the content fits below it. Move
      // up only by the part of the measured height that would overflow.
      const top =
        bounds.anchorTop === null
          ? ""
          : `${bounds.anchorTop - Math.max(0, targetHeight - bounds.compactHeight)}px`;
      setPopupStyle("top", top);
      setPopupStyle("width", `${supportWidth}px`);
      setPopupStyle("left", `${Math.max(offsetLeft, rect.left)}px`);
      setPopupStyle("bottom", bottom);
      const navigationHeight =
        bounds.anchorTop === null ? "" : `${bounds.expandedHeight}px`;
      setPopupStyle("--bridge-navigation-height", navigationHeight);
      setPopupStyle("max-height", navigationHeight || `${availableHeight}px`);
      setPopupStyle("--bridge-available-height", `${availableHeight}px`);
      setPopupStyle("--bridge-expanded-height", `${targetHeight}px`);
      if (!finishViewTransition) setPopupStyle("height", `${targetHeight}px`);
      setPopupStyle("--bridge-action-width", `${supportWidth / 2}px`);
      positionPicker?.();
      return;
    }
    if (!finishViewTransition && !popup.querySelector(".overlay")) {
      popup.style.removeProperty("height");
      popup.style.removeProperty("--bridge-main-height");
      popup.style.removeProperty("--bridge-expanded-height");
    }
    setPopupStyle("--bridge-navigation-height", "");
    const checkoutAtSidebar =
      bounds.anchorTop !== null && popup.dataset.secondaryView === "Top up";
    setPopupStyle("max-height", `${bounds.compactHeight}px`);
    setPopupStyle("--bridge-available-height", `${bounds.compactHeight}px`);
    setPopupStyle("width", `${rect.width}px`);
    if (!finishViewTransition) {
      // Top up stays anchored to its utility tab while async policy data can
      // refine the hug height. Other compact navigation popovers may shift up
      // to remain inside the viewport.
      setPopupStyle(
        "top",
        bounds.anchorTop === null
          ? ""
          : `${checkoutAtSidebar ? bounds.anchorTop : bounds.anchorTop - Math.max(0, popup.getBoundingClientRect().height - bounds.compactHeight)}px`,
      );
    }
    setPopupStyle("--bridge-action-width", `${rect.width / 2}px`);
    setPopupStyle("left", `${Math.max(offsetLeft, rect.left)}px`);
    setPopupStyle("bottom", bottom);
    const rail = popup.querySelector<HTMLElement>(
      ".shtabium-route-side:not([hidden])",
    );
    const modelColumn = rail?.previousElementSibling as HTMLElement | null;
    if (rail && modelColumn?.matches(".model-column:not([hidden])")) {
      const railHeight = modelColumn.getBoundingClientRect().height + "px";
      if (rail.style.height !== railHeight) rail.style.height = railHeight;
    }
    positionPicker?.();
  }
  document.defaultView?.addEventListener("resize", positionPopup);
  document.defaultView?.visualViewport?.addEventListener(
    "resize",
    positionPopup,
  );
  document.defaultView?.visualViewport?.addEventListener(
    "scroll",
    positionPopup,
  );
  function reconcileComposer() {
    if (disposed) return;
    reconcileNavigation();
    reconcileQuota();
    const placement = findComposer(document, replacedModels);
    const available = client.developmentMode || !!placement;
    if (available !== composerAvailable) {
      composerAvailable = available;
      if (opened) render();
    }
    if (
      !placement &&
      anchor.isConnected &&
      owned.isConnected &&
      (client.developmentMode ||
        anchor.querySelector("[data-bridge-preview-model]"))
    ) {
      rememberPlacement();
      return;
    }
    if (!placement?.toolbarTarget) {
      retainPlacement(placement);
      modelTriggers = placement?.modelTriggers ?? [];
      syncNativeProviderControl();
      positionPopup();
      return;
    }
    const { surface, scope } = placement;
    const next = placement.modelTrigger;
    const placementChanged =
      next !== modelTrigger ||
      placement.toolbarTarget !== placementTarget ||
      retainedPosition ||
      !owned.isConnected ||
      composerSurface !== surface;
    locate(scope, placement);
    if (placementChanged) {
      // Composer replacement is DOM maintenance, never a reason to request
      // native thread data. A snapshot read can itself replace the composer;
      // reading again here turns that into an unbounded redraw/RPC loop.
      resizeObserver?.disconnect();
      if (modelTrigger) resizeObserver?.observe(modelTrigger);
      resizeObserver?.observe(composerSurface);
      syncAppearance();
    }
    syncNativeProviderControl();
    positionPopup();
  }
  let composerReconcileScheduled = false;
  const scheduleComposerReconcile = () => {
    if (composerReconcileScheduled || disposed) return;
    composerReconcileScheduled = true;
    // Relocate within the mutation checkpoint, before the next paint. A timer
    // leaves one frame with the pill detached during native React replacement.
    // Microtasks also work in hidden windows without depending on RAF.
    document.defaultView?.queueMicrotask(() => {
      composerReconcileScheduled = false;
      reconcileComposer();
    });
  };
  const placementSelector = `[data-codex-composer],[data-composer-layout],[data-bridge-preview-composer],[data-app-navigation-rail],[data-shtabium-native-quota-actions],[data-shtabium-native-quota-banner],${modelSelector}`;
  const containsPlacement = (element: Element) =>
    element.matches(placementSelector) ||
    !!element.querySelector(placementSelector);
  const lifecycleObserver = new document.defaultView!.MutationObserver(
    (records) => {
      // Streaming text and unrelated transcript controls need no placement
      // scan. Keep reacting in the same microtask to native control replacement.
      if (
        records.some((record) => {
          const target = record.target as Element;
          if (target === portal || target === owned) return false;
          if (record.type === "attributes") {
            if (record.attributeName?.startsWith("data-shtabium-native-quota-"))
              return true;
            return (
              !!target.closest(placementSelector) ||
              (composerAvailable && target.contains(composerSurface)) ||
              (record.attributeName !== "class" &&
                record.attributeName !== "style" &&
                containsPlacement(target))
            );
          }
          const relatedTarget = target.closest(placementSelector);
          return Array.from(record.addedNodes)
            .concat(Array.from(record.removedNodes))
            .some(
              (node) =>
                node.nodeType === 1 &&
                (relatedTarget ||
                  node === owned ||
                  node === navigationEntry ||
                  containsPlacement(node as Element)),
            );
        })
      )
        scheduleComposerReconcile();
    },
  );
  lifecycleObserver.observe(document.body, {
    childList: true,
    subtree: true,
    attributes: true,
    attributeFilter: [
      "class",
      "style",
      "data-shtabium-native-quota-actions",
      "data-shtabium-native-quota-banner",
      "hidden",
      "aria-hidden",
      "aria-label",
      "aria-haspopup",
      "data-codex-intelligence-trigger",
      "data-composer-navigation-target",
      "data-composer-layout",
      "data-composer-surface-variant",
      "data-codex-composer",
      "contenteditable",
    ],
  });
  let eventRefreshRunning = false;
  let eventRefreshQueued = false;
  let eventRefreshUsageOnly = true;
  function scheduleEventRefresh(usageOnly = false) {
    if (disposed) return;
    eventRefreshQueued = true;
    eventRefreshUsageOnly &&= usageOnly;
    if (eventRefreshRunning) return;
    eventRefreshRunning = true;
    void (async () => {
      while (eventRefreshQueued && !disposed) {
        const usage = eventRefreshUsageOnly;
        eventRefreshQueued = false;
        eventRefreshUsageOnly = true;
        await refresh(undefined, usage);
      }
    })().finally(() => {
      eventRefreshRunning = false;
    });
  }
  const routeObserver = new document.defaultView!.MutationObserver(() => {
    render();
    scheduleEventRefresh();
  });
  routeObserver.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-shtabium-route", "data-shtabium-route-intent"],
  });
  const onDocumentScroll = () => {
    if (opened) positionPopup();
  };
  document.addEventListener("scroll", onDocumentScroll, true);
  async function refresh(next?: Context, usageOnly = false) {
    if (disposed) return;
    if (next && !sameContext(next, context)) ++navigationVersion;
    if (busy || freshTransition || routeTransition) {
      navigationPending = true;
      if (next) navigationContext = structuredClone(next);
      return;
    }
    if (next && !sameContext(next, context)) {
      deferPendingOperation(snapshot ? operationScope(snapshot) : null);
      context = structuredClone(next);
      snapshot = null;
      // Do not leave the previous conversation's context or spend visible
      // while the replacement conversation snapshot is in flight.
      updateComposerStatus();
      opened = false;
      close();
    }
    try {
      const captured = structuredClone(context);
      const sequence = ++refreshSequence;
      const value = await client.snapshot(captured);
      if (
        !disposed &&
        sequence === refreshSequence &&
        sameContext(captured, context) &&
        sameContext(value.context, context) &&
        (snapshot === null || value.revision >= snapshot.revision)
      ) {
        const routingScopeChanged = restoreRoutingPreferences(value);
        if (
          (routingScopeChanged ||
            snapshot === null ||
            snapshot.visible.thread_id !== value.visible.thread_id ||
            snapshot.visible.composer_id !== value.visible.composer_id ||
            snapshot.selected.route !== value.selected.route ||
            snapshot.selected.model_ref?.model_id !==
              value.selected.model_ref?.model_id ||
            snapshot.selected.model_ref?.provider_id !==
              value.selected.model_ref?.provider_id ||
            snapshot.selected.hosted_selection?.routeId !==
              value.selected.hosted_selection?.routeId) &&
          value.selected.route !== "native"
        ) {
          model = value.selected.model ?? model;
          if (
            value.selected.route === "byok" &&
            value.selected.model_ref?.provider_id &&
            value.selected.model_ref.model_id
          ) {
            // BYOK selection is persisted in the authoritative route snapshot.
            // Rehydrate it after a renderer/helper restart before destination()
            // falls back to the first configured provider/model (often Astra).
            byokProviderId = value.selected.model_ref.provider_id;
            byokModelId = value.selected.model_ref.model_id;
          }
          if (value.selected.hosted_selection) {
            hostedRouteId = value.selected.hosted_selection.routeId;
            hostedModelId = value.selected.model_ref?.model_id ?? null;
            hostedProviderId =
              providerForModel(hostedModelId ?? "") ?? "shtabium";
            const key = `hosted/${hostedRouteId}/${hostedModelId}`;
            parameterPreferences[key] = {};
            delete thinkingPreferences[key];
            const descriptors =
              value.hosted_catalog?.routes
                .find((r) => r.id === hostedRouteId)
                ?.models.find((m) => m.id === hostedModelId)?.parameters ?? [];
            for (const p of descriptors) {
              const setting = value.selected.model_parameters?.[p.id],
                path = p.wirePaths["openai-response"];
              if (setting === undefined || !path) continue;
              if (path === "reasoning.effort")
                thinkingPreferences[key] = setting as ReasoningEffort;
              else parameterPreferences[key]![path] = setting;
            }
          }
          if (value.selected.reasoning_effort)
            thinkingPreferences[activeModelKey()] =
              value.selected.reasoning_effort;
          if (!value.selected.hosted_selection)
            parameterPreferences[activeModelKey()] = Object.fromEntries(
              Object.entries(value.selected.model_parameters ?? {}).filter(
                (entry): entry is [string, string] =>
                  typeof entry[1] === "string",
              ),
            );
          channel = value.selected.policy?.primary ?? "cheaper";
        }
        const scope = JSON.stringify([
          value.context.installation_id,
          value.context.host_id,
          value.visible.thread_id,
          value.visible.composer_id,
        ]);
        if (scope !== numberScope) {
          for (const key of ["chat-Context", "chat-Tokens", "chat-Spend"])
            numberNodes.delete(key);
          numberScope = scope;
        }
        syncOperationScope(value);
        const previous = snapshot;
        const accountChanged =
          !client.developmentMode &&
          (previous?.hosted_customer_id ??
            previous?.hosted_catalog?.customerId) !==
            (value.hosted_customer_id ?? value.hosted_catalog?.customerId);
        if (accountChanged) {
          referralSnapshot = null;
          referralRequest++;
          referralSeenEarnings.clear();
        }
        snapshot = value;
        const byokCatalogChanged = byokProvidersChanged(previous, value);
        if (byokCatalogChanged) refreshModelsView?.();
        const view = dialog?.dataset.view;
        const profileChanged =
          previous && byokEnabled(previous) !== byokEnabled(value);
        if (
          ((accountChanged || profileChanged) &&
            (view === "Checkout" || view === "Top up")) ||
          (accountChanged && (view === "Invite & Earn" || view === "Support"))
        )
          close();
        prepareAccountViews();
        language.observe(value.language);
        if (
          value.selected.route === "native" &&
          document.documentElement.dataset.shtabiumRouteIntent === "external" &&
          !(isFreshComposer() && storedRoutePreference() === "development")
        ) {
          // Do not let route attributes from a previous fresh composer hide a
          // newly discovered native composer in the next chat.
          delete document.documentElement.dataset.shtabiumRoute;
          delete document.documentElement.dataset.shtabiumRouteIntent;
        }
        const previousNotice = notice;
        notice = switchNeedsManualCheck()
          ? switchReviewMessage()
          : ((client as BridgeClient & { previewMessage?: string })
              .previewMessage ??
            (value.account === "expired"
              ? t("message.your.shtabium.session.expired.sign.in.again")
              : value.account === "revoked"
                ? t("message.shtabium.access.was.revoked")
                : value.account === "provisioning"
                  ? t("message.signed.in.preparing.your.access")
                  : ""));
        const overview = root.querySelector<HTMLElement>(".overview");
        if (
          previous &&
          previousNotice === notice &&
          JSON.stringify({ ...previous, revision: 0, language: null }) ===
            JSON.stringify({ ...value, revision: 0, language: null })
        ) {
          // An operation reply and its event often deliver the same snapshot.
          // A preference acknowledgement must not rebuild the main controls.
          if (reasoningRow) reasoningControls();
        } else if (
          usageOnly &&
          !byokCatalogChanged &&
          overview &&
          previous &&
          previous.visible.thread_id === value.visible.thread_id &&
          previous.visible.composer_id === value.visible.composer_id &&
          previous.visible.switch_ready === value.visible.switch_ready &&
          previous.visible.turn_active === value.visible.turn_active &&
          previous.visible.active_response === value.visible.active_response &&
          JSON.stringify(previous.selected) ===
            JSON.stringify(value.selected) &&
          previous.account === value.account &&
          JSON.stringify(previous.hosted_feed) ===
            JSON.stringify(value.hosted_feed)
        ) {
          updateComposerStatus();
          overview.replaceWith(usageOverview());
          if (reasoningRow) reasoningControls();
        } else render();
        restoreAutomaticRoute(value);
      }
    } catch (error) {
      if (disposed || busy || routeTransition || pending) return;
      notice =
        error instanceof Error && error.message === "Disposed"
          ? t(
              "message.bridge.disconnected.local.manager.recovery.remains.available",
            )
          : t("errors.refreshFailed");
      render();
    }
  }
  function automaticRouteIsVisible(attempt: AutomaticRoute) {
    return (
      !disposed &&
      automaticRoute === attempt &&
      attempt.scope === routingPreferenceScope &&
      snapshot?.visible.thread_id === null &&
      snapshot.visible.composer_id === attempt.composer
    );
  }

  function automaticRouteIsCurrent(attempt: AutomaticRoute) {
    return (
      automaticRouteIsVisible(attempt) &&
      storedRoutePreference() === "development"
    );
  }

  async function finishAutomaticRoute(
    attempt: AutomaticRoute,
    result: OperationResult | null | undefined,
  ) {
    if (!automaticRouteIsVisible(attempt) || pendingAutomatic === attempt)
      return;
    if (!automaticRouteIsCurrent(attempt)) return;
    const error = result?.error;
    const retryable =
      !result ||
      error?.retryable ||
      retryableSwitchRejection(result) ||
      error?.code === "UPSTREAM_UNAVAILABLE" ||
      error?.code === "TURN_BUSY";
    if (retryable && attempt.attempts < 3) {
      automaticRouteTimer = setTimeout(() => {
        attempt.waiting = false;
        void refresh();
      }, attempt.attempts * 300);
      return;
    }
    attempt.attempts = 3;
    attempt.waiting = false;
    if (result?.state === "failed" && error) {
      attempt.failure = error;
      reportFreshRouteFailure(attempt.composer, error.message);
      updateComposerStatus();
    }
  }

  function restoreAutomaticRoute(value: Snapshot) {
    const composer =
      value.visible.thread_id === null ? value.visible.composer_id : null;
    if (
      !composer ||
      composer !== automaticRoute?.composer ||
      automaticRoute.scope !== routingPreferenceScope ||
      storedRoutePreference() !== "development"
    ) {
      clearTimeout(automaticRouteTimer);
      automaticRoute = !composer
        ? undefined
        : pendingAutomatic?.composer === composer &&
            pendingAutomatic.scope === routingPreferenceScope
          ? pendingAutomatic
          : {
              composer,
              scope: routingPreferenceScope,
              attempts: 0,
              waiting: false,
            };
    }
    const attempt = automaticRoute;
    if (
      !attempt ||
      busy ||
      pending ||
      routeTransition ||
      attempt.waiting ||
      attempt.attempts >= 3 ||
      client.nativeRouteAvailable === false ||
      value.selected.route !== "native" ||
      storedRoutePreference() !== "development"
    )
      return;
    const target = destination();
    const saved = readRoutingPreferences(
      document.defaultView?.localStorage,
      routingPreferenceScope,
    );
    const matchingModel =
      !saved?.model ||
      (target.model_ref?.model_id ?? target.model) === saved.model;
    const matchingRoute =
      !hostedMode() ||
      !saved?.route ||
      target.hosted_selection?.routeId === saved.route;
    const matchingLocalProvider =
      target.route !== "byok" ||
      !saved?.provider ||
      target.provider_id === saved.provider;
    if (
      (!target.model && !target.model_ref) ||
      !matchingModel ||
      !matchingRoute ||
      !matchingLocalProvider
    ) {
      reportFreshRouteFailure(attempt.composer, t("errors.upstream"));
      return;
    }
    attempt.attempts++;
    attempt.waiting = true;
    attempt.failure = undefined;
    void prepare(target, attempt).then((result) =>
      finishAutomaticRoute(attempt, result),
    );
  }
  function reportFreshRouteFailure(composerId: string, reason: string) {
    const view = document.defaultView;
    view?.postMessage(
      { type: "shtabium-first-send-unavailable", composerId, reason },
      view.location.origin,
    );
  }
  function prepareFirstSend(event: MessageEvent) {
    const view = document.defaultView;
    const composer = event.data?.composerId;
    if (
      disposed ||
      event.source !== view ||
      event.data?.type !== "shtabium-prepare-first-send" ||
      typeof composer !== "string" ||
      composer.length > 256
    )
      return;
    if (automaticRoute?.composer === composer && automaticRoute.waiting) return;
    if (automaticRoute?.composer === composer && automaticRoute.attempts >= 3)
      automaticRoute = undefined;
    void refresh();
  }
  document.defaultView?.addEventListener("message", prepareFirstSend);
  let checkingSwitchReadiness = false;
  const switchReadinessTimer = document.defaultView!.setInterval(() => {
    if (
      !opened ||
      !snapshot?.visible.thread_id ||
      pending ||
      busy ||
      routeTransition ||
      checkingSwitchReadiness
    )
      return;
    checkingSwitchReadiness = true;
    void refresh().finally(() => {
      checkingSwitchReadiness = false;
    });
  }, 3000);

  // Content-free preference observation also reaches idle injected windows.
  // It never calls render(), reads messages or changes thread/operation state.
  let languageReading = false;
  const languageTimer = document.defaultView!.setInterval(() => {
    if (
      disposed ||
      !!client.language ||
      languageReading ||
      languageSaving ||
      busy ||
      !document.hasFocus()
    )
      return;
    languageReading = true;
    const captured = structuredClone(context);
    void client
      .snapshot(captured)
      .then((value) => {
        if (!disposed && sameContext(captured, context))
          language.observe(value.language);
      })
      .catch(() => {})
      .finally(() => {
        languageReading = false;
      });
  }, 2000);
  const unsubscribe = client.subscribe((event) => {
    if (
      sameContext(event.context, context) &&
      event.event_id.startsWith("account-")
    ) {
      accountReads.invalidate("feed", "support", "referral");
      void refreshHostedInbox(true);
      return;
    }
    if (
      sameContext(event.context, context) &&
      (event.event_id.startsWith("navigation-") ||
        event.event_id.startsWith("usage-"))
    ) {
      if (event.event_id.startsWith("navigation-")) {
        ++navigationVersion;
        cancelContextReview?.();
      }
      if (busy || freshTransition || routeTransition) {
        // The helper also uses this event for asynchronous BYOK probe results.
        navigationPending = true;
      } else scheduleEventRefresh(event.event_id.startsWith("usage-"));
    } else if (acceptEvent(event, context, snapshot?.revision ?? -1)) {
      // A local Models operation carries its authoritative snapshot in the
      // reply. Its matching event is redundant; refreshing here rebuilds the
      // whole panel and collapses Expanded mode during the operation.
      if (busy && preservingSurface) {
        if (event.operation_id && event.operation_id !== activeSurfaceOperation)
          navigationPending = true;
      } else scheduleEventRefresh();
    }
  });
  render();
  void refresh();
  function openModels() {
    if (!opened || !byokEnabled()) return;
    switchUtility(modelsView);
  }
  function dispose() {
    clearTimeout(automaticRouteTimer);
    notificationReads?.dispose();
    if (disposed) return;
    disposed = true;
    cancelContextReview?.();
    clearSupportOutboxes(client);
    stopLanguage();
    language.dispose();
    document.defaultView!.clearInterval(languageTimer);
    document.defaultView!.clearInterval(switchReadinessTimer);
    document.defaultView?.removeEventListener("message", prepareFirstSend);
    if (
      document.documentElement.dataset.shtabiumRoutingScope ===
      routingPreferenceScope
    )
      delete document.documentElement.dataset.shtabiumRoutingScope;
    finishViewTransition?.();
    finishNotificationsTransition?.();
    viewContentMotion?.cancel();
    if (reconciliationTimer) clearTimeout(reconciliationTimer);
    cleanupTooltips();
    document.defaultView?.removeEventListener("blur", blurTooltips);
    document.removeEventListener("visibilitychange", hideBackgroundTooltips);
    unsubscribe();
    unsubscribeReferrals();
    if (accountWarmTimer) clearTimeout(accountWarmTimer);
    accountWarmOwner = "";
    stopBackgroundTopup();
    accountReads.clear();
    if (referralCopyTimer) clearTimeout(referralCopyTimer);
    themeObserver.disconnect();
    document.defaultView?.removeEventListener("storage", onThemeStorage);
    appearanceMedia?.removeEventListener?.("change", syncAppearance);
    lifecycleObserver.disconnect();
    resizeObserver?.disconnect();
    stopScrollbarHover();
    utilityLabelResize?.disconnect();
    scrollSurfaceObserver.disconnect();
    scrollSurfaceResize?.disconnect();
    if (scrollSurfaceFrame !== null)
      document.defaultView?.cancelAnimationFrame(scrollSurfaceFrame);
    document.removeEventListener("pointerdown", outside);
    document.removeEventListener("pointerdown", outsideContextTooltip, true);
    contextTooltips.clear();
    document.removeEventListener("keydown", keyboard);
    document.defaultView?.removeEventListener("resize", positionPopup);
    document.removeEventListener("scroll", onDocumentScroll, true);
    document.defaultView?.visualViewport?.removeEventListener(
      "resize",
      positionPopup,
    );
    document.defaultView?.visualViewport?.removeEventListener(
      "scroll",
      positionPopup,
    );
    close();
    syncNativeProviderControl();
    document.defaultView?.removeEventListener("resize", sizeQuota);
    releaseQuota();
    routeObserver.disconnect();
    portal.remove();
    owned.remove();
    navigationEntry.remove();
  }
  return { refresh, dispose, openModels };
}
