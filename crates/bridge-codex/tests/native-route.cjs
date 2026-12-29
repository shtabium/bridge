// Exercise the actual source-pinned adapter with typed native-store/RPC fixtures.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const mountedQuota = process.argv.includes('--mounted-quota');
(async () => {
  const {Window} = await import(require.resolve('happy-dom', {paths: [process.cwd()]}));
  const w = new Window({url: 'https://bridge.test', settings: {enableJavaScriptEvaluation: true}});
  w.eval("window.postMessage=data=>queueMicrotask(()=>window.dispatchEvent(new MessageEvent('message',{data,source:window})))");
  const scopedPreference = 'shtabium.routing.v1:'+JSON.stringify(['fixture','hosted','account-a']);
  const setExternalDefault = () => {
    w.document.documentElement.dataset.shtabiumRoutingScope=scopedPreference;
    w.localStorage.setItem(scopedPreference,JSON.stringify({provider:null,model:null,route:null,unit:1000000,defaultRoute:'development'}));
  };
  const globalToken = {id: 'global'}, localToken = {id: 'local', parent: globalToken};
  let afterStoreSet=()=>{};
  const createStore = () => {
    const values = new Map();
    const states = new WeakMap(), mounted = new Map(), subscribers = new Map();
    const mountDependencies = (_blocks, _store, atom) => {
      if (mounted.has(atom)) {
        const dependencies = [...blocks[0].get(atom).d.keys()];
        mounted.set(atom, dependencies);
        for (const dependency of dependencies) if (!mounted.has(dependency)) {
          mounted.set(dependency, []);
          mountDependencies(_blocks, _store, dependency);
        }
      }
    };
    const store = {
      get(atom) {
        if (values.has(atom) || typeof atom.write === 'function' || !atom.read)
          return values.get(atom) ?? atom.init;
        if (!mountedQuota) return atom.read(store.get);
        const state = states.get(atom) ?? {d:new Map(), n:0};
        const dependencies = new Map();
        const value = atom.read(dependency => {
          const current = store.get(dependency);
          dependencies.set(dependency, (states.get(dependency) ?? {n:0}).n);
          return current;
        });
        state.d = dependencies;
        state.value = value;
        states.set(atom, state);
        return value;
      },
      set(atom,value) {
        values.set(atom,value);
        afterStoreSet();
        if (!mountedQuota) return;
        const reached = new Set([atom]);
        for (const dependency of reached) for (const [reader, dependencies] of mounted)
          if (dependencies.includes(dependency)) reached.add(reader);
        for (const reader of reached) {
          const subscription = subscribers.get(reader);
          if (!subscription) continue;
          const next = store.get(reader);
          for (const dependency of states.get(reader).d.keys())
            if (mounted.has(dependency)) store.get(dependency);
          mountDependencies(blocks, store, reader);
          if (!Object.is(next, subscription.value)) {
            subscription.value = next;
            subscription.notify();
          }
        }
      },
      sub(atom, notify) {
        subscribers.set(atom,{value:store.get(atom),notify});
        mounted.set(atom, []);
        mountDependencies(blocks, store, atom);
        return () => {subscribers.delete(atom);mounted.delete(atom);};
      },
    };
    const blocks = [];
    blocks[0] = {get(atom) {
      if (!states.has(atom)) states.set(atom,{d:new Map(),n:0});
      return states.get(atom);
    }};
    blocks[17] = mountDependencies;
    return {store, values, blocks};
  };
  const {store,values,blocks} = createStore();
  const serviceToken = {scope:globalToken,resolve:()=>null}; let nativeService = null; const routeWatchers = new Set();
  const requestClientAtom = {scope:globalToken,resolve:()=>null};
  const selection={provider:'openai',revision:0};
  w.addEventListener('message',event=>{
    if(event.data?.type!=='shtabium-provider-request')return;
    const r=event.data.selection;
    if(!r.read_only){selection.provider=r.provider??'openai';selection.revision++;}
    w.postMessage({type:'shtabium-provider-reply',id:event.data.id,result:{provider:selection.provider,native_provider:'openai',revision:String(selection.revision)}},w.location.origin);
  });
  let engineVersion='fixture';
  class RequestClient { constructor(){this.hostId='local';} getAppServerVersion(){return engineVersion;} async enqueueRequest(method,params){if(method==='config/read')return {config:{model_provider:selection.provider}};if(method==='thread/read')return await rpc.sendRequest(method,params);throw Error('Unexpected native fixture request '+method);} }
  const requestClient = new RequestClient();
  Object.defineProperty(w.navigator,'locks',{value:{request:async(_name,fn)=>fn(),query:async()=>({held:[]})}});
  w.document.hasFocus=()=>false;
  const router = {scope:globalToken,resolve:()=>null}, routeValue = {pathname: '/local/external', routeConversationId: 'external', hostId: null, clientThreadId: 'draft'};
  // Runtime Jotai nodes can have an unrelated truthy `value`; the current
  // route snapshot belongs to the scope wrapper, not the node itself.
  const globalNode = {store}, localNode = {store, value:{nodeState:true}, contextVersionAtom: {init: 0}};
  const chain = new Map([[globalToken.id,globalNode],[localToken.id,localNode]]);
  const globalScope = {scope: globalToken, node:globalNode, chain, get: atom => atom === requestClientAtom ? requestClient : atom === serviceToken ? nativeService : atom === router ? {pathname: w.__fixtureGlobalRoute ?? routeValue.pathname} : globalNode.store.get(atom.resolve(globalNode,chain)), watch: fn => {routeWatchers.add(fn);return () => routeWatchers.delete(fn);}};
  const localScope = {scope: localToken, node: localNode, value: routeValue, get: atom => atom === serviceToken ? nativeService : atom === workspaceToken ? workspace : store.get(atom.resolve(localNode,chain))};
  const originalAtom = mountedQuota ? {read:() => true} : {init: true};
  const quota = {scope:globalToken, resolve: () => originalAtom};
  const originalResolve = quota.resolve;
  let reads = 0, starts=0, turns=0, lastParams, mappings=0;
  const workspaceToken={};
  const workspace={hostId:'local',isActiveWorkspaceRootLoading:false,cwd:'C:/work'};
  const nativeStart=async(params,options={})=>{starts++;lastParams=params;await options.afterConversationCreated?.('created-on-send');turns++;return {status:'created',conversationId:'created-on-send',firstTurn:{status:'accepted'}}};
  class NativeHandle { get startConversation() { return nativeStart; } }
  const originalDescriptor=Object.getOwnPropertyDescriptor(NativeHandle.prototype,'startConversation');
  const rpc=Object.assign(new NativeHandle(),{sendRequest:async(method,params)=>{if(method==='thread/read'){reads++;return {thread:{id:params.threadId,modelProvider:params.threadId==='external'?'shtabium_bridge_thread_test':'openai'}}};if(method==='thread/start'){starts++;lastParams=params;return {thread:{id:'created-on-send',modelProvider:params.modelProvider}}};throw Error('unexpected rpc '+method)},getConversation:()=>null});
  const navigation=[];
  const shared = {
    nativeMessages:{subscribe:()=>()=>{},dispatchHostMessage:event=>navigation.push(event)},
    H0t:globalToken, Q4:localToken, j0t:router,
    creationMapping:(scope,{clientThreadId,conversationId,hostId})=>{mappings++;assert.equal(clientThreadId,`local:${conversationId}`);assert.equal(hostId,'local')},
    misleadingMutation: () => { throw Error('Discovery invoked an unrelated export'); },
    aon: (scope, compute) => ({scope, resolve: () => ({read: () => compute(scope===globalToken?{scope:globalScope,get:globalScope.get}:{scope:localScope, get: localScope.get})})}),
    y$t: (scope, host) => scope.get(serviceToken)?.forHost(host) ?? rpc,
  };
  const root = w.document.createElement('div');root.id='root';w.document.body.append(root);
  const visibleHost=w.document.createElement('div');visibleHost.setAttribute('data-composer-layout','');visibleHost.innerHTML='<div data-codex-composer contenteditable="true"></div>';root.append(visibleHost);
  visibleHost.firstChild.getClientRects=()=>[{}];
  const visibleFiber={type:{name:'RenamedComposerForRuntimeDiscovery'},memoizedState:{memoizedState:{current:localScope}},child:{stateNode:visibleHost}};
  const hiddenGlobal={...globalScope,get:atom=>atom===router?{pathname:'/chat'}:globalScope.get(atom)};
  const hiddenLocal={...localScope,value:{pathname:'/chat',clientThreadId:'hidden',routeConversationId:null}};
  const hiddenFiber={type:{name:'RenamedComposerForRuntimeDiscovery'},memoizedState:{memoizedState:{current:hiddenLocal},next:{memoizedState:{current:hiddenGlobal}}},sibling:visibleFiber};
  // React's sibling chain is a list. The scanner must not enqueue each tail
  // repeatedly while walking a wide native subtree.
  let fiberTail=visibleFiber;
  for(let i=0;i<20;i++)fiberTail=fiberTail.sibling={memoizedState:null};
  root.__reactContainer$test = {stateNode:{current:{memoizedState:{memoizedState:{current:globalScope}},child:hiddenFiber}}};
  visibleHost.__reactFiber$test = {return:visibleFiber};
  visibleFiber.return = root.__reactContainer$test.stateNode.current;
  w.__fixtureShared=Object.fromEntries(Object.values(shared).map((value,index)=>['bundled_export_'+index,value]));
  const unrelatedQuota={scope:globalToken,resolve:()=>({init:false})};
  w.__fixturePrimary={firstDecoy:unrelatedQuota,renamedSubscriptionSelector:quota};
  w.__fixturePrimarySource='const localSelector=factory(root,({get:read})=>{const account=read(auth),usage=read(rate);return account.authMethod===`chatgpt`&&account.authenticatedAccountId===usage.account_id&&usage.user_id&&usage.plan_type&&usage.rate_limit.allowed===false;});export{localSelector as renamedSubscriptionSelector};';
  const runtime = () => { throw Error('Discovery must not require unloaded modules'); };
  runtime.c = {
    shared:{id:'shared', exports:w.__fixtureShared},
    quota:{id:'quota', exports:{nativeQuota:quota,unrelatedQuota}},
    decoy:{id:'decoy', exports:{unrelatedQuota}},
    admission:{id:'admission',exports:{requestClientAtom}},
  };
  runtime.m = {quota:function(){ throw Error('Factory must not execute'); let quota=(0,r.un)(root,({get:read})=>{const account=read(auth),usage=read(rate);return account.authMethod===`chatgpt`&&account.authenticatedAccountId===usage.account_id&&usage.user_id&&usage.plan_type&&usage.rate_limit?.allowed!==!1;}); n.d(exports,{}, {nativeQuota:quota,unrelatedQuota}); }};
  runtime.c.usage={id:'usage',exports:{unrelatedQuota}};
  runtime.m.usage=function(){throw Error('Factory must not execute');let usage=(0,r.un)(root,({get:read})=>{const account=read(auth),usage=read(rate);return account.authMethod===`chatgpt`&&account.authenticatedAccountId===usage.account_id&&usage.user_id&&usage.plan_type&&usage.rate_limit?.allowed===!0?usage:null;});};
  runtime.m.admission=function(){throw Error('Factory must not execute');'pendingConfigReadRequests getAppServerVersion enqueueRequest mcp-request';};
  let sendBlocked, disposeSendGate;
  const reserveBlock = {init:false};
  const graphs = new WeakMap();
  if (mountedQuota) {
    // The native send-reason family captures the original subscription atom
    // before Bridge attaches. Resolve-only changes cannot notify this reader.
    const capturedQuota = quota.resolve(globalNode,chain);
    const sendReasons = {read:get=>[
      get(reserveBlock) && 'reserve-limit',
      get(capturedQuota) && 'usage-limit',
    ].filter(Boolean).join(',')};
    sendBlocked = store.get(sendReasons);
    disposeSendGate = store.sub(sendReasons, () => {sendBlocked = store.get(sendReasons);});
    graphs.set(store,blocks);
    const getGraph = eval('(function(e){let t=graphs.get(e),n=t[24];return n?n(t,e):t})');
    runtime.c.jotai = {id:'jotai',exports:{getGraph}};
    runtime.m.jotai = function(){throw Error('Factory must not execute');'INTERNAL_onInit no atom init atom not writable';};
  }
  w.__fixtureRuntimeModule={__webpack_require__:runtime};
  const source=fs.readFileSync('crates/bridge-codex/src/native-route.js','utf8')
    .replace(/const sharedModule = await load\('shared',[\s\S]*?\n  \}\);/, 'const sharedModule = loadedExports(globalThis.__fixtureRuntimeModule);')
    .replace(/const primaryModule = await load\('primary',[\s\S]*?const primary = primaryResolutions.get\(primaryModule\);/, 'const primary=await resolvePrimaryModule(sharedModule,shared,"https://bridge.test/runtime.js");if(!primary?.quotaAtom)throw Error("Live module quota discovery failed");if(quotaFromSource(globalThis.__fixturePrimary,globalThis.__fixturePrimarySource,shared.globalScopeAtom)!==primary.quotaAtom)throw Error("ESM quota discovery regressed");');
  try {
    await w.eval(fs.readFileSync('crates/bridge-codex/src/provider-admission.js','utf8'));
    const realAdmission=w.__shtabiumInstallProviderAdmission;
    // Queue/remote admission has its own cross-window regression fixture.
    // Keep these creation/history/quota assertions independent of its I/O.
    let syncFocus=async()=>{}, providerBlocked=false;
    const switchReservations = new Set();
    w.__shtabiumInstallProviderAdmission=client=>({engineVersion:client.getAppServerVersion(),hasUnconfirmedRequest:()=>providerBlocked,
      switchBlocked:async()=>providerBlocked || switchReservations.size>0,
      reserveSwitch:async(_thread,operation,isIdle)=>{
        if(providerBlocked || switchReservations.size || !await isIdle())throw Object.assign(Error('Chat is busy'),{admissionBlocked:true});
        switchReservations.add(operation);
        return ()=>switchReservations.delete(operation);
      },syncFocus:async()=>syncFocus(),rememberThread:()=>{},dispose:()=>{},protocol:(_method,params,options,execute)=>execute(options,params),operation:async(method,params,execute,operation)=>{
        if(method==='thread/resume' && params.threadId==='external' && switchReservations.size && !switchReservations.has(operation))
          throw Error('Chat is busy');
        return execute();
      }});
    if (!mountedQuota) {
      // Current Codex uses memo hooks, direct factory calls and signals.
      const currentGlobal=root.__reactContainer$test.stateNode.current;
      const hidden=hiddenFiber.memoizedState;
      hiddenFiber.memoizedState=null;
      visibleFiber.memoizedState.memoizedState=[localScope,[]];
      currentGlobal.memoizedState.memoizedState=[globalScope,[]];
      const legacyFactory=runtime.m.quota;
      runtime.m.quota=function(){throw Error('Factory must not execute');let quota=r.u(a.u,({get:read})=>{const account=read(auth),usage=read(rate);return account.authMethod==='chatgpt'&&account.authenticatedAccountId===usage.account_id&&account.userId===usage.user_id&&account.plan===usage.plan_type&&usage.rate_limit?.allowed!==!1;});};
      Object.defineProperty(runtime.c.quota.exports,'nativeQuota',{configurable:true,get:()=>quota});
      delete globalNode.store;
      globalNode.graph={get:store.get};
      await w.eval(source);
      const current=w.__shtabiumNativeRoute;
      assert.equal((await current.capabilities()).capabilities.read_route,true);
      assert.equal((await current.metadata()).thread_id,'external');
      const read=rpc.sendRequest, conversation=rpc.getConversation;
      rpc.sendRequest=async()=>({thread:{id:'external',status:{type:'active'}}});
      rpc.getConversation=async()=>({threadRuntimeStatus:{type:'active'},latestTurnStartMessageId:'running'});
      assert.equal((await current.switchAvailability('external')).response,'running');
      rpc.sendRequest=read;rpc.getConversation=conversation;
      routeValue.pathname='/dots/new';routeValue.routeConversationId=null;
      assert.equal((await current.metadata()).composer_id,'draft');
      assert.equal((await current.prepare('signals','draft')).composer_id,'draft');
      const arm=await current.arm('signals','shtabium_bridge_thread_'+'a'.repeat(64),{},'gpt-6-astra');
      assert.equal(arm.creation,'deferred-until-submit');
      assert.equal(w.document.documentElement.dataset.shtabiumRoute,'external');
      await current.disarm('draft');
      assert.equal(starts,0);
      assert.equal(quota.resolve,originalResolve);
      current.dispose();
      assert.equal(reads,1);
      reads=0;
      routeValue.pathname='/local/external';routeValue.routeConversationId='external';
      delete globalNode.graph;globalNode.store=store;
      runtime.m.quota=legacyFactory;
      hiddenFiber.memoizedState=hidden;
      visibleFiber.memoizedState.memoizedState={current:localScope};
      currentGlobal.memoizedState.memoizedState={current:globalScope};
    }
    await w.eval(source);
    const capabilityReport = await w.__shtabiumNativeRoute.capabilities();
    assert.equal(capabilityReport.schema, 1);
    assert.equal(capabilityReport.route.state, 'discovered');
    assert.equal(capabilityReport.capabilities.read_route, true);
    assert.equal(capabilityReport.capabilities.intercept_native_creation, true);
    assert.equal(capabilityReport.capabilities.protocol_thread_operations, false);
    assert.equal(unrelatedQuota.resolve().init,false,'unrelated global atoms retain their original behavior');
    assert.equal(
      quota.resolve({}, new Map()),
      originalAtom,
      'a scope without native contexts falls back to native quota resolution',
    );
    assert.equal(localScope.get(quota),true,'unacknowledged route retains the native quota gate');
    await w.__shtabiumNativeRoute.metadata();
    assert.equal(localScope.get(quota),false,'only acknowledged external route releases quota');
    if (mountedQuota) {
      assert.equal(sendBlocked,'','the already mounted native Send and Enter reader is notified');
      const alternate = createStore();
      graphs.set(alternate.store,alternate.blocks);
      const alternateGate = {read:get=>get(originalAtom)};
      let alternateBlocked = alternate.store.get(alternateGate);
      const unsubscribe = alternate.store.sub(alternateGate, () => {
        alternateBlocked = alternate.store.get(alternateGate);
      });
      const notify = () => { for (const watch of routeWatchers) watch({get:globalScope.get}); };
      try {
        assert.equal(alternateBlocked,true,'the inactive store retains its own native quota');
        globalNode.store=alternate.store;
        notify();
        assert.equal(alternateBlocked,false,'the newly active store updates its already mounted reader');
        assert.equal(sendBlocked,'usage-limit','the previous store restores native quota');
      } finally {
        globalNode.store=store;
        notify();
        unsubscribe();
      }
      assert.equal(sendBlocked,'','return to the original store reactivates its mounted reader');
      assert.equal(alternateBlocked,true,'moving away restores the alternate store before disposal');
      for (let n=0;n<100;n++) {
        const replacement = createStore();
        graphs.set(replacement.store,replacement.blocks);
        globalNode.store=replacement.store;
        notify();
        assert.equal(w.__shtabiumNativeRoute.performanceDiagnostics().quotaStores,1);
      }
      globalNode.store=store;
      notify();
      assert.equal(w.__shtabiumNativeRoute.performanceDiagnostics().quotaReaders,1);

    }
    await w.__shtabiumNativeRoute.navigate('child');
    assert.equal(mappings,0);
    assert.equal(routeValue.clientThreadId,'draft');
    assert.equal(navigation.at(-1).path,'/local/child');
    assert.deepEqual(JSON.parse(JSON.stringify(navigation.at(-1).threadSelection)),{kind:'local',conversationId:'child',hostId:'local'});
    routeValue.clientThreadId='local:source';routeValue.routeConversationId='child';
    await w.__shtabiumNativeRoute.navigate('child');
    assert.equal(mappings,1,'only legacy saved aliases are repaired to the child itself');
    routeValue.clientThreadId='draft';routeValue.routeConversationId='external';
    const cleanup=[];
    rpc.archiveConversation=async(thread,options)=>{cleanup.push(['archive',thread]);assert.deepEqual(JSON.parse(JSON.stringify(options)),{cleanupWorktree:false,useAppServerPins:false,silent:true})};
    rpc.deleteArchivedConversation=async thread=>{cleanup.push(['delete',thread]);return [thread]};
    await w.__shtabiumNativeRoute.deleteSource('source');
    assert.deepEqual(cleanup,[['archive','source'],['delete','source']]);
    rpc.deleteArchivedConversation=async()=>[];
    await assert.rejects(()=>w.__shtabiumNativeRoute.deleteSource('source'),/not acknowledged/);
    rpc.unarchiveConversation=async(thread,options)=>{cleanup.push(['restore',thread]);assert.equal(options.restorePin,false)};
    rpc.deleteArchivedConversation=async()=>{throw Error('forked history still references it')};
    await assert.rejects(()=>w.__shtabiumNativeRoute.deleteSource('source'),/forked history/);
    assert.deepEqual(cleanup.at(-1),['restore','source']);
    // Exercise the real retained Rust RPC script with native Stop promises that
    // hang/reject/throw, and with Stop unavailable. No source read/resume is allowed.
    if (process.env.BRIDGE_FORK_PROBE_SCRIPT) {
      const originalSend=rpc.sendRequest, originalGet=rpc.getConversation;
      w.location.href='app://-/index.html';
      let forkCalls=0, childReads=0, stopCalls=0, sourceReads=0;
      // Like the installed Desktop client: reading a method result before
      // awaiting it yields a callable remote proxy, never a plain object.
      const remote = value => new Proxy(function(){}, {get:(_t,key)=>key==='then'
        ? Promise.resolve(value).then.bind(Promise.resolve(value))
        : remote(value?.[key])});
      rpc.getConversation=thread=>{
        if(thread==='external')sourceReads++;
        return remote(thread==='child'
          ? {cwd:'C:/work',latestModel:'native-model',latestThreadSettings:{model:'native-model',approvalPolicy:'on-request',sandboxPolicy:{type:'workspaceWrite'}}}
          : {cwd:'C:/work',latestModel:'native-model',latestTurnStartMessageId:'response-1',threadRuntimeStatus:{type:'active',activeFlags:['waitingOnApproval']}});
      };
      rpc.sendRequest=async(method,params)=>{
        assert.equal(method,'thread/read','fork context uses the native metadata-only read');
        assert.equal(params.includeTurns,false,'fork context must not request conversation turns');
        if(params.threadId==='external')return {thread:{id:'external',cwd:'C:/work',model:'native-model',modelProvider:'openai'}};
        assert.equal(params.threadId,'child'); childReads++;
        return {thread:{id:'child',forkedFromId:'external',modelProvider:'openai'}};
      };
      rpc.forkConversationFromLatest=async params=>{
        assert.equal(params.sourceConversationId,'external');
        assert.equal(params.config.model_provider,'openai');
        assert.equal(params.excludeTurns,true,'fork response omits hydrated turns; inherited history remains intact');
        assert.equal(params.cwd,'C:/work','remote cwd must be resolved before IPC');
        structuredClone(params);
        forkCalls++;
        return {status:'created',conversationId:'child',synchronization:{status:'complete'}};
      };
      w.electronBridge={sendMessageFromView:()=>{throw Error('Raw preload bypass must not be used')}};
      const stops=[()=>new Promise(()=>{}),()=>Promise.reject(Error('Stop refused')),()=>{throw Error('Stop failed')},null];
      for(const [index,stop] of stops.entries()) {
        rpc.interruptConversation=stop ? (thread,reason)=>{stopCalls++;assert.equal(thread,'external');assert.equal(reason,'user-stop');return stop();} : undefined;
        assert.equal(await w.__shtabiumNativeRoute.requestStopForFork('external','stale','old-response'),false);
        const accepted=await w.__shtabiumNativeRoute.requestStopForFork('external','stop-'+index,'response-1');
        assert.equal(accepted,index<2);
        if(accepted)assert.equal(await w.__shtabiumNativeRoute.requestStopForFork('external','stop-'+index,'response-1'),true);
        w.__shtabiumDesktopProbeOperations?.clear();
        for(let retry=0;retry<2;retry++) {
          const reply=await w.eval(process.env.BRIDGE_FORK_PROBE_SCRIPT);
          assert.equal(reply.status,'completed',JSON.stringify({index,forkCalls,childReads,reply}));assert.equal(reply.result.thread.id,'child');
        }
        assert.equal(forkCalls,index+1,'reconciliation must not create a duplicate fork');
      }
      assert.equal(stopCalls,3,'native Stop is scoped and deduplicated');
      assert.equal(childReads,4);
      const readsBeforeForkContext=sourceReads;
      assert.deepEqual(
        JSON.parse(JSON.stringify(await w.__shtabiumNativeRoute.forkContext('external'))),
        {cwd:'C:/work',model:'native-model',provider:'shtabium_bridge_thread_test'},
      );
      assert.equal(sourceReads,readsBeforeForkContext,'fork context does not hydrate the full source conversation');
      delete rpc.forkConversationFromLatest;
      rpc.sendRequest=originalSend;rpc.getConversation=originalGet;
      delete rpc.interruptConversation;delete w.electronBridge;
      w.location.href='https://bridge.test';
    }
    const reactQuota = () => store.get(quota.resolve(globalNode,new Map([[globalToken.id,globalNode]])));
    const checkLiveQuotaRecovery=async()=>{
      const originalQuota=store.get(originalAtom);
      const button=w.document.createElement('button');button.type='submit';
      button.__reactFiber$test={return:visibleFiber};visibleHost.append(button);
      let otherBlock=false,submitted=0,refreshes=0;
      const render=()=>{const disabled=otherBlock||reactQuota();if(button.disabled!==disabled)button.disabled=disabled;};
      afterStoreSet=()=>{refreshes++;render();};
      const submit=()=>{if(!button.disabled)submitted++;};
      button.addEventListener('click',submit);
      const enter=e=>{if(e.key==='Enter'&&!e.shiftKey&&!e.isComposing)submit();};
      visibleHost.addEventListener('keydown',enter);
      try{
        values.set(originalAtom,false);render();
        assert.equal(button.disabled,false);
        const notify=()=>{for(const watch of routeWatchers)watch({get:globalScope.get});};
        notify();
        const before=refreshes;
        values.set(originalAtom,true);notify();
        assert.ok(refreshes>before,'quota changes proactively refresh readers before any disabled mutation');
        assert.equal(button.disabled,false);
        values.set(originalAtom,true);
        button.disabled=true;
        await new Promise(resolve=>setTimeout(resolve,15));
        assert.equal(button.disabled,false,'background native quota refresh must recompute the external composer');
        assert.equal(submitted,0,'repair never submits a turn by itself');
        button.disabled=true;
        button.dispatchEvent(new w.MouseEvent('pointerdown',{bubbles:true}));
        assert.equal(button.disabled,false,'disabled pointer attempt refreshes the native scoped selector');
        button.click();assert.equal(submitted,1,'the original user click submits once');
        button.disabled=true;
        visibleHost.firstChild.dispatchEvent(new w.KeyboardEvent('keydown',{key:'Enter',bubbles:true}));
        assert.equal(button.disabled,false,'Enter recovers before native submission handling');
        assert.equal(submitted,2,'the original user Enter submits once');
        values.set(originalAtom,false);
        button.disabled=true;
        button.dispatchEvent(new w.MouseEvent('pointerdown',{bubbles:true}));
        assert.equal(button.disabled,false,'stale readers recover even if native quota is allowed');
        const replacement=w.document.createElement('button');replacement.disabled=true;
        replacement.__reactFiber$test={return:visibleFiber};
        visibleHost.append(replacement);
        const beforeReplacement=refreshes;
        await new Promise(resolve=>setTimeout(resolve,15));
        assert.ok(refreshes>beforeReplacement,'already-disabled replacement triggers refresh without an attribute mutation');
        replacement.remove();
        const originalProps=visibleFiber.memoizedProps;
        const beforeModel=refreshes;
        visibleFiber.memoizedProps={...originalProps,activeCollaborationMode:{settings:{model:'changed-native-model'}}};
        const marker=w.document.createElement('span');visibleHost.append(marker);
        await new Promise(resolve=>setTimeout(resolve,15));
        assert.ok(refreshes>beforeModel,'model change refreshes the existing composer without a quota change');
        visibleFiber.memoizedProps=originalProps;marker.remove();
        const originalNode=localScope.node,beforeRemount=refreshes;
        localScope.node={...originalNode};
        visibleHost.append(marker);
        await new Promise(resolve=>setTimeout(resolve,15));
        assert.ok(refreshes>beforeRemount,'same-chat composer replacement refreshes new scoped readers');
        localScope.node=originalNode;marker.remove();
        otherBlock=true;button.disabled=true;
        button.dispatchEvent(new w.MouseEvent('pointerdown',{bubbles:true}));
        assert.equal(button.disabled,true,'other native gates remain disabled');
        assert.equal(submitted,2);
        const blockedRefreshes=refreshes;
        await new Promise(resolve=>setTimeout(resolve,15));
        assert.ok(refreshes-blockedRefreshes<=4,'a genuine blocker must not cause a refresh loop');
      }finally{
        values.set(originalAtom,originalQuota);
        afterStoreSet=()=>{};visibleHost.removeEventListener('keydown',enter);button.remove();
      }
    };
    assert.equal(reactQuota(),false,'React global-chain subscription must release Send and Enter too');
    if (!mountedQuota) await checkLiveQuotaRecovery();
    routeValue.hostId='remote';
    assert.equal(localScope.get(quota),true,'remote host never inherits a local quota bypass');
    assert.equal(reactQuota(),true,'global reader also preserves remote quota');
    routeValue.hostId=null;
    routeValue.pathname='/chat';
    assert.equal(reactQuota(),true,'ChatGPT route keeps native quota');
    await assert.rejects(w.__shtabiumNativeRoute.metadata(), /Select a local chat/);
    routeValue.pathname='/local/external';
    assert.equal(w.document.documentElement.dataset.shtabiumRoute,'external');
    await w.__shtabiumNativeRoute.metadata();
    assert.equal(reads,1,'menu refresh must not republish native thread state');
    // Dots saved routes may not populate routeConversationId even though the
    // route thread and its confirmed external provider are authoritative.
    routeValue.pathname='/dots/thread/external';
    routeValue.routeConversationId=null;
    assert.equal(localScope.get(quota),false,'external Dots route releases the native quota gate without routeConversationId');
    assert.equal(reactQuota(),false,'external Dots route keeps Send and Enter available');
    if (!mountedQuota) await checkLiveQuotaRecovery();
    routeValue.pathname='/local/external';
    routeValue.routeConversationId='external';
    const getConversation = rpc.getConversation;
    let resolveUsage;
    rpc.getConversation = () => new Promise(resolve => { resolveUsage = resolve; });
    const pendingMetadata = w.__shtabiumNativeRoute.metadata();
    routeValue.routeConversationId='native';routeValue.pathname='/local/native';
    resolveUsage(null);
    await assert.rejects(pendingMetadata, /Selected chat changed/);
    rpc.getConversation = getConversation;
    assert.equal(localScope.get(quota),true,'native route stays blocked before and after metadata');
    assert.equal(reactQuota(),true,'React Send and Enter restore the native quota gate');
    await w.__shtabiumNativeRoute.metadata();
    assert.equal(localScope.get(quota),true);
    assert.equal(w.document.documentElement.dataset.shtabiumRoute,'native');
    routeValue.routeConversationId=null;routeValue.pathname='/';
    assert.equal(localScope.get(quota),true,'fresh composer preference is not engine acknowledgment');
    const composerFiber=visibleFiber;
    composerFiber.memoizedProps={selectedProject:{type:'local',projectId:'project'},activeCollaborationMode:{mode:'default',settings:{model:'gpt-6.1-sol'}},serviceTier:null};
    composerFiber.updateQueue={memoCache:{data:[[{shouldSendPermissionOverrides:true,agentMode:'workspace-write',permissionProfileId:'workspace-write',shouldUseAppServerPermissionDefault:false,permissionOverrideThreadSettings:null},{workspaceRootsForSubmit:['C:/work'],composerMode:'local'}]]}};
    let native= w.__shtabiumNativeRoute;
    const provider='shtabium_bridge_thread_'+'a'.repeat(64);
    // A projectless composer with no private React memo cache is valid.
    delete composerFiber.updateQueue;
    composerFiber.memoizedProps={};
    for (let n=0;n<12;n++) {
      await native.prepare('toggle-'+n);
      await native.arm('toggle-'+n,provider,{},'gpt-6-astra');
      assert.equal(reactQuota(),false,'fresh route releases the global-chain quota reader');
      if(n===0&&!mountedQuota)await checkLiveQuotaRecovery();
      if (mountedQuota) assert.equal(sendBlocked,'');
      assert.equal(starts,0); assert.equal(turns,0);
      await native.disarm();
      assert.equal(w.document.documentElement.dataset.shtabiumRoute,'native');
      assert.equal(localScope.get(quota),true);
      assert.equal(reactQuota(),true);
      if (mountedQuota) assert.equal(sendBlocked,'usage-limit','return to Native restores its send blocker');
    }
    // Hosted -> BYOK re-arms the same draft while its native props and
    // external marker remain unchanged. The composer and global UI readers
    // can be backed by separate stores.
    await native.prepare('hosted-draft');
    await native.arm('hosted-draft',provider,{},'gpt-6-astra');
    const globalStore = globalNode.store;
    const originalLocalStore = localNode.store;
    const localValues = new Map();
    localNode.store = {
      get: atom => localValues.get(atom) ?? globalStore.get(atom),
      set: (atom, value) => localValues.set(atom, value),
    };
    // Observe the remount before switching providers so its own invalidation
    // cannot satisfy the assertion for the subsequent re-arm.
    for (const watch of routeWatchers) watch({get:globalScope.get});
    let globalWrites = 0;
    afterStoreSet = () => globalWrites++;
    await native.prepare('byok-draft');
    await native.arm('byok-draft','shtabium_bridge_thread_'+'b'.repeat(64),{},'deepseek-v4-pro');
    assert.ok(globalWrites > 0, 're-arming an external draft invalidates the global Send and Enter readers');
    assert.equal(reactQuota(),false);
    if (mountedQuota) {
      assert.equal(sendBlocked,'','switching from hosted to BYOK keeps the mounted reader released');
      store.set(reserveBlock,true);
      assert.equal(sendBlocked,'reserve-limit','an independent native send blocker remains effective');
      await native.prepare('hosted-again');
      await native.arm('hosted-again',provider,{},'gpt-6-astra');
      await native.prepare('byok-again');
      await native.arm('byok-again','shtabium_bridge_thread_'+'b'.repeat(64),{},'deepseek-v4-pro');
      assert.equal(sendBlocked,'reserve-limit');
      store.set(reserveBlock,false);
      assert.equal(sendBlocked,'');
    }
    assert.equal(starts,0);
    assert.equal(turns,0);
    afterStoreSet = () => {};
    localNode.store = originalLocalStore;
    await native.disarm();
    assert.equal(reactQuota(),true);
    // The privileged call must restore the actual composer while the UI's
    // saved cross-world preference still says external.
    setExternalDefault();
    await native.prepare('return-before-preference');
    syncFocus=async()=>{throw Error('Focus configuration is temporarily unavailable');};
    await native.arm('return-before-preference',provider,{},'gpt-6-astra');
    assert.equal(w.document.documentElement.dataset.shtabiumRoute,'external');
    assert.equal((await native.armedStatus('return-before-preference')).state,'committed');
    const returningDraft=routeValue.clientThreadId;
    assert.equal((await native.disarmStatus(returningDraft,'not-delivered')).state,'not_started');
    assert.equal((await native.disarm(returningDraft,'not-delivered')).state,'not_started');
    assert.equal(w.document.documentElement.dataset.shtabiumRoute,'external','a late sealed return cannot change the active route');
    // Simulate an acknowledged mutation whose CDP reply never reached the helper.
    await native.disarm(returningDraft,'reply-lost');
    const receipt=await native.disarmStatus(returningDraft,'reply-lost');
    assert.equal(receipt.state,'committed');
    assert.equal(receipt.released_arm,'return-before-preference');
    await assert.rejects(native.disarmStatus('another-draft','reply-lost'),/operation identity changed/);
    assert.equal((await native.capabilities()).provider_admission.error,'Focus configuration is temporarily unavailable');
    syncFocus=async()=>{};
    await native.prepare('return-while-focus-pending');
    await native.arm('return-while-focus-pending',provider,{},'gpt-6-astra');
    let releaseFocus;
    syncFocus=()=>new Promise(resolve=>{releaseFocus=resolve;});
    const disarming=native.disarm();
    try {
      assert.equal(await Promise.race([disarming,new Promise(resolve=>setTimeout(resolve,150,'waiting'))]),true,
        'returning to Codex is acknowledged while focus synchronization is queued');
    } finally { releaseFocus?.(); }
    syncFocus=async()=>{};
    assert.equal(w.document.documentElement.dataset.shtabiumRoute,'native');
    assert.equal(w.document.documentElement.dataset.shtabiumRouteIntent,undefined);
    assert.equal(reactQuota(),true);
    w.localStorage.removeItem(scopedPreference);
    await native.prepare('wrong-composer');
    routeValue.clientThreadId='another-draft';
    await assert.rejects(native.arm('wrong-composer',provider,{},'gpt-6-astra'),/Selected composer changed/);
    assert.equal((await native.armedStatus('wrong-composer')).state,'rejected');
    await assert.rejects(native.disarm('draft'),/Selected composer changed/);
    assert.equal(routeValue.clientThreadId,'another-draft');
    await native.disarm();
    await native.prepare('late-arm');
    assert.equal(await native.armedStatus('late-arm'),null);
    await assert.rejects(native.arm('late-arm',provider,{},'gpt-6-astra'),/Prepared composer unavailable/);
    await native.prepare('byok-custom-model');
    await native.arm('byok-custom-model',provider,{},'anthropic/claude-sonnet-4-5');
    assert.equal((await native.armedStatus('byok-custom-model')).state,'committed',
      'provider-defined BYOK model IDs are valid fresh routes');
    await native.disarm();
    routeValue.clientThreadId='draft';
    await native.prepare('draft-selection');
    await native.arm('draft-selection',provider,{model_providers:{[provider]:{wire_api:'responses'}},'features.code_mode_only':true,'features.code_mode_only_strict_3p_tools':true,'features.code_mode_tool_search':true},'gpt-6-astra');
    assert.equal(starts,0,'selecting provider cannot create a chat');assert.equal(turns,0);
    assert.equal((await native.metadata()).thread_id,null);
    assert.equal(w.document.documentElement.dataset.shtabiumRoute,'external');
    assert.equal(localScope.get(quota),false,'authorized draft route releases only its quota gate');
    const input=[{type:'text',text:'Write a parser'}];let mapped=0;
    assert.equal((await native.armedStatus('draft-selection')).operation_id,'draft-selection');
    const secondHandle=new NativeHandle();
    // Native callers can borrow another handle sharing this getter prototype.
    const sending=secondHandle.startConversation({input,initialTitle:'Write a parser',cwd:'C:/work',sandbox:'workspace-write',collaborationMode:{mode:'default',settings:{model:'gpt-6.1-sol'}},config:{unrelated:true,features:{unrelated_feature:false,code_mode_only:false},'features.code_mode_only':false,model_providers:{unrelated_provider:{name:'Preserved'}}}},{clientThreadId:'draft',afterConversationCreated:()=>mapped++});
    await new Promise(resolve=>setTimeout(resolve,0));
    assert.equal(starts,1);assert.equal(turns,0,'native turn waits for privileged route acknowledgment');
    assert.equal(lastParams.input,input,'native prompt is retained without copying/replay');assert.equal(lastParams.initialTitle,'Write a parser');assert.equal(lastParams.cwd,'C:/work');assert.equal(lastParams.sandbox,'workspace-write');assert.equal(lastParams.config.unrelated,true);assert.equal(lastParams.config.model_provider,provider);assert.equal(lastParams.collaborationMode.settings.model,'gpt-6-astra');
    assert.equal(lastParams.config.features.unrelated_feature,false);
    for(const flag of ['code_mode_only','code_mode_only_strict_3p_tools','code_mode_tool_search'])assert.equal(lastParams.config['features.'+flag],true);assert.equal(lastParams.config.features.code_mode_only,undefined);
    assert.equal(lastParams.config.model_providers.unrelated_provider.name,'Preserved');
    assert.equal((await native.created()).thread_id,'created-on-send');
    const duplicateSending=rpc.startConversation({input},{clientThreadId:'draft'});
    await assert.rejects(()=>native.disarm(),/pending/);
    await assert.rejects(()=>native.acknowledge('wrong-child',provider),/mismatch/);
    await native.acknowledge('created-on-send',provider);await sending;await duplicateSending;
    assert.equal(JSON.stringify(await native.armedStatus('draft-selection')), JSON.stringify({operation_id:'draft-selection',state:'committed',composer_id:'draft',provider_id:provider,model:'gpt-6-astra'}));
    assert.equal(turns,1);assert.equal(mapped,1);assert.equal(starts,1);assert.equal(await native.created(),null);
    assert.equal(w.document.documentElement.dataset.shtabiumRoute,'external','acknowledged fresh route stays external until native navigation settles');
    assert.equal(localScope.get(quota),false,'acknowledged fresh route keeps the external quota gate released during navigation');
    routeValue.clientThreadId='cancel-draft';
    await native.prepare('cancel-selection');await native.arm('cancel-selection',provider,{},'gpt-6-astra');await native.disarm();
    assert.equal(starts,1,'returning Native sends nothing');

    // Same-thread lifecycle: realistic top-level effective settings, stale
    // nested provider metadata, native history hydration and no coding turn.
    const originalSend = rpc.sendRequest, originalGet = rpc.getConversation;
    const startsBeforeSwitch = starts, turnsBeforeSwitch = turns;
    routeValue.pathname='/dots/thread/external';routeValue.routeConversationId='external';routeValue.clientThreadId='external';
    const sandbox={type:'workspaceWrite',writableRoots:['C:/work'],networkAccess:false,excludeSlashTmp:false,excludeTmpdirEnvVar:false};
    const history=[{id:'turn-one',status:'completed',items:[{id:'message-one',type:'userMessage',content:[{type:'text',text:'synthetic history'}]}]}];
    let effectiveProvider='openai', effectiveModel='native-model', resumeState='resumed';
    let switching='success', mutations=0, detached=0, hydrations=0, lostRelease, paged=false, historyReads=0, historicalPermissions=null;
    const older={id:'older-turn',status:'completed',items:[{id:'older-message',type:'userMessage',content:[{type:'text',text:'older synthetic history'}]}]};
    const reply=()=>({...paged?{turnsBackwardsCursor:'older',initialTurnsPage:{data:structuredClone(history),nextCursor:'older'}}:{},thread:{id:'external',modelProvider:'openai',turns:paged?[]:structuredClone(history).reverse()},
      cwd:'C:/work',model:effectiveModel,modelProvider:effectiveProvider,approvalPolicy:'on-request',sandbox:structuredClone(sandbox),
      approvalsReviewer:'user',activePermissionProfile:null,runtimeWorkspaceRoots:['C:/work']});
    rpc.getConversation=async()=>({resumeState,threadRuntimeStatus:{type:'idle'},latestThreadSettings:{...reply(),modelProvider:undefined,sandboxPolicy:structuredClone(sandbox)},currentPermissions:{approvalPolicy:'on-request',sandboxPolicy:structuredClone(historicalPermissions??sandbox),approvalsReviewer:'user',activePermissionProfile:null,runtimeWorkspaceRoots:['C:/work']}});
    rpc.sendRequest=async(method,params)=>{
      if(method==='thread/turns/list'){
        assert.equal(params.threadId,'external');assert.equal(params.sortDirection,'asc');historyReads++;
        if(params.itemsView==='notLoaded'){
          const identities=turns=>turns.map(({id,status})=>({id,status,items:[],itemsView:'notLoaded'}));
          if(!paged)return {data:identities(history),nextCursor:null};
          return params.cursor===null?{data:identities([older]),nextCursor:'next'}:{data:identities(history),nextCursor:switching==='cursor-loop'?'next':null};
        }
        assert.equal(params.itemsView,'full');
        if(!paged)return {data:structuredClone(history),nextCursor:null};
        return params.cursor===null?{data:[structuredClone(older)],nextCursor:'next'}:{data:structuredClone(history),nextCursor:switching==='cursor-loop'?'next':null};
      }
      assert.equal(method,'thread/read');
      return {thread:{id:params.threadId,modelProvider:effectiveProvider,status:{type:'idle'}}};
    };
    assert.equal(await native.portableHistory('external'),null);
    // A restart can leave visible turns but no marker or private sidecar.
    const manual=await native.portableHistory('external',true);
    assert.equal(manual.thread.id,'external');
    assert.ok(manual.thread.turns.length>0);
    paged=true;
    history[0].items.push({type:'contextCompaction',encrypted_content:'never-export'});
    const recovered=await native.portableHistory('external');
    assert.equal(recovered.thread.turns.length,2);
    assert.ok(JSON.stringify(recovered).includes('older synthetic history'));
    assert.ok(!JSON.stringify(recovered).includes('never-export'));
    history[0].status = 'failed';
    const failedTurn = await native.portableHistory('external',true,true);
    assert.ok(failedTurn.thread.turns.some(turn=>turn.status==='failed'),'a failed turn still permits context preparation');
    history[0].status = 'inProgress';
    await assert.rejects(native.portableHistory('external'));
    const activeFork = await native.portableHistory('external',false,true);
    assert.equal(activeFork.omitted,true);
    assert.ok(!activeFork.thread.turns.some(turn=>turn.status==='inProgress'));
    history[0].status = 'completed';
    history[0].items.pop(); paged=false; historyReads=0;
    let stopsBeforeDetach=0;
    rpc.interruptConversation=async()=>{stopsBeforeDetach++;};
    rpc.unsubscribeInactiveConversation=async()=>{detached++;resumeState='needs_resume';};
    rpc.resumeThread=async params=>{
      assert.ok(params.modelProvider,'receipt checks must never invoke bare thread/resume');
      if(params.modelProvider){
        if(switching==='admission-race')
          throw Object.assign(Error('Provider admission closed before dispatch'),{delivery:{stage:'not-sent'},admissionBlocked:true});
        if(switching==='config-not-sent') {
          routeValue.pathname='/dots/thread/another-chat';
          throw Object.assign(Error('Workspace configuration failed'),{delivery:{stage:'not-sent'}});
        }
        mutations++;
        assert.equal(params.threadId,'external');assert.equal(params.cwd,'C:/work');
        assert.equal(params.approvalPolicy,'on-request');assert.equal(params.sandbox,'workspace-write');
        if(switching==='rejected-reset' || switching==='rejected-policy-drift'){
          sandbox.writableRoots=[];
          if(switching==='rejected-policy-drift') sandbox.networkAccess=true;
          throw Object.assign(Error('Provider mismatch'),{jsonRpcCode:-32600});
        }
        if(switching==='rejected')throw Object.assign(Error('This chat uses its original provider'),{jsonRpcCode:-32600});
        if(switching!=='ignored'){effectiveProvider=params.modelProvider;effectiveModel=params.model;}
        if(switching==='permission-drift') sandbox.networkAccess=true;
        if(switching==='history-drift') history[0].status='failed';
        if(switching==='lost') await new Promise(resolve=>{lostRelease=resolve;});
      }
      return reply();
    };
    rpc.resumeConversation=async params=>{
      assert.equal(params.conversationId,'external');
      assert.equal(params.preserveServerConfiguration,true,'hydration preserves the acknowledged server configuration');
      hydrations++;resumeState='resumed';return {status:'ready'};
    };
    rpc.updateThreadPermissions=async (thread,value)=>{assert.equal(thread,'external');Object.assign(sandbox,structuredClone(value.sandboxPolicy));};
    const switchParams={threadId:'external',modelProvider:provider,model:'gpt-6-astra',config:{}};
    const unsupported=await native.switchThread('direct-queue-no-request-boundary',switchParams);
    assert.equal(unsupported.state,'refused');
    assert.deepEqual({mutations,hydrations,detached},{mutations:0,hydrations:0,detached:0});
    // In-place switches require a host-service facade that identifies the exact
    // high-level resume call before it enters the asynchronous native manager.
    native.dispose();
    nativeService={forHost:()=>rpc};
    shared.v$t=serviceToken;
    w.__fixtureShared=Object.fromEntries(Object.values(shared).map((value,index)=>['switch_bundle_export_'+index,value]));
    runtime.c.shared.exports=w.__fixtureShared;
    await w.eval(source);
    native=w.__shtabiumNativeRoute;

    providerBlocked=true;
    assert.equal(native.switchAdmissionBlocked(),true);
    let switched=await native.switchThread('blocked-before-detach',switchParams);
    assert.equal(switched.state,'refused');
    assert.equal(switched.admissionBlocked,true);
    assert.deepEqual({stopsBeforeDetach,mutations,hydrations,detached},{stopsBeforeDetach:0,mutations:0,hydrations:0,detached:0});
    providerBlocked=false;
    const schedule=w.setTimeout;
    w.setTimeout=(callback,delay,...args)=>schedule.call(w,callback,delay===5000?15:delay,...args);
    const sendWithHistory=rpc.sendRequest;
    rpc.sendRequest=async(method,params)=>method==='thread/read'
      ? new Promise(()=>{})
      : sendWithHistory(method,params);
    switched=await native.switchThread('baseline-read-stalled',switchParams);
    assert.equal(switched.state,'refused');
    assert.equal(switched.readTimedOut,true);
    assert.equal(detached,0);
    assert.equal(mutations,0);
    const unblocked=new w.Event('submit',{bubbles:true,cancelable:true});
    visibleHost.dispatchEvent(unblocked);
    assert.equal(unblocked.defaultPrevented,false,'a stalled observation must release the original send control');
    w.setTimeout=schedule;
    rpc.sendRequest=sendWithHistory;
    const originalResumeThread = rpc.resumeThread;
    let enterSwitchResume, allowSwitchResume;
    const switchResumeEntered=new Promise(resolve=>{enterSwitchResume=resolve;});
    const switchResumeGate=new Promise(resolve=>{allowSwitchResume=resolve;});
    rpc.resumeThread=async request=>{
      enterSwitchResume(request);
      await switchResumeGate;
      return originalResumeThread(request);
    };
    const beforeContextRead = rpc.sendRequest;
    w.setTimeout=(callback,delay,...args)=>schedule.call(w,callback,delay===8000?15:delay,...args);
    let completeContextRead;
    rpc.sendRequest=async(method,params)=>method==='thread/read'
      ? new Promise(resolve=>{completeContextRead=()=>resolve(beforeContextRead(method,params));})
      : beforeContextRead(method,params);
    assert.equal(await native.reserveContext('external','stalled-context-read'),false);
    completeContextRead();
    rpc.sendRequest=beforeContextRead;
    w.setTimeout=schedule;
    assert.equal((await native.switchAvailability('external')).ready,true,'a timed-out context read cannot retain provider admission');
    assert.equal(await native.reserveContext('external','cancelled-review'),true);
    assert.equal((await native.switchAvailability('external')).ready,false);
    await native.releaseContext('cancelled-review');
    assert.equal((await native.switchAvailability('external')).ready,true);
    assert.equal(await native.reserveContext('external','same-id-success'),true);
    const switchingTask=native.switchThread('same-id-success',switchParams);
    const switchRequest=await switchResumeEntered;
    const competingRpc=nativeService.forHost('local');
    await assert.rejects(competingRpc.resumeThread({...switchRequest}),/Chat is busy/);
    const reconnect=await competingRpc.resumeConversation({conversationId:'external',intent:'open',preserveServerConfiguration:true});
    assert.equal(reconnect.status,'not-ready','an automatic reconnect cannot consume a suspended switch permission');
    allowSwitchResume();
    switched=await switchingTask;
    rpc.resumeThread=originalResumeThread;
    assert.equal(switched.state,'committed',JSON.stringify(switched));
    assert.equal(switched.effective.thread.id,'external');
    assert.equal(switched.effective.modelProvider,provider,'top-level provider wins over stale metadata');
    const blocked=new w.Event('submit',{bubbles:true,cancelable:true});visibleHost.dispatchEvent(blocked);
    assert.equal(blocked.defaultPrevented,true,'Send stays blocked until helper commits its scoped credential');
    await native.finishSwitch('same-id-success');
    const allowed=new w.Event('submit',{bubbles:true,cancelable:true});visibleHost.dispatchEvent(allowed);
    assert.equal(allowed.defaultPrevented,false);
    await native.switchThread('same-id-success',switchParams);
    assert.equal(mutations,1,'receipt lookup cannot repeat a provider change');
    assert.equal(stopsBeforeDetach,0,'switching must not stop the chat');
    effectiveProvider='openai';effectiveModel='native-model';switching='ignored';
    switched=await native.switchThread('same-id-ignored',switchParams);
    assert.equal(switched.state,'refused','other subscribers can prevent a provider change');
    assert.equal(switched.effective.modelProvider,'openai');
    const refusedSend=new w.Event('submit',{bubbles:true,cancelable:true});visibleHost.dispatchEvent(refusedSend);
    assert.equal(refusedSend.defaultPrevented,false,'definite refusal releases the original route');
    switching='lost';
    switched=await native.switchThread('same-id-lost',switchParams);
    assert.equal(switched.state,'pending');
    assert.equal(mutations,3);
    await native.switchThread('same-id-lost',switchParams);
    assert.equal(mutations,3,'a missing reply cannot replay the mutation');
    native.dispose();
    assert.equal(switchReservations.has('same-id-lost'),true,'disposal retains a pending cross-window reservation');
    assert.equal(w.__shtabiumNativeRoute,native,'the original receipt and RPC guards survive disposal');
    const pendingSend=new w.Event('submit',{bubbles:true,cancelable:true});
    visibleHost.dispatchEvent(pendingSend);
    assert.equal(pendingSend.defaultPrevented,true);
    await w.eval(source);
    assert.equal(w.__shtabiumNativeRoute,native,'reattachment reuses the pending operation');
    lostRelease();await new Promise(resolve=>setTimeout(resolve,50));
    switched=await native.switchThreadStatus('same-id-lost');
    assert.equal(switched.state,'committed');
    assert.equal(switchReservations.has('same-id-lost'),true,'a native response is not a helper commit');
    await native.finishSwitch('same-id-lost');
    assert.equal(switchReservations.has('same-id-lost'),false);
    for (const scenario of ['permission-drift','history-drift']) {
      effectiveProvider='openai';effectiveModel='native-model';switching=scenario;
      const id='same-id-'+scenario;
      switched=await native.switchThread(id,switchParams);
      assert.equal(switched.state,'uncertain',scenario+' cannot offer a fork or claim success');
      const blocked=new w.Event('submit',{bubbles:true,cancelable:true});visibleHost.dispatchEvent(blocked);
      assert.equal(blocked.defaultPrevented,true);
      sandbox.networkAccess=false;history[0].status='completed';history[0].items[0].content[0].text='synthetic history';
      switched=await native.switchThreadStatus(id);
      assert.equal(switched.state,'committed',JSON.stringify(switched));
      await native.finishSwitch(id);
    }
    effectiveProvider='openai';effectiveModel='native-model';switching='success';paged=true;
    switched=await native.switchThread('same-id-paginated',switchParams);
    assert.equal(switched.state,'committed',JSON.stringify(switched));
    assert.ok(historyReads>=6,'read-only baseline and hydration verify every native history page');
    await native.finishSwitch('same-id-paginated');
    const beforeCursorFailure={detached,hydrations,mutations};
    switching='cursor-loop';
    switched=await native.switchThread('same-id-repeated-cursor',switchParams);
    assert.equal(switched.state,'refused','a broken pagination read cannot authorize a provider mutation');
    assert.equal(starts,startsBeforeSwitch);assert.equal(turns,turnsBeforeSwitch);
    assert.deepEqual({detached,hydrations,mutations},beforeCursorFailure);
    paged=false;effectiveProvider='openai';effectiveModel='native-model';switching='rejected';
    switched=await native.switchThread('same-id-rejected',switchParams);
    assert.equal(switched.state,'refused',JSON.stringify(switched));
    assert.equal(resumeState,'resumed','definite rejection automatically restores the original Desktop chat');
    const rejectedMutations=mutations;
    await native.switchThreadStatus('same-id-rejected');
    assert.equal(mutations,rejectedMutations,'terminal rejection never repeats a provider mutation');
    const restoredSend=new w.Event('submit',{bubbles:true,cancelable:true});visibleHost.dispatchEvent(restoredSend);
    assert.equal(restoredSend.defaultPrevented,false,'original chat is usable after rejection');
    switching='rejected-reset';historicalPermissions={...sandbox,writableRoots:[]};
    switched=await native.switchThread('same-id-rejected-permissions',switchParams);
    assert.equal(switched.state,'refused',JSON.stringify(switched));
    assert.deepEqual(switched.effective.sandbox.writableRoots,['C:/work'],'rollback restores the original write access');
    assert.deepEqual(sandbox.writableRoots,['C:/work']);
    assert.deepEqual(historicalPermissions.writableRoots,[],'historic turn permissions need no store rewrite');
    switching='rejected-policy-drift';
    const conflict='same-id-rejected-policy-drift';
    switched=await native.switchThread(conflict,switchParams);
    assert.equal(switched.state,'blocked_permissions',JSON.stringify(switched));
    const atConflict={mutations,hydrations,detached};
    assert.equal((await native.switchThreadStatus(conflict)).state,'blocked_permissions');
    const existing=w.__shtabiumThreadSwitches.get(conflict);
    existing.state='uncertain';existing.reconcileVersion=4;
    assert.equal((await native.switchThreadStatus(conflict)).state,'blocked_permissions','an older renderer receipt is reconciled after reinjection');
    assert.deepEqual({mutations,hydrations,detached},atConflict,'checking a known permission conflict is read-only');
    assert.deepEqual(sandbox.writableRoots,[]);
    assert.equal(sandbox.networkAccess,true);
    const conflictSend=new w.Event('submit',{bubbles:true,cancelable:true});visibleHost.dispatchEvent(conflictSend);
    assert.equal(conflictSend.defaultPrevented,true);
    sandbox.writableRoots=['C:/work'];sandbox.networkAccess=false;
    assert.equal((await native.switchThreadStatus(conflict)).state,'refused','original settings and history can settle the same receipt');
    assert.deepEqual({mutations,hydrations,detached},atConflict);
    const recoveredSend=new w.Event('submit',{bubbles:true,cancelable:true});visibleHost.dispatchEvent(recoveredSend);
    assert.equal(recoveredSend.defaultPrevented,false);
    const legacy='same-id-rejected-narrowed';
    switching='rejected-policy-drift';
    await native.switchThread(legacy,switchParams);
    const old=w.__shtabiumThreadSwitches.get(legacy);
    assert.equal(old.state,'blocked_permissions');
    old.reconcileVersion=5;
    sandbox.networkAccess=false;sandbox.excludeSlashTmp=true;sandbox.excludeTmpdirEnvVar=true;
    const beforeRecovery={mutations,hydrations,detached};
    switched=await native.switchThreadStatus(legacy);
    assert.equal(switched.state,'refused','a definite refusal with narrower permissions can continue in a native fork');
    assert.deepEqual({mutations,hydrations,detached},beforeRecovery);
    assert.deepEqual(sandbox.writableRoots,[]);
    assert.equal(sandbox.excludeSlashTmp,true);
    assert.equal(sandbox.excludeTmpdirEnvVar,true);
    const beforeNavigation={mutations,hydrations,detached};
    routeValue.pathname='/dots/thread/another-chat';
    switched=await native.switchThread('saved-selection-already-changed',switchParams);
    assert.equal(switched.state,'refused');
    assert.equal(switched.selectionChanged,true);
    assert.deepEqual({mutations,hydrations,detached},beforeNavigation);
    routeValue.pathname='/dots/thread/external';
    const unsubscribe=rpc.unsubscribeInactiveConversation;
    rpc.unsubscribeInactiveConversation=async()=>{
      await unsubscribe();
      routeValue.pathname='/dots/thread/another-chat';
    };
    switched=await native.switchThread('saved-selection-changed-after-detach',switchParams);
    assert.equal(switched.state,'refused',JSON.stringify(switched));
    assert.equal(switched.selectionChanged,true);
    assert.equal(switched.effective.modelProvider,'openai','rollback preserves the original provider');
    assert.equal(mutations,beforeNavigation.mutations,'navigation never dispatches a provider override');
    assert.equal(detached,beforeNavigation.detached+1);
    assert.equal(hydrations,beforeNavigation.hydrations+1);
    assert.equal(routeValue.pathname,'/dots/thread/another-chat','rollback leaves the selected chat open');
    // Older completed receipts may still be present after reinjection.
    const receipts=w.__shtabiumThreadSwitches;
    for(let n=0;n<128;n++)receipts.set('legacy-complete-'+n,{state:'refused'});
    switched=await native.switchThread('after-many-completed-switches',switchParams);
    assert.equal(switched.selectionChanged,true,'finished switches do not exhaust admission');
    assert.equal(await native.retireSwitch('after-many-completed-switches'),true);
    assert.equal(await native.switchThreadStatus('after-many-completed-switches'),null);
    for(let n=0;n<128;n++)receipts.set('unresolved-'+n,{state:'pending'});
    switched=await native.switchThread('at-live-switch-limit',switchParams);
    assert.equal(switched.state,'refused');
    assert.equal(switched.capacityReached,true);
    assert.equal((await native.switchThreadStatus('at-live-switch-limit')).capacityReached,true);
    assert.equal(await native.retireSwitch('unresolved-0'),false,'an unsettled receipt cannot be retired');
    assert.equal(await native.retireSwitch('at-live-switch-limit'),true);
    for(let n=0;n<128;n++){
      receipts.delete('legacy-complete-'+n);
      receipts.delete('unresolved-'+n);
    }
    routeValue.pathname='/dots/thread/external';
    rpc.unsubscribeInactiveConversation=unsubscribe;
    switching='admission-race';
    const beforeAdmissionRace={mutations,hydrations,detached};
    switched=await native.switchThread('not-sent-after-detach',switchParams);
    assert.equal(switched.state,'refused',JSON.stringify(switched));
    assert.equal(switched.admissionBlocked,true);
    assert.equal(switched.effective.modelProvider,'openai');
    assert.equal(mutations,beforeAdmissionRace.mutations);
    assert.equal(detached,beforeAdmissionRace.detached+1);
    assert.equal(hydrations,beforeAdmissionRace.hydrations+1);
    switching='config-not-sent';
    switched=await native.switchThread('workspace-rejected-before-dispatch',switchParams);
    assert.equal(switched.state,'refused',JSON.stringify(switched));
    assert.equal(switched.notSent,true);
    assert.equal(switched.admissionBlocked,false);
    assert.equal(switched.effective.modelProvider,'openai');
    assert.equal(mutations,beforeAdmissionRace.mutations,'workspace failure never sends the override');
    assert.equal(hydrations,beforeAdmissionRace.hydrations+2);
    assert.equal(routeValue.pathname,'/dots/thread/another-chat','rollback cannot take over a different chat');
    routeValue.pathname='/dots/thread/external';
    switching='success';
    w.setTimeout=(callback,delay,...args)=>schedule.call(w,callback,delay===5000?15:delay,...args);
    const beforeStalledVerification={mutations,hydrations};
    rpc.sendRequest=async(method,params)=>method==='thread/turns/list' && hydrations>beforeStalledVerification.hydrations
      ? new Promise(()=>{})
      : sendWithHistory(method,params);
    switched=await native.switchThread('history-read-stalled-after-resume',switchParams);
    assert.equal(switched.state,'uncertain');
    assert.equal(mutations,beforeStalledVerification.mutations+1);
    assert.equal(hydrations,beforeStalledVerification.hydrations+1);
    rpc.sendRequest=sendWithHistory;
    w.setTimeout=schedule;
    switched=await native.switchThreadStatus('history-read-stalled-after-resume');
    assert.equal(switched.state,'committed',JSON.stringify(switched));
    assert.equal(mutations,beforeStalledVerification.mutations+1,'read recovery must not repeat the provider mutation');
    assert.equal(hydrations,beforeStalledVerification.hydrations+1,'read recovery must not repeat confirmed hydration');
    native.dispose();
    assert.equal(switchReservations.has('history-read-stalled-after-resume'),true,'disposal waits for helper-confirmed commit');
    await native.finishSwitch('history-read-stalled-after-resume');
    assert.equal(switchReservations.has('history-read-stalled-after-resume'),false);
    await new Promise(resolve=>setTimeout(resolve,10));
    assert.equal(w.__shtabiumNativeRoute,undefined,'deferred disposal completes once the reservation is released');
    routeValue.pathname='/';routeValue.routeConversationId=null;routeValue.clientThreadId='draft';
    delete rpc.resumeThread;delete rpc.resumeConversation;delete rpc.unsubscribeInactiveConversation;delete rpc.interruptConversation;delete rpc.updateThreadPermissions;
    rpc.sendRequest=originalSend;rpc.getConversation=originalGet;
    assert.deepEqual(Object.getOwnPropertyDescriptor(NativeHandle.prototype,'startConversation'),originalDescriptor);assert.equal(rpc.startConversation,nativeStart);assert.equal(quota.resolve,originalResolve);assert.equal(quota.scope,globalToken);
    assert.equal(w.document.documentElement.dataset.shtabiumRoute,undefined);
    assert.equal(store.get(originalAtom),true,'subscription state was never modified');
    assert.equal(reactQuota(),true,'detach restores all quota readers');

    w.__shtabiumInstallProviderAdmission=realAdmission;

    // Desktop rebuilds request settings after the Qft callback. Its native
    // immutable RPC must be intercepted at creation, after provisional navigation.
    const realClientId='client-new-thread:2ff5880b-a130-49bb-ace7-d2b21e7ea9b2';
    routeValue.clientThreadId=realClientId;
    let localStarts=0, localTurns=0, localMapped=0, localParams;
    let refuseCreation=false, uncertainCreation=false, lateSettlement;
    const create=async(params,options)=>{
      assert.equal(selection.provider,params.config.model_provider,'remote creation receives its selected provider');
      localStarts++;localParams=params;
      if (uncertainCreation) {
        lateSettlement=options.onSettled;
        return {status:'outcome-unknown', requestId:'uncertain-draft-send'};
      }
      if (refuseCreation) return {status:'failed',message:'Draft was refused before thread creation'};
      const thread='local-created-'+localStarts;
      await options.afterConversationCreated?.(thread);
      assert.equal(selection.provider,params.config.model_provider,'first turn retains its admitted provider across the helper callback');
      localTurns++;
      return {conversationId:thread};
    };
    const remoteRpc={startConversation:()=> 'remote-unchanged'};
    const callable=fn=>new Proxy(fn,{get(target,key,receiver){if(['call','bind','apply'].includes(key))throw Error('RPC method property access is a remote operation');return Reflect.get(target,key,receiver);}});
    const immutableRpc=Object.freeze(new Proxy({}, {get:(_target,key)=>key==='startConversation'?callable(create):key==='dup'?()=>immutableRpc:typeof rpc[key]==='function'?callable(rpc[key]):rpc[key]}));
    const forHost=host=>host==='local'?immutableRpc:remoteRpc;
    nativeService={forHost};
    shared.v$t=serviceToken;
    shared.y$t=(scope,host)=>scope.get(serviceToken).forHost(host);
    w.__fixtureShared=Object.fromEntries(Object.values(shared).map((value,index)=>['second_bundle_export_'+index,value]));
    runtime.c.shared.exports=w.__fixtureShared;
    const submitLocal=async(context,cwd)=>{
      // Captured by React before arming; changing props cannot change this function.
      // Like the installed build, native code discards context.config and reads
      // its own settings, then navigates before calling startConversation.
      const client=routeValue.clientThreadId;
      routeValue.pathname=routeValue.pathname === '/dots/new'
        ? '/dots/'+encodeURIComponent(client) : '/local/'+client;
      routeValue.routeConversationId=client;
      for(const fn of routeWatchers)fn({get:globalScope.get});
      assert.equal(w.document.documentElement.dataset.shtabiumRoute,'external','provisional route is external before native creation is called');
      return shared.y$t(localScope,'local').startConversation({input:context.prompt,cwd,sandbox:'workspace-write',config:{native:true},collaborationMode:{mode:'default',settings:{model:'native-model'}}},{clientThreadId:client,afterConversationCreated:()=>localMapped++});
    };
    composerFiber.memoizedProps={onSubmitLocal:submitLocal};
    engineVersion='0.171.0-alpha.13.2';
    await w.eval(source);
    const localNative=w.__shtabiumNativeRoute;
    {
      const send=rpc.sendRequest;
      rpc.sendRequest=(method,params)=>method==='thread/read' && params.threadId==='saved-external'
        ? Promise.resolve({thread:{id:params.threadId,modelProvider:provider,cwd:'C:/work'}}) : send(method,params);
      const original={defaultFeatureOverrides:{code_mode_only:false,'features.code_mode_tool_search':false,unrelated:false},defaultPersonality:'friendly'};
      const pending={status:'not-ready',reason:'execution-config-loading'};
      const settings=async ({model,cwd})=>{assert.equal(cwd,'C:/work');return model?original:pending;};
      const resume={workspaceRoots:['C:/work'],intent:'open'};
      const options={readResumeInputs:settings,hydrationObserver:{fixture:true}};
      rpc.resumeConversation=async(params,actual)=>{
        assert.equal(actual.hydrationObserver,options.hydrationObserver);
        assert.equal(params.workspaceRoots,resume.workspaceRoots);
        assert.equal(await actual.readResumeInputs({model:null,cwd:'C:/work'}),pending);
        return actual.readResumeInputs({model:'test',cwd:'C:/work'});
      };
      const local=nativeService.forHost('local');
      try {
        const result=await local.resumeConversation({...resume,conversationId:'saved-external'},options);
        assert.deepEqual(JSON.parse(JSON.stringify(result)),{defaultFeatureOverrides:{code_mode_only:true,code_mode_only_strict_3p_tools:true,code_mode_tool_search:true,unrelated:false},defaultPersonality:'friendly'});
        assert.equal(original.defaultFeatureOverrides.code_mode_only,false);
        assert.equal(await local.resumeConversation({...resume,conversationId:'native'},options),original);
      } finally {rpc.sendRequest=send;delete rpc.resumeConversation;}
      engineVersion='fixture';
    }
    for(let n=0;n<3;n++) {
      await localNative.prepare('local-toggle-'+n);
      await localNative.arm('local-toggle-'+n,provider,{},'gpt-6-astra');
      await localNative.disarm();
    }
    composerFiber.memoizedProps={...composerFiber.memoizedProps};
    await localNative.prepare('local-send');
    await localNative.arm('local-send',provider,{},'gpt-6-astra');
    assert.equal(composerFiber.memoizedProps.onSubmitLocal,submitLocal,'React closure stays native');
    assert.equal(nativeService.forHost('remote'),remoteRpc,'remote hosts keep their original RPC');
    assert.equal((await nativeService.forHost('local').sendRequest('thread/read',{threadId:'native',includeTurns:false})).thread.id,'native','callable RPC passthrough must not access remote .bind/.call/.apply properties');
    const localInput=[{type:'text',text:'Native draft stays native'}];
    assert.throws(() => nativeService.forHost('local').startConversation({input:localInput},{}), /did not identify this draft/);
    assert.equal(localStarts,0,'an unidentified first send cannot fall back to ChatGPT');
    let localError;
    const localSending=submitLocal({prompt:localInput},'C:/work');
    localSending.catch(error=>{localError=error;});
    for(let n=0;n<100 && localStarts===0;n++)await new Promise(resolve=>setTimeout(resolve,5));
    const duplicateLocalSending=nativeService.forHost('local').dup().startConversation({input:localInput},{clientThreadId:realClientId});
    assert.equal(localStarts,1,'native creation is intercepted after provisional navigation: '+String(localError));
    assert.equal(localTurns,0,'first turn stays gated until route binding');
    assert.equal(localParams.input,localInput);
    assert.equal(localParams.cwd,'C:/work');assert.equal(localParams.sandbox,'workspace-write');
    assert.equal(localParams.config.native,true);assert.equal(localParams.config.model_provider,provider);
    assert.equal(localParams.collaborationMode.settings.model,'gpt-6-astra');
    assert.equal(w.document.documentElement.dataset.shtabiumRoute,'external','provisional navigation never flashes native controls');
    assert.equal(reactQuota(),false,'provisional navigation retains external quota state');
    assert.equal((await localNative.metadata()).composer_id,realClientId);
    assert.equal((await localNative.created()).thread_id,'local-created-1');
    // Route atom changes before startConversation() and still uses the
    // client-side ID after acknowledgment; neither interval may lose the pill.
    await localNative.acknowledge('local-created-1',provider);
    assert.deepEqual(await localSending,{conversationId:'local-created-1'});
    assert.deepEqual(await duplicateLocalSending,{conversationId:'local-created-1'});
    assert.equal(localStarts,1);assert.equal(localTurns,1);assert.equal(localMapped,1);
    assert.equal(w.document.documentElement.dataset.shtabiumRoute,'external','acknowledgment preserves the provisional client route');
    assert.equal(w.document.documentElement.dataset.shtabiumRouteIntent,'external');
    assert.equal((await localNative.metadata()).thread_id,'local-created-1','metadata resolves the confirmed child during provisional navigation');
    routeValue.pathname='/';routeValue.routeConversationId=null;
    let resolveCompletedUsage;
    rpc.getConversation=()=>new Promise(resolve=>{resolveCompletedUsage=resolve});
    const pendingCompleted=localNative.metadata();
    routeValue.clientThreadId='client-new-thread:interleaved';
    resolveCompletedUsage(null);
    await assert.rejects(pendingCompleted,/Selected chat changed/);
    rpc.getConversation=originalGet;
    routeValue.pathname='/local/'+realClientId;routeValue.routeConversationId=realClientId;routeValue.clientThreadId=realClientId;
    await assert.rejects(()=>localNative.prepare('late-refresh'),/still settling/);
    assert.equal(w.document.documentElement.dataset.shtabiumRoute,'external','a late refresh cannot clear the acknowledged handoff');

    // New Chat replaces the scope and props; the explicit default awaits a new
    // per-composer arm and retains a pending visual state instead of flickering.
    setExternalDefault();
    const projectDraft='client-new-thread:project-draft';
    routeValue.pathname='/projects';routeValue.routeConversationId=null;routeValue.clientThreadId=projectDraft;
    composerFiber.memoizedProps={onSubmitLocal:submitLocal};
    assert.equal((await localNative.metadata()).composer_id,projectDraft,'a verified local draft can live on a different route');
    await localNative.prepare('project-draft',projectDraft);
    routeValue.pathname='/dots/new';
    await localNative.arm('project-draft',provider,{},'gpt-6-astra');
    await localNative.disarm(projectDraft);
    const unavailableFirstSend = event => {
      if(event.data?.type==='shtabium-prepare-first-send')
        w.postMessage({type:'shtabium-first-send-unavailable',composerId:event.data.composerId,reason:'fixture route unavailable'});
    };
    w.addEventListener('message',unavailableFirstSend);
    // Simulate Desktop opening a distinct composer after returning to Native.
    const nextDraft='client-new-thread:next-draft';
    routeValue.clientThreadId=nextDraft;
    // A legacy global preference and another account's saved default cannot
    // unlock a new account's draft or schedule its external first send.
    w.localStorage.setItem('shtabium.bridge.default-route','development');
    w.document.documentElement.dataset.shtabiumRoutingScope='shtabium.routing.v1:'+JSON.stringify(['fixture','hosted','account-b']);
    for(const fn of routeWatchers)fn({get:globalScope.get});
    assert.equal(reactQuota(),true,'a new account retains the native quota gate');
    assert.notEqual(w.document.documentElement.dataset.shtabiumRoute,'pending');
    delete w.document.documentElement.dataset.shtabiumRoutingScope;
    for(const fn of routeWatchers)fn({get:globalScope.get});
    assert.equal(reactQuota(),true,'an unknown scope cannot inherit the legacy route');
    w.localStorage.removeItem('shtabium.bridge.default-route');
    w.document.documentElement.dataset.shtabiumRoutingScope=scopedPreference;
    for(const fn of routeWatchers)fn({get:globalScope.get});
    assert.equal(w.document.documentElement.dataset.shtabiumRoute,'pending');
    assert.equal((await localNative.metadata()).composer_id,nextDraft,'the new Desktop route reports the local draft identity');
    w.removeEventListener('message',unavailableFirstSend);
    const accountChangingSend=nativeService.forHost('local').startConversation({input:localInput},{clientThreadId:nextDraft});
    w.document.documentElement.dataset.shtabiumRoutingScope='shtabium.routing.v1:'+JSON.stringify(['fixture','hosted','account-b']);
    await assert.rejects(accountChangingSend,/routing account changed/);
    assert.equal(localStarts,1,'the previous account cannot dispatch its waiting first send');
    w.document.documentElement.dataset.shtabiumRoutingScope=scopedPreference;
    w.addEventListener('message',unavailableFirstSend);
    await assert.rejects(nativeService.forHost('local').startConversation({input:localInput},{clientThreadId:nextDraft}),/fixture route unavailable/);
    assert.equal(localStarts,1,'Send before the next composer is armed cannot silently create a native chat');

    // The router has already moved, but React still exposes the old route or
    // has no mounted composer. The request ID matches the provisional URL.
    const pendingClientId='client-new-thread:pending';
    w.__fixtureGlobalRoute='/dots/'+encodeURIComponent(pendingClientId);
    await assert.rejects(nativeService.forHost('local').startConversation({input:localInput},{clientThreadId:pendingClientId}),/fixture route unavailable/);
    assert.equal(localStarts,1,'a route/composer transition cannot send a native turn');
    delete w.__fixtureGlobalRoute;
    routeValue.pathname='/dots/'+encodeURIComponent(nextDraft);
    routeValue.routeConversationId=nextDraft;
    assert.equal((await localNative.metadata()).composer_id,nextDraft,'an unarmed provisional URL remains a fresh draft');
    routeValue.pathname='/dots/new';
    routeValue.routeConversationId=null;
    await localNative.prepare('next-chat');
    w.localStorage.removeItem(scopedPreference);
    assert.throws(()=>nativeService.forHost('local').startConversation({input:localInput},{clientThreadId:nextDraft}),/still preparing/,
      'an explicit selection protects its draft before the preference is saved');
    routeValue.pathname='/projects';
    w.__fixtureGlobalRoute='/dots/new';
    assert.throws(()=>nativeService.forHost('local').startConversation({input:localInput},{clientThreadId:nextDraft}),/still preparing/,
      'the exact prepared draft stays protected while its editor is being replaced');
    assert.equal(localStarts,1);
    delete w.__fixtureGlobalRoute;
    routeValue.pathname='/projects';
    await localNative.arm('next-chat',provider,{},'gpt-6-astra');
    const nextSending=submitLocal({prompt:localInput},'C:/other');
    for(let n=0;n<100 && localStarts<2;n++)await new Promise(resolve=>setTimeout(resolve,5));
    assert.equal(localStarts,2);assert.equal(localTurns,1);
    assert.equal(localParams.config.model_provider,provider);
    const thirdDraft='client-new-thread:third-draft';
    routeValue.pathname='/dots/new';routeValue.routeConversationId=null;routeValue.clientThreadId=thirdDraft;
    setExternalDefault();
    await localNative.acknowledge('local-created-2',provider);await nextSending;
    assert.equal(localTurns,2);assert.equal(localMapped,2);
    assert.equal((await localNative.metadata()).composer_id,thirdDraft,'late acknowledgment must not claim a different new draft');
    assert.equal(w.document.documentElement.dataset.shtabiumRoute,'pending');
    await assert.rejects(nativeService.forHost('local').startConversation({input:localInput},{clientThreadId:thirdDraft}),/fixture route unavailable/);
    w.removeEventListener('message',unavailableFirstSend);
    routeValue.pathname='/dots/thread/local-created-2';
    routeValue.routeConversationId='local-created-2';
    assert.equal((await localNative.metadata()).thread_id,'local-created-2','saved Desktop route resolves the same thread');
    assert.equal((await localNative.metadata()).provider,provider);
    assert.equal(reactQuota(),false);
    await localNative.forkContext('local-created-2');
    w.__shtabiumThreadSwitches.set('fresh-to-native',{state:'committed',effective:{thread:{id:'local-created-2'},modelProvider:'openai'}});
    await localNative.finishSwitch('fresh-to-native');
    assert.equal((await localNative.metadata()).provider,'openai');
    assert.equal(w.document.documentElement.dataset.shtabiumRoute,'native');
    assert.equal(reactQuota(),true);
    await localNative.navigate('next-fork');
    assert.equal(navigation.at(-1).path,'/dots/thread/next-fork','a fork stays on the same Codex surface');
    routeValue.pathname='/dots/new';routeValue.routeConversationId=null;routeValue.clientThreadId='client-new-thread:refused';
    await localNative.prepare('refused-chat',routeValue.clientThreadId);
    await localNative.arm('refused-chat',provider,{},'gpt-6-astra');
    refuseCreation=true;
    assert.equal((await submitLocal({prompt:localInput},'C:/other')).status,'failed');
    routeValue.pathname='/dots/new';routeValue.routeConversationId=null;routeValue.clientThreadId='client-new-thread:after-rejection';
    await localNative.prepare('recover-new-draft',routeValue.clientThreadId);
    await localNative.arm('recover-new-draft',provider,{},'gpt-6-astra');
    const admission = requestClient.__shtabiumAdmission;
    const operation = admission.operation;
    admission.operation=async()=>{throw Error('Provider selection failed before dispatch');};
    const beforeBlockedSend=localStarts;
    try {
      await assert.rejects(submitLocal({prompt:localInput},'C:/other'),/Provider selection failed before dispatch/);
      assert.equal(localStarts,beforeBlockedSend);
    } finally {
      admission.operation=operation;
    }
    routeValue.pathname='/dots/new';routeValue.routeConversationId=null;routeValue.clientThreadId='client-new-thread:after-admission-error';
    await localNative.prepare('after-admission-error',routeValue.clientThreadId);
    await localNative.arm('after-admission-error',provider,{},'gpt-6-astra');
    uncertainCreation=true;
    assert.equal((await submitLocal({prompt:localInput},'C:/other')).status,'outcome-unknown');
    routeValue.pathname='/dots/new';routeValue.routeConversationId=null;routeValue.clientThreadId='client-new-thread:after-unknown';
    await assert.rejects(localNative.prepare('after-unknown-creation'),/Creation pending/);
    await lateSettlement({status:'failed',message:'Native confirmed the original attempt failed'});
    await localNative.prepare('after-late-rejection',routeValue.clientThreadId);
    await localNative.arm('after-late-rejection',provider,{},'gpt-6-astra');
    uncertainCreation=false;
    const beforeRecoveredSend=localStarts;
    assert.equal((await submitLocal({prompt:localInput},'C:/other')).status,'failed');
    assert.equal(localStarts,beforeRecoveredSend+1,'a confirmed original failure releases the provider admission fence');



    refuseCreation=false;
    const coldDraft='client-new-thread:cold-send';
    routeValue.pathname='/dots/new';routeValue.routeConversationId=null;routeValue.clientThreadId=coldDraft;
    setExternalDefault();
    const beforeColdSend=localStarts;
    const armAtSend = async event => {
      if(event.data?.type!=='shtabium-prepare-first-send' || event.data.composerId!==coldDraft)return;
      await localNative.prepare('cold-at-send',coldDraft);
      await localNative.arm('cold-at-send',provider,{},'gpt-6-astra');
    };
    w.addEventListener('message',armAtSend);
    const first = nativeService.forHost('local').startConversation({input:localInput},{clientThreadId:coldDraft});
    const same = nativeService.forHost('local').startConversation({input:localInput},{clientThreadId:coldDraft});
    assert.equal(first,same,'two clicks share the preparation and native creation');
    for(let n=0;n<100 && localStarts<beforeColdSend+1;n++)await new Promise(resolve=>setTimeout(resolve,5));
    assert.equal(localStarts,beforeColdSend+1,'the first send creates the chat after its external route is ready');
    assert.equal(localParams.config.model_provider,provider);
    await localNative.acknowledge(`local-created-${beforeColdSend+1}`,provider);
    await first;
    w.removeEventListener('message',armAtSend);

    localNative.dispose();
    if (mountedQuota) {
      assert.equal(sendBlocked,'usage-limit','detaching restores the mounted native reader');
      disposeSendGate();
    }
    assert.equal(nativeService.forHost,forHost,'detach restores the app service without disposing RPC handles');
    assert.equal(composerFiber.memoizedProps.onSubmitLocal,submitLocal);
  } finally {w.happyDOM.abort();}
})().catch(e=>{console.error(e);process.exitCode=1;});
