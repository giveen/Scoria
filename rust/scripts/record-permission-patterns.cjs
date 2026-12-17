'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=path.resolve(__dirname,'../..'),source=fs.readFileSync(path.join(root,'src/agent/agent-tools.js'),'utf8'),factory=fs.readFileSync(path.join(root,'src/agent/agent-tool-schemas.js'),'utf8');
const recorded={};
for(const platform of ['linux','darwin','win32']){
 const context=vm.createContext({window:{openghost:{platform}}});vm.runInContext(factory,context);
 // Record the source regex data; the differential oracle separately loads the whole unchanged module.
 const prefix=source.slice(0,source.indexOf('// What a step does'));
 vm.runInContext(prefix+'globalThis.patterns={risk:RISKY_SHELL.map(re=>({source:re.source,flags:re.flags})),outside:OUTSIDE_SHELL.map(re=>({source:re.source,flags:re.flags})),absolute:{source:ABSOLUTE.source,flags:ABSOLUTE.flags}};})();',context);
 recorded[platform]=context.patterns;
}
fs.mkdirSync(path.join(root,'rust/app/src/permissions'),{recursive:true});fs.writeFileSync(path.join(root,'rust/app/src/permissions/patterns.json'),JSON.stringify(recorded,null,2)+'\n');
