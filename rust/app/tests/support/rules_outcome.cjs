const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const context={window:{}};vm.createContext(context);
vm.runInContext(fs.readFileSync(path.join(process.argv[2],'src/settings/rules.js'),'utf8'),context);
process.stdin.setEncoding('utf8');
let input='';process.stdin.on('data',part=>input+=part);process.stdin.on('end',()=>{
 const results=JSON.parse(input).map(test=>{
  const r=context.window.Rules;
  if(test.op==='answer')return r.readAnswer(test.event,test.result,test.handler);
  if(test.op==='verdict')return r.readVerdict(test.event,test.text,test.handler);
  if(test.op==='merge')return r.merge(test.results);
  throw Error('Unknown oracle operation');
 });process.stdout.write(JSON.stringify({events:Object.keys(context.window.Rules.EVENTS),results}));
});
