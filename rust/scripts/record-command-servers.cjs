'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm'),crypto=require('node:crypto');
const root=path.resolve(__dirname,'../..'),source=fs.readFileSync(path.join(root,'src/chat/chat-helpers.js'),'utf8');
const marker='window._ChatHelpers = {';if(!source.includes(marker))throw Error('Original shared command classifier moved');
const context={window:{}};vm.createContext(context);vm.runInContext(source.replace(marker,'window.__OwnedShared = SHARED; '+marker),context);
fs.writeFileSync(path.join(root,'rust/assets/command-servers.json'),JSON.stringify({source_sha256:crypto.createHash('sha256').update(source).digest('hex'),pattern:context.window.__OwnedShared.server.source,flags:context.window.__OwnedShared.server.flags,settle:context.window._ChatHelpers.DESK.settle},null,2)+'\n');
