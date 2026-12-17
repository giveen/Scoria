'use strict';
// Actual Chat.compact/ruleModel with inert presentation and scripted completion.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],tests=JSON.parse(fs.readFileSync(0,'utf8'));
(async()=>{const out=[];for(const test of tests){
 const events=[],context={window:{Rules:{}},console,URL,AgentTools:{runs:pages=>pages.join(', ')},Library:{samePath:(a,b)=>a===b},Skills:{blocks:()=>''},I18n:{lang:'en',t:key=>key}};
 vm.createContext(context);const load=file=>vm.runInContext(fs.readFileSync(path.join(root,file),'utf8'),context);
 load('src/core/file-kinds.js');context.FileKinds=context.window.FileKinds;load('src/chat/chat-helpers.js');load('src/chat/chat.js');
 const chat=Object.create(context.window.Chat.prototype),conv={messages:JSON.parse(JSON.stringify(test.messages||[])),list:{append(){}}};
 chat.cwd=()=>'/owned/project';chat.nodes=new Map();chat.settings={windowOf:()=>128000};chat.span=()=>({on:false,room:128000,limit:100000});chat.ghostOf=()=>0;
 chat.compactNotice=()=>({});chat.closePart=()=>{};chat.openPart=()=>{};chat.viewOf=()=>({followBottom(){}});chat.finishNotice=()=>{};chat.system=async()=>[];chat.history=()=>[];chat.save=()=>events.push({kind:'save'});
 chat.rules=async(_conv,_turn,event,facts)=>{events.push({kind:'rule',event,facts});if(event==='PostCompact')return new Promise(()=>{});return test.got;};
 context.Providers={complete:async(_config,request)=>{events.push({kind:'model',messages:request.messages});if(test.error)throw Error(test.error);return test.summary||'Owned summary';}};
 if(test.op==='model'){
  chat.ruleModel(conv,test.from,test.to);await Promise.resolve();await Promise.resolve();
  out.push({events,notes:conv.ruleNotes||[]});continue;
 }
 const turn={config:{id:'custom:canonical-model',window:128000,output:8000},controller:{signal:{aborted:false}},part:{view:{el:{before(){}}}},queue:[],compacting:!!test.manual,switch:test.switch?'previous':''};
 try{const ok=await chat.compact(conv,turn);out.push({ok,events,messages:conv.messages});}catch(error){out.push({error:error.message,events,messages:conv.messages});}
 }process.stdout.write(JSON.stringify(out));})().catch(error=>{console.error(error);process.exitCode=1;});
