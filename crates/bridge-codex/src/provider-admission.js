// Install at the native request queue, before its capacity/deadline accounting.
// Web Locks serialize all installed windows in the same official app origin.
globalThis.__shtabiumInstallProviderAdmission = function(client, focusedProvider) {
  const owner = Object.getPrototypeOf(client);
  const existing = owner.__shtabiumAdmission;
  if (existing) {
    if(!existing.alive)throw Error('An earlier provider admission is still settling; reconcile before reattachment');
    existing.focusedProvider = focusedProvider; return existing;
  }
  if (typeof navigator.locks?.request !== 'function' || typeof client.enqueueRequest !== 'function' ||
      typeof client.getAppServerVersion !== 'function') throw Error('Native provider admission boundary unavailable');
  const descriptor = Object.getOwnPropertyDescriptor(owner, 'enqueueRequest');
  if (!descriptor?.configurable || typeof descriptor.value !== 'function') throw Error('Native request queue is not interceptable');
  const original = descriptor.value;
  const state = {focusedProvider, engineVersion:client.getAppServerVersion(), alive:true, pending:0};
  const engineScope=JSON.stringify(globalThis.__shtabiumEngineScope??'fixture');
  const lock = 'shtabium.bridge.engine-provider-selection:'+JSON.stringify(globalThis.__shtabiumEngineScope?.[0]??engineScope);
  const selectionKey=lock+':confirmed';
  const identities=new Map();
  state.rememberThread=(thread,provider,cwd)=>{
    if(typeof thread!=='string'||typeof provider!=='string')return;
    if(identities.size>=512 && !identities.has(thread))identities.delete(identities.keys().next().value);
    identities.set(thread,{provider,cwd:cwd??identities.get(thread)?.cwd});
  };
  const intentKey = 'shtabium.bridge.focused-provider:'+engineScope;
  const fenceKey = 'shtabium.bridge.provider-admission-unknown:'+engineScope;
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
  const readState = () => management({read_only:true,provider:null,expected_revision:null});
  const select = async (receiver, provider, cwd) => {
    const record=selected=>localStorage.setItem(selectionKey,JSON.stringify({scope:engineScope,provider:selected,cwd:cwd??null}));
    const desiredProvider=provider??state.nativeProvider;
    try {const known=JSON.parse(localStorage.getItem(selectionKey));
      if(known?.scope===engineScope && known.provider===desiredProvider && known.cwd===(cwd??null))return;
    } catch { /* Only a confirmed exact workspace selection can use the fast path. */ }
    localStorage.removeItem(selectionKey);
    const observed = await native(receiver,'config/read',{includeLayers:false,...(cwd?{cwd}:{})});
    const selected = observed.config?.model_provider ?? 'openai';
    if(provider!==null && selected===provider) {record(selected);return;}
    if(provider===null && state.nativeProvider===selected){record(selected);return;}
    const disk = await readState();
    state.nativeProvider=disk.native_provider;
    const desired = provider ?? disk.native_provider;
    if (selected === desired) {record(selected);return;}
    if (selected !== disk.provider) throw Error('Project provider overrides prevent this chat selection; native settings were preserved');
    await management({provider:provider ?? null,expected_revision:disk.revision,read_only:false});
    const confirmed = await native(receiver,'config/read',{includeLayers:false,...(cwd?{cwd}:{})});
    if ((confirmed.config?.model_provider ?? 'openai') !== desired)
      throw Error('Effective provider selection was not confirmed; no message was sent');
    record(desired);
  };
  const readIntent = () => {
    try {const value=JSON.parse(localStorage.getItem(intentKey));return value && typeof value.id==='string' &&
      (value.provider===null || typeof value.provider==='string') ? value : null;} catch{return null;}
  };
  let focusEpoch=0;
  state.syncFocus = async () => {
    const epoch=++focusEpoch;
    if (!state.alive || !document.hasFocus() || document.visibilityState === 'hidden') return;
    const focus = await state.focusedProvider();
    if (!focus || epoch!==focusEpoch || !document.hasFocus()) return;
    if(focus.threadId)state.rememberThread(focus.threadId,focus.provider,focus.cwd);
    const intent = {id:crypto.randomUUID(),provider:focus.provider,cwd:focus.cwd??null};
    localStorage.setItem(intentKey,JSON.stringify(intent));
    return navigator.locks.request(lock,async()=>{
      if (!state.alive || readIntent()?.id !== intent.id) return;
      if(localStorage.getItem(fenceKey))throw Error('An earlier native request requires reconciliation before switching providers');
      await select(client,intent.provider,intent.cwd);
    });
  };
  const methods = new Set(['thread/start','thread/startAeon','thread/fork','thread/resume',
    'thread/sample','turn/start','turn/addUserMessage','turn/steer','review/start','thread/compact/start','thread/realtime/start']);
  const admit = function(method,params,tail,execute) {
    const receiver=client;
    if (state.pending >= 64) return Promise.reject(Error('Provider admission queue is full; no message was sent'));
    state.pending++;
    const started=globalThis.performance?.now()??Date.now();
    return navigator.locks.request(lock,async()=>{
      if(localStorage.getItem(fenceKey))throw Error('An earlier native request requires reconciliation; no request was replayed');
      let provider=params?.modelProvider??params?.config?.model_provider??null, cwd=params?.cwd;
      if (params?.threadId) {
        // Exact request identity, never the selected tab or last-used provider.
        let identity=identities.get(params.threadId);
        if(!identity){
          const reply=await native(receiver,'thread/read',{threadId:params.threadId,includeTurns:false});
          if(reply.thread?.id!==params.threadId || typeof reply.thread.modelProvider!=='string') throw Error('Request provider identity unavailable');
          state.rememberThread(params.threadId,reply.thread.modelProvider,reply.thread.cwd);identity=identities.get(params.threadId);
        }
        provider=provider??identity.provider;cwd=cwd??identity.cwd;
      }
      let unsettled=false;
      const options={...tail[0],onOutcomeUnknown:delivery=>{
        unsettled=true;
        localStorage.setItem(fenceKey,JSON.stringify({id:String(delivery.requestId),method,thread:params?.threadId??null}));
        tail[0]?.onOutcomeUnknown?.(delivery);
      }};
      await select(receiver,provider,cwd);
      state.lastAdmissionMs=(globalThis.performance?.now()??Date.now())-started;
      try {
        const result=await execute(options);
        if(method==='thread/resume' && params?.threadId){
          const effective=result?.modelProvider??result?.thread?.modelProvider;
          if(typeof effective==='string')state.rememberThread(params.threadId,effective,result?.cwd??result?.thread?.cwd??cwd);
          else identities.delete(params.threadId);
        }
        const uncertain=result?.status==='outcome-unknown'?result:result?.firstTurn?.status==='outcome-unknown'?result.firstTurn:result==='unconfirmed'?{}:null;
        if(uncertain){unsettled=true;localStorage.setItem(fenceKey,JSON.stringify({id:String(uncertain.requestId??crypto.randomUUID()),method,thread:params?.threadId??result?.conversationId??null}));}
        // A high-level callback may return before its uncertain low-level request.
        // Only its exact lifecycle receipt may clear that fence.
        return result;
      } catch(error) {
        const delivery=error?.delivery;
        if(!unsettled && delivery?.stage==='outcome-unknown') {unsettled=true;localStorage.setItem(fenceKey,JSON.stringify({id:String(delivery.requestId??crypto.randomUUID()),method,thread:params?.threadId??null}));}
        throw error;
      }
      finally {
        // A known native reply is the admission boundary, not a timer.
        // An uncertain request must retain its selection; never infer nonexecution.
        if(!unsettled) {
          const intent=readIntent();
          if(intent && intent.provider!==provider) {
            try {await select(receiver,intent.provider,intent.cwd);}
            catch(error){state.lastError=String(error?.message??error);}
          }
        }
      }
    }).finally(()=>{state.pending--;if(!state.alive && !state.pending)state.dispose();});
  };
  const wrapped=function(method,params,...tail){
    if(this.hostId!=='local'||!methods.has(method))return Reflect.apply(original,this,[method,params,...tail]);
    return admit(method,params,tail,options=>Reflect.apply(original,this,[method,params,options,...tail.slice(1)]));
  };
  // Desktop's host client can run in another JS realm. Its remote manager does
  // not share the renderer queue prototype, so guard that boundary explicitly.
  state.protocol=(method,params,options,execute)=>methods.has(method)
    ? admit(method,params,[options],execute) : execute(options);
  state.operation=(method,params,execute)=>admit(method,params,[],()=>execute());
  Object.defineProperty(owner,'enqueueRequest',{...descriptor,value:wrapped});
  Object.defineProperty(owner,'__shtabiumAdmission',{configurable:true,value:state});
  const focus=()=>{void state.syncFocus().catch(error=>{state.lastError=String(error?.message??error);});};
  const unwatch=client.addRequestLifecycleListener?.(event=>{
    if(event.type!=='completed' && !(event.type==='failed' && event.error?.delivery?.stage!=='outcome-unknown'))return;
    try {
      const fence=JSON.parse(localStorage.getItem(fenceKey));
      if(fence?.id===String(event.id)){localStorage.removeItem(fenceKey);focus();}
    } catch { /* A malformed fence is never a license to replay. */ }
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
