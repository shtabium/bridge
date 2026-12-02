// Bridge-owned routing of Desktop metadata. Reuse the native one-shot text
// generator: it owns ephemeral threads, tool-free settings and cancellation.
globalThis.__shtabiumInstallMetadataRouting = function(services, routing) {
  const descriptor = Object.getOwnPropertyDescriptor(services, 'threadMetadataGeneration');
  const text = services.textGeneration;
  if (!descriptor?.configurable || !text || typeof text.generate !== 'function')
    throw Error('Native lightweight metadata generation is unavailable');
  const original = descriptor.value;
  let alive = true;
  const active = new Set();
  const status={available:true,nativeAttempts:0,nativeRefusals:0,externalFallbacks:0,lastOutcome:null};
  // Only definite upstream admission refusals permit an automatic second request.
  // Empty/invalid output, interruption, transport loss and timeout do not.
  const refused = error => /^Structured turn failed:/.test(String(error?.message ?? error)) &&
    /(?:usage[_ -]?limit|rate[_ -]?limit|quota|insufficient[_ -]?credits|not[_ -]?authenticated|unauthorized|authentication|\b401\b|\b429\b)/i.test(String(error?.message ?? error)) &&
    !/timeout|timed out|connection|network|interrupted|stream|partial/i.test(String(error?.message ?? error));
  const bounded = (value, size) => typeof value === 'string' ? value.slice(0,size) : '';
  const generate = async (request, source, schema, instructions, input) => {
    const run = async model => {
      if (!alive) throw Error('Bridge metadata routing was detached');
      const handle = await text.generate({hostId:request.hostId, cwd:request.cwd ?? null,
        model, instructions, input, structuredOutputSchema:schema,
        threadSource:'thread_metadata',turnTrigger:'thread_metadata'});
      active.add(handle);
      try {
        const value = await handle.wait();
        if (!value) return null;
        try {return JSON.parse(value);} catch {return null;}
      } finally { active.delete(handle); handle[Symbol.dispose]?.(); }
    };
    try { const result=await routing.native(request,()=>{status.nativeAttempts++;return run('gpt-6-luna');});status.lastOutcome=result?'native_completed':'native_empty';return result; }
    catch (error) {
      if(refused(error)){status.nativeRefusals++;status.lastOutcome='native_refused';}
      if (!alive || !refused(error) || !source || source.external === false) throw error;
      // This is a distinct, owner-authorized metadata operation after a definite
      // native refusal. It never sends/replays a coding turn or changes its chat.
      const result=await routing.external(source,()=>{status.externalFallbacks++;return run(source.model);});status.lastOutcome=result?'fallback_completed':'fallback_empty';return result;
    }
  };
  const sourceFor = request => routing.source(request.refreshFrom?.threadId ?? request.threadId ?? null,request);
  const contextualInput = async (source, prompt) => {
    const context = source ? await routing.context(source) : '';
    return context ? `${prompt}\n\nRecent conversation context:\n${context}` : prompt;
  };
  const metadata = new Proxy(original, {get(target,key) {
    if (!['generateTitle','generateDescription','generateSummary'].includes(key)) return Reflect.get(target,key,target);
    return async request => {
      if (request?.hostId !== 'local') return Reflect.get(target,key,target)(request);
      let source = null;
      try { source = await sourceFor(request); } catch { /* Native metadata remains independent of external discovery. */ }
      try {
        if (key === 'generateTitle') {
          const limit = Math.min(120,Math.max(1,request.maxTitleChars ?? 60));
          const input = request.refreshFrom ? await contextualInput(source,bounded(request.prompt,8000)) : bounded(request.prompt,8000);
          if (!input.trim()) return null;
          const result = await generate(request,source,{type:'object',properties:{title:{type:'string',minLength:1,maxLength:limit},description:{type:'string',maxLength:320}},required:['title','description'],additionalProperties:false},
            `Generate a concise chat title in the user's language, at most ${limit} characters, and a short search description. Use only the supplied context. Do not use tools.`,input);
          return typeof result?.title === 'string' && result.title.trim() ? {title:result.title.trim().slice(0,limit),description:bounded(result.description,320).trim() || null} : null;
        }
        if (key === 'generateDescription') {
          const input = await contextualInput(source,`Current title: ${bounded(request.title,120)}`);
          const result = await generate(request,source,{type:'object',properties:{description:{type:'string',maxLength:320}},required:['description'],additionalProperties:false},
            'Write a concise search description of the conversation’s latest purpose in the user’s language. Use only the supplied context. Do not use tools.',input);
          return bounded(result?.description,320).trim() || null;
        }
        const compact = request.includeCompactSummary === true;
        const properties = {summary:{type:'string',minLength:1,maxLength:2000},...(compact?{compactSummary:{type:'string',minLength:1,maxLength:4000}}:{})};
        const input = [request.title,request.previousUserMessage,request.previousAssistantMessage,request.latestMessage].map(v=>bounded(v,2000)).filter(Boolean).join('\n\n');
        if (!input.trim()) return null;
        const result = await generate(request,source,{type:'object',properties,required:Object.keys(properties),additionalProperties:false},
          'Summarize the latest conversation activity in the user’s language. Use only the supplied context. Do not use tools.',input);
        const summary = bounded(result?.summary,2000).trim();
        return !summary ? null : compact ? {summary,compactSummary:bounded(result.compactSummary,4000).trim()} : summary;
      } catch (error) {
        // Preserve Desktop's metadata contract: a failed optional generation
        // yields its existing local title/description fallback, never a turn.
        routing.failure?.(key,error);
        return null;
      }
    };
  }});
  const guardedServices=[];
  const guardHandles=(name,methods)=>{
    const owned=Object.getOwnPropertyDescriptor(services,name);
    if(!owned?.configurable || !owned.value)return;
    const service=owned.value;
    const facade=new Proxy(service,{get(target,key){
      if(!methods.includes(key))return Reflect.get(target,key,target);
      return (request,...tail)=>{
        if(request?.hostId!=='local')return Reflect.get(target,key,target)(request,...tail);
        let handle,disposed=false;
        const run=async()=>{
          if(disposed || !alive)return null;
          handle=await Reflect.get(target,key,target)(request,...tail);
          active.add(handle);
          try {if(disposed){handle[Symbol.dispose]?.();return null;}return await handle.wait();}
          finally {active.delete(handle);handle[Symbol.dispose]?.();}
        };
        const result=routing.native(request,run);
        result.catch(()=>{});
        return {wait:()=>result,[Symbol.dispose](){disposed=true;handle?.[Symbol.dispose]?.();}};
      };
    }});
    Object.defineProperty(services,name,{...owned,value:facade});
    guardedServices.push(()=>{if(Object.getOwnPropertyDescriptor(services,name)?.value===facade)Object.defineProperty(services,name,owned);});
  };
  guardHandles('textGeneration',['generate']);
  guardHandles('gitMessageGeneration',['generateCommit','generatePullRequest','generateCommitPullRequest']);
  Object.defineProperty(services,'threadMetadataGeneration',{...descriptor,value:metadata});
  return Object.assign(status,{dispose(){alive=false;for(const restore of guardedServices)restore();for(const handle of active)handle[Symbol.dispose]?.();active.clear();if(Object.getOwnPropertyDescriptor(services,'threadMetadataGeneration')?.value===metadata)Object.defineProperty(services,'threadMetadataGeneration',descriptor);}});
};
