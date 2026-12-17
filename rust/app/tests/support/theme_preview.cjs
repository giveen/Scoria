const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],css=fs.readFileSync(path.join(root,'src/styles/tokens.css'),'utf8');
const context={window:{},Theme:{choice:'basalt'},I18n:{t:key=>key},Glyphs:{ghost:''}};
vm.createContext(context);vm.runInContext(fs.readFileSync(path.join(root,'src/settings/settings-appearance.js'),'utf8'),context);
const names=['basalt','dark','light','system'];
const fields={foreground:'fg-rgb',ground:'chat-bg',composer:'composer-bg',border:'composer-border',accent:'composer-accent-rgb',contour:'contour-inner'};
const colors={};
for(const name of names.slice(0,3)){
 const block=css.slice(css.indexOf('[data-theme="'+name+'"] {')).split('\n}')[0];
 colors[name]={};
 for(const [field,key] of Object.entries(fields)){
  const raw=new RegExp('--'+key+':\\s*([^;]+);').exec(block)[1];
  const parts=raw.replace(/^rgb\(|\)$/g,'').split(',').map(Number);
  colors[name][field]=(parts[0]<<16)|(parts[1]<<8)|parts[2];
 }
 colors[name].shadow=Number(/--shadow:\s*([^;]+);/.exec(block)[1]);
}
let input='';process.stdin.on('data',part=>input+=part);process.stdin.on('end',()=>{
 const keys=JSON.parse(input).map(test=>{
  context.Theme.choice=test.choice;let picked=null,prevented=false;
  const view=Object.create(context.window.AppearanceSettings.prototype);
  view.options=names.map(choice=>({dataset:{choice},focus:()=>{}}));view.pick=item=>{picked=item.dataset.choice;};
  view.onKey({key:test.key,preventDefault:()=>{prevented=true;}});
  return {picked,prevented};
 });process.stdout.write(JSON.stringify({colors,keys}));
});
