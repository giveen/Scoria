'use strict';
// The actual Electron attachment preparation and slim/flat history are the oracle.
// Attachment promises are fulfilled from owned fixture bytes; paths are never read.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=path.resolve(process.argv[2]),cases=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
const context={window:{},console,AgentTools:{runs:pages=>pages.join(', ')},Library:{samePath:(a,b)=>a===b}};vm.createContext(context);
vm.runInContext(fs.readFileSync(path.join(root,'src/core/file-kinds.js'),'utf8'),context);context.FileKinds=context.window.FileKinds;
vm.runInContext(fs.readFileSync(path.join(root,'src/chat/chat-helpers.js'),'utf8'),context);
function owner(name){const module={exports:{}};new Function('require','module','exports',fs.readFileSync(path.join(root,'desktop',name+'.js'),'utf8'))(name=>name==='@anthropic-ai/sdk'?class{}:require(name),module,module.exports);return module.exports;}
const openai=owner('openai'),anthropic=owner('anthropic');
(async()=>{const out=[];for(const test of cases){
 const attachments=test.attachments.map(item=>({...item,ready:Promise.resolve(item.payload)}));
 const content=await context.window._ChatHelpers.userContent({text:test.text,attachments},test.agent);
 const entry={role:'user',text:test.text,content,attachments:attachments.map(context.window._ChatHelpers.slim)};
 const wire=context.window._ChatHelpers.flat([entry]);out.push({entry,wire,openai:openai.convert(wire,true),anthropic:anthropic.convert(wire,true)});
}process.stdout.write(JSON.stringify(out));})().catch(error=>{console.error(error);process.exitCode=1});
