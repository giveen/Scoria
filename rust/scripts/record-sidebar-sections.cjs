'use strict';
// Execute the original render planner with inert row/group DOM, preserving source filters.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const list=fs.readFileSync(path.join(process.argv[2],'src/chat/chat-list.js'),'utf8'),library=fs.readFileSync(path.join(process.argv[2],'src/ui/library.js'),'utf8');
function slice(text,a,b){const start=text.indexOf(a),end=text.indexOf(b,start);if(start<0||end<start)throw Error('Original method moved: '+a);return text.slice(start,end)}
const methods=['isHome','within','activity'].map(name=>new RegExp(' '+name+'\\([^]*?\\n \\}').exec(library)?.[0]);if(methods.some(method=>!method))throw Error('Original Library methods moved');
const cases=JSON.parse(fs.readFileSync(0,'utf8'));
console.log(JSON.stringify(cases.map(input=>{
 const scope={window:{openghost:{platform:input.platform||'linux'},Routines:{of:id=>input.runs?.[id]||[]}},Routines:{live:item=>!!item.live},I18n:{t:key=>key},FORK_STEPS:2,key:path=>path,HOME:Symbol(),clearTimeout(){},place:(parent,children)=>{scope.result=children},Map,Set};vm.createContext(scope);
 vm.runInContext(slice(library,'const pathKey =','function titleFrom')+'class LibRef{'+methods.join('')+'titleOf(chat){return chat.lock?"":chat.title}};this.lib=new LibRef;class Reference{'+slice(list,' render() {',' folder(folder,')+slice(list,' tree(chats) {',' // The first `count` chats')+'};this.ref=new Reference;',scope);
 Object.assign(scope.lib,{chats:input.chats,folders:input.folders,home:{}});
 const ref=scope.ref;Object.assign(ref,{library:scope.lib,query:input.query||'',workspace:input.plain?'chat':'ghost',chat:{workspaceMode:input.plain?'chat':'ghost',isDraft:false},draft:{fresh:false},rows:new Map(),groups:new Map(),pairGroups:new Map(),glide:{kind:'glide'},pinnedHead:{kind:'pinned'},chatsHead:{kind:'chats'},foldersHead:{kind:'folders'},archivedHead:{kind:'archived'},trashHead:{kind:'trash'},hint:{kind:'hint'},onCalendar:null,onSkills:null,onNewRoutine:()=>{},pairChats:(_pairs,match)=>input.chats.filter(match),measure:()=>new Map(),flip(){},item:chat=>({id:chat.id}),routinesGroup:chats=>({kind:'routines',ids:chats.map(chat=>chat.id)}),home:chats=>({kind:'home',ids:chats.map(chat=>chat.id)}),folder:(folder,chats)=>({kind:'project',path:folder.path,ids:chats.map(chat=>chat.id)})});ref.render();
 const groups=[];let current=null;
 for(const item of scope.result){
  if(item.kind==='archived'||item.kind==='trash')break;
  if(item.kind==='pinned'||item.kind==='chats'){current={kind:item.kind==='chats'?'loose':'pinned',ids:[]};groups.push(current);}
  else if(['routines','home','project'].includes(item.kind)){groups.push(item);current=null;}
  else if(item.kind==='folders')current=null;
  else if(item.id&&current)current.ids.push(item.id);
 }
 return groups;
})));
