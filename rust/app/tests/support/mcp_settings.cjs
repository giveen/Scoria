'use strict';
// Actual Source settings renderer and discovery, with inert SDK and fixture-only file reads.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm'),Module=require('module');
const root=path.resolve(__dirname,'../../../..'),original=Module._load;
let files={};
Module._load=function(id,parent,...args){
 if(id.startsWith('@modelcontextprotocol/sdk/'))return new Proxy({},{get:()=>class{}});
 if(id==='node:fs/promises')return {readFile:async file=>{if(!(file in files))throw Error('Absent fixture');return files[file];}};
 if(id==='node:os')return {homedir:()=>'/owned-home'};
 return original.call(this,id,parent,...args);
};
const {McpManager}=require(path.join(root,'desktop/mcp.js'));
const {McpError}=original.call(Module,path.join(root,'node_modules/@modelcontextprotocol/sdk/dist/cjs/types.js'),module);
const context={window:{},I18n:{t:(key,params)=>params?.tools??key}};vm.createContext(context);
vm.runInContext(fs.readFileSync(path.join(root,'src/settings/settings-mcp.js'),'utf8'),context);
const unescape=s=>s.replace(/&quot;/g,'"').replace(/&lt;/g,'<').replace(/&gt;/g,'>').replace(/&amp;/g,'&');
(async()=>{
 const out=[];
 for(const job of JSON.parse(fs.readFileSync(0,'utf8'))){
  if(job.kind==='error'){out.push(new McpError(job.code,job.message,job.data).message);continue;}
  if(job.kind==='discover'){
   files=Object.fromEntries(Object.entries(job.files).map(([name,data])=>[path.join('/owned-home',name),typeof data==='string'?data:JSON.stringify(data)]));
   for(const [name,bytes] of Object.entries(job.rawFiles||{}))files[path.join('/owned-home',name)]=Buffer.from(bytes).toString('utf8');
   const manager=new McpManager();manager.servers=job.existing||[];out.push(await manager.discover());continue;
  }
  const settings=Object.create(context.window.McpSettings.prototype);
  Object.assign(settings,{servers:[job.server],expanded:new Set(),subtab:new Map(),confirmRemove:'',emptyEl:{},listEl:{},bindListEvents:()=>{}});
  settings.renderList();const html=settings.listEl.innerHTML;
  const target=unescape(html.match(/class="mcp-server-target">([^<]*)/)[1]);
  const pills=[...html.matchAll(/class="mcp-pill">([^<]*)/g)].map(match=>unescape(match[1]));
  const tools=job.server.tools||[],disabled=new Set(job.server.disabledTools||[]);
  out.push({target,transport:pills[0],version:pills[1]||'',tools:tools.length,enabledTools:tools.filter(tool=>!disabled.has(tool.name)).length,resources:(job.server.resources||[]).length,prompts:(job.server.prompts||[]).length});
 }
 process.stdout.write(JSON.stringify(out));
})().catch(error=>{console.error(error);process.exitCode=1;});
