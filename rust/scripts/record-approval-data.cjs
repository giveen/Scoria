'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=path.resolve(__dirname,'../..'),source=fs.readFileSync(path.join(root,'src/agent/agent-tools.js'),'utf8'),factory=fs.readFileSync(path.join(root,'src/agent/agent-tool-schemas.js'),'utf8');
const context=vm.createContext({window:{openghost:{platform:'linux'}}});
vm.runInContext(factory,context);
const prefix=source.slice(0,source.indexOf('// Commands and pipeline stages'));
vm.runInContext(prefix+`globalThis.data={SHELL_EFFECTS,READ_COMMAND,READ_WORDS,FILE_COMMANDS,POSIX_EFFECTS,POSIX_READS,POSIX_FILES,POSIX_FIRST,POSIX_LEADING,POSIX_VALUES,POSIX_PATH_OPTIONS,POSIX_STOPS,POSIX_PREFIXES};})();`,context);
const data=JSON.stringify(context.data,(_key,value)=>Object.prototype.toString.call(value)==='[object Set]'?[...value]:Object.prototype.toString.call(value)==='[object RegExp]'?{source:value.source,flags:value.flags}:value,2);
fs.writeFileSync(path.join(root,'rust/app/src/permissions/approval-data.json'),data+'\n');
vm.runInContext(fs.readFileSync(path.join(root,'src/core/glyphs.js'),'utf8'),context);
for(const name of ['terminal','folder','file','globe']) {
 const svg=context.window.Glyphs[name].replace('<svg ','<svg xmlns="http://www.w3.org/2000/svg" ').replaceAll('currentColor','#ffffff');
 fs.writeFileSync(path.join(root,`rust/assets/approval-${name}.svg`),svg+'\n');
}
