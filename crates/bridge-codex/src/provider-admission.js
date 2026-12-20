// Install at the native request queue, before its capacity/deadline accounting.
// Web Locks serialize all installed windows in the same official app origin.
globalThis.__shtabiumInstallProviderAdmission = function(client, focusedProvider) {
  const owner = Object.getPrototypeOf(client);
  const existing = owner.__shtabiumAdmission;
  if (existing) {
    if(!existing.alive)throw Error('An earlier provider admission is still settling; reconcile before reattachment');
    existing.focusedProvider = focusedProvider; return existing;
  }
  if (typeof navigator.locks?.request !== 'function' || typeof navigator.locks.query !== 'function' ||
      typeof client.enqueueRequest !== 'function' ||
      typeof client.getAppServerVersion !== 'function') throw Error('Native provider admission boundary unavailable');
  const descriptor = Object.getOwnPropertyDescriptor(owner, 'enqueueRequest');
  if (!descriptor?.configurable || typeof descriptor.value !== 'function') throw Error('Native request queue is not interceptable');
  const original = descriptor.value;
  const state = {focusedProvider, engineVersion:client.getAppServerVersion(), alive:true, pending:0};
  // The tested engine recognizes these settings on thread/resume. Keep the
  // override on the specific request; workspace and user config stay intact.
  const qualifiedResume = state.engineVersion === '0.171.0-alpha.13.2';
  const bridgeProvider = provider => typeof provider === 'string' && /^shtabium_bridge_thread_[a-f0-9]{64}$/.test(provider);
  const deferral = {code_mode_only:true,code_mode_only_strict_3p_tools:true,code_mode_tool_search:true};
  const resumeDeferral = (method, params, provider, seenProvider) => method === 'thread/resume' &&
    typeof params?.threadId === 'string' && provider === seenProvider &&
    (params?.config?.model_provider == null || params.config.model_provider === provider) &&
    bridgeProvider(provider) && qualifiedResume;
  const resumeParams = params => {
    const config = {...params.config};
    if (config.features && typeof config.features === 'object' && !Array.isArray(config.features))
      config.features = {...config.features};
    for (const [key, enabled] of Object.entries(deferral)) {
      if (config.features && typeof config.features === 'object' && !Array.isArray(config.features))
        delete config.features[key];
      config[`features.${key}`] = enabled;
    }
    return {...params,config};
  };
  const engineScope=JSON.stringify(globalThis.__shtabiumEngineScope??'fixture');
  const lock = 'shtabium.bridge.engine-provider-selection:'+JSON.stringify(globalThis.__shtabiumEngineScope?.[0]??engineScope);
  const selectionKey=lock+':confirmed';
  const selectionPendingKey=lock+':pending-selection';
  const identities=new Map();
  const terminalRequests = new Set();
  state.rememberThread=(thread,provider,cwd)=>{
    if(typeof thread!=='string'||typeof provider!=='string')return;
    if(identities.size>=512 && !identities.has(thread))identities.delete(identities.keys().next().value);
    identities.set(thread,{provider,cwd:cwd??identities.get(thread)?.cwd});
  };
  const intentKey = 'shtabium.bridge.focused-provider:'+engineScope;
  const fenceKey = 'shtabium.bridge.provider-admission-unknown:'+engineScope;
  state.hasUnconfirmedRequest = () => localStorage.getItem(fenceKey) !== null;
  const switchLock = thread => lock + ':switch:' + thread;
  const switchOwners = new Map();
  const busySwitch = () => Object.assign(Error('Chat is busy; no request was sent'), {
    delivery: {stage:'not-sent'}, admissionBlocked: true,
  });
  const switchHeld = async thread => (await navigator.locks.query()).held
    .some(entry => entry.name === switchLock(thread));
  state.reserveSwitch = (thread, operation, isIdle) => navigator.locks.request(lock, async () => {
    if (state.hasUnconfirmedRequest() || await switchHeld(thread) || !await isIdle()) throw busySwitch();
    return new Promise((resolve, reject) => {
      const held = navigator.locks.request(switchLock(thread), () => new Promise(unlock => {
        switchOwners.set(thread, operation);
        resolve(() => {
          switchOwners.delete(thread);
          unlock();
          return held;
        });
      }));
      void held.catch(reject);
    });
  });
  state.switchBlocked = async thread => state.hasUnconfirmedRequest() || await switchHeld(thread);
  const clearFence = id => {
    try {
      if (JSON.parse(localStorage.getItem(fenceKey))?.id !== String(id)) return false;
      localStorage.removeItem(fenceKey);
      return true;
    } catch { return false; }
  };
  const native = (receiver, method, params, options) => Reflect.apply(original,receiver,[method,params,options]);
  const management = async fields => {
    const id = crypto.randomUUID();
    return new Promise((resolve,reject) => {
      const receive = event => {
        if (event.source !== window || event.data?.type !== 'shtabium-provider-reply' || event.data.id !== id) return;
        clearTimeout(timer); window.removeEventListener('message',receive);
        event.data.error ? reject(Error(event.data.error)) : resolve(event.data.result);
      };
      const timer = setTimeout(()=>{window.removeEventListener('message',receive);reject(Error('Provider selection outcome is unknown; no request was replayed'));},30000);
      window.addEventListener('message',receive);
      window.postMessage({type:'shtabium-provider-request',id,selection:{operation_id:id,...fields}},location.origin);
    });
  };
  const readState = (invalidate = false) => management({
    read_only:true, provider:null, expected_revision:null, invalidate_previous_revision:invalidate,
  });
  const readNative = async (receiver, method, params, timeoutMessage) => {
    let timer;
    try {
      const deadline = new Promise((_, reject) => {
        timer = setTimeout(() => reject(Error(timeoutMessage)), 5000);
      });
      return await Promise.race([
        // Direct queue calls bypass sendRequest's default options.
        native(receiver,method,params,{}),
        deadline,
      ]);
    } finally { clearTimeout(timer); }
  };
  const readNativeConfig = (receiver,cwd) => readNative(receiver,'config/read',
    {includeLayers:false,...(cwd?{cwd}:{})},'Codex configuration read timed out');
  const select = async (receiver, provider, cwd) => {
    if (localStorage.getItem(selectionPendingKey) !== null) {
      // The helper rotates the revision under its config lock before any
      // newer admission can use a cached provider or send a native request.
      localStorage.removeItem(selectionKey);
      await readState(true);
      localStorage.removeItem(selectionPendingKey);
    }
    const record=selected=>localStorage.setItem(selectionKey,JSON.stringify({scope:engineScope,provider:selected,cwd:cwd??null}));
    const desiredProvider=provider??state.nativeProvider;
    try {const known=JSON.parse(localStorage.getItem(selectionKey));
      if(known?.scope===engineScope && known.provider===desiredProvider && known.cwd===(cwd??null))return;
    } catch { /* Only a confirmed exact workspace selection can use the fast path. */ }
    localStorage.removeItem(selectionKey);
    const observed = await readNativeConfig(receiver,cwd);
    const selected = observed.config?.model_provider ?? 'openai';
    if(provider!==null && selected===provider) {record(selected);return;}
    if(provider===null && state.nativeProvider===selected){record(selected);return;}
    const disk = await readState();
    state.nativeProvider=disk.native_provider;
    const desired = provider ?? disk.native_provider;
    if (selected === desired) {record(selected);return;}
    if (selected !== disk.provider) throw Error('Project provider overrides prevent this chat selection; native settings were preserved');
    localStorage.setItem(selectionPendingKey,'pending');
    await management({provider:provider ?? null,expected_revision:disk.revision,read_only:false});
    localStorage.removeItem(selectionPendingKey);
    const confirmed = await readNativeConfig(receiver,cwd);
    if ((confirmed.config?.model_provider ?? 'openai') !== desired)
      throw Error('Effective provider selection was not confirmed; no message was sent');
    record(desired);
  };
  const readIntent = () => {
    try {const value=JSON.parse(localStorage.getItem(intentKey));return value && typeof value.id==='string' &&
      (value.provider===null || typeof value.provider==='string') ? value : null;} catch{return null;}
  };
  let focusEpoch=0;
  let focusReads = 0, queuedFocus;
  const syncFocusedProvider = async epoch => {
    if (!state.alive || !document.hasFocus() || document.visibilityState === 'hidden') return;
    const focus = await state.focusedProvider();
    if (!state.alive || !focus || epoch!==focusEpoch || !document.hasFocus()) return;
    if(focus.threadId)state.rememberThread(focus.threadId,focus.provider,focus.cwd);
    const intent = {id:crypto.randomUUID(),provider:focus.provider,cwd:focus.cwd??null};
    localStorage.setItem(intentKey,JSON.stringify(intent));
    return navigator.locks.request(lock,async()=>{
      if (!state.alive || epoch !== focusEpoch || readIntent()?.id !== intent.id) return;
      if(localStorage.getItem(fenceKey))throw Error('An earlier native request requires reconciliation before switching providers');
      await select(client,intent.provider,intent.cwd);
    });
  };
  const runFocus = epoch => {
    focusReads++;
    return syncFocusedProvider(epoch).finally(() => {
      focusReads--;
      if (queuedFocus) {
        const queued = queuedFocus;
        queuedFocus = undefined;
        if (state.alive) runFocus(focusEpoch).then(queued.resolve, queued.reject);
        else queued.resolve();
      }
    });
  };
  state.syncFocus = () => {
    const epoch = ++focusEpoch;
    if (focusReads < 2) return runFocus(epoch);
    // One stale read must not block a newly focused chat, but further events
    // share one latest-only observation instead of growing the native queue.
    if (!queuedFocus) {
      let resolve, reject;
      const promise = new Promise((ok, fail) => {resolve=ok;reject=fail;});
      queuedFocus = {promise,resolve,reject};
    }
    return queuedFocus.promise;
  };
  let focusRestorePending = false;
  const restoreFocusedProvider = () => {
    if (focusRestorePending) return;
    focusRestorePending = true;
    const restore = async () => navigator.locks.request(lock,async()=>{
      const intent = readIntent();
      if (!state.alive || !intent || state.hasUnconfirmedRequest()) return;
      await select(client,intent.provider,intent.cwd);
    });
    void restore().catch(error => {
      state.lastError = String(error?.message ?? error);
    }).finally(() => { focusRestorePending = false; });
  };
  const methods = new Set(['thread/start','thread/startAeon','thread/fork','thread/resume',
    'thread/sample','turn/start','turn/addUserMessage','turn/steer','review/start','thread/compact/start','thread/realtime/start']);
  const notSent = error => Object.assign(Error(String(error?.message ?? error), {cause:error}), {
    delivery: {stage:'not-sent'},
  });
  const admit = function(method,params,tail,execute,switchOperation) {
    const receiver=client;
    if (state.pending >= 64) return Promise.reject(notSent(Error('Provider admission queue is full; no message was sent')));
    state.pending++;
    let dispatchStarted = false;
    const started=globalThis.performance?.now()??Date.now();
    const admitted = async () => navigator.locks.request(lock,async()=>{
      if (state.hasUnconfirmedRequest()) {
        throw Object.assign(Error('An earlier native request requires reconciliation; no request was replayed'), {
          delivery: {stage:'not-sent'},
          admissionBlocked: true,
        });
      }
      if (switchOperation ? switchOwners.get(params?.threadId) !== switchOperation
        : params?.threadId && await switchHeld(params.threadId)) throw busySwitch();
      let provider=params?.modelProvider??params?.config?.model_provider??null, cwd=params?.cwd, seenProvider;
      if (params?.threadId) {
        // Exact request identity, never the selected tab or last-used provider.
        let identity=identities.get(params.threadId);
        if(!identity || (method === 'thread/resume' && qualifiedResume && bridgeProvider(identity.provider) && (provider == null || provider === identity.provider))){
          const reply=await readNative(receiver,'thread/read',{threadId:params.threadId,includeTurns:false},
            'Codex thread metadata read timed out');
          if(reply.thread?.id!==params.threadId || typeof reply.thread.modelProvider!=='string') throw Error('Request provider identity unavailable');
          state.rememberThread(params.threadId,reply.thread.modelProvider,reply.thread.cwd);identity=identities.get(params.threadId);
        }
        seenProvider=identity.provider;provider=provider??seenProvider;cwd=cwd??identity.cwd;
      }
      let fenceId, terminalReceipt = false;
      const recordUncertain = (id, thread) => {
        if (terminalReceipt) return;
        const requestId = String(id ?? fenceId ?? crypto.randomUUID());
        if (terminalRequests.has(requestId)) return;
        fenceId = requestId;
        localStorage.setItem(fenceKey,JSON.stringify({id:fenceId,method,thread}));
      };
      const confirm = result => {
        if (result?.status !== 'failed' && !(result?.status === 'created' &&
            ['accepted','rejected','not-started','not-requested'].includes(result.firstTurn?.status))) return;
        terminalReceipt = true;
        if (!fenceId) return;
        if (clearFence(fenceId)) focus();
        fenceId = undefined;
      };
      const options={...tail[0],onOutcomeUnknown:delivery=>{
        recordUncertain(delivery.requestId,params?.threadId??null);
        tail[0]?.onOutcomeUnknown?.(delivery);
      }};
      await select(receiver,provider,cwd);
      state.lastAdmissionMs=(globalThis.performance?.now()??Date.now())-started;
      try {
        dispatchStarted = true;
        const deferTools=resumeDeferral(method,params,provider,seenProvider);
        const result=await execute(options,confirm,deferTools?resumeParams(params):params,deferTools?deferral:null);
        if(method==='thread/resume' && params?.threadId){
          const effective=result?.modelProvider??result?.thread?.modelProvider;
          if(typeof effective==='string')state.rememberThread(params.threadId,effective,result?.cwd??result?.thread?.cwd??cwd);
          else identities.delete(params.threadId);
        }
        const uncertain=result?.status==='outcome-unknown'?result:result?.firstTurn?.status==='outcome-unknown'?result.firstTurn:result==='unconfirmed'?{}:null;
        if(uncertain)recordUncertain(uncertain.requestId,params?.threadId??result?.conversationId??null);
        // A native lifecycle event or the admitted operation's own terminal
        // callback may confirm an earlier uncertain result.
        return result;
      } catch(error) {
        const delivery=error?.delivery;
        if(!fenceId && delivery?.stage==='outcome-unknown') recordUncertain(delivery.requestId,params?.threadId??null);
        throw error;
      }
      finally {
        // A known native reply is the admission boundary, not a timer.
        // An uncertain request must retain its selection; never infer nonexecution.
        if (!fenceId) {
          const intent = readIntent();
          if (intent && (intent.provider !== provider || (intent.cwd ?? null) !== (cwd ?? null)))
            restoreFocusedProvider();
        }
      }
    });
    return admitted().catch(error => {
      // A failure checking workspace configuration can lose its own response.
      // The requested native method still has no dispatch in that case.
      if (!dispatchStarted && error?.delivery?.stage !== 'not-sent') throw notSent(error);
      throw error;
    }).finally(()=>{state.pending--;if(!state.alive && !state.pending)state.dispose();});
  };
  const wrapped=function(method,params,...tail){
    if(this.hostId!=='local'||!methods.has(method))return Reflect.apply(original,this,[method,params,...tail]);
    return admit(method,params,tail,(options,_confirm,next)=>Reflect.apply(original,this,[method,next,options,...tail.slice(1)]));
  };
  // Desktop's host client can run in another JS realm. Its remote manager does
  // not share the renderer queue prototype, so guard that boundary explicitly.
  state.protocol=(method,params,options,execute)=>methods.has(method)
    ? admit(method,params,[options],(nextOptions,_confirm,next)=>execute(nextOptions,next)) : execute(options,params);
  state.operation=(method,params,execute,switchOperation)=>admit(method,params,[],(_options,confirm,next,deferTools)=>execute(confirm,next,deferTools),switchOperation);
  Object.defineProperty(owner,'enqueueRequest',{...descriptor,value:wrapped});
  Object.defineProperty(owner,'__shtabiumAdmission',{configurable:true,value:state});
  const focus=()=>{void state.syncFocus().catch(error=>{state.lastError=String(error?.message??error);});};
  const unwatch=client.addRequestLifecycleListener?.(event=>{
    if(event.type!=='completed' && !(event.type==='failed' && event.error?.delivery?.stage!=='outcome-unknown'))return;
    if (event.id == null) return;
    const id = String(event.id);
    if (terminalRequests.size >= 128) terminalRequests.delete(terminalRequests.values().next().value);
    terminalRequests.add(id);
    if (clearFence(id)) focus();
  });
  window.addEventListener('focus',focus);document.addEventListener('visibilitychange',focus);
  state.dispose=()=>{
    localStorage.removeItem(selectionKey);
    state.alive=false;window.removeEventListener('focus',focus);document.removeEventListener('visibilitychange',focus);
    unwatch?.();
    // A queued or uncertain native operation still owns this boundary.
    if(state.pending) return;
    if(Object.getOwnPropertyDescriptor(owner,'enqueueRequest')?.value===wrapped) Object.defineProperty(owner,'enqueueRequest',descriptor);
    if(owner.__shtabiumAdmission===state)delete owner.__shtabiumAdmission;
  };
  return state;
};
