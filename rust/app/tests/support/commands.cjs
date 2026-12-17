'use strict';
// Actual trusted source helpers; Electron and all other desktop services stay inert.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const [root,serialized]=process.argv.slice(2),input=JSON.parse(serialized),moduleStub={exports:{}};
const context=vm.createContext({require(name){if(name==='electron')return {app:{getPath:()=>'/owned-profile'},net:{}};if(name.startsWith('./'))return {};return require(name)},module:moduleStub,process,Buffer,setTimeout,clearTimeout,URL,AbortController});
vm.runInContext(fs.readFileSync(path.join(root,'desktop/tools.js'),'utf8')+'\nmodule.exports.reference={Output,clampSeconds};',context);
const {Output,clampSeconds}=moduleStub.exports.reference;
const outputs=input.outputs.map(chunks=>{const output=new Output;for(const chunk of chunks)output.add(chunk);return output.text()});
const schemasContext=vm.createContext({window:{}});let source=fs.readFileSync(path.join(root,'src/agent/agent-tools.js'),'utf8');source=source.slice(0,source.indexOf('const SHELL ='))+'globalThis.shells=SHELLS;})();';vm.runInContext(source,schemasContext);
vm.runInContext(fs.readFileSync(path.join(root,'src/agent/agent-tool-schemas.js'),'utf8'),schemasContext);
const schemas=Object.fromEntries(Object.entries(schemasContext.shells).map(([platform,SHELL])=>[platform,schemasContext.window.AgentToolSchemas({SHELL}).SCHEMAS.filter(schema=>[SHELL.tool,'git'].includes(schema.function.name))]));
console.log(JSON.stringify({outputs,timeouts:input.timeouts.map(value=>clampSeconds(value,120)),schemas}));
