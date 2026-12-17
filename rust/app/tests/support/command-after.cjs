'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],source=fs.readFileSync(path.join(root,'src/chat/chat.js'),'utf8');
const start=source.indexOf('async afterCommand('),end=source.indexOf('// Whether the agent itself',start);
if(start<0||end<0)throw Error('Actual Source afterCommand moved');
const cases=JSON.parse(fs.readFileSync(0,'utf8'));
(async()=>{
 const results=[];
 for(const item of cases){
  let clock=0;const servers=new Map(),seen=[];
  const scope={DESK:{settle:2500},Date:{now:()=>clock},setTimeout:fn=>{clock+=500;fn();},AgentTools:{ports:async()=>item.after},Desk:{servers},PlanProof:{note:(_,events)=>seen.push(...events)}};
  vm.createContext(scope);const chat=vm.runInContext('({'+source.slice(start,end)+'})',scope);chat.taskOf=()=>null;
  const conv={},done=await chat.afterCommand(conv,{controller:{signal:{aborted:false}}},item.done,{before:new Set(item.before),planned:true});
  results.push({done,events:seen,ports:[...servers.keys()]});
 }
 process.stdout.write(JSON.stringify(results));
})().catch(error=>{console.error(error);process.exitCode=1;});
