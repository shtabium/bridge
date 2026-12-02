// Read-only, behavior-first capability probe for the official renderer.
// This file intentionally does not import chunks or refer to minified exports.
// It only reports stable DOM/protocol/object relationships and is safe to run
// before the route runtime is available.
(() => {
  const visible = element => {
    try { return !!element && element.getClientRects().length > 0 &&
      getComputedStyle(element).visibility !== 'hidden' &&
      getComputedStyle(element).display !== 'none'; }
    catch { return false; }
  };
  const editors = [...document.querySelectorAll('[contenteditable="true"]')].filter(visible);
  const surfaces = editors.map(editor => editor.closest('[data-composer-layout][data-composer-surface-variant]'))
    .filter(Boolean);
  const links = [...document.querySelectorAll('link[rel="modulepreload"],link[rel="preload"][as="script"]')]
    .map(link => link.href).filter(Boolean);
  const protocols = [...document.querySelectorAll('script[type="application/json"]')]
    .map(node => node.textContent || '').filter(Boolean)
    .some(text => /app.?server|thread\/read|thread\/start/i.test(text));
  const appServer = [globalThis.codexAppServer, globalThis.__codexAppServer,
    globalThis.appServer].find(value => value &&
    (typeof value.request === 'function' || typeof value.send === 'function'));
  const report = {
    schema: 1,
    renderer_generation: globalThis.__shtabiumRendererGeneration || null,
    composer: { visible_count: editors.length, surface_count: surfaces.length,
      ready: editors.length === 1 && surfaces.length === 1 },
    protocol: { embedded_hints: protocols, app_server: !!appServer },
    resources: { module_preload_count: links.length },
    capabilities: {
      find_visible_composer: editors.length === 1 && surfaces.length === 1,
      read_route: false,
      read_native_model: false,
      read_thread_metadata: false,
      prepare_fresh_composer: false,
      arm_fresh_composer: false,
      intercept_native_creation: false,
      disarm_fresh_composer: false,
      fork_saved_conversation: false,
      navigate_saved_conversation: false,
      restore_native_controls: editors.length === 1 && surfaces.length === 1,
      reconcile_creation: false,
      protocol_thread_operations: !!appServer
    },
    route: { state: 'unavailable', reason: 'behavioral route boundary not installed' }
  };
  globalThis.__shtabiumCapabilityDiagnostic = () => JSON.parse(JSON.stringify(report));
  return report;
})()
