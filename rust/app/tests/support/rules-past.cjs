'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],cases=JSON.parse(fs.readFileSync(0,'utf8'));
const context={window:{},console,URL};
vm.createContext(context);
vm.runInContext(fs.readFileSync(path.join(root,'src/settings/rules.js'),'utf8'),context);
process.stdout.write(JSON.stringify(cases.map(test=>{
 const calls=[];
 const value=context.window.Rules.past(test.rule,test.chats,(cwd,p)=>{
  calls.push([cwd,p===undefined?{undefined:true}:p]);
  return test.prefix?`${cwd}/${String(p)}`:p;
 });
 return {value,calls};
})));
