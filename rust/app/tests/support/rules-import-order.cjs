'use strict';
// Run original import and authoring functions unchanged; completion is scripted.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],cases=JSON.parse(fs.readFileSync(0,'utf8'));
const source=fs.readFileSync(path.join(root,'src/settings/rules.js'),'utf8');
(async()=>{
 const results=[];
 for(const test of cases){
  const context={window:{openghost:{platform:test.platform||'linux'}},console,URL,Promise,setTimeout,clearTimeout};
  vm.createContext(context);vm.runInContext(source,context);const api=context.window.Rules;
  const imported=api.importClaude(test.hooks,test.from);imported.forEach((rule,index)=>rule.id=`<generated-${index}>`);
  const serialized=JSON.stringify(imported),edits=[];
  if(test.edit)for(const rule of imported)for(const op of ['adapt','revise']){
   const calls=[];const complete=async messages=>{calls.push(messages);return JSON.stringify(test.reply);};
   if(op==='adapt')await api.adapt(rule,complete,test.lang,test.places);
   else await api.revise(rule,test.words,complete,test.lang,test.places);
   edits.push({op,calls});
  }
  results.push({serialized,edits});
 }
 process.stdout.write(JSON.stringify(results));
})().catch(error=>{console.error(error);process.exitCode=1;});
