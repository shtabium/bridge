const test=require('node:test'),assert=require('node:assert/strict'),vm=require('node:vm'),fs=require('node:fs');
const source=fs.readFileSync('crates/bridge-codex/src/metadata-routing.js','utf8');
function fixture(results, owned={threadId:'source',provider:'external',model:'selected-model'}) {
 const realm={Symbol,JSON,Error,Proxy,Object,Set};vm.runInNewContext(source,realm);
 const calls=[],routes=[];let disposed=0;const original={generateTitle:async()=>({title:'Remote title'})};
 const services={threadMetadataGeneration:original,textGeneration:{generate:async request=>{calls.push(request);const value=results.shift();return {wait:async()=>{if(value instanceof Error)throw value;return value;},[Symbol.dispose](){disposed++;}};}}};
 const adapter=realm.__shtabiumInstallMetadataRouting(services,{
  source:async()=>owned,context:async()=> 'Only scoped recent messages',
  native:async(_request,execute)=>{routes.push('native');return execute();},
  external:async(source,execute)=>{assert.equal(source,owned);routes.push('external');return execute();},
 });
 return {services,calls,routes,original,adapter,disposed:()=>disposed};
}
test('metadata always attempts native, including when a renderer believes quota is exhausted',async()=>{
 const f=fixture(['{"title":"A title","description":"A short description"}']);
 try{const reply=await f.services.threadMetadataGeneration.generateTitle({hostId:'local',prompt:'A tiny task',quotaExhausted:true});assert.equal(reply.title,'A title');assert.deepEqual(f.routes,['native']);assert.equal(f.calls[0].model,'gpt-6-luna');assert.ok(f.calls[0].instructions.length<300);assert.equal(f.disposed(),1);}finally{f.adapter.dispose()}
});
test('only a definite native refusal authorizes one source-bound lightweight fallback',async()=>{
 const f=fixture([Error('Structured turn failed: You have hit your usage limit. Please try again later.'),'{"title":"Recovered","description":"Task"}']);
 try{assert.equal((await f.services.threadMetadataGeneration.generateTitle({hostId:'local',prompt:'A tiny task'})).title,'Recovered');assert.deepEqual(f.routes,['native','external']);assert.equal(f.calls[1].model,'selected-model');assert.equal(f.calls[1].input,'A tiny task');assert.equal(f.disposed(),2);}finally{f.adapter.dispose()}
});
test('uncertain failures, empty output and unknown sources never trigger paid inference',async()=>{
 for(const result of [Error('Timed out waiting for structured result.'),Error('Structured turn was interrupted.'),Error('Structured turn failed: Connection closed after partial output.'),Error('Structured turn failed: Model output is invalid.'),null,'not JSON']){
  const f=fixture([result]);try{assert.equal(await f.services.threadMetadataGeneration.generateTitle({hostId:'local',prompt:'A tiny task'}),null);assert.deepEqual(f.routes,['native']);}finally{f.adapter.dispose()}
 }
 const f=fixture([Error('Structured turn failed: Usage limit reached')],null);try{await f.services.threadMetadataGeneration.generateTitle({hostId:'local',prompt:'A tiny task'});assert.deepEqual(f.routes,['native']);}finally{f.adapter.dispose()}
});
test('metadata refreshes, descriptions and summaries use bounded scoped input and preserve remote hosts',async()=>{
 const f=fixture(['{"title":"Fresh","description":"Index"}','{"description":"Purpose"}','{"summary":"Recent work","compactSummary":"Compact"}']);
 try{
  assert.equal((await f.services.threadMetadataGeneration.generateTitle({hostId:'local',prompt:'Refresh',refreshFrom:{threadId:'source'}})).title,'Fresh');assert.match(f.calls[0].input,/Only scoped recent messages/);
  assert.equal(await f.services.threadMetadataGeneration.generateDescription({hostId:'local',threadId:'source',title:'Title'}),'Purpose');
  assert.equal((await f.services.threadMetadataGeneration.generateSummary({hostId:'local',threadId:'source',latestMessage:'x'.repeat(10000),includeCompactSummary:true})).summary,'Recent work');assert.ok(f.calls[2].input.length<=2000);
  assert.equal((await f.services.threadMetadataGeneration.generateTitle({hostId:'remote',prompt:'Remote'})).title,'Remote title');assert.deepEqual(f.routes,['native','native','native']);
 }finally{f.adapter.dispose();assert.equal(f.services.threadMetadataGeneration,f.original)}
});
test('native metadata does not fall back from a native source and generated handles restore ownership on disposal',async()=>{
 const f=fixture([Error('Structured turn failed: Usage limit reached')],{threadId:'native',provider:'openai',model:'gpt-6.1-sol',external:false});
 try{await f.services.threadMetadataGeneration.generateTitle({hostId:'local',prompt:'Task'});assert.deepEqual(f.routes,['native']);}finally{f.adapter.dispose()}
 const h=fixture(['{"text":"Scoped text"}']);
 const guarded=h.services.textGeneration;
 const handle=guarded.generate({hostId:'local',input:'Scoped text'});
 assert.equal(await handle.wait(),'{"text":"Scoped text"}');
 assert.deepEqual(h.routes,['native']);assert.equal(h.disposed(),1);
 h.adapter.dispose();assert.notEqual(h.services.textGeneration,guarded);
});
