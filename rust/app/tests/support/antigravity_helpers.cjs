'use strict';
// Characterize actual original helpers/permission handler without editing source,
// launching agy, reading account files or making network requests.
const fs=require('node:fs'),path=require('node:path'),{createRequire}=require('node:module');
const {PassThrough}=require('node:stream'),{EventEmitter}=require('node:events');
const source=path.resolve(process.argv[2]),input=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
const record={exports:{}};
new Function('require','module','exports','__filename','__dirname',fs.readFileSync(source,'utf8')+'\nmodule.exports.testOnly={createRuntime,hashTurns,hashText,chunkText,MODE_MAP,listedModels,imageBlocksOf,imageTypeOf};')(
  createRequire(source),record,record.exports,source,path.dirname(source));
const agy=record.exports;
(async()=>{
 const child=new EventEmitter();child.stdin=new PassThrough();child.stdout=new PassThrough();child.stderr=new PassThrough();
 child.stdin.on('data',chunk=>{
  for(const line of chunk.toString().trim().split('\n')){const message=JSON.parse(line);if(message.method==='initialize')queueMicrotask(()=>child.stdout.write(JSON.stringify({jsonrpc:'2.0',id:message.id,result:{protocolVersion:1}})+'\n'));}
 });
 const runtime=agy.testOnly.createRuntime({cliPath:'owned-in-memory-fixture',spawner:()=>child});await runtime.ready;
 runtime.sessions.set('live',{});const select=runtime.rpc.requests.get('session/request_permission');
 const permissions=[];for(const item of input.permissions)permissions.push(await select({sessionId:item.live?'live':'missing',options:item.options}));
 runtime.rpc.close();child.stdin.end();child.stdout.end();child.stderr.end();
 const listings=[];for(const text of input.listings){listings.push(await agy.testOnly.listedModels('owned-in-memory-fixture',()=>{const child=new EventEmitter();child.stdout=new PassThrough();child.kill=()=>{};queueMicrotask(()=>{child.stdout.write(text);child.emit('exit',0);});return child;}));}
 process.stdout.write(JSON.stringify({
  models:input.models.map(item=>agy.offeredModels(item.reply,item.context)),
  mcps:input.mcps.map(agy.acpMcpServers),dirs:input.dirs.map(agy.acpAdditionalDirectories),
  commands:input.commands.map(agy.commandList),usage:input.usage.map(agy.parseUsage),
  prompts:input.prompts.flatMap(messages=>[true,false].map(vision=>{const made=agy.buildPrompt(messages,vision);return{system:made.system,history:made.history,blocks:made.blocks,turns:made.turns,toolNames:Object.fromEntries(made.toolNames),formatted:agy.formatPrompt(messages,vision),hash:agy.testOnly.hashTurns(made.turns)};})),
  permissions,thinking:input.levels.map(level=>agy.THINKING[level]||null),modes:input.modes.map(mode=>agy.testOnly.MODE_MAP[mode]||null),chunks:input.chunks.map(agy.testOnly.chunkText),
  listings,images:input.images.map(agy.testOnly.imageBlocksOf),imageTypes:input.imageTypes.map(agy.testOnly.imageTypeOf),
 }));
})().catch(error=>{console.error(error);process.exitCode=1;});
