'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const list=fs.readFileSync(path.join(process.argv[2],'src/chat/chat-list.js'),'utf8'),library=fs.readFileSync(path.join(process.argv[2],'src/ui/library.js'),'utf8');
const loose=[...list.matchAll(/const loose = this\.tree\((.+)\);/g)].map(match=>match[1]);
const pinned=/const pinned = this\.tree\((.+)\);/.exec(list)?.[1];if(loose.length!==2||!pinned)throw Error('Original tree group expressions moved');
const pathBegin=library.indexOf('const pathKey ='),pathEnd=library.indexOf('function titleFrom',pathBegin);
const methods=['isHome','within'].map(name=>new RegExp(' '+name+'\\([^]*?\\n \\}').exec(library)?.[0]);if(methods.some(method=>!method))throw Error('Original library grouping methods moved');
const cases=JSON.parse(fs.readFileSync(0,'utf8'));
console.log(JSON.stringify(cases.map(entry=>{
 const scope={window:{openghost:{platform:entry.platform}},main:entry.chats};vm.createContext(scope);
 vm.runInContext(library.slice(pathBegin,pathEnd)+'class LibRef{'+methods.join('')+'};this.lib=new LibRef;',scope);
 scope.routines=entry.chats.filter(chat=>!chat.pinned&&chat.routine);
 const groups=[vm.runInContext(pinned,scope),vm.runInContext(loose[entry.plain?0:1],scope)];
 if(!entry.plain)for(const folder of new Set(entry.chats.filter(chat=>!scope.lib.isHome(chat)).map(chat=>chat.folder)))groups.push(entry.chats.filter(chat=>!chat.pinned&&scope.lib.within(chat,folder)));
 return groups.some(group=>entry.chats.every(chat=>group.includes(chat)));
})));
