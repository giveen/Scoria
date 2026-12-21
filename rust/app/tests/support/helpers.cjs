'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],cases=JSON.parse(fs.readFileSync(0,'utf8'));
let clock=0;class Chat{};Chat.internals={};
Chat.prototype.run=()=>null;Chat.prototype.end=()=>null;
let waitLimit=0;
const context={Chat,window:{dispatchEvent(){}},CustomEvent:class{},Date:{now:()=>clock},Map,Set,AbortController,setTimeout(fn,ms){waitLimit=ms;fn();return 1;},clearTimeout(){}};vm.createContext(context);
vm.runInContext(fs.readFileSync(path.join(root,'src/chat/chat-helpers.js'),'utf8'),context);Chat.internals=context.window._ChatHelpers;
const source=fs.readFileSync(path.join(root,'src/core/helpers.js'),'utf8'),marker='Chat.HELPERS = HELPERS;';
if(!source.includes(marker))throw Error('Actual Source helper export moved');
vm.runInContext(source.replace(marker,'window.__Core={words,short,line,report,stored,restored,helperTranscript,NOTE,find,listOf,working,unread};'+marker),context);
const core=context.window.__Core;
(async()=>{
const answer=[];
for(const item of cases){
 clock=item.now??10000;
 if(item.op==='words')answer.push(core.words(item.value));
 else if(item.op==='schemas'){vm.runInContext(fs.readFileSync(path.join(root,'src/agent/agent-tool-schemas.js'),'utf8'),context);answer.push(context.window.AgentToolSchemas({SHELL:'run_bash'}).SCHEMAS.filter(tool=>['spawn_agent','wait_agent','send_message','interrupt_agent','list_agents'].includes(tool.function.name)));}
 else if(item.op==='short')answer.push(core.short(item.value,item.limit));
 else if(item.op==='restore')answer.push(core.stored(core.restored(item.helper)));
 else if(item.op==='report'){const helper=core.restored(item.helper);const text=core.report(helper);answer.push({text,reported:helper.reported});}
 else if(item.op==='line')answer.push(core.line(core.restored(item.helper)));
 else if(item.op==='transcript')answer.push(core.helperTranscript(item.messages));
 else if(item.op==='stored')answer.push(core.stored({...item.helper,files:new Set(item.helper.files)}));
 else if(item.op==='find'){const conv={helpers:new Map(item.helpers.map(helper=>[helper.id,core.restored(helper)]))};answer.push(core.find(conv,item.name)?.id??null);}
 else if(item.op==='note')answer.push(core.NOTE[item.name](...item.args));
 else if(item.op==='waitLimit'){
  const chat=new Chat();chat.keepHelpers=()=>{};const helper=core.restored({id:'h1',title:'Owned',task:'Task',state:'done'});helper.state='working';helper.ended=0;
  await chat.waitHelpers({helpers:new Map([['h1',helper]])},{controller:new AbortController()},item.args);answer.push(waitLimit/1000);
 }
 else if(item.op==='wake'){
  const chat=new Chat(),guard=item.guard;let resumed=0;chat.library={chat:()=>guard.chat_exists?{}:null};chat.agent=()=>guard.agent;chat.config=()=>({ready:guard.model_ready});chat.resume=()=>{resumed++;};
  const helper=core.restored(item.helper);helper.state=item.helper.state;helper.reported=!!item.helper.reported;
  const conv={helpers:new Map([[helper.id,helper]]),turn:guard.turn_active?{}:null,helpersHeld:item.held,record:guard.record_exists?{}:null,locked:!guard.unlocked};
  answer.push({ready:chat.wakeAgent(conv),resumed});
 }
 else if(item.op==='actions'){
  const items=item.helpers||[],conv={helpers:items.length?new Map(items.map(helper=>[helper.id,core.restored(helper)])):null,helperSeq:Math.max(0,...items.map(helper=>Number(String(helper.id).slice(1))||0))};
  const chat=new Chat();chat.helpersOn=true;chat.keepHelpers=()=>{};chat.wakeAgent=()=>false;chat.helperConv=(_,helper)=>(helper.conv||={});
  chat.runHelper=(_,helper)=>{helper.state='working';helper.ended=0;helper.spent=false;};
  const steps=[];
  for(const step of item.steps){clock=step.now??clock;let reply=null;
   if(step.name==='spawn_agent')reply=chat.spawnHelper(conv,{config:{}},step.args);
   else if(step.name==='send_message')reply=chat.messageHelper(conv,{config:{}},step.args);
   else if(step.name==='interrupt_agent')reply=chat.interruptHelper(conv,step.args);
   else if(step.name==='list_agents')reply=chat.listHelpers(conv);
   else if(step.name==='news')reply=chat.helperNews(conv);
   else if(step.name==='user')chat.run(conv,'',{},null);
   else if(step.name==='end')chat.end(conv,{},null,null);
   else if(step.name==='stop')chat.stopHelpers(conv);
   else if(step.name==='tell')reply=chat.tellHelper(conv,step.id,step.text);
   else if(step.name==='finish'){const helper=conv.helpers.get(step.id);Object.assign(helper,{state:step.state,ended:clock,deed:null});if('final'in step)helper.final=step.final;if('error'in step)helper.error=step.error;}
   else throw Error('Unknown action '+step.name);
   steps.push(JSON.parse(JSON.stringify({reply,held:!!conv.helpersHeld,helpers:core.listOf(conv).map(helper=>({stored:core.stored(helper),inbox:helper.inbox}))})));
  }
  answer.push(steps);
 }
 else throw Error('Unknown Source helper fixture '+item.op);
}
process.stdout.write(JSON.stringify(answer));
})().catch(error=>{console.error(error);process.exitCode=1;});
