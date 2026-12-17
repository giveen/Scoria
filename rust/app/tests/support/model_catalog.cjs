'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=path.resolve(process.argv[2]),cases=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
class Node {constructor(){this.dataset={};this.style={};this.classList={add(){},toggle(){}};this.children=[];this.attributes={};}append(...nodes){this.children.push(...nodes);}setAttribute(key,value){this.attributes[key]=value;}replaceChildren(...nodes){this.children=nodes;}}
const context={window:{},console,document:{createElement:()=>new Node()},localStorage:{getItem:()=>null},I18n:{t:key=>key,has:()=>false},setTimeout,clearTimeout};vm.createContext(context);
for(const name of ['src/settings/providers.js','src/settings/settings.js'])vm.runInContext(fs.readFileSync(path.join(root,name),'utf8'),context);
context.Providers=context.window.Providers;
context.window._ChatHelpers={};vm.runInContext(fs.readFileSync(path.join(root,'src/chat/chat.js'),'utf8'),context);
let source=fs.readFileSync(path.join(root,'src/ui/model-stage.js'),'utf8').replace('window.ModelStage = ModelStage;','window.ModelStage = ModelStage; window.modelHelpers={size,grouped,byName};');vm.runInContext(source,context);
const Settings=context.window.Settings,Stage=context.window.ModelStage;
const out=cases.map(c=>{
 if(c.kind==='size')return context.window.modelHelpers.size(c.tokens);
 const settings=Object.create(Settings.prototype);Object.assign(settings,{catalog:{},models:[],model:c.preferred||'',keys:c.keys||{},account:{connected:!!c.account},copilot:{connected:!!c.copilot},antigravity:{connected:!!c.antigravity},hand:{custom:{address:c.address||''}},paint(){}});
 for(const model of c.catalog||[])(settings.catalog[model.provider]||=[]).push(model);
 if(c.kind==='connected')return c.providers.map(provider=>settings.connected(provider));
 if(c.kind==='hand'){
  const values={[c.provider+'.models']:c.names,[c.provider+'.context']:c.context};context.localStorage.getItem=key=>values[key]??null;
  const all=settings.readHand(),hand=all[c.provider];settings.hand=all;settings.basaltContext=c.basalt||0;
  return{hand,models:settings.byHand(c.provider,c.catalog)};
 }
 settings.collect();
 if(c.kind==='collect')return{models:settings.models,resolved:settings.resolve(c.requested||'')};
 if(c.kind==='switch'){const chat=Object.create(context.window.Chat.prototype);chat.settings=settings;chat.modelOf=()=>c.current;return{history:chat.hasHistory({messages:c.messages}),summarizer:chat.summarizerFor(c.next,{}),window:settings.windowOf(c.next)};}
 // Invoke the actual build on a minimal DOM; snapshot its provider/company rows.
 const stage=Object.create(Stage.prototype);Object.assign(stage,{settings,chat:{model:c.chosen||''},list:new Node(),canMulti:()=>false,activeModelId:()=>c.chosen||'',syncDock(){}});
 if(c.kind==='sort')return c.names.slice().sort(context.window.modelHelpers.byName);
 stage.build();
 return [...new Set(settings.models.map(model=>model.provider))].map(provider=>{const companies=[...stage.companies.values()].filter(company=>company.provider===provider);return{provider,label:stage.groups.find(group=>group.dataset.provider===provider)?.textContent||'',companies:companies.map(company=>({key:company.key,name:company.name,open:company.open,models:company.models})),models:companies.length?[]:settings.models.filter(model=>model.provider===provider)};});
});process.stdout.write(JSON.stringify(out));
