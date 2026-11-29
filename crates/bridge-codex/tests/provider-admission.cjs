// Focus/admission races exercise the actual installed wrapper, without real credentials.
const test=require('node:test'),assert=require('node:assert/strict'),vm=require('node:vm'),fs=require('node:fs'),{randomUUID}=require('node:crypto');
const source=fs.readFileSync('crates/bridge-codex/src/provider-admission.js','utf8');
function fixture(shared,focused){
 const handlers=new Set(),lifecycle=new Set();const window={addEventListener:(_n,f)=>handlers.add(f),removeEventListener:(_n,f)=>handlers.delete(f)};
 const localStorage={getItem:k=>shared.storage.get(k)??null,setItem:(k,v)=>shared.storage.set(k,v),removeItem:k=>shared.storage.delete(k)};
 window.postMessage=data=>queueMicrotask(()=>{for(const f of [...handlers])f({source:window,data});if(data.type==='shtabium-provider-request'){
  let result,error;const r=data.selection;try{if(!r.read_only){assert.equal(r.expected_revision,String(shared.revision));shared.selected=r.provider??'openai';shared.revision++;shared.writes.push(shared.selected)}result={provider:shared.selected,native_provider:'openai',revision:String(shared.revision)}}catch(e){error=e.message}
  queueMicrotask(()=>{for(const f of [...handlers])f({source:window,data:{type:'shtabium-provider-reply',id:data.id,result,error}})})
 }});
 class RequestClient{
  constructor(){this.hostId='local'}getAppServerVersion(){return 'behavior-only-fixture'}
  addRequestLifecycleListener(f){lifecycle.add(f);return()=>lifecycle.delete(f)}
  async enqueueRequest(method,params,options){
   if(method==='config/read'){shared.reads++;return {config:{model_provider:shared.selected}};}
   if(method==='thread/read'){shared.reads++;return {thread:{id:params.threadId,modelProvider:shared.threads[params.threadId],cwd:'C:/workspace'}};}
   shared.calls.push({method,thread:params.threadId,provider:shared.selected});
   const required=params.modelProvider??params.config?.model_provider??shared.threads[params.threadId]??'openai';assert.equal(shared.selected,required,'each admission sees its own exact provider');
   if(params.uncertain){options.onOutcomeUnknown({requestId:'uncertain-native'});throw Object.assign(Error('outcome unknown'),{delivery:{stage:'outcome-unknown'}})}
   await new Promise(ok=>setTimeout(ok,2));return {accepted:true};
  }
 }
 RequestClient.prototype.__rawRequest=RequestClient.prototype.enqueueRequest;
 const client=new RequestClient();const context=vm.createContext({globalThis:null,window,document:{hasFocus:()=>focused.value,visibilityState:'visible',addEventListener(){},removeEventListener(){}},navigator:{locks:{request:(_name,fn)=>{const p=shared.tail.then(fn);shared.tail=p.catch(()=>{});return p}}},localStorage,location:{origin:'app://-'},crypto:{randomUUID},setTimeout,clearTimeout,console,__shtabiumEngineScope:['fixture',1,1]});context.globalThis=context;
 vm.runInContext(source,context);const state=context.__shtabiumInstallProviderAdmission(client,async()=>focused.chat);return {client,state,lifecycle,remote:(method,params,options)=>RequestClient.prototype.__rawRequest.call(client,method,params,options)};
}
function shared(){return {selected:'openai',revision:0,reads:0,writes:[],calls:[],storage:new Map(),tail:Promise.resolve(),threads:{a:'provider_a',b:'provider_b',native:'openai'}}}
test('focused provider persists; same-chat requests do not rewrite configuration; another window is serialized',async()=>{
 const s=shared(),focus={value:true,chat:{provider:'provider_a',cwd:'C:/workspace'}},a=fixture(s,focus),b=fixture(s,{value:false,chat:{provider:'provider_b'}});
 try{await a.state.syncFocus();assert.equal(s.selected,'provider_a');assert.deepEqual(s.writes,['provider_a']);
 await a.client.enqueueRequest('turn/start',{threadId:'a'});await a.client.enqueueRequest('turn/start',{threadId:'a'});assert.deepEqual(s.writes,['provider_a']);
 await b.state.protocol('turn/start',{threadId:'b'},undefined,options=>b.remote('turn/start',{threadId:'b'},options));assert.equal(s.calls.at(-1).provider,'provider_b','remote worker bypasses the renderer prototype but keeps exact admission');assert.equal(s.selected,'provider_a');
 await Promise.all([b.client.enqueueRequest('turn/start',{threadId:'b'}),a.client.enqueueRequest('turn/steer',{threadId:'a'})]);assert.equal(s.selected,'provider_a');
 await a.client.enqueueRequest('thread/start',{});assert.equal(s.calls.at(-1).provider,'openai');assert.equal(s.selected,'provider_a');
 focus.chat={provider:'openai'};await a.state.syncFocus();assert.equal(s.selected,'openai');
 await a.client.enqueueRequest('thread/fork',{threadId:'a',modelProvider:'provider_b'});assert.equal(s.calls.at(-1).provider,'provider_b');assert.equal(s.selected,'openai');
 assert.equal(s.calls.filter(c=>c.thread==='a'&&c.method==='turn/start').length,2);
 }finally{a.state.dispose();b.state.dispose()}
});
test('uncertain admission blocks later provider mutations until its exact native receipt arrives',async()=>{
 const s=shared(),a=fixture(s,{value:true,chat:{provider:'provider_a'}});
 try{await a.state.syncFocus();await assert.rejects(a.client.enqueueRequest('turn/start',{threadId:'a',uncertain:true}),/outcome unknown/);
 const count=s.calls.length;await assert.rejects(a.client.enqueueRequest('turn/start',{threadId:'b'}),/requires reconciliation/);assert.equal(s.calls.length,count);assert.equal(s.selected,'provider_a');
 for(const f of a.lifecycle)f({type:'completed',id:'unrelated'});
 await assert.rejects(a.client.enqueueRequest('turn/start',{threadId:'b'}),/requires reconciliation/);
 for(const f of a.lifecycle)f({type:'completed',id:'uncertain-native'});
 await a.client.enqueueRequest('turn/start',{threadId:'b'});assert.equal(s.calls.at(-1).provider,'provider_b');
 }finally{a.state.dispose()}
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

test('an identified active chat sends and steers without additional metadata/config RPCs',async()=>{
 const s=shared(),a=fixture(s,{value:true,chat:{threadId:'a',provider:'provider_a',cwd:'C:/workspace'}});
 try{await a.state.syncFocus();const reads=s.reads;await a.client.enqueueRequest('turn/start',{threadId:'a'});await a.client.enqueueRequest('turn/steer',{threadId:'a'});assert.equal(s.reads,reads);assert.deepEqual(s.writes,['provider_a']);}finally{a.state.dispose()}
});
