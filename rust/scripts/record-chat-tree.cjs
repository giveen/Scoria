'use strict';
// Run the actual source tree method with inert constructor state only.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const source=fs.readFileSync(path.join(process.argv[2],'src/chat/chat-list.js'),'utf8');
const begin=source.indexOf(' tree(chats) {'),end=source.indexOf(' // The first `count` chats',begin);
if(begin<0||end<begin)throw Error('Original ChatList.tree moved');
const scope={FORK_STEPS:Number(/const FORK_STEPS = (\d+);/.exec(source)?.[1])};if(!Number.isInteger(scope.FORK_STEPS))throw Error('Source fork depth limit moved');vm.createContext(scope);
vm.runInContext('class Reference{'+source.slice(begin,end)+'};this.reference=new Reference;',scope);
const cases=JSON.parse(fs.readFileSync(0,'utf8'));
console.log(JSON.stringify(cases.map(chats=>{scope.reference.depths=new Map();return scope.reference.tree(chats).map(chat=>({index:chats.indexOf(chat),depth:scope.reference.depths.get(chat.id)}))})));
