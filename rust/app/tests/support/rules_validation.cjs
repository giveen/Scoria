const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const context={window:{}};vm.createContext(context);vm.runInContext(fs.readFileSync(path.join(process.argv[2],'src/settings/rules.js'),'utf8'),context);
process.stdin.setEncoding('utf8');let input='';process.stdin.on('data',part=>input+=part);process.stdin.on('end',()=>{
 const r=context.window.Rules;
 const clean=(value,op)=>{
  const rule=item=>{if(item&&typeof item==='object')item.id='<generated>';return item};
  if(op==='import')value=value.map(rule);
  if(op==='pasted'&&value)value.rules=value.rules.map(rule);
  if(op==='shaped'&&value.rule)value.rule=rule(value.rule);
  return value;
 };
 const results=JSON.parse(input).map(test=>{
  try{
   let value;
   if(test.op==='issues')value=r.issues(test.rule);
   else if(test.op==='import')value=r.importClaude(test.hooks,test.from);
   else if(test.op==='pasted')value=r.readPasted(test.text);
   else if(test.op==='parse')value=r.parseRule(test.text);
   else if(test.op==='shaped')value=r.shaped(test.raw);
   else throw Error('Unknown oracle operation');
   return clean(value,test.op);
  }catch(error){return{errorClass:error.name}}
 });
 process.stdout.write(JSON.stringify({schema:{events:r.EVENTS,foreign:r.FOREIGN_EVENTS,can:r.CAN,ops:Object.keys(r.OPS)},results}));
});
