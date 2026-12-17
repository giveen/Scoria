'use strict';
// The actual source Library.fork method with owned in-memory stores/media adapters.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
(async()=>{
 const root=process.argv[2],input=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
 const source=fs.readFileSync(path.join(root,'src/ui/library.js'),'utf8'),begin=source.indexOf(' async fork(id, {'),end=source.indexOf(' // Sealed with the key',begin);
 if(begin<0||end<begin)throw Error('Original fork method moved');
 const copies=[],writes={};const scope={uid:()=>input.id,Date:{now:()=>input.now},I18n:{t:()=> 'New chat'},window:{openghost:{pictures:{copy:async(...args)=>copies.push(args)}}}};
 vm.createContext(scope);vm.runInContext('class Reference{'+source.slice(begin,end)+'};this.reference=new Reference;',scope);
 Object.assign(scope.reference,{chat:()=>input.chat,titleOf:()=>input.title,keys:new Map(),titles:new Map(),fresh:new Set(),chats:[input.chat],notes:async()=>input.notes,side:async()=>input.mini,record:async()=>input.record.text,queue:async(_id,fn)=>fn(),store:{write:async(key,value)=>{writes[key]=value}},changed:()=>{}});
 const made=await scope.reference.fork(input.chat.id,{messages:input.messages,tokens:input.tokens});
 console.log(JSON.stringify({chat:made,writes,copies},null,2));
})().catch(error=>{console.error(error);process.exitCode=1});
