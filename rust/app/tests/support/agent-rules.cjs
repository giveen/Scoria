'use strict';
// Actual Electron Chat rule adapters, with effects supplied as scripted Fired snapshots.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],cases=JSON.parse(fs.readFileSync(0,'utf8'));
const context={window:{openghost:{platform:process.platform,mcp:{list:async()=>({tools:[]}),onChange(){}}}},console,URL,setTimeout,clearTimeout,Library:{samePath:(a,b)=>a===b}};
vm.createContext(context);
function load(file){vm.runInContext(fs.readFileSync(path.join(root,file),'utf8'),context);}
load('src/agent/agent-tool-schemas.js');load('src/agent/agent-tools.js');context.AgentTools=context.window.AgentTools;
load('src/core/file-kinds.js');context.FileKinds=context.window.FileKinds;
load('src/chat/chat-helpers.js');load('src/settings/rules.js');context.Rules=context.window.Rules;
load('src/chat/chat.js');
load('src/agent/ask-card.js');context.AskDeck=context.window.AskDeck;
context.Rules.untrusted=async()=>null;
(async()=>{const results=[];for(const test of cases){
 const chat=Object.create(context.window.Chat.prototype),seen=[];
 chat.cwd=()=>test.cwd;chat.rules=async(_conv,_turn,event,facts)=>{seen.push({event,facts});if(test.arriveAt===event)(_conv.ruleNotes||=[]).push(test.arrivalNote);return test.gotByEvent?.[event]??test.got;};
 const conv={messages:test.messages||[],record:test.fork?{forkOf:'parent'}:{},ruleNotes:test.notes||[]},turn={config:{id:test.model||'fixture'},controller:{signal:{aborted:false}},stopKept:test.kept||0,stopTotal:test.total||0};
 let result;
 if(test.op==='before')result=await chat.ruleBefore(conv,turn,{name:test.name,args:test.args,cwd:test.cwd,id:test.id});
 else if(test.op==='permission')result=await chat.rulePermission(conv,turn,{name:test.name,args:test.args,cwd:test.cwd});
 else if(test.op==='after')result=await chat.ruleAfter(conv,turn,{name:test.name,args:test.args,cwd:test.cwd,id:test.id,notes:test.notes||''},test.output);
 else if(test.op==='stop')result=await chat.ruleStopping(conv,turn,test.said);
 else if(test.op==='facts')result=chat.stepFacts(test.name,test.args,{cwd:test.cwd,id:test.id});
 else if(test.op==='prompt'){try{result=await chat.rulePrompt(conv,turn,test.messages.at(-1));}catch(error){result={error:String(error.message),rule:!!error.rule};}}
 else if(test.op==='error')result=context.window._ChatHelpers.ruleError({status:test.status});
 else if(test.op==='notice'){chat.ruleNotice(conv,turn,test.type,test.message);result=null;}
 else if(test.op==='ask'){
  turn.queue=test.queued?[{}]:[];turn.pills=[];
  chat.main={querySelector:()=>test.supported?{}:null};
  chat.dismissGhost=()=>{};chat.syncAsk=()=>{if(conv.ask)conv.ask.settle(test.answers);};chat.replied=()=>{};chat.viewOf=()=>chat;chat.showGhost=()=>{};
  result={report:await chat.useAsk(conv,turn,{},test.args),pills:turn.pills};
 }
 else if(test.op==='apply'){
  result=JSON.parse(JSON.stringify(test.messages));const entry=result.findLast(entry=>entry.role==='user');
  if(entry){if(test.blocked)context.window._ChatHelpers.drop(result,entry);else entry.content=context.window._ChatHelpers.withNote(entry.content,test.note);}
 }
 else throw Error('Unknown owned operation');
 results.push({result,seen,stopped:turn.ruleStop||null,kept:turn.stopKept,total:turn.stopTotal,pending:conv.ruleNotes||[]});
 }process.stdout.write(JSON.stringify(results));})().catch(error=>{console.error(error);process.exitCode=1;});
