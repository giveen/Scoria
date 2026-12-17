'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=path.resolve(process.argv[2]),cases=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
const context={window:{dispatchEvent(){}},CustomEvent:class{},localStorage:{getItem:()=>null},I18n:{t:(key)=>({key}),has:()=>false},setTimeout,clearTimeout};vm.createContext(context);
vm.runInContext(fs.readFileSync(path.join(root,'src/settings/settings.js'),'utf8').replace('window.Settings = Settings;','window.Settings = Settings;window.sourceAntigravityRows=antigravityRows;'),context);
const Settings=context.window.Settings;
const out=cases.map(c=>{
 if(c.kind==='spec'){const html=context.window.sourceAntigravityRows();return{links:[...html.matchAll(/href="([^"]+)"/g)].map(match=>match[1]),actions:[...html.matchAll(/data-action="([^"]+)"/g)].map(match=>match[1]),masked:html.includes('type="password"')};}
 const settings=Object.create(Settings.prototype);let status=null,refresh=0,changed=false;Object.assign(settings,{antigravity:c.account||{connected:!!c.was},antigravityEnabled:!!c.enabled,catalog:{antigravity:c.models||[]},setStatus(_provider,text){status=text},refresh(){refresh++;return Promise.resolve()},changed(){changed=true},paint(){}});
 if(c.kind==='problem')return settings.antigravityProblem(c.info);
 if(c.kind==='paint'){
  context.I18n.t=key=>key;
  const node=()=>({textContent:null,dataset:{},classList:{toggle(){}},querySelector(){return this.word??=node()}});
  const box=node(),cells={},sections={};settings.list={};settings.antigravityBox=box;settings.cellOf=id=>cells[id]??=node();settings.sectionOf=id=>sections[id]??=node();settings.working=id=>id==='antigravity'&&!!settings.antigravity.connected;delete settings.paint;Settings.prototype.paint.call(settings);
  const text=box.word.textContent;context.I18n.t=key=>({key});
  return{state:box.dataset.state,who:text.startsWith('settings.antigravity.connected')?{key:'settings.antigravity.connected',suffix:text.slice('settings.antigravity.connected'.length)}:text?{key:text}:''};
 }
 settings.setAntigravity(c.info,!!c.showError);return{connected:settings.antigravity.connected,tier:settings.antigravity.tier,status,refresh:refresh>0,changed};
});process.stdout.write(JSON.stringify(out));
