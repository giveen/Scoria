'use strict';
// Execute unchanged owning source with in-memory HTTP only; no SDK instances,
// CLI credential files, real accounts, network requests or inference calls.
const fs=require('node:fs'),path=require('node:path');
const root=path.resolve(process.argv[2]),input=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
const RealDate=Date;global.Date=class extends RealDate{constructor(...args){super(...(args.length?args:[input.now]));}static now(){return new RealDate(input.now).getTime();}};
const cache=new Map();
function load(file){file=path.resolve(file);if(cache.has(file))return cache.get(file).exports;
 const module={exports:{}};cache.set(file,module);
 const local=name=>{if(name==='@anthropic-ai/sdk')return class{};if(name.startsWith('.')){const target=path.resolve(path.dirname(file),name);if(target.endsWith('.json'))return JSON.parse(fs.readFileSync(target,'utf8'));return load(target.endsWith('.js')?target:target+'.js');}return require(name);};
 new Function('require','module','exports','__filename','__dirname',fs.readFileSync(file,'utf8'))(local,module,module.exports,file,path.dirname(file));return module.exports;
}
(async()=>{
 const results=[];
 for(const test of input.cases){
  let at=0;const calls=[];
  const fetch=async(url,options={})=>{calls.push({url,headers:options.headers||{}});const response=test.responses[at++];if(!response||response.network)throw new Error('Owned network fixture');return{ok:response.status>=200&&response.status<300,status:response.status,json:async()=>{if(response.invalid)throw new Error('Owned malformed JSON');return response.body;}};};
  global.fetch=fetch;let value=null,error=null;
  try{
   if(test.provider==='deepseek'){
    const window={};new Function('window','I18n','fetch',fs.readFileSync(path.join(root,'src/settings/deepseek.js'),'utf8'))(window,{has:()=>false,t:()=>''},fetch);value=await window.DeepSeek.balance(test.key);
   }else{
    const provider=test.provider==='opencode-go'?'opencode':test.provider;
    const module=load(path.join(root,'desktop',provider+'.js'));
    value=await module.account({provider:test.provider,key:test.key},{apiUrl:'http://fixture/v1',baseURL:'http://fixture',origin:'http://fixture',fetchImpl:fetch});
   }
  }catch(cause){error={message:cause.message,status:cause.status||0,code:cause.code||''};}
  results.push({value,error,calls});
 }
 process.stdout.write(JSON.stringify(results));
})().catch(error=>{console.error(error);process.exitCode=1});
