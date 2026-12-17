const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2];let input='';process.stdin.on('data',part=>input+=part);process.stdin.on('end',()=>{
 const results=JSON.parse(input).map(test=>{
  const context={window:{addEventListener(){}},document:{documentElement:{dataset:{theme:test.theme},style:{removeProperty(){},setProperty(){}}}},localStorage:{getItem(){return JSON.stringify(test.saved)},setItem(){}}};
  vm.createContext(context);vm.runInContext(fs.readFileSync(path.join(root,'src/core/look.js'),'utf8'),context);
  Object.assign(context,{Look:context.window.Look,Theme:{},I18n:{},Glyphs:{}});
  vm.runInContext(fs.readFileSync(path.join(root,'src/settings/settings-appearance.js'),'utf8').replace('window.AppearanceSettings = AppearanceSettings;','window.LookSettings = LookSettings; window.AppearanceSettings = AppearanceSettings;'),context);
  const look=context.window.Look,options=look.options(test.part),all=options.map(item=>({dataset:{id:item.id},focus(){},classList:{toggle(){}},getAnimations(){return[]}}));
  const gap={hidden:true},box={children:[...all,gap],querySelectorAll(){return all},querySelector(){return gap},append(...items){this.children=items}};
  const view=Object.create(context.window.LookSettings.prototype);view.arrange(box,test.part,false);
  const order=box.children.filter(item=>item!==gap).map(item=>item.dataset.id),picked=look.get(test.part);let prevented=false;
  view.onKey({key:test.key,preventDefault(){prevented=true}},test.part,{querySelectorAll(){return box.children.filter(item=>item!==gap)}});
  return{options,picked,order,forward:gap.hidden?0:box.children.indexOf(gap)-1,next:look.get(test.part),prevented};
 });process.stdout.write(JSON.stringify(results));
});
