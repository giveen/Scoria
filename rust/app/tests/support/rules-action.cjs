'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],cases=JSON.parse(fs.readFileSync(0,'utf8'));
const context={window:{},console,URL};vm.createContext(context);
const source=fs.readFileSync(path.join(root,'src/settings/rules.js'),'utf8');
vm.runInContext(source.replace('window.Rules = {','window.Rules = { act,'),context);
(async()=>{
 const values=[];
 for(const test of cases){
  const events=[];
  context.window.openghost={rules:{run:async(id,handler,input,options)=>{
   events.push({kind:handler.async?'start':'run',handler,input,...(!handler.async?{effort:options.env?.CLAUDE_EFFORT??null}:{})});
   if(test.runError)throw Error(test.runError);
   return test.result;
  }}};
  const ctx={...test.context,notify:(rule,text)=>events.push({kind:'notify',rule,text}),log:line=>events.push({kind:'log',line})};
  if(!test.noAsk)ctx.ask=async(messages,action)=>{events.push({kind:'ask',messages,action});if(test.askError)throw Error(test.askError);return test.answer;};
  let out;
  if(Array.isArray(test.rules)){
   context.window.openghost.rules.read=async()=>({rules:test.rules});
   await context.window.Rules.load();
   out=await context.window.Rules.fire(test.event,test.facts,ctx);
  }else out=await context.window.Rules.act(test.rule,test.action,test.event,test.facts,ctx);
  values.push({out,events});
 }
 process.stdout.write(JSON.stringify(values));
})().catch(error=>{console.error(error);process.exitCode=1;});
