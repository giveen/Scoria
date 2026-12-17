'use strict';
// Actual source exported status/login with an inert in-memory ACP runtime.
const fs=require('node:fs');const agy=require(process.argv[2]);const tiers=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
(async()=>{
 const results=[];
 for(const tier of tiers){
  const calls=[];const runtime={cliPath:'owned-in-memory',sessions:new Map(),rpc:{closed:false,async sendRequest(method,params){calls.push({method,params});return method==='session/new'?{_meta:{antigravity:{tier}}}:{};}}};
  const context={runtime};const status=await agy.status({},context);const login=await agy.login({apiKey:'owned-key'},context);
  const project=value=>({tier:value.tier,connected:value.connected,installed:value.installed,...(Object.hasOwn(value,'authenticated')?{authenticated:value.authenticated}:{})});
  results.push({status:project(status),login:project(login),authenticate:calls.find(call=>call.method==='authenticate').params});
 }
 process.stdout.write(JSON.stringify(results));
})().catch(error=>{console.error(error);process.exitCode=1;});
