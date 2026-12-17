'use strict';
// Unchanged source module, inert bridges: no tool execution is invoked.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],cases=JSON.parse(fs.readFileSync(0,'utf8'));
const source=fs.readFileSync(path.join(root,'src/agent/agent-tools.js'),'utf8');
const factory=fs.readFileSync(path.join(root,'src/agent/agent-tool-schemas.js'),'utf8');
(async()=>{
 const contexts={};
 for(const platform of ['linux','darwin','win32']){
  let changed;const context=vm.createContext({I18n:{t:key=>key},window:{openghost:{platform,mcp:{list:()=>Promise.resolve({tools:[]}),onChange:cb=>changed=cb}}}});
  vm.runInContext(factory,context);vm.runInContext(source,context);await Promise.resolve();
  contexts[platform]={api:context.window.AgentTools,changed};
 }
 const result=cases.map(c=>{
  const {api,changed}=contexts[c.platform];changed({tools:c.meta?[{fullName:c.name,...c.meta}]:[]});
  return {rule:api.approvalRule(c.name,c.args,{cwd:c.cwd}),...(c.describe?{about:api.describe(c.name,c.args,c.cwd)}:{})};
 });
 console.log(JSON.stringify(result));
})().catch(error=>{console.error(error);process.exitCode=1;});
