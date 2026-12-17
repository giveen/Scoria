'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm'),crypto=require('node:crypto');
const root=process.argv[2],context={window:{matchMedia:()=>({matches:true})},I18n:{t:key=>key},console,URL};
vm.createContext(context);
vm.runInContext(fs.readFileSync(path.join(root,'src/settings/rules.js'),'utf8'),context);
context.Rules=context.window.Rules;
const file='src/settings/settings-rules.js',source=fs.readFileSync(path.join(root,file),'utf8');
vm.runInContext(source.replace('window.RulesSettings = RulesSettings;','window.RulesSettings = RulesSettings; window.editorSpec={when:WHEN,steps:STEPS,toolEvents:[...TOOL_EVENTS],fields:FIELDS,ops:OPS,handlers:HANDLERS,kinds:KIND,kindOrder:KIND_ORDER,icons:ICON_OF,colors:COLOR,glyphs:G};window.editorKind=kindOf;'),context);
const spec={source:file,sha256:crypto.createHash('sha256').update(source).digest('hex'),...context.window.editorSpec};
if(process.argv.includes('--record')){
 fs.writeFileSync(path.join(root,'rust/assets/rules-editor.json'),JSON.stringify(spec,null,2)+'\n');
}else{
 const cases=JSON.parse(fs.readFileSync(0,'utf8'));
 const values=cases.map(test=>{
  const rule=JSON.parse(JSON.stringify(test.rule));
  const api=context.window.RulesSettings.prototype;
  const self={editing:{rule},root:{querySelector:()=>null},redraw:()=>{},flash:()=>{},fields:api.fields,open:(button,items,current,pick)=>pick(test.value)};
  if(test.op==='kind')return context.window.editorKind(rule);
  if(test.op==='fields')return api.fields.call(self,rule);
  if(test.op==='when'||test.op==='steps'||test.op==='field'||test.op==='op'||test.op==='shell')api.pickToken.call(self,{dataset:{part:test.op,index:String(test.index||0)}});
  else if(test.op==='add'){context.window.openghost={platform:test.platform};api.addStep.call(self,test.value,null);}
   else if(test.op==='text')api.onInput.call(self,{target:{value:test.value,dataset:{part:test.part,index:'0'},classList:{contains:name=>test.part==='name'?name==='rules-name':name==='rules-tok'}}});
  else throw Error('Unknown editor fixture');
  return rule;
 });
 process.stdout.write(JSON.stringify({spec,values}));
}
