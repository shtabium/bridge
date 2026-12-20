// Focus/admission races exercise the actual installed wrapper, without real credentials.
const test=require('node:test'),assert=require('node:assert/strict'),vm=require('node:vm'),fs=require('node:fs'),{randomUUID}=require('node:crypto');
const source=fs.readFileSync('crates/bridge-codex/src/provider-admission.js','utf8');
function fixture(shared,focused){
 const handlers=new Set(),lifecycle=new Set();const window={addEventListener:(_n,f)=>handlers.add(f),removeEventListener:(_n,f)=>handlers.delete(f)};
 const localStorage={getItem:k=>shared.storage.get(k)??null,setItem:(k,v)=>shared.storage.set(k,v),removeItem:k=>shared.storage.delete(k)};
 window.postMessage=data=>queueMicrotask(()=>{for(const f of [...handlers])f({source:window,data});if(data.type==='shtabium-provider-request'){
  const r=data.selection;
  const apply=()=>{
   let result,error;
   try {
    if(r.read_only&&r.invalidate_previous_revision)shared.revision++;
    if(!r.read_only){assert.equal(r.expected_revision,String(shared.revision));shared.selected=r.provider??'openai';shared.revision++;shared.writes.push(shared.selected);}
    result={provider:shared.selected,native_provider:'openai',revision:String(shared.revision)};
   }catch(e){error=e.message;}
   queueMicrotask(()=>{for(const f of [...handlers])f({source:window,data:{type:'shtabium-provider-reply',id:data.id,result,error}});});
  };
  if(!r.read_only&&shared.holdSelectionWrite){const hold=shared.holdSelectionWrite;delete shared.holdSelectionWrite;hold(apply);}
  else apply();
 }});
 class RequestClient{
  constructor(){this.hostId='local'}getAppServerVersion(){return shared.engineVersion??'behavior-only-fixture'}
  addRequestLifecycleListener(f){lifecycle.add(f);return()=>lifecycle.delete(f)}
  async enqueueRequest(method,params,options){
   // Desktop's queue reads options.source before dispatch, including for internal reads.
   if(method==='config/read'||method==='thread/read')assert.ok(options,'missing native queue options');
   if(method==='config/read'){
    shared.reads++;
    if(shared.configReadError) throw shared.configReadError;
    await shared.beforeConfigRead?.();
    return {config:{model_provider:shared.selected}};
   }
   if(method==='thread/read'){shared.reads++;await shared.beforeThreadRead?.();return {thread:{id:params.threadId,modelProvider:shared.threads[params.threadId],cwd:'C:/workspace'}};}
   shared.calls.push({method,thread:params.threadId,provider:shared.selected,config:params.config});
   const required=params.modelProvider??params.config?.model_provider??shared.threads[params.threadId]??'openai';assert.equal(shared.selected,required,'each admission sees its own exact provider');
   if(params.uncertain){options.onOutcomeUnknown({requestId:'uncertain-native'});throw Object.assign(Error('outcome unknown'),{delivery:{stage:'outcome-unknown'}})}
   await new Promise(ok=>setTimeout(ok,2));return {accepted:true};
  }
 }
 RequestClient.prototype.__rawRequest=RequestClient.prototype.enqueueRequest;
 const locks={
  request(name,fn){
   const queue=shared.lockQueues.get(name)??Promise.resolve();
   const request=queue.then(async()=>{
    shared.heldLocks.add(name);
    try{return await fn();}finally{shared.heldLocks.delete(name);}
   });
   shared.lockQueues.set(name,request.catch(()=>{}));
   if(!name.includes(':switch:'))shared.tail=shared.lockQueues.get(name);
   return request;
  },
  async query(){return {held:[...shared.heldLocks].map(name=>({name}))};}
 };
 const client=new RequestClient();const context=vm.createContext({globalThis:null,window,document:{hasFocus:()=>focused.value,visibilityState:'visible',addEventListener(){},removeEventListener(){}},navigator:{locks},localStorage,location:{origin:'app://-'},crypto:{randomUUID},setTimeout:(fn,delay)=>setTimeout(fn,(delay===5000&&shared.fastConfigTimeout)||(delay===30000&&shared.fastSelectionTimeout)?10:delay),clearTimeout,console,__shtabiumEngineScope:['fixture',1,1]});context.globalThis=context;
 vm.runInContext(source,context);const state=context.__shtabiumInstallProviderAdmission(client,async()=>focused.chat);return {client,state,lifecycle,remote:(method,params,options)=>RequestClient.prototype.__rawRequest.call(client,method,params,options)};
}
function shared(){return {selected:'openai',revision:0,reads:0,writes:[],calls:[],storage:new Map(),lockQueues:new Map(),heldLocks:new Set(),tail:Promise.resolve(),threads:{a:'provider_a',b:'provider_b',native:'openai'}}}
test('saved Bridge resumes restore tool deferral on qualified engines without changing Native or switch inputs',async()=>{
 const s=shared(), bridge='shtabium_bridge_thread_'+ 'a'.repeat(64);
 s.threads.a=bridge;s.engineVersion='0.171.0-alpha.13.2';
 const a=fixture(s,{value:false});
 try {
  const original={features:{code_mode_only:false,unrelated:false},'features.code_mode_tool_search':false,approval_policy:'on-request'};
  const config={features:{unrelated:false},'features.code_mode_tool_search':true,approval_policy:'on-request',
   'features.code_mode_only':true,'features.code_mode_only_strict_3p_tools':true};
  await a.client.enqueueRequest('thread/resume',{threadId:'a',config:original});
  assert.deepEqual(JSON.parse(JSON.stringify(s.calls.at(-1).config)),config);
  assert.equal(original.features.code_mode_only,false);
  await a.state.protocol('thread/resume',{threadId:'a',config:original},undefined,
   (options,params)=>a.remote('thread/resume',params,options));
  assert.deepEqual(JSON.parse(JSON.stringify(s.calls.at(-1).config)),config);
  await a.client.enqueueRequest('thread/resume',{threadId:'native',config:original});
  assert.equal(s.calls.at(-1).config,original);
  await a.client.enqueueRequest('thread/resume',{threadId:'a',config:original,modelProvider:'provider_b'});
  assert.equal(s.calls.at(-1).config,original);
  const unknown=fixture({...s,engineVersion:'unsupported'},{value:false});
  try{await unknown.client.enqueueRequest('thread/resume',{threadId:'a',config:original});
   assert.equal(s.calls.at(-1).config,original);}finally{unknown.state.dispose();}
  s.threads.a='openai';
  a.state.rememberThread('a',bridge);
  await a.client.enqueueRequest('thread/resume',{threadId:'a',config:original});
  assert.equal(s.calls.at(-1).config,original,'a stale external identity cannot change a restored native chat');
 }finally{a.state.dispose();}
});
test('focused provider persists; same-chat requests do not rewrite configuration; another window is serialized',async()=>{
 const s=shared(),focus={value:true,chat:{provider:'provider_a',cwd:'C:/workspace'}},a=fixture(s,focus),b=fixture(s,{value:false,chat:{provider:'provider_b'}});
 try{await a.state.syncFocus();assert.equal(s.selected,'provider_a');assert.deepEqual(s.writes,['provider_a']);
 await a.client.enqueueRequest('turn/start',{threadId:'a'});await a.client.enqueueRequest('turn/start',{threadId:'a'});assert.deepEqual(s.writes,['provider_a']);
 await b.state.protocol('turn/start',{threadId:'b'},undefined,options=>b.remote('turn/start',{threadId:'b'},options));assert.equal(s.calls.at(-1).provider,'provider_b','remote worker bypasses the renderer prototype but keeps exact admission');await s.tail;assert.equal(s.selected,'provider_a');
 await Promise.all([b.client.enqueueRequest('turn/start',{threadId:'b'}),a.client.enqueueRequest('turn/steer',{threadId:'a'})]);await s.tail;assert.equal(s.selected,'provider_a');
 await a.client.enqueueRequest('thread/start',{});assert.equal(s.calls.at(-1).provider,'openai');await s.tail;assert.equal(s.selected,'provider_a');
 focus.chat={provider:'openai'};await a.state.syncFocus();assert.equal(s.selected,'openai');
 await a.client.enqueueRequest('thread/fork',{threadId:'a',modelProvider:'provider_b'});assert.equal(s.calls.at(-1).provider,'provider_b');await s.tail;assert.equal(s.selected,'openai');
 assert.equal(s.calls.filter(c=>c.thread==='a'&&c.method==='turn/start').length,2);
 }finally{a.state.dispose();b.state.dispose()}
});
test('a known native reply reaches its caller while focus restoration waits',async()=>{
 const s=shared(),a=fixture(s,{value:true,chat:{provider:'provider_a',cwd:'C:/workspace'}});
 let entered,release;const restoreStarted=new Promise(ok=>{entered=ok}),held=new Promise(ok=>{release=ok});
 try {
  await a.state.syncFocus();
  const reply={thread:{id:'b',modelProvider:'provider_b'}};
  const settled=a.state.operation('thread/resume',{threadId:'b'},async()=>{
   assert.equal(s.selected,'provider_b');
   s.beforeConfigRead=async()=>{entered();await held;};
   return reply;
  });
  await restoreStarted;
  assert.equal(await Promise.race([settled,new Promise(ok=>setTimeout(ok,100,'waiting'))]),reply);
  const next=a.client.enqueueRequest('turn/start',{threadId:'a'});
  assert.equal(s.calls.length,0,'a queued request cannot overtake the configuration lock');
  release();
  await next;
  await s.tail;
  assert.equal(s.calls.at(-1).provider,'provider_a');
  assert.equal(s.selected,'provider_a');
 } finally {release();a.state.dispose();}
});
test('a stalled background configuration read eventually releases queued admission',async()=>{
 const s=shared(),a=fixture(s,{value:true,chat:{provider:'provider_a',cwd:'C:/workspace'}});
 try {
  await a.state.syncFocus();
  s.fastConfigTimeout=true;
  const reply={thread:{id:'b',modelProvider:'provider_b'}};
  assert.equal(await a.state.operation('thread/resume',{threadId:'b'},async()=>{
   s.beforeConfigRead=()=>{
    delete s.beforeConfigRead;
    return new Promise(()=>{});
   };
   return reply;
  }),reply);
  await a.client.enqueueRequest('turn/start',{threadId:'a'});
  assert.equal(s.calls.at(-1).provider,'provider_a');
  assert.match(a.state.lastError,/configuration read timed out/);
 }finally{a.state.dispose();}
});
test('uncertain admission blocks later provider mutations until its exact native receipt arrives',async()=>{
 const s=shared(),a=fixture(s,{value:true,chat:{provider:'provider_a'}});
 try{await a.state.syncFocus();await assert.rejects(a.client.enqueueRequest('turn/start',{threadId:'a',uncertain:true}),/outcome unknown/);
 assert.equal(a.state.hasUnconfirmedRequest(),true);
 const count=s.calls.length;await assert.rejects(a.client.enqueueRequest('turn/start',{threadId:'b'}),error=>error.delivery?.stage==='not-sent'&&error.admissionBlocked===true);assert.equal(s.calls.length,count);assert.equal(s.selected,'provider_a');
 for(const f of a.lifecycle)f({type:'completed',id:'unrelated'});
 await assert.rejects(a.client.enqueueRequest('turn/start',{threadId:'b'}),/requires reconciliation/);
 for(const f of a.lifecycle)f({type:'completed',id:'uncertain-native'});
 assert.equal(a.state.hasUnconfirmedRequest(),false);
 await a.client.enqueueRequest('turn/start',{threadId:'b'});assert.equal(s.calls.at(-1).provider,'provider_b');
 }finally{a.state.dispose()}
});
test('a configuration reply loss proves the requested override never reached dispatch',async()=>{
 const s=shared(),a=fixture(s,{value:false});
 try {
  s.configReadError=Object.assign(Error('Configuration reply lost'),{delivery:{stage:'outcome-unknown'}});
  await assert.rejects(a.client.enqueueRequest('thread/resume',{threadId:'a',modelProvider:'provider_b'}),
   error=>error.delivery?.stage==='not-sent' && error.cause===s.configReadError);
  assert.equal(s.calls.length,0);
  assert.equal(a.state.hasUnconfirmedRequest(),false);
  delete s.configReadError;
  await a.client.enqueueRequest('thread/resume',{threadId:'a',modelProvider:'provider_b'});
  assert.equal(s.calls.at(-1).provider,'provider_b');
 }finally{a.state.dispose();}
});
test('a late selection write cannot overtake the next window after reply loss',async()=>{
 const s=shared(),a=fixture(s,{value:false}),b=fixture(s,{value:false});
 try {
  s.fastSelectionTimeout=true;
  let lateWrite;
  s.holdSelectionWrite=apply=>{lateWrite=apply;};
  await assert.rejects(a.client.enqueueRequest('thread/resume',{threadId:'a',modelProvider:'provider_a'}),
   error=>error.delivery?.stage==='not-sent');
  assert.equal(s.calls.length,0);
  assert.equal(typeof lateWrite,'function');
  const reply=await b.state.operation('turn/start',{threadId:'native'},async()=>{
   lateWrite();
   assert.equal(s.selected,'openai');
   return {accepted:true};
  });
  assert.equal(reply.accepted,true);
  assert.equal(s.revision,1,'the helper must rotate the revision before dispatch');
  assert.deepEqual(s.writes,[]);
 }finally{a.state.dispose();b.state.dispose();}
});
test('a stalled identity read releases the lock without dispatch',async()=>{
 const s=shared(),a=fixture(s,{value:false});
 try {
  s.fastConfigTimeout=true;
  s.beforeThreadRead=()=>{delete s.beforeThreadRead;return new Promise(()=>{});};
  await assert.rejects(a.client.enqueueRequest('turn/start',{threadId:'a'}),
   error=>error.delivery?.stage==='not-sent'&&/thread metadata read timed out/.test(error.message));
  assert.equal(s.calls.length,0);
  await a.client.enqueueRequest('turn/start',{threadId:'b'});
  assert.equal(s.calls.at(-1).provider,'provider_b');
 }finally{a.state.dispose();}
});
test('an older asynchronous focus observation cannot override the newly focused chat',async()=>{
 const s=shared();let release;const focus={value:true,chat:new Promise(ok=>{release=ok})},a=fixture(s,focus);
 try{const old=a.state.syncFocus();focus.chat={provider:'provider_b'};await a.state.syncFocus();release({provider:'provider_a'});await old;assert.equal(s.selected,'provider_b');assert.deepEqual(s.writes,['provider_b']);}finally{a.state.dispose()}
});
test('remote first-turn outcomes and unconfirmed results retain the selection without replay',async()=>{
 for(const outcome of [{status:'created',conversationId:'a',firstTurn:{status:'outcome-unknown',requestId:'remote-unknown'}},'unconfirmed']){
  const s=shared(),a=fixture(s,{value:true,chat:{provider:'provider_b'}});
  try{await a.state.syncFocus();let calls=0;await a.state.operation('turn/start',{threadId:'a'},async()=>{calls++;return outcome});assert.equal(calls,1);assert.equal(s.selected,'provider_a');await assert.rejects(a.state.operation('turn/start',{threadId:'b'},async()=>{calls++}),/requires reconciliation/);assert.equal(calls,1);}finally{a.state.dispose()}
 }
});

