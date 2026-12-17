'use strict';
// Record the actual source schema factory for each platform without desktop APIs.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=path.resolve(__dirname,'../..'),context=vm.createContext({window:{}});
let source=fs.readFileSync(path.join(root,'src/agent/agent-tools.js'),'utf8');
source=source.slice(0,source.indexOf('const SHELL ='))+'globalThis.shells=SHELLS;})();';vm.runInContext(source,context);
vm.runInContext(fs.readFileSync(path.join(root,'src/agent/agent-tool-schemas.js'),'utf8'),context);
const schemas=Object.fromEntries(Object.entries(context.shells).map(([platform,SHELL])=>[platform,context.window.AgentToolSchemas({SHELL}).SCHEMAS.filter(schema=>[SHELL.tool,'git'].includes(schema.function.name))]));
fs.writeFileSync(path.join(root,'rust/app/src/commands/schemas.json'),JSON.stringify(schemas,null,2)+'\n');
