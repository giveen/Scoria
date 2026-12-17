'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],cases=JSON.parse(fs.readFileSync(0,'utf8')),context={window:{},URL};vm.createContext(context);
for(const file of ['agent-plan','plan-proof'])vm.runInContext(fs.readFileSync(path.join(root,'src/agent',file+'.js'),'utf8'),context);
(async()=>{const out=[];for(const test of cases){const api=context.window.PlanProof;let result;const calls=[];
 if(test.op==='read')result=api.read(test.name,test.args,test.output,{worked:test.worked,shell:test.shell,check:context.window.AgentPlan.PLAN.check,place:p=>test.prefix===undefined?p:test.prefix+p});
 else if(test.op==='changes')result=api.changes(test.found,p=>test.prefix===undefined?p:test.prefix+p);
 else if(test.op==='moves'){const got=api.moves(test.events);result={from:[...got.from],to:[...got.to]};}
 else if(test.op==='describe')result=api.describe(test.facts);
 else if(test.op==='describeUnits')result=api.describe(test.facts).split('').map(char=>char.charCodeAt(0));
 else if(test.op==='judge')result=api.judgeMessages(test.request,test.docs);
 else if(test.op==='journal'){const conv={};api.begin(conv);for(const action of test.actions){if(action.close)api.closed(conv);else if(action.begin)api.begin(conv);else api.note(conv,action.events);}result=conv;}
 else if(test.op==='short')result=api.short(test.saw);
 else if(test.op==='verdict')result=api.verdict(test.answer);
 else if(test.op==='file')result=api.fileUrl(test.file);
 else if(test.op==='saw'){const conv=JSON.parse(JSON.stringify(test.conv));result={worked:context.window.AgentPlan.saw(conv,test.call),conv};}
 else if(test.op==='sources')result=api.sources(test.events,test.texts,test.given,{writ:test.writ});
 else if(test.op==='audit')result=api.audit({planLog:test.events},test.answer,test.given);
 else if(test.op==='gate'){
  const conv={};api.begin(conv);api.note(conv,test.events);const io={};for(const[kind,value]of Object.entries(test.io||{}))io[kind]=async(...args)=>{calls.push({kind,args:kind==='project'||kind==='servers'?null:kind==='glimpse'?{url:args[0],shots:args[1]}:args[0]});const reply=kind==='facts'&&value.byPath?value.byPath[args[0]]:value;if(reply?.throw)throw Error(reply.throw);return reply;};
  const rounds=[];for(const action of test.operations||Array.from({length:test.rounds||1},()=>({}))){if(action.begin)api.begin(conv);if(action.close)api.closed(conv);if(action.events)api.note(conv,action.events);rounds.push(await api.gate(conv,action.step||test.step||1,{io,last:!!test.last,texts:test.texts||[],given:test.given||[],vision:test.vision!==false}));}
  result={rounds,state:conv};
 }else throw Error('unknown proof fixture');
 out.push({result,calls});}process.stdout.write(JSON.stringify(out));})().catch(error=>{console.error(error);process.exitCode=1;});