test('terminal callbacks release only their own admission and cannot reintroduce a settled fence',async()=>{
 const s=shared(),a=fixture(s,{value:false});
 try {
  let first,second;
  await a.state.operation('thread/start',{modelProvider:'provider_a'},async confirm=>{
   first=confirm; return {status:'outcome-unknown',requestId:'first'};
  });
  first({status:'failed'});
  await a.state.operation('thread/start',{modelProvider:'provider_b'},async confirm=>{
   second=confirm; return {status:'outcome-unknown',requestId:'second'};
  });
  first({status:'failed'});
  await assert.rejects(a.client.enqueueRequest('turn/start',{threadId:'b'}),/requires reconciliation/);
  second({status:'created',firstTurn:{status:'not-started'}});
  await a.state.operation('thread/start',{modelProvider:'provider_a'},async confirm=>{
   confirm({status:'failed'});
   return {status:'outcome-unknown',requestId:'already-settled'};
  });
  await a.client.enqueueRequest('turn/start',{threadId:'b'});
  assert.equal(s.calls.at(-1).provider,'provider_b');
 } finally {a.state.dispose()}
});
test('an unconfirmed result preserves the original request ID for native reconciliation',async()=>{
 const s=shared(),a=fixture(s,{value:false});
 try {
  await a.state.protocol('turn/start',{threadId:'a'},undefined,async options=>{
   options.onOutcomeUnknown({requestId:'exact-delivery'});
   return 'unconfirmed';
  });
  await assert.rejects(a.client.enqueueRequest('turn/start',{threadId:'b'}),/requires reconciliation/);
  for(const f of a.lifecycle)f({type:'completed',id:'exact-delivery'});
  await a.client.enqueueRequest('turn/start',{threadId:'b'});
 } finally {a.state.dispose()}
});

