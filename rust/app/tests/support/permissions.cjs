'use strict';
// The whole original module is evaluated unchanged. All adapters are inert and
// only its public, pure needsApproval/inside/place methods are called.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],cases=JSON.parse(fs.readFileSync(0,'utf8'));
const source=fs.readFileSync(path.join(root,'src/agent/agent-tools.js'),'utf8');
const factory=fs.readFileSync(path.join(root,'src/agent/agent-tool-schemas.js'),'utf8');
(async()=>{
 const contexts={};
 for(const platform of ['linux','darwin','win32']){
  let changed;const context=vm.createContext({window:{openghost:{platform,mcp:{list:()=>Promise.resolve({tools:[]}),onChange:cb=>changed=cb}}}});
  vm.runInContext(factory,context);vm.runInContext(source,context);await Promise.resolve();
  contexts[platform]={api:context.window.AgentTools,changed};
 }
 const result=cases.map(c=>{
  const {api,changed}=contexts[c.platform];changed({tools:c.annotations?[{fullName:c.name,name:'fixture',annotations:c.annotations}]:[]});
  return {approval:api.needsApproval(c.name,c.args,{mode:c.mode,cwd:c.cwd}),inside:api.inside(c.cwd,c.path),place:api.place(c.cwd,c.path)};
 });
 console.log(JSON.stringify(result));
})().catch(error=>{console.error(error);process.exitCode=1;});
