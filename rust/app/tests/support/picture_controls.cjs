const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const context={window:{},Theme:{},Glyphs:{},I18n:{},Backdrops:{}};vm.createContext(context);
vm.runInContext(fs.readFileSync(path.join(process.argv[2],'src/settings/settings-appearance.js'),'utf8').replace('window.AppearanceSettings = AppearanceSettings;','window.PictureSettings = PictureSettings; window.AppearanceSettings = AppearanceSettings;'),context);
let input='';process.stdin.on('data',part=>input+=part);process.stdin.on('end',()=>{
 const result=JSON.parse(input).map(test=>{
  let next=null,prevented=false;context.Backdrops.get=()=>test.picked;context.Backdrops.pick=id=>{next=id};
  const view=Object.create(context.window.PictureSettings.prototype);view.box={querySelectorAll(){return test.ids.map(id=>({dataset:{id},focus(){}}))}};
  view.onKey({key:test.key,target:{closest(){return test.on_tile}},preventDefault(){prevented=true}});
  return{next,prevented};
 });process.stdout.write(JSON.stringify(result));
});
