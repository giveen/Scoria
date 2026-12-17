'use strict';
// Actual source classification/navigation/creation methods; no renderer or provider calls.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],chat=fs.readFileSync(path.join(root,'src/chat/chat.js'),'utf8'),workspace=fs.readFileSync(path.join(root,'src/ui/workspace-mode.js'),'utf8'),library=fs.readFileSync(path.join(root,'src/ui/library.js'),'utf8');
function section(text,begin,end){const a=text.indexOf(begin),b=text.indexOf(end,a);if(a<0||b<a)throw Error('Original methods moved: '+begin);return text.slice(a,b)}
const scope={window:{},AgentTools:{available:true},MODES:['chat','ghost'],STORAGE:'openghost.workspace',reducedMotion:()=>true,localStorage:{setItem:()=>{}},document:{documentElement:{dataset:{}}},uid:()=> 'new-fixture',Date:{now:()=>123},titleFrom:()=> 'Fixture title'};
vm.createContext(scope);
vm.runInContext('class ChatRef{'+section(chat,' isPlainChat(conv',' chatTools(conv')+section(chat,' agent(conv)',' begin(conv,')+section(chat,' newTemporary() {',' // Keeping a temporary')+'};this.chatReference=new ChatRef;',scope);
scope.chatReference.config=()=>({tools:true});scope.chatReference.cwd=()=>'/owned/workspace';
const classify=[];
for(const mode of ['chat','ghost'])for(const record of [null,{}, {kind:'chat'},{kind:'task'},{kind:'CHAT'}]){const conv=record?{record}:{};scope.chatReference.workspaceMode=mode;classify.push({mode,record,plain:scope.chatReference.isPlainChat(conv),agent:scope.chatReference.agent(conv)})}
const temporaryDrafts=[];
for(const mode of ['chat','ghost']){Object.assign(scope.chatReference,{workspaceMode:mode,draft:null,newDraft:()=>({}),settings:{resolve:()=> 'fixture'},opening:0,activate(value){this.active=value},onChange(){}});scope.chatReference.newTemporary();const value=scope.chatReference.active;temporaryDrafts.push({mode,kind:value.kind,folder:value.folder,temporary:value.temporaryDraft,plain:scope.chatReference.isPlainChat(value),agent:scope.chatReference.agent(value)})}
vm.runInContext('class WorkspaceRef{'+section(workspace,' set(mode, {',' animateWorkspace(')+'};this.reference=new WorkspaceRef;',scope);
const noop=()=>{},tabs={};for(const mode of ['chat','ghost'])tabs[mode]={classList:{toggle:noop},setAttribute:noop};
const calls=[],records={agent:{id:'agent'},plain:{id:'plain',kind:'chat'}};
Object.assign(scope.reference,{mode:'ghost',ready:true,last:{chat:'',ghost:''},chat:{activeId:'agent',open:id=>calls.push(['open',id]),newChat:()=>calls.push(['new'])},library:{chat:id=>records[id]},app:{classList:{toggle:noop}},root:{dataset:{}},tabs,snapBar:noop,sync:noop});
const transitions=[];
for(const [next,active] of [['chat','agent'],['ghost','plain'],['chat','agent'],['chat','plain'],['ghost',''],['chat','agent']]){scope.reference.chat.activeId=active;const start=calls.length;scope.reference.set(next,{animate:false});transitions.push({next,active,calls:calls.slice(start),last:{...scope.reference.last}})}
vm.runInContext('class LibraryRef{'+section(library,' create({ folder,',' // A temporary chat the user chooses')+'};this.libraryReference=new LibraryRef;',scope);
Object.assign(scope.libraryReference,{home:{path:'/owned/chats'},space:()=> 'owned-space',folder:folder=>({path:folder.path}),fresh:new Set(),chats:[],changed:noop});
const created=[];for(const kind of ['','chat'])for(const temporary of [false,true]){const record=temporary?scope.libraryReference.createTemporary({kind}):scope.libraryReference.create({kind,folder:{path:'/owned/project'},text:'Fixture',attachments:[]});created.push({kind,temporary,record})}
const memoryExpression=/const kept = (Memory\.on && !conv\.record\?\.memoryOff && !conv\.record\?\.temporary) \? Memory\.lines/.exec(chat)?.[1];if(!memoryExpression)throw Error('Original memory guard moved');
const memory=[];for(const global of [false,true])for(const temporary of [false,true])for(const memoryOff of [null,false,true,0,1,'','false',{}]){scope.Memory={on:global};scope.conv={record:{temporary,memoryOff}};memory.push({global,temporary,memoryOff,enabled:vm.runInContext('!!('+memoryExpression+')',scope)})}
console.log(JSON.stringify({classify,temporaryDrafts,transitions,created,memory},null,2));
