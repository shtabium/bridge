// Bridge-owned adapter for the official Codex renderer.
// Borrow native stores/RPC clients; never dispose app-owned objects or read drafts.
(async () => {
  if (globalThis.__shtabiumNativeRoute) {
    globalThis.__shtabiumNativeRoute.reactivate?.();
    return true;
  }
  // Renderer-local receipts survive adapter disposal/reinjection; a pending
  // native mutation must retain its identity and submit barrier.
  const switchAttempts = globalThis.__shtabiumThreadSwitches ||= new Map();
  const nativeReturns = globalThis.__shtabiumDraftNativeReturns ||= new Map();
  let disposalRequested = false;
  let fibersCache;
  let composerAncestorsCache;
  let scopeEntriesCache;
  let fiberScans = 0;
  const sharedResolutions = new WeakMap();
  const primaryResolutions = new WeakMap();
  const runtimeExports = new WeakMap();
  const runtimeQuotaCandidates = new WeakMap();
  const runtimeAtomGraphs = new WeakMap();
  const runtimeAdmissionCandidates = new WeakMap();
  function loadedExports(module) {
    const runtime = module?.__webpack_require__;
    if (typeof runtime !== 'function' || !runtime.c) return module;
    const records = Object.values(runtime.c);
    const cached = runtimeExports.get(runtime);
    if (cached?.count === records.length) return cached.exports;
    // Rspack chunks export factories, not the application's live exports.
    // Inspect only already instantiated modules; never invoke their factories
    // or require an otherwise unloaded module during capability discovery.
    const exports = Object.create(null);
    const quotaCandidates = [];
    const atomGraphs = new Set();
    const admissionCandidates = [];
    let index = 0;
    for (const record of records) {
      const value = record?.exports;
      let quotaModule = false;
      let admissionModule = false;
      try {
        const factory = runtime.m?.[record.id];
        const source = typeof factory === 'function' ? Function.prototype.toString.call(factory) : '';
        quotaModule = quotaExports(value, source);
        admissionModule = ['pendingConfigReadRequests','getAppServerVersion','enqueueRequest','mcp-request'].every(field=>source.includes(field));
        // Find the instantiated Jotai store accessor, not a minified module
        // ID or export name. Its layout is checked on Bridge-owned atoms below.
        if (['INTERNAL_onInit', 'no atom init', 'atom not writable'].every(field => source.includes(field))) {
          for (const getter of Object.values(value)) {
            if (typeof getter === 'function' &&
                /^function\((\w+)\)\{let (\w+)=\w+\.get\(\1\),(\w+)=\2\[24\];return \3\?\3\(\2,\1\):\2\}$/.test(String(getter)))
              atomGraphs.add(getter);
          }
        }
      } catch { /* Factory source is optional; it is never executed. */ }
      if (value && (typeof value === 'object' || typeof value === 'function'))
        for (const key of Object.keys(value)) {
          try {
            const entry = value[key];
            if (entry && typeof entry === 'object' && entry.window === entry) continue;
            exports[index++] = entry;
            if (quotaModule && quotaModule.includes(entry)) quotaCandidates.push(entry);
            if (admissionModule && entry && typeof entry.resolve === 'function') admissionCandidates.push(entry);
          } catch { /* Unavailable live export or cross-origin Window. */ }
        }
    }
    runtimeExports.set(runtime, {count:records.length, exports});
    runtimeQuotaCandidates.set(exports, quotaCandidates);
    if (atomGraphs.size) runtimeAtomGraphs.set(exports, atomGraphs);
    runtimeAdmissionCandidates.set(exports, admissionCandidates);
    return exports;
  }
  let visibleComposerCache = new WeakMap();
  const resourceUrls = () => [...document.scripts].map(s => s.src)
    .concat([...document.querySelectorAll('link[rel="modulepreload"],link[rel="preload"][as="script"]')]
      .map(link => link.href))
    .concat(Array.isArray(globalThis.__shtabiumRouteLoadedScriptUrls)
      ? globalThis.__shtabiumRouteLoadedScriptUrls : [])
    .concat(typeof performance?.getEntriesByType === 'function'
      ? performance.getEntriesByType('resource').map(e => e.name)
      : []);
  const moduleCache = globalThis.__shtabiumRouteModuleCache ||= new Map();
  const locationCache = globalThis.__shtabiumRouteLocationCache ||= new Map();
  const rendererKey = JSON.stringify(globalThis.__shtabiumRendererGeneration || null);
  // BYOK model IDs are provider-defined strings (often namespaced, such as
  // `provider/model-name`). The helper has already authenticated and checked
  // the selected model; this renderer guard only rejects malformed values.
  const validExternalModel = model => typeof model === 'string' &&
    model.length > 0 && model.length <= 256 && !/[\u0000-\u001f\u007f]/.test(model);
  const mergeRouteConfig = (original, external) => {
    const merged = {...original, ...external,
      ...(external?.features ? {features:{...original?.features, ...external.features}} : {}),
      ...(external?.model_providers ? {model_providers:{...original?.model_providers, ...external.model_providers}} : {})};
    for (const key of Object.keys(external || {})) {
      if (key.startsWith('features.') && merged.features) {
        merged.features = {...merged.features};
        delete merged.features[key.slice('features.'.length)];
      }
    }
    return merged;
  };
  const load = async (kind, matches) => {
    const cached = locationCache.get(`${rendererKey}:${kind}`);
    if (cached) {
      try {
        const module = await (moduleCache.get(cached) || import(cached));
        moduleCache.set(cached, Promise.resolve(module));
        const exports = loadedExports(module);
        if (module && await matches(exports, cached)) return exports;
      } catch {
        locationCache.delete(`${rendererKey}:${kind}`);
      }
    }
    // Codex loads the shared/primary chunks lazily.  Injection can run before
    // those requests have entered PerformanceResourceTiming, so discovery must
    // wait briefly instead of treating that normal race as incompatibility.
    const deadline = Date.now() + 4000;
    let observed = 0;
    while (Date.now() <= deadline) {
      const urls = [...new Set(resourceUrls())].filter(value => {
        try { const url = new URL(value, location.href); return url.origin === location.origin && url.pathname.endsWith('.js'); }
        catch { return false; }
      });
      observed = Math.max(observed, urls.length);
      for (let start = 0; start < urls.length; start += 16) {
        const batch = urls.slice(start, start + 16);
        if (Date.now() >= deadline) break;
        const modules = await Promise.all(batch.map(async url => {
          let promise = moduleCache.get(url);
          if (!promise) {
            promise = import(url).catch(() => { moduleCache.delete(url); return null; });
            moduleCache.set(url, promise);
          }
          let timeout;
          try {
            return await Promise.race([promise, new Promise(resolve => {
              timeout = setTimeout(() => resolve(null), Math.max(1, Math.min(750, deadline - Date.now())));
            })]);
          } finally { clearTimeout(timeout); }
        }));
        for (let index = 0; index < modules.length; index++) {
          const module = loadedExports(modules[index]);
          if (!module || Date.now() >= deadline) continue;
          if (typeof module === 'object' && await matches(module, batch[index])) {
            locationCache.set(`${rendererKey}:${kind}`, batch[index]);
            return module;
          }
        }
      }
      await new Promise(resolve => setTimeout(resolve, 80));
    }
    throw Error(`Codex ${kind} module exports unavailable after resource discovery (${observed} JavaScript resources)`);
  };
  const moduleValues = value => {
    const values = Object.values(value || {});
    const nested = values.find(candidate => {
      try { return candidate && typeof candidate === 'object' &&
        candidate.default && typeof candidate.default === 'object'; }
      catch { return false; }
    });
    return nested ? values.concat(Object.values(nested.default)) : values;
  };
  const moduleObjects = value => moduleValues(value).filter(candidate =>
    candidate && typeof candidate === 'object');
  const moduleFunctions = value => [...new Set(moduleValues(value).filter(candidate =>
    typeof candidate === 'function'))];
  // The current Desktop memoizes the scope in a React [value, deps] hook.
  // Older builds retain it in a ref. Never infer a chat from DOM text.
  function hookScope(hook) {
    const state = hook.memoizedState;
    const value = Array.isArray(state) && state.length === 2 ? state[0] : state?.current;
    return value?.scope && typeof value.get === 'function' ? value : undefined;
  }
  const scopeEntries = () => scopeEntriesCache ||= fibers().flatMap(f => {
    const result = []; let hook = f.memoizedState;
    for (let n = 0; hook && n < 100; n++, hook = hook.next) {
      const current = hookScope(hook);
      if (current) result.push({entry: current, fiber: f});
    }
    return result;
  });
  const identityMappers = module => moduleFunctions(module).filter(fn => {
    try {
      const parameters = /^[^(]*\([^,()]+,\s*\{([^}]*)\}\)/.exec(Function.prototype.toString.call(fn))?.[1];
      const keys = parameters?.split(',').map(field => field.trim().split(/[:=]/)[0]);
      return keys?.length === 3 && ['clientThreadId','conversationId','hostId'].every(key => keys.includes(key));
    } catch { return false; }
  });
  const first = (items, predicate) => items.find(value => {
    try { return predicate(value); } catch { return false; }
  });
  function readOnlyProbeScope(entry) {
    const sourceNode = entry.node || {};
    const sourceStore = sourceNode.store || {};
    const store = new Proxy(Object.create(null), {
      get(_target, key) {
        if (key === 'set') return () => { throw Error('Discovery probe mutation blocked'); };
        if (key === 'get') return atom => typeof sourceStore.get === 'function' ? sourceStore.get(atom) : undefined;
        return Reflect.get(sourceStore, key, sourceStore);
      }
    });
    const node = new Proxy(Object.create(null), {
      get(_target, key) {
        if (key === 'store') return store;
        return Reflect.get(sourceNode, key, sourceNode);
      }
    });
    return new Proxy(Object.create(null), {
      get(_target, key) {
        if (key === 'node') return node;
        if (key === 'watch') return () => () => {};
        if (['set', 'query', 'when'].includes(key)) return () => { throw Error('Discovery effect blocked'); };
        if (key === 'get') return (...args) => entry.get(...args);
        return Reflect.get(entry, key, entry);
      }
    });
  }
  function resolveSharedModule(module) {
    if (sharedResolutions.has(module)) return sharedResolutions.get(module);
    const functions = moduleFunctions(module);
    const rpcCandidates = functions.filter(fn => {
      try { return /\.forHost\s*\(/.test(Function.prototype.toString.call(fn)); }
      catch { return false; }
    });
    if (!rpcCandidates.length) throw Error('No host-client boundary in module');
    const objects = moduleObjects(module);
    const entries = scopeEntries();
    const ancestors = new Set(composerAncestors());
    const submissionEntries = entries.filter(candidate => ancestors.has(candidate.fiber) &&
      typeof candidate.fiber.memoizedProps?.onSubmitLocal === 'function');
    const localEntry = first(submissionEntries.concat(entries), candidate => {
      const value = candidate.entry.value;
      return hasVisibleComposer(candidate.fiber) && value &&
        typeof value.pathname === 'string' && typeof value.clientThreadId === 'string';
    }) || first(entries, candidate => {
      const value = candidate.entry.value;
      return value && typeof value.pathname === 'string' && typeof value.clientThreadId === 'string';
    });
    if (!localEntry) throw Error('Local composer scope unavailable');
    const localPath = localEntry.entry.value.pathname;
    let rootToken = localEntry.entry.scope;
    for (let depth = 0; rootToken.parent && depth < 32; depth++) rootToken = rootToken.parent;
    let globalEntry, routeToken;
    const rootEntries = entries.filter(candidate => candidate.entry.scope === rootToken);
    const routeCandidates = objects.filter(candidate => candidate.scope === rootToken &&
      typeof candidate.resolve === 'function');
    // Probe only the matching scope's typed atoms; unrelated exports and
    // descendant scopes are not candidates for global route state.
    for (const scopeCandidate of rootEntries) {
      const token = first(routeCandidates, tokenCandidate => {
        const route = scopeCandidate.entry.get(tokenCandidate);
        return route && route.pathname === localPath;
      });
      if (token) { globalEntry = scopeCandidate.entry; routeToken = token; break; }
    }
    if (!globalEntry || !routeToken) throw Error('Native router scope unavailable');
    const probeScope = readOnlyProbeScope(localEntry.entry);
    const rpcGetter = first(rpcCandidates, fn => {
      // Candidate invocation is limited to the semantic host-client boundary.
      // Do not execute every exported function while looking for an RPC value.
      const source = Function.prototype.toString.call(fn);
      if (!/\.forHost\s*\(/.test(source)) return false;
      const result = fn(probeScope, 'local');
      return result && typeof result.sendRequest === 'function';
    });
    if (!rpcGetter) throw Error('Native host-client capability unavailable');
    const serviceToken = first(objects.filter(candidate => typeof candidate.resolve === 'function'), candidate => {
      const service = localEntry.entry.get(candidate) ?? globalEntry.get(candidate);
      return service && typeof service.forHost === 'function';
    });
    const messageBuses = [...new Set(objects.filter(candidate =>
      typeof candidate.dispatchHostMessage === 'function' && typeof candidate.subscribe === 'function'))];
    const mappers = identityMappers(module);
    const resolved = { globalScopeAtom: globalEntry.scope, localScopeAtom: localEntry.entry.scope, routeAtom: routeToken,
      rpcGetter, hostServiceAtom: serviceToken, messages:messageBuses.length === 1 ? messageBuses[0] : null,
      mapIdentity:mappers.length === 1 ? mappers[0] : null };
    resolved.requestClient = first(runtimeAdmissionCandidates.get(module)||[], atom=>{
      const client=globalEntry.get(atom,'local');
      return client?.hostId==='local' && typeof client.enqueueRequest==='function' && typeof client.getAppServerVersion==='function';
    });
    if(resolved.requestClient) resolved.requestClient=globalEntry.get(resolved.requestClient,'local');
    resolved.metadataServices = objects.find(candidate => {
      try { return Object.getOwnPropertyDescriptor(candidate,'threadMetadataGeneration')?.configurable &&
        typeof candidate.textGeneration?.generate === 'function'; } catch { return false; }
    });
    sharedResolutions.set(module, resolved);
    return resolved;
  }
  function callbackBody(source, start) {
    let depth = 1, quote;
    for (let i = start; i < source.length && i - start < 4096; i++) {
      const char = source[i];
      if (quote) {
        if (char === '\\') i++;
        else if (char === quote) quote = undefined;
      } else if (char === '"' || char === "'" || char === '`') quote = char;
      else if (char === '{') depth++;
      else if (char === '}' && --depth === 0) return source.slice(start, i);
    }
    return null;
  }
  function quotaBindings(source) {
    const matches = [];
    // Match the subscription-exhausted selector itself, not every export of a
    // module that happens to mention account/usage fields. Current Rspack can
    // expose several unrelated quota/status selectors in the same runtime.
    const constructors = /\b([\w$]+)\s*=\s*(?:[\w$]+(?:\.[\w$]+)?|\(0,\s*[\w$]+\.[\w$]+\))\(\s*[\w$.]+\s*,\s*\(\{\s*get\s*:\s*[\w$]+\s*\}\)\s*=>\s*\{/g;
    for (const match of source.matchAll(constructors)) {
      const body = callbackBody(source, match.index + match[0].length);
      if (!body || !['rate_limit', 'allowed', 'authenticatedAccountId', 'authMethod', 'user_id', 'plan_type']
        .every(field => body.includes('.' + field))) continue;
      // Distinguish exhaustion from admission, usage objects and premium
      // recovery strings. Unknown shapes remain unavailable rather than
      // changing an arbitrary native selector.
      if (!/\.allowed\s*(?:===\s*false|!==\s*!1|===\s*!1|!==\s*true)/.test(body)) continue;
      matches.push(match[1]);
    }
    return matches;
  }
  function quotaExports(module, source) {
    const bindings = new Set(quotaBindings(source));
    if (!bindings.size) return [];
    const direct = new Set();
    // Rspack's value export map uses data properties, unlike ESM/webpack
    // getters. Resolve its explicit local-binding -> public-export mapping.
    const maps = /\.d\(\s*[\w$]+\s*,\s*\{[^{}]*\}\s*,\s*\{/g;
    for (const match of source.matchAll(maps)) {
      const body = callbackBody(source, match.index + match[0].length);
      if (body == null) continue;
      for (const entry of body.matchAll(/(?:^|,)\s*([\w$]+)\s*:\s*([\w$]+)\s*(?=,|$)/g))
        if (bindings.has(entry[2])) direct.add(entry[1]);
    }
    return Object.keys(module || {}).flatMap(key => {
      const descriptor = Object.getOwnPropertyDescriptor(module, key);
      const getter = descriptor?.get && Function.prototype.toString.call(descriptor.get);
      const name = getter && /^(?:\(\)|[\w$]+)\s*=>\s*([\w$]+)$/.exec(getter)?.[1];
      if (!direct.has(key) && (!name || !bindings.has(name))) return [];
      try {
        const candidate = module[key];
        return typeof candidate?.resolve === 'function' ? [candidate] : [];
      } catch { return []; }
    });
  }
  function quotaFromSource(module, source, globalToken) {
    const matches = new Set();
    for (const localName of quotaBindings(source)) {
      const exports = source.slice(source.lastIndexOf('export'));
      const escaped = localName.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      const alias = new RegExp('(?:[,{]\\s*)' + escaped + '\\s+as\\s+([\\w$]+)(?=\\s*[,}])').exec(exports)?.[1];
      const candidate = module[alias || localName];
      if (candidate?.scope === globalToken && typeof candidate.resolve === 'function') matches.add(candidate);
    }
    return matches.size === 1 ? [...matches][0] : null;
  }
  async function resolvePrimaryModule(module, shared, url) {
    if (primaryResolutions.has(module)) return primaryResolutions.get(module);
    if (!url || !moduleObjects(module).some(candidate => typeof candidate.resolve === 'function' && candidate.scope === shared.globalScopeAtom)) return null;
    const liveQuotas = runtimeQuotaCandidates.has(module)
      ? runtimeQuotaCandidates.get(module).filter(candidate => candidate.scope === shared.globalScopeAtom)
      : moduleObjects(module).filter(candidate => {
      if (candidate.scope !== shared.globalScopeAtom || typeof candidate.resolve !== 'function') return false;
      try {
        const source = Function.prototype.toString.call(candidate.resolve);
        return ['rate_limit', 'allowed', 'authenticatedAccountId', 'authMethod', 'user_id', 'plan_type']
          .every(field => source.includes('.' + field));
      } catch { return false; }
    });
    if (liveQuotas.length === 1) {
      const resolved = {quotaAtom:liveQuotas[0]};
      primaryResolutions.set(module, resolved);
      return resolved;
    }
    if (runtimeQuotaCandidates.has(module)) return null;
    let timeout;
    try {
      const controller = new AbortController();
      timeout = setTimeout(() => controller.abort(), 750);
      const response = await fetch(url, {signal: controller.signal});
      if (!response.ok) return null;
      const source = await response.text();
      if (source.length > 20 * 1024 * 1024) return null;
      const quota = quotaFromSource(module, source, shared.globalScopeAtom);
      if (!quota) return null;
      const resolved = {quotaAtom: quota};
      primaryResolutions.set(module, resolved);
      return resolved;
    } catch { return null; }
    finally { clearTimeout(timeout); }
  }
  const sharedModule = await load('shared', module => {
    try { resolveSharedModule(module); return true; } catch { return false; }
  });
  const shared = resolveSharedModule(sharedModule);
  // A live runtime already contains its instantiated selectors. Reuse that
  // graph before considering ESM chunks; importing lazy chunks is unnecessary
  // and can execute application module initializers during discovery.
  const livePrimary = await resolvePrimaryModule(sharedModule, shared, 'runtime');
  if (!livePrimary && runtimeQuotaCandidates.has(sharedModule))
    throw Error('Native subscription-quota capability is unrecognized; native controls were preserved');
  const primaryModule = livePrimary ? sharedModule : await load('primary', async (module, url) =>
    !!await resolvePrimaryModule(module, shared, url));
  const primary = livePrimary || primaryResolutions.get(primaryModule);
  if (!shared.messages) {
    try {
      await load('navigation', module => {
        const buses = [...new Set(moduleObjects(module).filter(candidate =>
          typeof candidate.dispatchHostMessage === 'function' && typeof candidate.subscribe === 'function'))];
        if (buses.length !== 1) return false;
        const mappers = identityMappers(module);
        if (mappers.length === 1) shared.mapIdentity = mappers[0];
        shared.messages = buses[0]; return true;
      });
    } catch { /* Navigation remains an explicitly unavailable capability. */ }
  }
  const knownProviders = new Map();
  const knownParents = new Map();
  const rememberMetadata = (map, key, value) => {
    map.delete(key);
    map.set(key, value);
    if (map.size > 512) map.delete(map.keys().next().value);
  };
  // Only this build's subscription-quota predicate is adapted. Native turn,
  // permission, workspace and sandbox checks remain in the original submit path.
  const nativeQuota = {...primary.quotaAtom};
  const quotaResolve = primary.quotaAtom.resolve;
  const revisionAtom = (initial = 0) => {
    const atom = {init: initial, read: get => get(atom), write: (_get, set, value) => set(atom, value)};
    return atom;
  };
  const routeRevision = revisionAtom();
  const atomGraphs = runtimeAtomGraphs.get(sharedModule);
  const quotaReaders = new Map();
  const quotaStores = new Set();
  const quotaScope = revisionAtom(null);
  let activeQuota, quotaInstalled = false;
  const completedComposer = id => completed && (id === completed.composerId || id === completed.currentComposerId);
  // Current Desktop exposes the same local Codex thread through its Dots
  // routes. Personal ChatGPT and remote routes do not own a Bridge binding.
  const freshPath = path => path === '/' || path === '/dots/new';
  const savedThread = path => /^\/(?:local|dots\/thread)\/([a-zA-Z0-9_-]+)$/.exec(path)?.[1];
  function provisionalComposer(path) {
    const segment = /^\/(?:local|dots(?:\/thread)?)\/([^/]+)$/.exec(path)?.[1];
    if (!segment) return undefined;
    try {
      const id = decodeURIComponent(segment);
      return /^client-new-thread:[a-zA-Z0-9_-]+$/.test(id) ? id : undefined;
    } catch { return undefined; }
  }
  // Also match exact Bridge-owned identities during handoff on older builds.
  const isComposerPath = (path, id) => !!id &&
    (provisionalComposer(path) === id || path === `/local/${id}`);
  const localScopeValue = value => value && (value.hostId == null || value.hostId === 'local');
  const freshLocal = (value, fiber) => localScopeValue(value) && typeof value.clientThreadId === 'string' &&
    ((freshPath(value.pathname) || verifiedLocalEditor(value, fiber) &&
      /^client-new-thread:[a-zA-Z0-9_-]+$/.test(value.clientThreadId)) && value.routeConversationId == null ||
      provisionalComposer(value.pathname) === value.clientThreadId &&
      (value.routeConversationId == null || value.routeConversationId === value.clientThreadId));
  function verifiedLocalEditor(value, fiber) {
    return localScopeValue(value) && typeof fiber?.memoizedProps?.onSubmitLocal === 'function';
  }
  function editorAt(path) {
    try {
      const editor = composer();
      return editor.scope.value.pathname === path ? editor : null;
    } catch { return null; }
  }
  function draftAt(path) {
    const editor = editorAt(path);
    return editor && freshLocal(editor.scope.value, editor.f) ? editor.scope.value : null;
  }
  async function usageAt(rpc, thread) {
    try { return (await rpc.getConversation(thread))?.latestTokenUsageInfo; }
    catch { return null; }
  }
  function threadAt(path) {
    const known = savedThread(path);
    if (known) return known;
    const editor = editorAt(path);
    const value = editor?.scope.value, thread = value?.routeConversationId;
    return verifiedLocalEditor(value, editor?.f) && typeof thread === 'string' &&
      /^[a-zA-Z0-9_-]{1,128}$/.test(thread) && value.clientThreadId === `local:${thread}` ? thread : undefined;
  }
  const onCreationRoute = (path, creation) => !!creation &&
    (isComposerPath(path, creation.state?.composerId ?? creation.composerId) ||
      isComposerPath(path, creation.currentComposerId) ||
      !!creation.thread && threadAt(path) === creation.thread);
  const completedHandoff = (path, receipt = completed) => receipt &&
    threadAt(path) !== receipt.thread && onCreationRoute(path, receipt);
  const wantsExternal = () => {
    if (disposalRequested) return false;
    try {
      const key = document.documentElement.dataset.shtabiumRoutingScope;
      const raw = key?.startsWith('shtabium.routing.v1:') && localStorage.getItem(key);
      if (!raw || raw.length > 8192) return false;
      const value = JSON.parse(raw);
      const id = v => v === null || typeof v === 'string' && v.length > 0 && v.length <= 512;
      return value?.defaultRoute === 'development' && id(value.provider) && id(value.model) &&
        id(value.route) && [1000,1000000].includes(value.unit) &&
        (!('fallback' in value) || typeof value.fallback === 'boolean');
    } catch { return false; }
  };
  const externalFor = (value, fiber) => {
    const path = value?.pathname, id = value?.clientThreadId;
    if ((armed?.state.composerId === id || completedComposer(id)) &&
        (freshLocal(value, fiber) || draftAt(path)?.clientThreadId === id)) return true;
    if (onCreationRoute(path, armed) || completedHandoff(path)) return true;
    // The current Dots renderer can leave routeConversationId unset while the
    // saved local route is already authoritative. The route thread segment and
    // the provider published for that exact thread are the stable identity.
    // Requiring the optional local-scope field can leave the native quota gate
    // active after an external switch; live confirmation is still required.
    const thread = threadAt(path);
    return !!thread &&
      knownProviders.get(thread)?.startsWith('shtabium_bridge_thread_') === true;
  };
  const draftWantsExternal = (value, fiber) => freshLocal(value, fiber) &&
    value.clientThreadId !== nativeComposer && wantsExternal();
  const externalForQuota = (value, fiber) => externalFor(value, fiber) || draftWantsExternal(value, fiber);
  const composerUsesExternal = () => {
    const path = globalScope().get(shared.routeAtom)?.pathname;
    const {f, scope: {value}} = composer();
    return value.pathname === path && localScopeValue(value) && externalForQuota(value, f);
  };
  // Codex's send-reasons atom (used by both Send and Enter) may already be
  // subscribed to the original atom. Preserve its identity and attach the
  // route revision to its existing dependency graph before publishing changes.
  const bindAtomRevision = (store, atom, revision, blocks) => {
    store.get(revision);
    const [states] = blocks;
    const state = states.get(atom), revisionState = states.get(revision);
    if (typeof state?.d?.set !== 'function' || !Number.isInteger(revisionState?.n))
      throw Error('Native quota dependency graph is unavailable');
    state.d.set(revision, revisionState.n);
    blocks[17](blocks, store, atom);
  };
  const verifiedAtomGraphs = new WeakMap();
  const verifyAtomGraph = store => {
    if (verifiedAtomGraphs.has(store)) return verifiedAtomGraphs.get(store);
    if (atomGraphs.size !== 1) throw Error('Native quota dependency graph is unrecognized');
    const blocks = [...atomGraphs][0](store);
    if (!Array.isArray(blocks) || typeof blocks[0]?.get !== 'function' || typeof blocks[17] !== 'function')
      throw Error('Native quota store is unrecognized');
    const revision = revisionAtom();
    const probe = {read: () => 0};
    let notified = false;
    const unsubscribe = store.sub(probe, () => { notified = true; });
    try {
      probe.read = get => get(revision);
      bindAtomRevision(store, probe, revision, blocks);
      store.set(revision, 1);
      if (store.get(probe) !== 1 || !notified)
        throw Error('Native quota subscribers did not observe the revision');
    } finally { unsubscribe(); }
    verifiedAtomGraphs.set(store, blocks);
    return blocks;
  };
  const bindNativeQuota = scope => {
    const {node, chain} = scope;
    const store = node.store;
    const atom = quotaResolve(node, chain);
    let reader = quotaReaders.get(atom);
    if (reader) {
      if (atom.read !== reader.read) throw Error('Native quota reader ownership changed');
      if (reader.stores.has(store)) return {atom, store};
    }
    const blocks = verifyAtomGraph(store);
    // Atom objects can be shared by several roots. Their dependencies and
    // ownership of the visible composer are local to each Jotai store.
    store.get(atom);
    if (!reader) {
      const descriptor = Object.getOwnPropertyDescriptor(atom, 'read');
      if (!descriptor?.writable || typeof descriptor.value !== 'function')
        throw Error('Native quota reader cannot be adapted');
      const original = descriptor.value;
      const read = function(get, ...options) {
        get(routeRevision);
        try {
          if (get(quotaScope) === atom && composerUsesExternal()) return false;
        } catch { /* Transitions and unknown scopes retain native quota. */ }
        return original.call(this, get, ...options);
      };
      reader = {descriptor, read, stores:new Map()};
    }
    bindAtomRevision(store, atom, routeRevision, blocks);
    atom.read = reader.read;
    reader.stores.set(store, blocks);
    quotaReaders.set(atom, reader);
    quotaStores.add(store);
    return {atom, store};
  };
  // Bridge owns the small derived read selector. Constructing it does not
  // require executing arbitrary native exports to discover an atom factory.
  const quotaSelectors = new WeakMap();
  const adaptedResolve = (node, chain) => {
    const nativeAtom = quotaResolve(node, chain);
    const local = chain.get(shared.localScopeAtom.id);
    if (!local && !chain.has(shared.globalScopeAtom.id)) return nativeAtom;
    const owner = local || node;
    let selector = quotaSelectors.get(owner);
    if (!selector || selector.nativeAtom !== nativeAtom) {
      const atom = {read: get => {
        get(routeRevision);
        try {
          // Some Desktop builds put an internal Jotai node in the scope chain;
          // its truthy `value` is not the route snapshot. Only trust scoped
          // values that actually carry the route identity.
          const scopedValue = local?.value;
          const value = typeof scopedValue?.pathname === 'string' ? scopedValue : composer().scope.value;
          const path = globalScope().get(shared.routeAtom)?.pathname;
          if (value.pathname === path && (value.hostId == null || value.hostId === 'local') && externalForQuota(value)) return false;
        } catch { /* Transitions and unknown scopes retain native quota. */ }
        return get(nativeAtom);
      }};
      selector = {nativeAtom, atom};
      quotaSelectors.set(owner, selector);
    }
    return selector.atom;
  };
  // Keep the native selector's global scope. ChatGPT readers do not have a
  // Codex composer in their chain; changing scope throws before resolve runs.
  const refreshQuotaSubscribers = () => {
    try {
      const nodes = new Set();
      for (const f of fibers()) {
        let hook = f.memoizedState;
        for (let n = 0; hook && n < 100; n++, hook = hook.next) {
          const current = hookScope(hook);
          const node = current?.node;
          if ((current?.scope === shared.localScopeAtom || current?.scope === shared.globalScopeAtom) &&
            node?.contextVersionAtom) nodes.add(node);
        }
      }
      for (const node of nodes)
        node.store.set(node.contextVersionAtom, node.store.get(node.contextVersionAtom) + 1);
    } catch { /* App mode can temporarily remove Codex scopes. */ }
  };
  const notifyQuotaReaders = () => {
    for (const store of quotaStores) {
      try {
        const scope = activeQuota?.store === store ? activeQuota.atom : null;
        if (store.get(quotaScope) !== scope) store.set(quotaScope, scope);
        store.set(routeRevision, store.get(routeRevision) + 1);
      } catch { /* A retiring root must not stop other quota readers or navigation. */ }
    }
  };
  const retireQuota = ({atom, store}) => {
    const reader = quotaReaders.get(atom);
    if (!reader) return;
    if (atom.read === reader.read) Object.defineProperty(atom, 'read', reader.descriptor);
    quotaReaders.delete(atom);
    quotaStores.delete(store);
    // Recompute the native atom before dropping the previous root's ownership.
    try {
      store.set(quotaScope, null);
      store.set(routeRevision, store.get(routeRevision) + 1);
    } catch { /* The previous root may already have been destroyed. */ }
  };
  const refreshQuota = () => {
    if (signalGraph) return;
    if (atomGraphs) {
      if (!quotaInstalled) return;
      const scope = globalScope();
      const atom = quotaResolve(scope.node, scope.chain);
      // A replacement root must not retain or invalidate the previous store.
      if (activeQuota && (activeQuota.store !== scope.node.store || activeQuota.atom !== atom)) {
        const previous = activeQuota;
        activeQuota = undefined;
        retireQuota(previous);
      }
      activeQuota = bindNativeQuota(scope);
      notifyQuotaReaders();
      return;
    }
    const stores = new Set([owner.node.store, globalScope().node.store]);
    try { stores.add(composer().scope.node.store); }
    catch { /* The router can update before the composer mounts. */ }
    for (const store of stores) store.set(routeRevision, store.get(routeRevision) + 1);
    refreshQuotaSubscribers();
  };
  const ownsQuotaReader = () => signalGraph || (atomGraphs
    ? !!activeQuota && activeQuota.atom.read === quotaReaders.get(activeQuota.atom)?.read
    : primary.quotaAtom.resolve === adaptedResolve);
  const quotaRecoveredControls = new WeakSet();
  const recoverExternalQuota = (target, automatic = false) => {
    try {
      if (automatic && quotaRecoveredControls.has(target)) return;
      if (atomGraphs || primary.quotaAtom.resolve !== adaptedResolve) return;
      const {f, scope} = composer(), value = scope.value;
      if (value.pathname !== globalScope().get(shared.routeAtom)?.pathname ||
          value.hostId != null && value.hostId !== 'local' || !externalForQuota(value, f)) return;
      // A model change/remount can leave a stale subscriber even when native
      // quota is currently allowed. Recompute all scoped readers; the original
      // submit path still owns every other blocker.
      let element = target?.nodeType === 1 ? target : target?.parentElement, fiber;
      for (let depth = 0; element && !fiber && depth < 64; depth++, element = element.parentElement) {
        const key = Object.keys(element).find(key => key.startsWith('__reactFiber$'));
        if (key) fiber = element[key];
      }
      for (let depth = 0; fiber && depth < 256; depth++, fiber = fiber.return) {
        if (fiber === f || fiber.alternate === f || f.alternate === fiber) {
          quotaRecoveredControls.add(target);
          refreshQuota(); return true;
        }
      }
    } catch { /* No verified local external composer: retain native behavior. */ }
  };
  const recoverQuotaOnInput = event => {
    const target = event.target;
    if (event.type === 'keydown') {
      if (event.key !== 'Enter' || event.shiftKey || event.isComposing || event.repeat ||
          !target?.closest?.('[contenteditable="true"],textarea')) return;
    } else if (!target?.closest?.('button:disabled,[aria-disabled="true"]')) return;
    invalidateFiberIndex();
    recoverExternalQuota(target);
  };
  const publishProvider = (thread, provider) => {
    if (knownProviders.get(thread) === provider) return;
    rememberMetadata(knownProviders, thread, provider);
    providerAdmission?.rememberThread(thread,provider);
    try { refreshQuota(); }
    catch { /* The next verified Codex scope refreshes the route. */ }
  };
  let quotaIdentity, quotaComposer;
  const syncRoute = path => {
    try {
      path ??= globalScope().get(shared.routeAtom)?.pathname;
      const id = threadAt(path);
      const provider = id && knownProviders.get(id);
      const current = composer();
      const value = current.scope.value;
      const composerId = value.clientThreadId;
      const draft = value.pathname === path && freshLocal(value, current.f);
      const returnedToNative = nativeComposer === composerId &&
        (draft || isComposerPath(path, composerId));
      const external = value.pathname === path && localScopeValue(value) && externalFor(value, current.f);
      const handoff = onCreationRoute(path, armed) || completedHandoff(path);
      const pendingExternal = draft && !returnedToNative && wantsExternal();
      const mode = external || handoff ? 'external' : returnedToNative ? 'native' : id
        ? provider ? 'native' : 'pending'
        : pendingExternal ? 'pending' : 'native';
      const externalIntent = mode === 'external' || pendingExternal;
      if (externalIntent && document.documentElement.dataset.shtabiumRouteIntent !== 'external')
        document.documentElement.dataset.shtabiumRouteIntent = 'external';
      else if (!externalIntent && document.documentElement.dataset.shtabiumRouteIntent !== undefined)
        delete document.documentElement.dataset.shtabiumRouteIntent;
      if (document.documentElement.dataset.shtabiumRoute !== mode)
        document.documentElement.dataset.shtabiumRoute = mode;
      const settings = current.f.memoizedProps?.activeCollaborationMode?.settings;
      const armedHere = external && (draft && armed?.state.composerId === composerId || onCreationRoute(path, armed));
      const identity = JSON.stringify([path, mode, composerId,
        armedHere ? armed.id : provider, settings?.model, settings?.reasoning_effort]);
      if (identity !== quotaIdentity || quotaComposer !== current.scope.node ||
          atomGraphs && activeQuota?.store !== globalScope().node.store) {
        refreshQuota();
        quotaIdentity = identity;
        quotaComposer = current.scope.node;
      }
    } catch {
      // App-mode transitions temporarily remove/replace router and composer
      // scopes. Bridge observers must never throw into the native store effect
      // or clear the last stable route: doing so makes the native selector
      // flash during an otherwise harmless React composer replacement.
      if (activeQuota) {
        const previous = activeQuota;
        activeQuota = undefined;
        quotaIdentity = quotaComposer = undefined;
        retireQuota(previous);
      }
    }
  };
  function invalidateFiberIndex() {
    fibersCache = undefined; composerAncestorsCache = undefined; scopeEntriesCache = undefined; visibleComposerCache = new WeakMap();
  }
  function composerAncestors() {
    if (composerAncestorsCache) return composerAncestorsCache;
    const nativeEditors = [...document.querySelectorAll('[data-codex-composer][contenteditable="true"]')];
    const editors = (nativeEditors.length ? nativeEditors : [...document.querySelectorAll('[contenteditable="true"]')]).filter(editor =>
      editor.getClientRects().length && getComputedStyle(editor).visibility !== 'hidden' &&
      !editor.closest('[data-shtabium-bridge]'));
    const result = new Set();
    for (const editor of editors) {
      let element = editor, fiber;
      for (let depth = 0; element && !fiber && depth < 64; depth++, element = element.parentElement) {
        const key = Object.keys(element).find(key => key.startsWith('__reactFiber$'));
        if (key) fiber = element[key];
      }
      for (let depth = 0; fiber && depth < 256; depth++, fiber = fiber.return) result.add(fiber);
    }
    // Structural fixtures and renderers without host-node fiber links can
    // still qualify through visible descendants and the same scope contract.
    composerAncestorsCache = result.size ? [...result] : fibers().filter(hasVisibleComposer);
    return composerAncestorsCache;
  }
  function fibers() {
    if (fibersCache) return fibersCache;
    fiberScans++;
    const root = document.getElementById('root');
    const key = root && Object.keys(root).find(k => k.startsWith('__reactContainer$'));
    const stack = [root?.[key]?.stateNode?.current ?? root?.[key]];
    const result = [], seen = new Set();
    while (stack.length && result.length < 40000) {
      const f = stack.pop(); if (!f) continue;
      if (seen.has(f)) continue;
      seen.add(f);
      result.push(f); if (f.child) stack.push(f.child); if (f.sibling) stack.push(f.sibling);
    }
    if (stack.length) throw Error('Native tree outside bounds');
    fibersCache = result;
    return result;
  }
  function scopes(f, kind) {
    const result = new Set();
    let hook = f.memoizedState;
    for (let n = 0; hook && n < 100; n++, hook = hook.next) {
      const v = hookScope(hook);
      if (v?.scope === kind && typeof v.get === 'function') result.add(v);
    }
    return [...result];
  }
  function hasVisibleComposer(f) {
    if (visibleComposerCache.has(f)) return visibleComposerCache.get(f);
    const stack = [f.child], seen = new Set();
    while (stack.length && seen.size < 10000) {
      const node = stack.pop();
      if (!node || seen.has(node)) continue;
      seen.add(node);
      const element = node?.stateNode;
      if (element?.querySelectorAll) {
        for (const editor of element.querySelectorAll('[contenteditable="true"]'))
          if (editor.getClientRects().length && getComputedStyle(editor).visibility !== 'hidden') {
            visibleComposerCache.set(f, true); return true;
          }
      }
      if (node?.child) stack.push(node.child);
      if (node?.sibling) stack.push(node.sibling);
    }
    visibleComposerCache.set(f, false);
    return false;
  }
  function activeComposerPath() {
    const paths = new Set();
    for (const f of composerAncestors()) {
      for (const scope of scopes(f, shared.localScopeAtom)) {
        if (typeof scope.value?.pathname === 'string') paths.add(scope.value.pathname);
      }
    }
    return paths.size === 1 ? [...paths][0] : null;
  }
  function globalScope() {
    const result = new Set(scopeEntries().filter(({entry}) => entry.scope === shared.globalScopeAtom).map(({entry}) => entry));
    const paths = new Set([...result].map(scope => scope.get(shared.routeAtom)?.pathname));
    const active = activeComposerPath();
    if (active) {
      const matches = [...result].filter(scope => scope.get(shared.routeAtom)?.pathname === active);
      if (matches.length) return matches[0];
    }
    if (!result.size || paths.size !== 1 || ![...paths][0]) throw Error('Ambiguous native router');
    return [...result][0];
  }
  function composer() {
    const path = globalScope().get(shared.routeAtom)?.pathname;
    const matches = composerAncestors().flatMap(f =>
      scopes(f, shared.localScopeAtom).filter(scope => scope.value.pathname === path).map(scope => ({f, scope})));
    const priority = candidate => typeof candidate.f.memoizedProps?.onSubmitLocal === 'function' ? 2
      : candidate.f.memoizedProps && 'activeCollaborationMode' in candidate.f.memoizedProps ? 1 : 0;
    matches.sort((a, b) => priority(a) - priority(b));
    const unique = [...new Map(matches.map(v => [v.scope.value.clientThreadId, v])).values()];
    if (unique.length !== 1) throw Error('Selected composer unavailable');
    return unique[0];
  }
  function captureState() {
    const {f, scope} = composer();
    if (!freshLocal(scope.value, f)) throw Error('Select a fresh local composer');
    // Selection arms an identity, not a copy of private workspace memo fields.
    // Codex validates workspace/sandbox/permissions on Send; the wrapper below
    // preserves the resulting native params and changes only provider/model.
    const execution = (f.updateQueue?.memoCache?.data ?? []).flat().find(v => v && typeof v === 'object' && 'composerMode' in v);
    if (execution && execution.composerMode !== 'local') throw Error('Select a local composer');
    const state = {composerId: scope.value.clientThreadId,
      collaborationMode: f.memoizedProps?.activeCollaborationMode};
    if (typeof state.composerId !== 'string' || !state.composerId) throw Error('Composer identity unavailable');
    return {scope, state, pathname: scope.value.pathname};
  }
  async function captureReadyState(expectedComposer) {
    const deadline = Date.now() + 3000;
    let last, previous;
    while (Date.now() <= deadline) {
      try {
        const current = captureState();
        // Codex can replace the fresh composer once while its settings and
        // React scopes settle. Require two consecutive observations before a
        // route is armed, so that transient identity churn is not reported as
        // a user selection change.
        if (current.state.composerId !== expectedComposer) {
          previous = undefined;
          last = Error('Selected composer changed');
        } else {
          if (current.pathname === previous?.pathname) return current;
          previous = current;
          last = undefined;
        }
      } catch (error) {
        last = error;
        previous = undefined;
        const message = String(error?.message ?? error);
        if (!/composer|settings|workspace|selected|router|ambiguous/i.test(message)) throw error;
      }
      await new Promise(resolve => setTimeout(resolve, 60));
    }
    throw last ?? Error('Local composer settings are not ready');
  }
  const prepared = new Map();
  const armAttempts = new Map();
  let armed = null;
  let nativeComposer = null;
  const contextReservations = new Map();
  const releaseContextReservation = async operation => {
    const reservation = contextReservations.get(operation);
    if (!reservation) return;
    contextReservations.delete(operation);
    clearTimeout(reservation.timer);
    await reservation.release();
  };
  let providerAdmission = null;
  function syncProviderFocus() {
    void providerAdmission?.syncFocus().catch(error => {
      providerAdmission.lastError = String(error?.message ?? error);
    });
  }
  let metadataRouting = null;
  // Native creation is acknowledged before the renderer finishes changing
  // the router from `/` to `/local/<thread>`. Keep the external visual state
  // tied to that exact composer during this handoff; otherwise the first send
  // briefly (or permanently, on builds that defer the route update) looks
  // like a return to Codex.
  let completed = null;
  function nativeReturnReceipt(operation, composerId) {
    const saved = nativeReturns.get(operation);
    if (saved.composer !== composerId) throw Error('Native return operation identity changed');
    return saved.receipt;
  }
  function disarmComposer(expectedComposer) {
    let current;
    try { current = captureState().state.composerId; }
    catch { return {state:'context_changed'}; }
    if (expectedComposer != null && current !== expectedComposer) return {state:'context_changed'};
    if (armed?.started) return {state:'creation_pending'};
    const released_arm = armed?.id ?? null;
    nativeComposer = current;
    armed = null; completed = null; prepared.clear();
    return {state:'committed', released_arm};
  }
  // Native services may be replaced as chats or roots are released. The
  // restoration registry must not extend their lifetime.
  const ownedWrappers = () => {
    const entries = new WeakMap(), targets = new Set();
    const collected = new FinalizationRegistry(ref => targets.delete(ref));
    return {
      get: target => entries.get(target),
      has: target => entries.has(target),
      set(target, value) {
        if (!entries.has(target)) {
          const ref = new WeakRef(target);
          targets.add(ref);
          collected.register(target, ref);
        }
        entries.set(target, value);
      },
      get size() { return targets.size; },
      *[Symbol.iterator]() {
        for (const ref of targets) {
          const target = ref.deref();
          if (target) yield [target, entries.get(target)];
          else targets.delete(ref);
        }
      },
      clear() {
        for (const [target] of this) entries.delete(target);
        targets.clear();
      }
    };
  };
  const wrappedClients = ownedWrappers();
  const wrappedServices = ownedWrappers();
  const wrappedRpcs = new WeakMap();
  const rpcFacades = new WeakSet();
  const waitingSends = new Map();
  function waitForFreshRoute(composerId, submit) {
    const existing = waitingSends.get(composerId);
    if (existing) return existing.promise;
    let timer;
    const pending = {scope:document.documentElement.dataset.shtabiumRoutingScope};
    pending.promise = new Promise((resolve, reject) => {
      pending.reject = reject;
      pending.ready = () => {
        if (waitingSends.get(composerId) !== pending || pending.dispatching || disposalRequested) return;
        if (pending.scope !== document.documentElement.dataset.shtabiumRoutingScope) {
          reject(Error('The routing account changed; no message was sent.'));
          return;
        }
        const path = globalScope().get(shared.routeAtom)?.pathname;
        if (draftAt(path)?.clientThreadId !== composerId && !isComposerPath(path, composerId)) {
          reject(Error('The draft is no longer selected; no message was sent.'));
          return;
        }
        // Keep this attempt registered while native creation settles so another
        // click on the original composer joins the same first submission.
        pending.dispatching = true;
        clearTimeout(timer);
        Promise.resolve().then(submit).then(resolve, reject);
      };
      timer = setTimeout(() => reject(Error('Shtabium could not prepare this chat; no message was sent.')), 12000);
    }).finally(() => {
      clearTimeout(timer);
      if (waitingSends.get(composerId) === pending) waitingSends.delete(composerId);
    });
    waitingSends.set(composerId,pending);
    window.postMessage({type:'shtabium-prepare-first-send',composerId},location.origin);
    return pending.promise;
  }
  function freshRouteFailed(event) {
    if (event.source !== window || event.data?.type !== 'shtabium-first-send-unavailable' || typeof event.data?.composerId !== 'string') return;
    const pending = waitingSends.get(event.data.composerId);
    if (pending && !pending.dispatching) pending.reject(Error(String(event.data.reason || 'Shtabium route is unavailable')));
  }
  window.addEventListener('message',freshRouteFailed);
  function routedStart(original, receiver, host, params, options = {}, remote = false, preparedSend = false) {
    const selected = armed;
    const start = (request, callbacks, beforeDispatch) => {
      const execute = confirm => {
        const options = confirm && beforeDispatch ? {...callbacks,
          onSettled: async result => {
            confirm(result);
            await callbacks.onSettled(result);
          }
        } : callbacks;
        beforeDispatch?.();
        return Reflect.apply(original, receiver, [request, options]);
      };
      return remote && providerAdmission
        ? providerAdmission.operation('thread/start', {modelProvider:request.config?.model_provider ?? null, cwd:request.cwd}, execute)
        : execute();
    };
    if (host !== 'local') return Reflect.apply(original, receiver, [params, options]);
    const clientId = options.clientThreadId;
    const pending = !preparedSend && waitingSends.get(clientId);
    if (pending) return pending.promise;
    if (disposalRequested) return start(params, options);
    if (!selected || clientId !== selected.state.composerId) {
      let path, visibleDraft;
      try {
        path = globalScope().get(shared.routeAtom)?.pathname;
        visibleDraft = draftAt(path)?.clientThreadId;
      } catch {
        // Provisional navigation may precede mounting the replacement editor.
        path ??= owner.get(shared.routeAtom)?.pathname;
      }
      const draftId = clientId || visibleDraft || provisionalComposer(path);
      const isCurrentDraft = !!draftId && (visibleDraft === draftId || isComposerPath(path, draftId));
      const preparingDraft = !!draftId &&
        [...prepared.values()].some(value => value.state.composerId === draftId);
      const interactive = params.input?.length || params.attachments?.length ||
        params.commentAttachments?.length || params.clientUserMessageId;
      // startConversation creates a local chat even if the router still points
      // at the preceding screen. Protect user input before trusting a route.
      const defaultExternal = wantsExternal() && draftId !== nativeComposer &&
        (interactive || isCurrentDraft);
      if ((preparingDraft || defaultExternal) && (clientId || interactive)) {
        if (!clientId) throw Error('Codex did not identify this draft; no message was sent through ChatGPT.');
        // An explicitly prepared route can still be building. The configured
        // default starts preparation here even if the panel has not refreshed.
        if (defaultExternal && !preparedSend)
          return waitForFreshRoute(clientId, () => routedStart(original,receiver,host,params,options,remote,true));
        throw Error('Shtabium is still preparing this new chat; no message was sent. Wait for Shtabium mode before sending.');
      }
      if (preparedSend) throw Error('The prepared route no longer belongs to this draft; no message was sent.');
      return start(params, options);
    }
    if (selected.started) {
      if (selected.submitPromise) return selected.submitPromise;
      throw Error('Creation outcome needs reconciliation; do not send again');
    }
    selected.started = true;
    syncRoute();
    const routed = {...params, config: {...mergeRouteConfig(params.config,selected.config), model_provider:selected.provider, model:selected.model},
      collaborationMode:params.collaborationMode ? {...params.collaborationMode, settings:{...params.collaborationMode.settings, model:selected.model}} : params.collaborationMode};
    let dispatched = false;
    const release = () => {
      if (armed !== selected || selected.submitPromise !== submission) return;
      selected.started = false;
      selected.submitPromise = undefined;
      signal(true);
    };
    // Synchronous duplicates share the attempt. A refusal before dispatch or
    // a definitive rejection from native creation can release it safely.
    const settle = result => {
      if (result?.status === 'failed' && !result.conversationId && !selected.thread) release();
    };
    const submission = Promise.resolve().then(() => start(routed, {...options,
      onSettled: async result => {
        settle(result);
        await options.onSettled?.(result);
      },
      afterConversationCreated:async thread => {
        if (typeof thread !== 'string' || !/^[a-zA-Z0-9_-]{1,128}$/.test(thread)) throw Error('Created thread identity unavailable');
        selected.thread = thread;
        await new Promise((resolve,reject) => {
          selected.resolve=resolve; selected.reject=reject;
          selected.timeout=setTimeout(() => {selected.reject=null;reject(Error('Bridge route setup timed out; the created chat is retained without replay'));},30000);
          signal(true);
        });
        await options.afterConversationCreated?.(thread);
      }
    }, () => { dispatched = true; })).then(result => {
      settle(result);
      return result;
    }, error => {
      if (!dispatched) release();
      throw error;
    });
    selected.submitPromise = submission;
    return submission;
  }
  const switchRpcCalls = new WeakMap();
  function wrapRpc(rpc) {
    if (wrappedRpcs.has(rpc)) return wrappedRpcs.get(rpc);
    // RpcPromise properties are immutable dynamic stubs. A separate facade
    // intercepts native creation without mutating or disposing the stub.
    const facade = new Proxy(Object.create(null), {get(_target,key) {
      const method = Reflect.get(rpc,key,rpc);
      if (key === 'startConversation') return (params,options) => routedStart(method,rpc,'local',params,options,true);
      if (key === 'sendRequest') return (name,params,options) => {
        const switching = [...switchAttempts.values()].find(e=>e.holdsThread && e.params.threadId === params?.threadId);
        if (name === 'thread/resume' && switching && !params?.modelProvider)
          return Promise.reject(Error('Provider switch owns this chat resume; no request was sent'));
        return providerAdmission
          ? providerAdmission.protocol(name,params,options,(next,admitted)=>Reflect.apply(method,rpc,[name,admitted,next]))
          : Reflect.apply(method,rpc,[name,params,options]);
      };
      if(providerAdmission && ['startTurn','startTurnWithOutcome','startEmptyTurn','steerTurn','sendFollowUpMessage','editLastUserTurn','compactThread','resumeThread','resumeConversation','forkConversationFromLatest','forkConversationFromTurn','prepareThreadStart'].includes(key)) {
        return (...args)=>{
          const first=args[0];
          const fork=key==='forkConversationFromLatest'||key==='forkConversationFromTurn';
          const fresh=key==='prepareThreadStart';
          const thread=typeof first==='string'?first:first?.threadId??first?.conversationId??first?.sourceConversationId;
          if(!fresh && typeof thread!=='string')throw Error('Native operation has no exact chat identity');
          const switching = [...switchAttempts.values()].find(e=>e.holdsThread && e.params.threadId === thread);
          // Native React eagerly opens a selected chat after it observes
          // needs_resume. That reconnect can subscribe before our provider
          // override, making the engine intentionally ignore the override.
          const permit = first && typeof first === 'object' && switchRpcCalls.get(first);
          const switchOperation = permit?.method === key ? permit.operation : undefined;
          if (switchOperation) switchRpcCalls.delete(first);
          if (switching && key === 'resumeConversation' && !switchOperation)
            return Promise.resolve({status:'not-ready',reason:'canceled'});
          if (switching && !key.startsWith('resume'))
            return Promise.reject(Error('Provider switch is still being checked; no coding turn was sent'));
          const params={...(fresh?{}:{threadId:thread}),modelProvider:first?.modelProvider??first?.config?.model_provider,cwd:first?.cwd,config:first?.config};
          return providerAdmission.operation(fresh?'thread/start':fork?'thread/fork':key.startsWith('resume')?'thread/resume':'turn/start',params,(_confirm,admitted,deferTools)=>{
            if (!deferTools) return Reflect.apply(method,rpc,args);
            if (key === 'resumeThread' && first && typeof first === 'object')
              return Reflect.apply(method,rpc,[{...first,config:admitted.config},...args.slice(1)]);
            if (key === 'resumeConversation' && typeof args[1]?.readResumeInputs === 'function') {
              const options=args[1];
              const readResumeInputs=async (...input)=>{
                const settings=await Reflect.apply(options.readResumeInputs,options,input);
                if (!settings || 'status' in settings) return settings;
                const overrides={...settings.defaultFeatureOverrides};
                for (const [name, value] of Object.entries(deferTools)) {
                  delete overrides[`features.${name}`];
                  overrides[name]=value;
                }
                return {...settings,defaultFeatureOverrides:overrides};
              };
              return Reflect.apply(method,rpc,[first,{...options,readResumeInputs},...args.slice(2)]);
            }
            return Reflect.apply(method,rpc,args);
          },switchOperation);
        };
      }
      if (key === 'dup') return (...args) => wrapRpc(Reflect.apply(method,rpc,args));
      return typeof method === 'function' ? (...args) => Reflect.apply(method,rpc,args) : method;
    }});
    wrappedRpcs.set(rpc,facade);
    rpcFacades.add(facade);
    return facade;
  }
  function installSubmitInterceptor(scope) {
    const service = shared.hostServiceAtom && scope.get(shared.hostServiceAtom);
    if (service) {
      const descriptor=Object.getOwnPropertyDescriptor(service,'forHost');
      if (!descriptor || typeof descriptor.value !== 'function' || !descriptor.configurable)
        throw Error('Native creation service cannot be intercepted safely');
      const installed=wrappedServices.get(service);
      if (installed && descriptor.value === installed.wrapped) return;
      const original=descriptor.value;
      const wrapped=function(host,...args) {
        const rpc=Reflect.apply(original,this,[host,...args]);
        return host === 'local' ? wrapRpc(rpc) : rpc;
      };
      Object.defineProperty(service,'forHost',{...descriptor,value:wrapped});
      if (service.forHost !== wrapped) throw Error('Native creation interception unacknowledged');
      wrappedServices.set(service,{descriptor,wrapped});
      if (!rpcFacades.has(shared.rpcGetter(scope,'local')))
        throw Error('Selected native creation service unavailable; Shtabium was not armed');
      return;
    }
    // A configurable native getter is another behavioral interception boundary.
    const rpc=shared.rpcGetter(scope,'local');
    let target=rpc, descriptor;
    while(target && !descriptor) {
      descriptor=Object.getOwnPropertyDescriptor(target,'startConversation');
      if (!descriptor) target=Object.getPrototypeOf(target);
    }
    if (!descriptor || !descriptor.configurable || typeof rpc.startConversation !== 'function')
      throw Error('Native creation service unavailable; Shtabium was not armed');
    if (wrappedClients.has(target)) return;
    const wrapped=function(params,options) {
      const original=descriptor.get ? descriptor.get.call(this) : descriptor.value;
      const host=typeof this.getHostId === 'function' ? this.getHostId() : 'local';
      return routedStart(original,this,host,params,options);
    };
    Object.defineProperty(target,'startConversation',{configurable:true,enumerable:descriptor.enumerable,writable:true,value:wrapped});
    if (rpc.startConversation !== wrapped) throw Error('Native creation interception unacknowledged');
    wrappedClients.set(target,{descriptor,wrapped,method:'startConversation'});
  }
  function responseIdentity(local) {
    const id = local?.latestTurnStartMessageId ?? local?.turns?.at?.(-1)?.id;
    return typeof id === 'string' && id.length > 0 && id.length <= 256 ? id : undefined;
  }
  function switchAvailability(thread, local) {
    const active = thread?.status?.type === 'active';
    const localStatus = local?.threadRuntimeStatus?.type;
    return {
      ready: ['idle', 'notLoaded'].includes(thread?.status?.type) && (!localStatus || localStatus === 'idle'),
      active,
      response: active && localStatus === 'active' ? responseIdentity(local) : undefined
    };
  }
  const owner = globalScope(); let sequence = 0, timer, alive = true, previous;
  // Desktop moved some installations from Jotai stores to a signal graph.
  // Routing uses the scope API on both. Never install a Jotai reader into
  // a signal graph or change the native graph's subscription controls.
  const signalGraph = !owner.node?.store && typeof owner.node?.graph?.get === 'function';
  const signal = (immediate=false) => {
    clearTimeout(timer);
    const dispatch=()=>{if(alive)window.postMessage({type:'shtabium-bridge-navigation',sequence:++sequence},location.origin);};
    if(immediate)dispatch();else timer=setTimeout(dispatch,80);
  };
  let lastIdentity;
  const identity = () => {
    const path = globalScope().get(shared.routeAtom)?.pathname;
    const draft = draftAt(path);
    const id = draft?.clientThreadId ?? threadAt(path);
    return id ? `${path}:${id}` : path;
  };
  const observeIdentity = () => {
    try {
      const next = identity();
      syncRoute();
      if (lastIdentity !== undefined && next !== lastIdentity) {
        const selected = threadAt(globalScope().get(shared.routeAtom)?.pathname);
        for (const [operation,reservation] of contextReservations) if (reservation.thread !== selected) void releaseContextReservation(operation);
        signal();
      }
      if (lastIdentity !== next) syncProviderFocus();
      lastIdentity = next;
    } catch { /* Native navigation may temporarily have no composer. */ }
  };
  observeIdentity();
  let identityTimer;
  // The route store already reports navigation. Observe composer replacement
  // and its controls without walking the React tree for streamed transcript DOM.
  const composerSelector = '[data-composer-layout],[data-codex-composer]';
  const observer = new MutationObserver(records => {
    if (records.some(record=>record.attributeName === 'data-shtabium-routing-scope')) {
      for (const wait of waitingSends.values()) {
        if (!wait.dispatching && wait.scope !== document.documentElement.dataset.shtabiumRoutingScope)
          wait.reject(Error('The routing account changed; no message was sent.'));
      }
      syncRoute();
    }
    const relevant = records.filter(({target,type,addedNodes,removedNodes}) => {
      if (type === 'attributes') return !!target.closest(composerSelector);
      return [...addedNodes,...removedNodes].some(node => node.nodeType === 1 &&
        (target.closest(composerSelector) || node.matches(composerSelector) || node.querySelector(composerSelector)));
    });
    if (!relevant.length) return;
    invalidateFiberIndex();
    // This runs in the mutation microtask, before the new composer can paint.
    // The debounced host notification is not the visual route boundary.
    syncRoute();
    let recovered = false;
    for (const record of relevant) {
      if (recovered) break;
      if (record.type === 'attributes') {
        const disabled = record.target.matches?.('button:disabled,[aria-disabled="true"]');
        if (!disabled || (record.attributeName === 'disabled' ? record.oldValue === null : record.oldValue !== 'true'))
          quotaRecoveredControls.delete(record.target);
        if (disabled) recovered = recoverExternalQuota(record.target, true) === true;
      }
      // React can replace the whole control with an already-disabled element;
      // no disabled-attribute mutation is emitted for that insertion.
      if (!recovered && record.type === 'childList') {
        for (const node of record.addedNodes) {
          const controls = node.querySelectorAll?.('button:disabled,[aria-disabled="true"]') || [];
          const candidates = node.matches?.('button:disabled,[aria-disabled="true"]') ? [node, ...controls] : controls;
          if ([...candidates].some(control => recoverExternalQuota(control, true))) { recovered = true; break; }
        }
      }
    }
    if (identityTimer) return;
    identityTimer = setTimeout(() => { identityTimer = undefined; if (alive) observeIdentity(); }, 80);
  });
  observer.observe(document.documentElement,{attributes:true,attributeFilter:['data-shtabium-routing-scope']});
  observer.observe(document.getElementById('root'), {childList: true, subtree: true,
    attributes: true, attributeOldValue: true, attributeFilter: ['disabled','aria-disabled']});
  let previousQuota;
  const unwatch = owner.watch(({get}) => {
    invalidateFiberIndex();
    const route = get(shared.routeAtom);
    const quota = signalGraph || atomGraphs ? undefined : get(nativeQuota);
    const signature = route?.pathname;
    syncRoute(signature);
    if (!signalGraph && !atomGraphs && quota !== previousQuota) {
      previousQuota = quota;
      refreshQuota();
    }
    if (previous !== undefined && signature !== previous) signal();
    if(previous!==signature)syncProviderFocus();
    previous = signature;
  });
  const disposeRuntime = () => {
      if (!alive) return;
      disposalRequested = true;
      for (const wait of waitingSends.values()) {
        if (!wait.dispatching) wait.reject(Error('Bridge detached before sending.'));
      }
      // A switch keeps its renderer admission, RPC wrappers and original
      // receipt until rollback or helper-confirmed commit releases the guard.
      // Reattachment can reuse the same runtime and reconcile that operation.
      if ([...switchAttempts.values()].some(entry => entry.holdsThread)) return;
      alive = false; clearTimeout(timer); clearTimeout(identityTimer); observer.disconnect(); unwatch(); prepared.clear(); armAttempts.clear();
      metadataRouting?.dispose();
      window.removeEventListener('message',freshRouteFailed);
      for (const operation of contextReservations.keys()) void releaseContextReservation(operation);
      providerAdmission?.dispose();
      document.removeEventListener('pointerdown',recoverQuotaOnInput,true);
      document.removeEventListener('keydown',recoverQuotaOnInput,true);
      if (armed) { clearTimeout(armed.timeout); armed.reject?.(Error("Bridge detached before route setup; no turn replayed")); armed=null; }
      for (const [target,{descriptor,wrapped,method}] of wrappedClients) {
        if (Object.getOwnPropertyDescriptor(target,method)?.value === wrapped)
          Object.defineProperty(target,method,descriptor);
      }wrappedClients.clear();
      for (const [service,{descriptor,wrapped}] of wrappedServices) {
        if (Object.getOwnPropertyDescriptor(service,'forHost')?.value === wrapped) Object.defineProperty(service,'forHost',descriptor);
      }wrappedServices.clear();
      if (primary.quotaAtom.resolve === adaptedResolve) { primary.quotaAtom.resolve = quotaResolve; primary.quotaAtom.scope = nativeQuota.scope; }
      activeQuota = undefined;
      for (const [atom, {descriptor, read, stores}] of quotaReaders) {
        if (atom.read !== read) continue;
        Object.defineProperty(atom, 'read', descriptor);
        // Retain the dependency for one update so mounted subscribers in
        // each root see the original native value again.
        for (const [store, blocks] of stores) {
          try { bindAtomRevision(store, atom, routeRevision, blocks); }
          catch { /* A retired store cannot prevent restoring the other roots. */ }
        }
      }
      notifyQuotaReaders();
      quotaReaders.clear();
      quotaStores.clear();
      if (!signalGraph && !atomGraphs) {
        owner.node.store.set(routeRevision, owner.node.store.get(routeRevision) + 1);
        refreshQuotaSubscribers();
      }
       delete document.documentElement.dataset.shtabiumRoute;
       delete document.documentElement.dataset.shtabiumRouteIntent;
       delete globalThis.__shtabiumRouteModuleCache;
      delete globalThis.__shtabiumNativeRoute; };
  try {
    if(!shared.requestClient)throw Error('Native provider admission capability unavailable');
    if (shared.requestClient) {
      providerAdmission = globalThis.__shtabiumInstallProviderAdmission(shared.requestClient,async()=>{
        const scope=globalScope(), path=scope.get(shared.routeAtom)?.pathname;
        const thread = threadAt(path);
        const draft = draftAt(path);
        if (armed && (onCreationRoute(path, armed) ||
            draft?.clientThreadId === armed.state.composerId)) return {provider:armed.provider};
        if(!thread)return {provider:null};
        const reply=await shared.rpcGetter(scope,'local').sendRequest('thread/read',{threadId:thread,includeTurns:false});
        if(scope.get(shared.routeAtom)?.pathname!==path)return null;
        if(reply.thread?.id!==thread || typeof reply.thread.modelProvider!=='string')throw Error('Focused chat provider unavailable');
        return {threadId:thread,provider:knownProviders.get(thread)??reply.thread.modelProvider,cwd:reply.thread.cwd};
      });
    }
    if (shared.metadataServices && typeof globalThis.__shtabiumInstallMetadataRouting === 'function') {
      const rpc = () => shared.rpcGetter(globalScope(),'local');
      const readSource = async (threadId,request) => {
        if (!threadId) {
          const creation = armed?.thread ? armed : completed;
          if (!creation?.thread) return null;
          const path = globalScope().get(shared.routeAtom)?.pathname;
          if (!onCreationRoute(path, creation)) return null;
          threadId=creation.thread;
        }
        const reply=await rpc().sendRequest('thread/read',{threadId,includeTurns:false});
        if(reply.thread?.id!==threadId || typeof reply.thread.modelProvider!=='string')return null;
        if(request.cwd && reply.thread.cwd && request.cwd.toLowerCase().replaceAll('\\','/')!==reply.thread.cwd.toLowerCase().replaceAll('\\','/'))return null;
        const model=(await rpc().getConversation(threadId))?.latestModel;
        if(typeof model!=='string'||!validExternalModel(model))return null;
        return {threadId,provider:reply.thread.modelProvider,cwd:reply.thread.cwd,model,external:/^shtabium_bridge_thread_[a-f0-9]{64}$/.test(reply.thread.modelProvider)};
      };
      metadataRouting=globalThis.__shtabiumInstallMetadataRouting(shared.metadataServices,{
        source:readSource,
        native:(request,execute)=>providerAdmission.operation('thread/start',{modelProvider:null,cwd:request.cwd??null},execute),
        external:async(source,execute)=>{
          const current=await readSource(source.threadId,{cwd:source.cwd});
          if(!current?.external || current.provider!==source.provider || current.model!==source.model)throw Error('Metadata source changed; no paid fallback was sent');
          return providerAdmission.operation('turn/start',{threadId:source.threadId,modelProvider:source.provider,cwd:source.cwd},execute);
        },
        context:async source=>{
          const reply=await rpc().sendRequest('thread/read',{threadId:source.threadId,includeTurns:true});
          if(reply.thread?.id!==source.threadId)throw Error('Metadata context changed');
          const messages=[];
          for(const turn of reply.thread.turns??[])for(const item of turn.items??[]) {
            if(item.type==='agentMessage' && typeof item.text==='string')messages.push(item.text.slice(0,2000));
            if(item.type==='userMessage')for(const part of item.content??[])if(part.type==='text'&&typeof part.text==='string')messages.push(part.text.slice(0,2000));
          }
          return messages.slice(-4).join('\n\n').slice(0,8000);
        },
        failure:()=>{if(metadataRouting)metadataRouting.lastFailure='metadata_unavailable';}
      });
    }
    if (String(providerAdmission?.engineVersion).includes('0.166.0-alpha.6') && !metadataRouting?.available)
      throw Error('Native metadata routing is unavailable; external mutations are disabled');
    installSubmitInterceptor(composer().scope);
    if (!signalGraph && atomGraphs) {
      quotaInstalled = true;
      refreshQuota();
    } else if (!signalGraph) {
      primary.quotaAtom.resolve = adaptedResolve;
      document.addEventListener('pointerdown',recoverQuotaOnInput,true);
      document.addEventListener('keydown',recoverQuotaOnInput,true);
    }
  } catch (error) { disposeRuntime(); throw error; }
  globalThis.__shtabiumNativeRoute = {
    performanceDiagnostics() {
      return {fiberScans, quotaStores:quotaStores.size, quotaReaders:quotaReaders.size,
        switchReceipts:switchAttempts.size, nativeReturnReceipts:nativeReturns.size,
        knownProviders:knownProviders.size, knownParents:knownParents.size,
        wrappedClients:wrappedClients.size, wrappedServices:wrappedServices.size};
    },
    async capabilities() {
      let composerReady = false;
      try { composerReady = !!composer()?.scope; } catch { /* The composer may be between trees. */ }
      const hostRpc = typeof shared.rpcGetter === 'function';
      const routeStore = (signalGraph || !!globalScope()?.node?.store) && typeof globalScope()?.get === 'function';
      return {
        schema: 1,
        renderer_generation: globalThis.__shtabiumRendererGeneration || null,
        engine_version: providerAdmission?.engineVersion ?? null,
        metadata_routing: {available:metadataRouting?.available===true,last_failure:metadataRouting?.lastFailure??null,native_attempts:metadataRouting?.nativeAttempts??0,native_refusals:metadataRouting?.nativeRefusals??0,external_fallbacks:metadataRouting?.externalFallbacks??0,last_outcome:metadataRouting?.lastOutcome??null},
        provider_admission: providerAdmission ? {available:true,error:providerAdmission.lastError??null,last_admission_ms:providerAdmission.lastAdmissionMs??null} : {available:false},
        route: {state: 'discovered'},
        capabilities: {
          read_route: routeStore,
          read_native_model: hostRpc,
          read_thread_metadata: hostRpc,
          find_visible_composer: composerReady,
          prepare_fresh_composer: composerReady && typeof this.prepare === 'function',
          arm_fresh_composer: composerReady && typeof this.arm === 'function',
          intercept_native_creation: wrappedClients.size > 0 || wrappedServices.size > 0,
          disarm_fresh_composer: typeof this.disarm === 'function',
          fork_saved_conversation: hostRpc,
          navigate_saved_conversation: !!shared.messages && typeof this.navigate === 'function',
          restore_native_controls: ownsQuotaReader(),
          reconcile_creation: typeof this.armedStatus === 'function' && typeof this.created === 'function',
          protocol_thread_operations: false
        },
        capability_reasons: {
          read_route: routeStore ? null : 'router store unavailable',
          read_native_model: hostRpc ? null : 'host RPC unavailable',
          read_thread_metadata: hostRpc ? null : 'host RPC unavailable',
          find_visible_composer: composerReady ? null : 'visible composer unavailable',
          prepare_fresh_composer: composerReady ? null : 'visible composer unavailable',
          arm_fresh_composer: composerReady ? null : 'visible composer unavailable',
          intercept_native_creation: wrappedClients.size || wrappedServices.size ? null : 'creation boundary not intercepted',
          disarm_fresh_composer: null,
          fork_saved_conversation: hostRpc ? null : 'host RPC unavailable',
          navigate_saved_conversation: shared.messages ? null : 'native navigation dispatcher unavailable',
          restore_native_controls: ownsQuotaReader() ? null : 'quota owner changed',
          reconcile_creation: null,
          protocol_thread_operations: 'no attachable app-server protocol observed'
        }
      };
    },
    quotaDiagnostics() {
      try {
        const path = globalScope().get(shared.routeAtom)?.pathname;
        const current = composer(), value = current.scope.value;
        const local = scopeEntries().find(entry => entry.scope === shared.localScopeAtom)?.value;
        const thread = threadAt(path);
        const quota = current.scope.get(primary.quotaAtom);
        return {
          available: true,
          route_kind: freshPath(path) ? 'fresh' : path?.startsWith('/dots/') ? 'dots' : path?.startsWith('/local/') ? 'local' : 'other',
          composer_route_matches: value.pathname === path,
          composer_is_local: localScopeValue(value),
          external_for_composer: value.pathname === path && localScopeValue(value) && externalFor(value),
          local_scope_has_route: typeof local?.pathname === 'string',
          local_scope_route_matches: typeof local?.pathname === 'string' && local.pathname === path,
          confirmed_external_thread: !!thread && knownProviders.get(thread)?.startsWith('shtabium_bridge_thread_') === true,
          quota_selector_installed: !signalGraph && ownsQuotaReader(),
          effective_quota_block: typeof quota === 'boolean' ? quota : null
        };
      } catch {
        return {available: false};
      }
    },
    async metadata() {
      const scope = globalScope(), path = scope.get(shared.routeAtom)?.pathname;
      const thread = threadAt(path);
      const draft = draftAt(path);
      const receipt = completed;
      if (receipt && (completedHandoff(path, receipt) ||
          draft && completedComposer(draft.clientThreadId))) {
        const createdThread = receipt.thread, draftId = draft?.clientThreadId;
        const usage = await usageAt(shared.rpcGetter(scope, 'local'), createdThread);
        if (globalScope().get(shared.routeAtom)?.pathname !== path || completed !== receipt ||
            (draftId && composer().scope.value.clientThreadId !== draftId)) throw Error('Selected chat changed');
        const number = v => Number.isSafeInteger(v) && v >= 0 ? v : null;
        return {thread_id:createdThread, composer_id:null, provider:knownProviders.get(createdThread),
          context_tokens:number(usage?.last?.totalTokens), context_limit:number(usage?.modelContextWindow), parent:null};
      }
      const handoff = armed && isComposerPath(path, armed.state.composerId);
      if (draft || handoff) {
        return {thread_id: null, composer_id: handoff ? armed.state.composerId : draft.clientThreadId,
          provider: 'openai', context_tokens: null, context_limit: null, parent: null};
      }
      if (!thread) throw Error('Select a local chat');
      const rpc = shared.rpcGetter(scope, 'local');
      let provider = knownProviders.get(thread);
      let parent = knownParents.get(thread) ?? null;
      if (!provider) {
        const info = await rpc.sendRequest('thread/read', {threadId: thread, includeTurns: false});
        if (info?.thread?.id !== thread || typeof info.thread.modelProvider !== 'string') throw Error('Provider unavailable');
        provider = info.thread.modelProvider;
        parent = info.thread.forkedFromId ?? parent;
        rememberMetadata(knownParents, thread, parent);
        publishProvider(thread, provider);
      }
      const usage = await usageAt(rpc, thread);
      const currentPath = globalScope().get(shared.routeAtom)?.pathname;
      if (threadAt(currentPath) !== thread) throw Error('Selected chat changed');
      syncRoute(currentPath);
      const number = v => Number.isSafeInteger(v) && v >= 0 ? v : null;
      return {thread_id: thread, composer_id: null, provider,
        context_tokens: number(usage?.last?.totalTokens), context_limit: number(usage?.modelContextWindow),
        parent};
    },
    async navigate(thread) {
      if (!/^[a-zA-Z0-9_-]+$/.test(thread)) throw Error('Invalid destination');
      // A persisted fork already owns its native composer identity. The native
      // creation mapping is for resolving a provisional draft after first Send;
      // applying it here aliases the source's composer/history to the child.
      // Native navigation owns loading/resume too: thread/read rejects unloaded
      // persisted chats, so it cannot be a prerequisite for opening them.
      if (!shared.messages) throw Error('Native navigation dispatcher unavailable');
      // Repair only the malformed saved→saved alias made by older Bridge
      // builds. Native first-Send aliases use opaque client IDs and stay intact.
      const malformed = scopeEntries().some(({entry}) => entry.scope === shared.localScopeAtom &&
        entry.value?.routeConversationId === thread && entry.value.clientThreadId?.startsWith('local:') &&
        entry.value.clientThreadId !== `local:${thread}`);
      if (malformed && shared.mapIdentity)
        shared.mapIdentity(globalScope(),{clientThreadId:`local:${thread}`,conversationId:thread,hostId:'local'});
      const path = globalScope().get(shared.routeAtom)?.pathname;
      const destination = path?.startsWith('/dots/') ? `/dots/thread/${thread}` : `/local/${thread}`;
      shared.messages.dispatchHostMessage({type:'navigate-to-route',path:destination,
        threadSelection:{kind:'local',conversationId:thread,hostId:'local'}});
      return true;
    },
    async archiveSource(thread) {
      const rpc = shared.rpcGetter(globalScope(), 'local');
      await rpc.archiveConversation(thread, {cleanupWorktree:false, useAppServerPins:false, silent:true});
      return {thread:{id:thread}};
    },
    async deleteSource(thread) {
      const rpc = shared.rpcGetter(globalScope(), 'local');
      // Match Desktop's archived-chat lifecycle, including native state/cache
      // cleanup. Never delete the project's worktree as part of chat cleanup.
      await this.archiveSource(thread);
      let deleted;
      try { deleted = await rpc.deleteArchivedConversation(thread); }
      catch (error) {
        // A definite dependency rejection left the original intact. Undo our
        // archive so failed deletion does not unexpectedly hide that original.
        // Never undo/repeat an uncertain deletion delivery.
        if (/forked history still references/i.test(String(error?.message??''))) {
          try { await rpc.unarchiveConversation(thread,{useAppServerPins:false,restorePin:false}); }
          catch { /* Preserve the original native rejection for reconciliation. */ }
        }
        throw error;
      }
      if (!Array.isArray(deleted) || !deleted.includes(thread))
        throw Error('Native deletion was not acknowledged');
      return {thread:{id:thread}};
    },
    async requestStopForFork(thread, operation, response) {
      if (!response || threadAt(globalScope().get(shared.routeAtom)?.pathname) !== thread) return false;
      const stops = this.forkStops ??= new Set();
      if (stops.has(operation)) return true;
      const rpc = shared.rpcGetter(globalScope(), 'local');
      const current = await rpc.getConversation(thread);
      if (threadAt(globalScope().get(shared.routeAtom)?.pathname) !== thread ||
          current?.threadRuntimeStatus?.type !== 'active' || responseIdentity(current) !== response ||
          typeof rpc.interruptConversation !== 'function') return false;
      if (stops.has(operation)) return true;
      stops.add(operation);
      // Dispatch once. Native Stop can remain unacknowledged. Never retry it
      // during fork reconciliation, which may run after a new turn starts.
      try { Promise.resolve(rpc.interruptConversation(thread, 'user-stop')).catch(() => {}); }
      catch { return false; }
      return true;
    },
    switchAdmissionBlocked() {
      return providerAdmission?.hasUnconfirmedRequest?.() === true;
    },
    async switchAvailability(thread) {
      const unavailable = {ready:false, active:false};
      if (!providerAdmission || await providerAdmission.switchBlocked(thread)) return unavailable;
      const rpc = shared.rpcGetter(globalScope(), 'local');
      const [native, local] = await Promise.all([
        rpc.sendRequest('thread/read', {threadId:thread,includeTurns:false}),
        rpc.getConversation(thread)
      ]);
      if (native?.thread?.id !== thread || threadAt(globalScope().get(shared.routeAtom)?.pathname) !== thread)
        return unavailable;
      return switchAvailability(native.thread, local);
    },
    async reserveContext(thread, operation) {
      if (!providerAdmission || contextReservations.has(operation)) return false;
      let accepting = true, timer;
      // Both the global admission lock and its read-only observations must
      // settle before the surrounding CDP deadline. A late acquisition must
      // never leave a reservation behind for a rejected helper operation.
      const deadline = new Promise(resolve => {
        timer = setTimeout(() => { accepting = false; resolve(null); }, 8000);
      });
      try {
        const rpc = shared.rpcGetter(globalScope(), 'local');
        const acquisition = providerAdmission.reserveSwitch(thread, operation, async () => {
          if (!accepting || threadAt(globalScope().get(shared.routeAtom)?.pathname) !== thread) return false;
          const observed = await Promise.race([
            Promise.all([rpc.sendRequest('thread/read', {threadId:thread,includeTurns:false}), rpc.getConversation(thread)]),
            deadline
          ]);
          if (!accepting || !observed) return false;
          const [native, local] = observed;
          return native?.thread?.id === thread && threadAt(globalScope().get(shared.routeAtom)?.pathname) === thread && switchAvailability(native.thread,local).ready;
        }).then(async release => {
          if (!accepting || !alive || disposalRequested) { await release(); return null; }
          return release;
        }, () => null);
        const release = await Promise.race([acquisition, deadline]);
        if (!release) return false;
        if (!alive || disposalRequested) { await release(); return false; }
        const expiry = setTimeout(()=>void releaseContextReservation(operation),130000);
        contextReservations.set(operation,{thread, release, timer:expiry});
        return true;
      } catch { return false; }
      finally { accepting = false; clearTimeout(timer); }
    },
    async releaseContext(operation) { await releaseContextReservation(operation); return true; },
    async portableHistory(thread, reviewCurrent = false, allowActive = false) {
      const rpc = shared.rpcGetter(globalScope(), 'local');
      const cursors = new Set(), ids = new Set(), turns = [];
      let cursor = null, compacted = false, size = 0, omitted = false;
      do {
        if (threadAt(globalScope().get(shared.routeAtom)?.pathname) !== thread ||
            cursors.has(cursor) || cursors.size >= 256) throw Error('Cannot verify history');
        cursors.add(cursor);
        const page = await rpc.sendRequest('thread/turns/list', {
          threadId:thread, cursor, limit:100, itemsView:'full', sortDirection:'asc'
        });
        if (!Array.isArray(page?.data)) throw Error('History unavailable');
        for (const turn of page.data) {
          if ((!allowActive && turn.status === 'inProgress') || !turn.id || ids.has(turn.id) || !Array.isArray(turn.items) ||
              turn.itemsView && turn.itemsView !== 'full') throw Error('Incomplete history');
          ids.add(turn.id);
          if (turn.status === "inProgress") {
            omitted = true;
            if (turn.items.some(item => ["contextCompaction", "compaction", "context_compaction", "compaction_summary"].includes(item.type))) compacted = true;
            continue;
          }
          const items = [];
          for (const item of turn.items) {
            if (['contextCompaction','compaction','context_compaction','compaction_summary'].includes(item.type)) compacted=true;
            // Do not export private fields, binary attachments or tool arguments.
            if (item.type === 'userMessage') items.push({type:item.type,content:(item.content??[])
              .filter(c=>c.type==='text').map(c=>({type:'text',text:String(c.text).slice(0,4000)}))});
            else if (item.type === 'agentMessage') items.push({type:item.type,text:String(item.text??'').slice(0,4000)});
          }
          const row = {id:turn.id,status:turn.status,items};
          const length = JSON.stringify(row).length;
          if(length>100000){omitted=true; continue;}
          turns.push(row); size+=length;
          while(size>200000 || turns.length>128){// Preserve the opening request alongside the latest turns.
            const index=turns.length>1 ? 1 : 0;
            size-=JSON.stringify(turns.splice(index,1)[0]).length; omitted=true;}
        }
        cursor = page.nextCursor ?? null;
      } while(cursor !== null);
      if (threadAt(globalScope().get(shared.routeAtom)?.pathname) !== thread) throw Error('Selection changed');
      return compacted || reviewCurrent ? {thread:{id:thread,turns},omitted} : null;
    },
    async switchThread(operation, params) {
      const attempts = switchAttempts;
      const prior = attempts.get(operation);
      const identity = JSON.stringify(params);
      if (prior) {
        if (prior.identity !== identity) throw Error('Switch operation identity changed');
        if (prior.reconcileVersion === 7 || prior.task || prior.reconciling ||
            !['uncertain', 'blocked_permissions'].includes(prior.state)) return this.switchThreadStatus(operation);
      }
      if (!prior && attempts.size >= 1024) {
        return {state:'refused', phase:'settled', capacityReached:true};
      }
      if (!prior && attempts.size >= 128 && [...attempts.values()].filter(entry =>
          entry.holdsThread || !['committed','refused'].includes(entry.state)).length >= 128) {
        attempts.set(operation,{identity,state:'refused',phase:'settled',capacityReached:true});
        return this.switchThreadStatus(operation);
      }
      const rpc = shared.rpcGetter(globalScope(), 'local');
      // Direct renderer queues cannot correlate the RPC generated asynchronously
      // by resumeConversation with its originating call. Keep the existing chat
      // intact and offer the native fork on those builds.
      if (!rpcFacades.has(rpc)) {
        if (prior) return {state:'uncertain', reason:'The original switch requires a request-scoped resume boundary.'};
        attempts.set(operation,{identity,state:'refused',phase:'settled',reason:'This Codex build cannot safely switch the saved chat in place.'});
        return this.switchThreadStatus(operation);
      }
      const entry = prior ?? {identity, params, state:'pending', phase:'checking_idle'};
      entry.reconcileVersion = 7;
      attempts.set(operation, entry);
      const switchResume = (method, request) => {
        switchRpcCalls.set(request,{operation,method});
        try { return rpc[method](request); }
        finally { switchRpcCalls.delete(request); }
      };
      // Only observations have a deadline. An interrupted mutation may still
      // complete; its original receipt remains the authority.
      const observe = async read => {
        let timer;
        try {
          const deadline = new Promise((_, reject) => {
            timer = setTimeout(() => reject(Object.assign(
              Error('Codex did not answer the chat status check.'), {readTimedOut:true})), 5000);
          });
          return await Promise.race([read(), deadline]);
        } finally { clearTimeout(timer); }
      };
      const readThread = () => observe(() =>
        rpc.sendRequest('thread/read', {threadId:params.threadId,includeTurns:false}));
      const readConversation = () => observe(() => rpc.getConversation(params.threadId));
      const settings = result => {
        if (result?.thread?.id !== params.threadId || !result.cwd || !result.model ||
            !result.modelProvider || result.approvalPolicy == null || !result.sandbox?.type)
          throw Error('Incomplete effective thread settings');
        return {thread:{id:result.thread.id,projectId:result.thread.projectId ?? null,
          forkedFromId:result.thread.forkedFromId ?? null,parentThreadId:result.thread.parentThreadId ?? null},
          cwd:result.cwd, model:result.model,
          modelProvider:result.modelProvider, approvalPolicy:result.approvalPolicy, sandbox:result.sandbox,
          approvalsReviewer:result.approvalsReviewer ?? null,
          activePermissionProfile:result.activePermissionProfile ?? null,
          runtimeWorkspaceRoots:result.runtimeWorkspaceRoots ?? null};
      };
      // A status read must never resume/reconfigure the engine. Read the native
      // metadata and Desktop's acknowledged settings instead.
      const readSettings = async () => {
        const reply = await readThread();
        const local = await readConversation();
        const latest = local?.latestThreadSettings;
        if (!latest) throw Error('Native thread settings are not ready');
        // latestThreadSettings is acknowledged for the next turn; currentPermissions
        // can still describe the preceding turn after a permission update.
        const permissions = {...local.currentPermissions,...latest};
        return {thread:{id:reply.thread?.id,projectId:reply.thread?.projectId,
          forkedFromId:reply.thread?.forkedFromId,parentThreadId:reply.thread?.parentThreadId},cwd:latest.cwd ?? reply.thread?.cwd,
          // Desktop can omit provider identity from its next-turn settings.
          // Read it from the same thread, including after hydration.
          model:latest.model ?? local.latestModel,
          modelProvider:latest.modelProvider ?? reply.thread?.modelProvider,
          approvalPolicy:permissions.approvalPolicy,sandbox:permissions.sandboxPolicy,
          approvalsReviewer:permissions.approvalsReviewer,
          activePermissionProfile:permissions.activePermissionProfile,
          runtimeWorkspaceRoots:permissions.runtimeWorkspaceRoots ?? null};
      };
      const hydrate = async effective => {
        if (entry.hydratedSettings?.modelProvider === effective.modelProvider &&
            entry.hydratedSettings.model === effective.model &&
            (await readConversation())?.resumeState === 'resumed') return {status:'ready'};
        entry.hydrating = true;
        providerAdmission?.rememberThread(params.threadId,effective.modelProvider,effective.cwd);
        try {
          const request = {conversationId:params.threadId,
            intent:'open',preserveServerConfiguration:true,
            workspaceRoots:effective.runtimeWorkspaceRoots ?? [effective.cwd]};
          const result = await switchResume('resumeConversation',request);
          entry.hydratedSettings = result?.status === 'ready' ? effective : null;
          return result;
        }
        finally { entry.hydrating = false; }
      };
      const stable = value => JSON.stringify(value, function(_key, item) {
        return item && typeof item === 'object' && !Array.isArray(item)
          ? Object.fromEntries(Object.keys(item).sort().map(key=>[key,item[key]])) : item;
      });
      const policyEqual = (a,b) => ['cwd','approvalPolicy','sandbox','approvalsReviewer','activePermissionProfile']
        .every(key=>stable(a[key]) === stable(b[key])) && stable(a.thread) === stable(b.thread);
      const permissionsOnlyNarrowed = (current, baseline) => {
        if (!policyEqual({...current, sandbox:baseline.sandbox}, baseline)) return false;
        const {writableRoots:before, excludeSlashTmp:beforeTmp, excludeTmpdirEnvVar:beforeEnv, ...original} = baseline.sandbox;
        const {writableRoots:after, excludeSlashTmp:afterTmp, excludeTmpdirEnvVar:afterEnv, ...observed} = current.sandbox;
        const narrows = (old, value) => old === value || old === false && value === true;
        return original.type === 'workspaceWrite' && stable(original) === stable(observed) &&
          Array.isArray(before) && Array.isArray(after) && after.every(root => before.includes(root)) &&
          narrows(beforeTmp, afterTmp) && narrows(beforeEnv, afterEnv);
      };
      const selected = () => {
        try { return threadAt(globalScope().get(shared.routeAtom)?.pathname) === params.threadId; }
        catch { return false; }
      };
      const requireSelected = () => {
        if (selected()) return;
        entry.selectionChanged = true;
        entry.rejectionReason = 'The selected chat changed during switching.';
        throw Error(entry.rejectionReason);
      };
      const requireSwitchAdmission = () => {
        if (providerAdmission?.hasUnconfirmedRequest?.()) {
          entry.admissionBlocked = true;
          throw Error('An earlier native request is still being checked.');
        }
      };
      const blockSend = event => {
        if (!selected()) return;
        const target = event.target;
        const sending = event.type === 'submit' ||
          event.type === 'keydown' && event.key === 'Enter' && !event.shiftKey &&
            target?.closest?.('[contenteditable="true"],textarea') ||
          event.type === 'click' && target?.closest?.('button[type="submit"]');
        if (sending) { event.preventDefault(); event.stopImmediatePropagation(); }
      };
      if (entry.removeSendGuard) entry.removeSendGuard();
      else if (!entry.releaseReservation) entry.releaseSend?.();
      for (const kind of ['submit','keydown','click']) document.addEventListener(kind,blockSend,true);
      const releaseSend = () => {
        for (const kind of ['submit','keydown','click']) document.removeEventListener(kind,blockSend,true);
      };
      entry.holdsThread = true;
      entry.removeSendGuard = releaseSend;
      entry.releaseSend = async () => {
        const releaseReservation = entry.releaseReservation;
        entry.releaseReservation = null;
        await releaseReservation?.();
        entry.holdsThread = false;
        releaseSend();
        if (disposalRequested) setTimeout(() => {
          if (disposalRequested && alive) disposeRuntime();
        },0);
      };
      const digestHistory = async turns => {
        const bytes = new TextEncoder().encode(stable(turns));
        return [...new Uint8Array(await crypto.subtle.digest('SHA-256',bytes))].map(b=>b.toString(16).padStart(2,'0')).join('');
      };
      const historyHash = async (_reply, capture = false) => {
        // Resume replies and paginated reads are different projections: a
        // resume may contain only the newest window, even without a cursor.
        // Compare the same full ordered read on both sides of the mutation.
        const turns = [], cursors = new Set();
        let cursor = null;
        do {
          if (cursors.has(cursor)) throw Error('History pagination did not advance');
          cursors.add(cursor);
          const page = await observe(() => rpc.sendRequest('thread/turns/list', {
            threadId:params.threadId, cursor, limit:100, itemsView:'notLoaded', sortDirection:'asc'
          }));
          if (!Array.isArray(page?.data) || page.data.some(t=>t.itemsView && t.itemsView !== 'notLoaded'))
            throw Error('History identity could not be read');
          turns.push(...page.data.map(turn=>({id:turn.id,status:turn.status})));
          cursor = page.nextCursor ?? null;
        } while (cursor !== null);
        if (!turns.every(t=>typeof t.id === 'string' && typeof t.status === 'string') ||
            new Set(turns.map(t=>t.id)).size !== turns.length)
          throw Error('History identity could not be confirmed');
        if (capture) entry.historyCount = turns.length;
        if (Number.isSafeInteger(entry.historyCount)) {
          if (turns.length < entry.historyCount) throw Error('Original history is incomplete');
          return digestHistory(turns.slice(0,entry.historyCount));
        }
        // Older in-memory receipts have only the full hash. Recognize an
        // unchanged prefix after a later native turn without replaying it.
        const full = await digestHistory(turns);
        if (full === entry.historyHash) { entry.historyCount = turns.length; return full; }
        for (let count = 0; count < Math.min(turns.length,128); count++) {
          if (await digestHistory(turns.slice(0,count)) === entry.historyHash) {
            entry.historyCount = count; return entry.historyHash;
          }
        }
        return full;
      };
      const restoreDroppedRoots = async effective => {
        const original = entry.baseline.sandbox, current = effective.sandbox;
        if (stable(original) === stable(current)) return effective;
        const {writableRoots:beforeRoots,...beforePolicy} = original;
        const {writableRoots:afterRoots,...afterPolicy} = current;
        // A resume can omit per-thread supplemental roots. Restore only a
        // strict subset loss with every other permission unchanged; concurrent
        // additions, network/profile/policy changes remain uncertain.
        if (original.type !== 'workspaceWrite' || stable(beforePolicy) !== stable(afterPolicy) ||
            !policyEqual({...effective,sandbox:original},entry.baseline) ||
            !Array.isArray(beforeRoots) || !Array.isArray(afterRoots) ||
            !afterRoots.every(root=>beforeRoots.includes(root)) ||
            beforeRoots.length <= afterRoots.length || entry.permissionsRestoreStarted)
          return effective;
        entry.permissionsRestoreStarted = true;
        await rpc.updateThreadPermissions(params.threadId,{sandboxPolicy:original});
        return settings(await readSettings());
      };
      const finish = async (effective, accepted) => {
        entry.effective = effective;
        entry.state = accepted ? 'committed' : 'refused';
        entry.reason = accepted ? null : entry.rejectionReason ?? 'This chat could not change provider in place.';
        entry.phase = 'settled';
        if (!accepted) {
          publishProvider(params.threadId,effective.modelProvider);
          syncRoute();
          await entry.releaseSend();
        }
      };
      const settle = async result => {
        let effective = settings(result);
        entry.observedSettings = effective;
        const accepted = effective.modelProvider === params.modelProvider && effective.model === params.model;
        const original = effective.modelProvider === entry.baseline.modelProvider && effective.model === entry.baseline.model;
        if (!accepted && !original) throw Error('Effective switch provider needs reconciliation');
        if (!accepted && entry.providerAttempted && !entry.resumeReturned && !entry.resumeRejected) throw Error('A late provider mutation is not excluded');
        if (await historyHash(result) !== entry.historyHash) throw Error('History acknowledgment is incomplete');
        const hydration = await hydrate(effective);
        if (hydration?.status !== 'ready') throw Error('Native history hydration is not confirmed');
        let confirmed = settings(await readSettings());
        confirmed = await restoreDroppedRoots(confirmed);
        entry.observedSettings = confirmed;
        if (!policyEqual(confirmed,entry.baseline) || confirmed.modelProvider !== effective.modelProvider || confirmed.model !== effective.model)
          throw Error('Thread settings changed during hydration: '+['cwd','approvalPolicy','sandbox','approvalsReviewer','activePermissionProfile','thread','modelProvider','model'].filter(key=>stable(confirmed[key]) !== stable({...entry.baseline,modelProvider:effective.modelProvider,model:effective.model}[key])).join(', '));
        if (await historyHash(result) !== entry.historyHash) throw Error('Hydrated history is incomplete');
        await finish(confirmed, accepted);
      };
      entry.reconcile = async () => {
        if (!['uncertain', 'blocked_permissions'].includes(entry.state) || entry.reconciling) return;
        entry.reconciling = true;
        try {
          if (entry.resumeRejected || !entry.providerAttempted) {
            const blocked = entry.state === 'blocked_permissions';
            const local = await readConversation();
            if (local?.resumeState !== 'resumed') {
              // After a policy conflict only read the acknowledged settings.
              if (blocked) throw Error('Original chat is not ready');
              const restored = await hydrate(entry.baseline);
              if (restored?.status !== 'ready') throw Error('Original chat is not ready');
            }
            let current = settings(await readSettings());
            if (current.modelProvider !== entry.baseline.modelProvider || current.model !== entry.baseline.model)
              throw Error('Original provider has not been restored');
            if (!blocked) current = await restoreDroppedRoots(current);
            if (!policyEqual(current,entry.baseline) &&
                !(entry.resumeRejected && permissionsOnlyNarrowed(current,entry.baseline))) {
              entry.state = 'blocked_permissions';
              entry.reason = 'Original chat settings differ after rollback.';
              return;
            }
            if (await historyHash(null) !== entry.historyHash) throw Error('Original history is incomplete');
            await finish(current, false);
            return;
          }
          // Raw resumeThread acknowledges the engine but does not hydrate
          // latestThreadSettings. Read them only after Desktop has attached to
          // the existing server configuration, never with another override.
          if (entry.resumeReturned && !entry.resumeRejected && !entry.resumeSettings) {
            const ready = await hydrate(entry.baseline);
            if (ready?.status !== 'ready') throw Error('Native history hydration is not confirmed');
          }
          await settle(entry.resumeSettings ?? await readSettings());
        } catch (error) {
          entry.reason = String(error?.message ?? 'Checking the original switch receipt');
        }
        finally { entry.reconciling = false; }
      };
      if (prior) return this.switchThreadStatus(operation);
      entry.task = (async()=>{
        let detached = false;
        try {
          requireSelected();
          const contextReservation = contextReservations.get(operation);
          if (contextReservation?.thread === params.threadId) {
            contextReservations.delete(operation);
            clearTimeout(contextReservation.timer);
            entry.releaseReservation = contextReservation.release;
          } else entry.releaseReservation = await providerAdmission.reserveSwitch(params.threadId, operation, async () => {
            requireSelected();
            const native = await readThread();
            const local = await readConversation();
            requireSelected();
            if (native?.thread?.id !== params.threadId) return false;
            const availability = switchAvailability(native.thread, local);
            entry.activeTurn = availability.active;
            entry.activeResponse = availability.response;
            return availability.ready;
          });
          entry.phase = 'baseline';
          const before = await readSettings();
          entry.baseline = settings(before);
          entry.historyHash = await historyHash(before,true);
          requireSelected();
          const sandbox = before.sandbox;
          const config = {...params.config};
          if (sandbox.type === 'workspaceWrite' && (sandbox.writableRoots == null || Array.isArray(sandbox.writableRoots))) {
            params = {...params,cwd:before.cwd,approvalPolicy:before.approvalPolicy,sandbox:'workspace-write',
              config:{...config,sandbox_workspace_write:{writable_roots:sandbox.writableRoots ?? [],
                network_access:sandbox.networkAccess ?? false,exclude_tmpdir_env_var:sandbox.excludeTmpdirEnvVar ?? false,
                exclude_slash_tmp:sandbox.excludeSlashTmp ?? false}}};
          } else if (sandbox.type === 'readOnly' && sandbox.networkAccess !== true) {
            params = {...params,cwd:before.cwd,approvalPolicy:before.approvalPolicy,sandbox:'read-only'};
          } else if (sandbox.type === 'dangerFullAccess') {
            params = {...params,cwd:before.cwd,approvalPolicy:before.approvalPolicy,sandbox:'danger-full-access'};
          } else throw Error('This permission mode cannot be preserved by an in-place switch.');
          if (before.activePermissionProfile?.id) {
            params.permissions = before.activePermissionProfile.id;
            delete params.sandbox;
            if (params.config) {
              const nextConfig = {...params.config};
              delete nextConfig.sandbox_workspace_write;
              params.config = nextConfig;
            }
          }
          if (before.approvalsReviewer != null) params.approvalsReviewer = before.approvalsReviewer;
          if (before.runtimeWorkspaceRoots != null) params.runtimeWorkspaceRoots = before.runtimeWorkspaceRoots;
          // unsubscribeInactiveConversation may deliberately skip/fail. Confirm
          // its lifecycle state instead of treating a resolved void as success.
          requireSwitchAdmission();
          entry.phase = 'detaching';
          detached = true;
          await rpc.unsubscribeInactiveConversation(params.threadId);
          const released = await readConversation();
          if (released?.resumeState !== 'needs_resume') {
            detached = false;
            throw Error('Desktop is still using this chat.');
          }
          requireSelected();
          entry.phase = 'resuming';
          entry.providerAttempted = true;
          let after;
          try { after = await switchResume('resumeThread',params); }
          catch (error) {
            // Admission can refuse locally after the preflight. A proven
            // unsubmitted request only needs to restore the earlier subscription.
            if (error?.delivery?.stage === 'not-sent') {
              entry.providerAttempted = false;
              entry.notSent = true;
              entry.admissionBlocked = error.admissionBlocked === true;
              entry.rejectionReason = 'The provider change was not sent.';
            } else if (Number.isInteger(error?.jsonRpcCode) && error?.delivery?.stage !== 'outcome-unknown') {
              entry.resumeRejected = true;
              entry.rejectionReason = String(error.message ?? 'The engine refused this provider change.');
            }
            throw error;
          }
          entry.resumeReturned = true;
          entry.resumeSettings = settings(after);
          await settle(after);
        } catch (error) {
          if (error?.admissionBlocked) entry.admissionBlocked = true;
          if (error?.readTimedOut && !entry.providerAttempted) entry.readTimedOut = true;
          entry.state = detached ? 'uncertain' : 'refused';
          entry.reason = detached ? 'The switch is being checked. No continuation has been created.' : String(error?.message ?? error);
          if (!detached) await entry.releaseSend();
          else if (entry.resumeRejected || !entry.providerAttempted) await entry.reconcile();
        } finally { entry.task = null; }
      })();
      await Promise.race([entry.task,new Promise(resolve=>setTimeout(resolve,1200))]);
      return this.switchThreadStatus(operation);
    },
    async switchThreadStatus(operation) {
      const entry = switchAttempts.get(operation);
      if (!entry) return null;
      if (['uncertain', 'blocked_permissions'].includes(entry.state) && !entry.task && !entry.reconciling) {
        if (entry.reconcileVersion !== 7) return this.switchThread(operation,entry.params);
        await Promise.race([entry.reconcile(),new Promise(resolve=>setTimeout(resolve,500))]);
      }
      const receipt = {state:entry.state, phase:entry.phase, baseline:entry.baseline ?? null,
        effective:entry.effective ?? null, reason:entry.reason ?? null,
        selectionChanged:entry.state === 'refused' && entry.selectionChanged === true,
        activeResponse:entry.state === 'refused' ? entry.activeResponse : undefined,
        activeTurn:entry.state === 'refused' && entry.activeTurn === true,
        admissionBlocked:entry.state === 'refused' && entry.admissionBlocked === true,
        notSent:entry.state === 'refused' && entry.notSent === true,
        readTimedOut:entry.state === 'refused' && entry.readTimedOut === true,
        capacityReached:entry.capacityReached === true};
      if (!entry.holdsThread && !entry.task && !entry.reconciling && ['committed','refused'].includes(entry.state)) {
        // Keep the terminal evidence until helper retirement without retaining
        // the route runtime, RPC facades or submit listeners in its closures.
        switchAttempts.set(operation,{...receipt,identity:entry.identity,reconcileVersion:entry.reconcileVersion});
      }
      return receipt;
    },
    async finishSwitch(operation) {
      const entry = switchAttempts.get(operation);
      if (entry?.state !== 'committed') throw Error('Switch is not confirmed');
      await entry.releaseSend?.();
      if (completed?.thread === entry.effective.thread.id) completed = null;
      publishProvider(entry.effective.thread.id,entry.effective.modelProvider);syncRoute();
      return true;
    },
    retireSwitch(operation) {
      const entry = switchAttempts.get(operation);
      if (!entry) return true;
      if (entry.holdsThread || !['committed', 'refused'].includes(entry.state)) return false;
      return switchAttempts.delete(operation);
    },
    async forkContext(thread) {
      const scope = globalScope();
      if (threadAt(scope.get(shared.routeAtom)?.pathname) !== thread) throw Error('Selected source changed');
      const rpc = shared.rpcGetter(scope, 'local');
      const source = (await rpc.sendRequest('thread/read', {threadId: thread, includeTurns:false}))?.thread;
      return {cwd: source?.cwd ?? null, model: source?.model ?? null,
        provider: knownProviders.get(thread) ?? source?.modelProvider ?? null};
    },
    async request(method, params) {
      // The native client owns request scheduling, chunked replies and delivery.
      // Do not bypass it with a second, incomplete preload response listener.
      return await shared.rpcGetter(globalScope(), 'local').sendRequest(method, params);
    },
    async fork(params, identity) {
      const rpc = shared.rpcGetter(globalScope(), 'local');
      // Routing already captured cwd from the source metadata. Avoid hydrating
      // the complete conversation (which may contain a large tool history) just
      // to recover the same directory before asking Desktop to fork it.
      const cwd = params.cwd ?? (await rpc.getConversation(params.threadId))?.cwd;
      // Use the same operation as Desktop's Fork: native config resolution,
      // child hydration/resume, project placement and metadata synchronization.
      // A client method/property may be an asynchronous remote proxy. Resolve
      // it before reading fields or passing anything to structured-clone IPC.
      const result = await rpc.forkConversationFromLatest({
        sourceConversationId: params.threadId,
        ...(cwd ? {cwd} : {}),
        threadSource: params.threadSource,
        // excludeTurns limits the fork response/hydration payload. It does
        // not remove the inherited model-visible conversation history.
        ...(params.excludeTurns === true ? {excludeTurns: true} : {}),
        model: params.model,
        config: {...params.config, model_provider: params.modelProvider, model: params.model},
      });
      if (result?.status !== 'created' || typeof result.conversationId !== 'string')
        throw Object.assign(Error('Native fork did not create a chat'), {bridgeNotCreated:true});
      identity(result.conversationId);
      return await this.forkResult(result.conversationId);
    },
    async forkResult(thread) {
      const rpc = shared.rpcGetter(globalScope(), 'local');
      const child = await rpc.getConversation(thread);
      const metadata = (await rpc.sendRequest('thread/read', {threadId: thread, includeTurns:false}))?.thread;
      const settings = child?.latestThreadSettings;
      const permissions = child?.currentPermissions;
      return {thread: {id: metadata?.id, forkedFromId: metadata?.forkedFromId},
        cwd: settings?.cwd ?? child?.cwd, model: settings?.model ?? child?.latestModel,
        modelProvider: metadata?.modelProvider,
        approvalPolicy: settings?.approvalPolicy ?? permissions?.approvalPolicy,
        sandbox: settings?.sandboxPolicy ?? permissions?.sandboxPolicy};
    },
    async nativeModel() {
      const scope = globalScope();
      const rpc = shared.rpcGetter(scope, 'local');
      const config = (await rpc.sendRequest('config/read', {includeLayers: false}))?.config;
      if ((config?.model_provider == null || config.model_provider === 'openai') && typeof config?.model === 'string' && config.model) return config.model;
      const models = await rpc.sendRequest('model/list', {includeHidden: false});
      const model = models?.data?.find(v => v.isDefault === true)?.model;
      if (typeof model !== 'string' || !model) throw Error('Native model settings are not ready');
      return model;
    },
    async prepare(id, expectedComposer) {
      expectedComposer ??= composer().scope.value.clientThreadId;
      const existing = prepared.get(id);
      if (existing) {
        if (existing.state.composerId !== expectedComposer) throw Error('Selected composer changed');
        return {composer_id: expectedComposer, native_model: existing.state.collaborationMode?.settings?.model ?? null};
      }
      if (armed?.started) throw Error('Creation pending; reconcile before changing route');
      // Keep the acknowledged handoff until native identity proves this is a
      // different fresh composer. Late snapshot refreshes cannot clear it.
      if (completedComposer(expectedComposer))
        throw Error('Created conversation is still settling; no new route was prepared');
      // A completed/cancelled selection must not exhaust a lifetime prepare cap.
      prepared.clear();
      const captured = await captureReadyState(expectedComposer), {state} = captured;
      completed = null; syncRoute();
      prepared.set(id, captured);
      return {composer_id: state.composerId, native_model: state.collaborationMode?.settings?.model ?? null};
    },
    async arm(id, provider, config, model) {
      armAttempts.set(id, {state:'applying'});
      if (armAttempts.size > 32) armAttempts.delete(armAttempts.keys().next().value);
      try {
      if (armed?.id === id && armed.provider === provider && armed.model === model) {
        armAttempts.set(id, {state:'committed', composer_id:armed.state.composerId, provider_id:provider, model});
        return {composer_id:armed.state.composerId, creation:'deferred-until-submit'};
      }
      const value = prepared.get(id);
      if (!value || value.started) throw Error('Prepared composer unavailable');
      // React may remount the editor. Only the prepared native draft identity
      // may receive this selection, including on its provisional route.
      const ready = await captureReadyState(value.state.composerId);
      if (prepared.get(id) !== value) throw Error('Prepared composer unavailable');
      Object.assign(value, ready);
      if (!/^shtabium_bridge_thread_[a-f0-9]{64}$/.test(provider) || !validExternalModel(model)) throw Error('Invalid route');
      if (armed?.started) throw Error('Creation pending');
      Object.assign(value, {id, provider, config, model});
      installSubmitInterceptor(value.scope);
      nativeComposer = null;
      armed = value;
      syncRoute();
      // The exact provider is verified again at send admission. Updating the
      // focused configuration may wait for a different in-flight request.
      syncProviderFocus();
        armAttempts.set(id, {state:'committed', composer_id:value.state.composerId, provider_id:provider, model});
      waitingSends.get(value.state.composerId)?.ready();
      return {composer_id:value.state.composerId, creation:'deferred-until-submit'};
      } catch (error) {
        // A settled validation exception is distinct from an outstanding CDP
        // write. Publish proof so the helper can release a rejected switch.
        armAttempts.set(id, {state:armed?.id === id ? 'committed' : 'rejected', ...(armed?.id === id ? {composer_id:armed.state.composerId, provider_id:armed.provider, model:armed.model} : {}), error:String(error?.message ?? error)});
        throw error;
      }
    },
    async disarm(expectedComposer, operation) {
      if (operation == null) {
        const receipt = disarmComposer(expectedComposer);
        if (receipt.state === 'context_changed') throw Error('Selected composer changed');
        if (receipt.state === 'creation_pending') throw Error('Creation pending; reconcile before changing route');
        syncRoute();
        syncProviderFocus();
        return true;
      }
      const prior = nativeReturns.get(operation);
      if (prior) return nativeReturnReceipt(operation, expectedComposer);
      // The local mutation and its receipt are written in one renderer turn.
      // Updating focused configuration is independent of this receipt.
      if (nativeReturns.size >= 1024) throw Error('Native return receipt capacity reached; reconcile or reload before another change');
      const receipt = disarmComposer(expectedComposer);
      nativeReturns.set(operation, {composer:expectedComposer, receipt});
      if (receipt.state === 'committed') {
        syncRoute();
        syncProviderFocus();
      }
      return receipt;
    },
    async disarmStatus(expectedComposer, operation) {
      if (!nativeReturns.has(operation)) {
        if (nativeReturns.size >= 1024) throw Error('Native return receipt capacity reached; reconcile before another change');
        // The original evaluation can still arrive. Close this ID before
        // returning proof that it did not change a composer.
        nativeReturns.set(operation, {composer:expectedComposer, receipt:{state:'not_started'}});
      }
      return nativeReturnReceipt(operation, expectedComposer);
    },
    retireNativeReturn(operation) {
      const entry = nativeReturns.get(operation);
      if (entry?.receipt.state === 'committed') nativeReturns.delete(operation);
      return !nativeReturns.has(operation);
    },
    async armedStatus(id) {
      if (armed?.id === id) return {operation_id:armed.id, state:'committed', composer_id:armed.state.composerId, provider_id:armed.provider, model:armed.model};
      if (!armAttempts.has(id)) {
        // The helper may have lost the write before Desktop evaluated it.
        // Revoke the preparation in the same read that proves no arm exists.
        prepared.delete(id);
        return null;
      }
      const attempt = armAttempts.get(id);
      return typeof attempt === 'string'
        ? {operation_id:id, state:attempt}
        : {operation_id:id, ...attempt};
    },
    async created() {
      return armed?.thread ? {operation_id:armed.id, thread_id:armed.thread, provider_id:armed.provider, composer_id:armed.state.composerId} : null;
    },
    async acknowledge(thread, provider) {
      if (!armed || armed.thread !== thread || armed.provider !== provider) throw Error('Created route mismatch');
      const value=armed; publishProvider(thread,provider); clearTimeout(value.timeout);
      let currentComposerId;
      try {
        const current = composer().scope.value;
        if (localScopeValue(current) && onCreationRoute(current.pathname, value))
          currentComposerId = current.clientThreadId;
      } catch { /* The route may be between composer trees. */ }
      completed = {composerId:value.state.composerId, currentComposerId, thread};
      armed=null; prepared.delete(value.id); value.resolve?.(); syncRoute(); return true;
    },
    reactivate() { disposalRequested = false; },
    dispose: disposeRuntime
  };
  setTimeout(syncProviderFocus,0);
  return true;
})()
