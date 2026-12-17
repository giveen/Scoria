'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],request=JSON.parse(fs.readFileSync(0,'utf8'));
const context={window:{},console,URL,Promise,setTimeout,clearTimeout};
vm.createContext(context);vm.runInContext(fs.readFileSync(path.join(root,'src/settings/rules.js'),'utf8'),context);
const api=context.window.Rules;
const results=request.map(test=>{
 const calls=[];
 const place=value=>{calls.push(value===undefined?{undefined:true}:value);switch(test.place){case 'prefix':return `/shown/${String(value)}`;case 'drop':return undefined;case 'shape':return value===undefined?'MISSING':value===null?'NULL':{display:value};case 'stateful':return `[${calls.length}]${String(value)}`;default:return value;}};
 let value;
 try{
  if(test.op==='as')value=api.asClaude(test.name,test.args,place);
  else if(test.op==='from')value=api.fromClaude(test.name,test.input,test.args);
  else if(test.op==='paths')value=api.pathsIn(test.command,place);
  else if(test.op==='step')value=api.stepFacts(test.name,test.args,{...test.context,place});
  else if(test.op==='input')value=api.inputOf(test.event,test.facts,test.context);
  else throw Error('Unknown fixture');
  return {value,calls};
 }catch(error){return {error:String(error),calls};}
});
process.stdout.write(JSON.stringify(results));
