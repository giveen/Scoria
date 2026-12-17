'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],cases=JSON.parse(fs.readFileSync(0,'utf8'));
const context={window:{},Date:{now:()=>12345}};vm.createContext(context);vm.runInContext(fs.readFileSync(path.join(root,'src/agent/agent-plan.js'),'utf8'),context);
process.stdout.write(JSON.stringify(cases.map(test=>{
 const api=context.window.AgentPlan;
 if(test.op==='inspect')return{open:api.open(test.plan),finished:api.finished(test.plan),current:api.current(test.plan),tally:api.tally(test.plan),lines:api.lines(test.plan)};
 if(test.op==='text')return{answer:api.answer(test.text),seen:api.seen(test.text)};
 try{return api.apply(test.plan,test.args,test.context);}catch(error){return{threw:true};}
})));
