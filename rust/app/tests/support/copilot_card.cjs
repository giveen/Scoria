'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=path.resolve(process.argv[2]),cases=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
const context={window:{},localStorage:{getItem:()=>null},I18n:{t:(key,params={})=>({key,...params}),has:()=>false},Glyphs:{eye:'<svg></svg>'},setTimeout,clearTimeout};vm.createContext(context);
vm.runInContext(fs.readFileSync(path.join(root,'src/settings/providers.js'),'utf8').replace('window.Providers =','window.copilotExplain=explain;window.Providers ='),context);
vm.runInContext(fs.readFileSync(path.join(root,'src/settings/settings.js'),'utf8').replace('window.Settings = Settings;','window.Settings = Settings;window.sourceCopilotRows=copilotRows;'),context);const Settings=context.window.Settings;
const node=()=>({textContent:null,dataset:{},classList:{toggle(){}},querySelector(){return this.word??=node()}});
const out=cases.map(c=>{
 if(c.kind==='modelError')return context.window.copilotExplain('copilot',c.info);
 if(c.kind==='spec'){const html=context.window.sourceCopilotRows();return{links:[...html.matchAll(/href="([^"]+)"/g)].map(match=>match[1]),placeholder:html.match(/placeholder="([^"]+)"/)[1],actions:[...html.matchAll(/data-action="([^"]+)"/g)].map(match=>match[1])};}
 const settings=Object.create(Settings.prototype);let status=null,refresh=0,changed=false;Object.assign(settings,{copilot:c.account||{connected:!!c.was},copilotEnabled:!!c.enabled,catalog:{copilot:c.models||[]},setStatus(_provider,text){status=text},refresh(){refresh++;return Promise.resolve()},changed(){changed=true},paint(){}});
 if(c.kind==='problem')return settings.copilotProblem(c.info);
 if(c.kind==='apply'){settings.setCopilot(c.info,!!c.showError);return{connected:settings.copilot.connected,login:settings.copilot.login,status,refresh:refresh>0,changed};}
 const box=node(),cells={},sections={};settings.list={};settings.copilotBox=box;settings.cellOf=id=>cells[id]??=node();settings.sectionOf=id=>sections[id]??=node();settings.accepted=new Set(c.accepted?['copilot']:[]);settings.has=()=>!!c.hasToken;settings.working=provider=>provider==='copilot'&&Settings.prototype.working.call(settings,provider);delete settings.paint;Settings.prototype.paint.call(settings);
 return{state:box.dataset.state,who:box.word.textContent,working:settings.working('copilot'),word:sections.copilot.word.textContent};
});process.stdout.write(JSON.stringify(out));
