const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const context={window:{}};vm.createContext(context);
vm.runInContext(fs.readFileSync(path.join(process.argv[2],'src/settings/rules.js'),'utf8').replace('window.Rules = {','window.ruleParts = parts; window.Rules = {'),context);
process.stdin.setEncoding('utf8');let input='';process.stdin.on('data',part=>input+=part);process.stdin.on('end',()=>{
 const results=JSON.parse(input).map(test=>{
  const r=context.window.Rules;
  if(test.op==='matches')return r.matches(test.matcher,test.values);
  if(test.op==='holds')return r.holds(test.condition,test.facts);
  if(test.op==='permitted')return r.permitted(test.rule,test.facts);
  if(test.op==='applies')return r.applies(test.rule,test.event,test.facts);
  if(test.op==='parts')return context.window.ruleParts(test.command);
  throw Error('Unknown oracle operation');
 });process.stdout.write(JSON.stringify(results));
});
