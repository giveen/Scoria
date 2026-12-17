'use strict';
const fs=require('node:fs'),vm=require('node:vm'),path=require('node:path');
const root=path.resolve(process.argv[2]),input=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
const RealDate=Date;class FixedDate extends RealDate{constructor(...args){super(...(args.length?args:[input.now]));}static now(){return input.now;}}
const openaiModule={exports:{}};new Function('require','module','exports','Date',fs.readFileSync(path.join(root,'desktop/openai.js'),'utf8'))(require,openaiModule,openaiModule.exports,FixedDate);
const routerModule={exports:{}};new Function('require','module','exports','Date',fs.readFileSync(path.join(root,'desktop/openrouter.js'),'utf8')+'\nmodule.exports.rateLimitsOf=rateLimitsOf;')(require,routerModule,routerModule.exports,FixedDate);
(async()=>{
 const parsed=[];
 for(const headers of input.headers){
  const duplicate=new Headers([['x-ratelimit-remaining-requests','12'],['x-ratelimit-remaining-requests','13']]);
  const get=name=>{if(headers.$throws)throw new Error('Owned unavailable header');if(headers.$duplicate)return duplicate.get(name);return Object.entries(headers).find(([key])=>key.toLowerCase()===name)?.[1]??null;};
  let deepseek=null;
  // Run the actual DeepSeek streaming header block, unchanged, inside its owner.
  const window={};const encoder=new TextEncoder();
  const fetch=async()=>({ok:true,headers:{get},body:new ReadableStream({start(controller){controller.enqueue(encoder.encode('data: [DONE]\n\n'));controller.close();}})});
  new Function('window','I18n','fetch','Date',fs.readFileSync(path.join(root,'src/settings/deepseek.js'),'utf8'))(window,{has:()=>false,t:()=>''},fetch,FixedDate);
  const result=await window.DeepSeek.streamChat({key:'owned-fixture-key',model:'owned',messages:[]});deepseek=result.rateLimits||null;
  parsed.push({openai:openaiModule.exports.rateLimitsOf({get}),openrouter:routerModule.exports.rateLimitsOf({get}),deepseek});
 }
 const cleaned=[];
 for(const value of input.rates){
  const store={read:async()=>null,write:async()=>{},onChange(){}};
  const context={window:{ChatStore:store},Date:FixedDate,setTimeout:()=>1,clearTimeout(){},console,structuredClone};vm.createContext(context);vm.runInContext(fs.readFileSync(path.join(root,'src/ui/usage.js'),'utf8'),context);const usage=context.window.Usage;await usage.ready;
  usage.rates('openai',value);await new Promise(resolve=>setImmediate(resolve));cleaned.push(usage.rateOf('openai'));usage.flush();
 }
 process.stdout.write(JSON.stringify({parsed,cleaned}));
})().catch(error=>{console.error(error);process.exitCode=1});
