'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
function load(root){
 const context={window:{}};vm.createContext(context);
 const source=fs.readFileSync(path.join(root,'src/agent/ask-card.js'),'utf8');
 const marker='window.AskDeck = Object.assign(AskDeck, { clean, report, record });';
 if(!source.includes(marker))throw Error('Source AskDeck export changed');
 vm.runInContext(source.replace(marker,'window.AskDeck = Object.assign(AskDeck, { clean, report, record, given, phrase, LIMITS, RECOMMENDED });'),context);
 const schemaSource=fs.readFileSync(path.join(root,'src/agent/agent-tool-schemas.js'),'utf8');
 vm.runInContext(schemaSource,context);
 const helpers=fs.readFileSync(path.join(root,'src/chat/chat-helpers.js'),'utf8'),at=helpers.indexOf('const ASK = {');
 if(at<0)throw Error('Source ASK errors changed');
 const errors=vm.runInNewContext(helpers.slice(at,helpers.indexOf('\n};',at)+3)+'\nASK;');
 errors.cancelled=vm.runInNewContext(/cancelled:\s*('(?:\\.|[^'])*')/.exec(helpers)[1]);
 const schema=context.window.AgentToolSchemas({SHELL:{tool:'owned_shell',about:'',command:''}}).SCHEMAS.find(schema=>schema.function.name==='ask_user');
 const api=context.window.AskDeck;
 return{api,source,schemaSource,helpers,errors,schema,other:/!\/(.*?)\/iu\.test\(option\.label\)/.exec(source)[1]};
}
module.exports={load};
if(require.main===module){
 const {api,schema,errors}=load(process.argv[2]),cases=JSON.parse(fs.readFileSync(0,'utf8'));
 const results=cases.map(test=>{
  if(test.op==='clean')return api.clean(test.raw);
  if(test.op==='headerUnits')return api.clean(test.raw)[0].header.split('').map(char=>char.charCodeAt(0));
  if(test.op==='format'){const questions=api.clean(test.raw);return{questions,report:api.report(questions,test.answers),record:api.record(questions,test.answers),given:test.answers.map(api.given),phrases:test.answers.map((answer,index)=>api.phrase(questions[index],answer))};}
  if(test.op==='schema')return{schema,errors};
  throw Error('unknown ask fixture');
 });
 process.stdout.write(JSON.stringify(results));
}