test('a native receipt can arrive before the delayed ambiguous result',async()=>{
 const s=shared(),a=fixture(s,{value:false});
 try {
  await a.state.operation('thread/start',{modelProvider:'provider_a'},async()=>{
   for(const f of a.lifecycle)f({type:'completed',id:'early-receipt'});
   return {status:'outcome-unknown',requestId:'early-receipt'};
  });
  await a.client.enqueueRequest('turn/start',{threadId:'b'});
  assert.equal(s.calls.at(-1).provider,'provider_b');
 } finally {a.state.dispose()}
});

test('an identified active chat sends and steers without additional metadata/config RPCs',async()=>{
 const s=shared(),a=fixture(s,{value:true,chat:{threadId:'a',provider:'provider_a',cwd:'C:/workspace'}});
 try{await a.state.syncFocus();const reads=s.reads;await a.client.enqueueRequest('turn/start',{threadId:'a'});await a.client.enqueueRequest('turn/steer',{threadId:'a'});assert.equal(s.reads,reads);assert.deepEqual(s.writes,['provider_a']);}finally{a.state.dispose()}
});

test('a provider switch reserves only its chat across windows and permits its own resume',async()=>{
 const s=shared(),a=fixture(s,{value:false}),b=fixture(s,{value:false});
 let release;
 try{
  await assert.rejects(a.state.reserveSwitch('a','busy',async()=>false),/Chat is busy/);
  release=await a.state.reserveSwitch('a','switch-a',async()=>true);
  await assert.rejects(b.client.enqueueRequest('turn/start',{threadId:'a'}),/Chat is busy/);
  await assert.rejects(b.client.enqueueRequest('thread/resume',{threadId:'a'}),/Chat is busy/);
  await b.client.enqueueRequest('turn/start',{threadId:'b'});
  await a.state.operation('thread/resume',{threadId:'a',modelProvider:'provider_b'},
   (_confirm,params)=>a.remote('thread/resume',params), 'switch-a');
  const exactParams={threadId:'a',modelProvider:'provider_b',model:'picked'};
  let enterResume, allowResume;
  const entered=new Promise(resolve=>{enterResume=resolve;});
  const gate=new Promise(resolve=>{allowResume=resolve;});
  const switching=a.state.operation('thread/resume',exactParams,async (_confirm,params)=>{
   enterResume();await gate;return a.remote('thread/resume',params);
  },'switch-a');
  await entered;
  // Identical same-window and cross-window reconnects queue while the exact
  // switch RPC is awaiting its native response; neither owns the reservation.
  const sameWindow=assert.rejects(a.client.enqueueRequest('thread/resume',{...exactParams}),/Chat is busy/);
  const otherWindow=assert.rejects(b.client.enqueueRequest('thread/resume',{...exactParams}),/Chat is busy/);
  allowResume();
  await switching;
  await Promise.all([sameWindow,otherWindow]);
  await release();
  await assert.rejects(a.state.operation('thread/resume',exactParams,()=>assert.fail('released switch dispatched'),'switch-a'),/Chat is busy/);
  await b.client.enqueueRequest('turn/start',{threadId:'a'});
 }finally{release?.();a.state.dispose();b.state.dispose();}
});

test('a send admitted first can make the queued switch busy',async()=>{
 const s=shared(),a=fixture(s,{value:false}),b=fixture(s,{value:false});
 try {
  let active=false;
  const sending=b.state.operation('turn/start',{threadId:'a'},async()=>{active=true;return {accepted:true};});
  const switching=a.state.reserveSwitch('a','after-send',async()=>!active);
  await sending;
  await assert.rejects(switching,/Chat is busy/);
 }finally{a.state.dispose();b.state.dispose();}
});
