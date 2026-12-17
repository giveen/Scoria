'use strict';
// Actual Source manager/SDK helpers with inert SDK constructors; no configured command is started.
const fs=require('fs'),path=require('path'),vm=require('vm'),Module=require('module');
const root=path.resolve(__dirname,'../../../..'),original=Module._load;
Module._load=function(id,parent,...args){if(id.startsWith('@modelcontextprotocol/sdk/'))return new Proxy({},{get:()=>class{}});return original.call(this,id,parent,...args);};
const {McpManager}=require(path.join(root,'desktop/mcp.js'));
(async()=>{const out=[];for(const job of JSON.parse(fs.readFileSync(0,'utf8'))){
 if(job.kind==='environment'){
  const file=path.join(root,'node_modules/@modelcontextprotocol/sdk/dist/cjs/client/stdio.js'),source=fs.readFileSync(file,'utf8');
  const environment=job.platform==='win32'?new Proxy(job.environment,{get:(target,key)=>Object.entries(target).findLast(([name])=>name.toUpperCase()===String(key).toUpperCase())?.[1]}):job.environment;
  const context={exports:{},require:id=>id==='node:process'?{platform:job.platform,env:environment}:{}};vm.createContext(context);vm.runInContext(source.slice(0,source.indexOf('class StdioClientTransport')),context);out.push(context.exports.getDefaultEnvironment());continue;
 }
 const manager=new McpManager();
 await manager.setup({store:{read:async()=>job.configs.map(config=>({...config,enabled:false})),write:async()=>{}}});
 manager.servers.forEach((config,k)=>{config.enabled=job.configs[k].enabled!==false;});
 if(job.kind==='snapshot'){
  for(const[id,values]of Object.entries(job.runtimes||{}))manager.runtimes.set(id,{...manager.runtimes.get(id),...values});
  manager.rebuildToolIndex();out.push(manager.snapshot());
 }else if(job.kind==='update'){
  const calls=[];manager.disconnect=async(id,silent)=>{calls.push(['disconnect',id,!!silent]);manager.clients.delete(id);};manager.connect=async id=>{calls.push(['connect',id]);return true;};
  if(job.connected)manager.clients.set(job.id,{});await manager.update(job.id,job.changes);out.push({calls,servers:manager.servers});
 }else throw Error('Unknown Source manager fixture');
 }process.stdout.write(JSON.stringify(out));})().catch(error=>{console.error(error);process.exitCode=1;});
