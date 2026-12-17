'use strict';
const fs=require('node:fs'),vm=require('node:vm'),path=require('node:path');
const [root,input]=process.argv.slice(2);
const cases=JSON.parse(fs.readFileSync(input,'utf8'));
(async()=>{
 const out=[];
 for(const item of cases){
  const at=item.at;
  class FixedDate extends Date { constructor(...args){super(...(args.length?args:[at]));} static now(){return at;} }
  const saved={usage:structuredClone(item.saved||null)};
  const context={window:{ChatStore:{read:async key=>saved[key],write:async(key,value)=>{saved[key]=value;},onChange(){}}},Date:FixedDate,setTimeout:()=>1,clearTimeout(){},console,structuredClone};
  vm.createContext(context);
  vm.runInContext(fs.readFileSync(path.join(root,'src/ui/usage.js'),'utf8'),context);
  const usage=context.window.Usage;
  await usage.ready;
  const parts=(item.parts||[]).map(value=>usage.parts(value));
  for(const record of item.records||[])usage.record(record.config,record.usage);
  await new Promise(resolve=>setImmediate(resolve));
  usage.flush();
  out.push({data:saved.usage,parts,totals:[0,1,7,30].map(days=>usage.totals(days)),daily:usage.daily(30),months:usage.months(),names:(item.names||[]).map(id=>usage.nameOf(id))});
 }
 console.log(JSON.stringify(out));
})().catch(error=>{console.error(error);process.exitCode=1;});
