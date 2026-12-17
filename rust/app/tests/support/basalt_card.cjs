'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=path.resolve(process.argv[2]),cases=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
class Node{constructor(){this.dataset={};this.style={};this.classList={add(){},toggle(){}};this.children=[];this.value='';this.textContent='';this.hidden=false;this.disabled=false;}addEventListener(){}append(...nodes){this.children.push(...nodes)}replaceChildren(...nodes){this.children=nodes}querySelector(selector){return this.nodes[selector]??=new Node()}nodes={};}
const context={window:{openghost:{basalt:{status:async()=>null,onChange(){}}}},console,document:{createElement:()=>new Node(),activeElement:null},localStorage:{getItem:()=>null},I18n:{t:key=>key,has:()=>false},setTimeout,clearTimeout,clearInterval,setInterval};vm.createContext(context);
const source=fs.readFileSync(path.join(root,'src/settings/settings.js'),'utf8').replace('this.onBasaltViewChange = syncTelemetryPolling;','this.basaltFixture={paintBasalt,paintMetrics,paintServerModels,fmtNum,fmtBytes};this.onBasaltViewChange = syncTelemetryPolling;');vm.runInContext(source,context);
const backend={module:{exports:{}},require:name=>name==='electron'?{dialog:{},net:{}}:require(name),process,console,setTimeout,clearTimeout};vm.runInNewContext(fs.readFileSync(path.join(root,'desktop/basalt.js'),'utf8'),backend);const manager=backend.module.exports;manager.requestJson=async(_address,_route,options)=>({ok:true,data:options.body});
(async()=>{const out=await Promise.all(cases.map(async c=>{
 if(c.kind==='reserve'){
  // Invoke the original UI callback and original manager method together.
  const nodes={};const api={status:async()=>null,onChange(){},setVram:async(...args)=>{const value=await manager.setVram(...args);api.result=value;return value;}};
  const section=new Node();section.querySelector=selector=>nodes[selector]??={...new Node(),addEventListener(_name,callback){this.callback=callback;}};
  const settings=Object.create(context.window.Settings.prototype);Object.assign(settings,{sectionOf:()=>section,cellOf:()=>new Node(),inputs:{basalt:{value:'owned'}},catalog:{},hand:{},onKeyInput(){},checkKey(){},saveCatalog(){},changed(){}});context.window.openghost.basalt=api;settings.initBasalt();nodes['.basalt-vram-input'].value=c.raw;await nodes['.basalt-vram-apply'].callback();return api.result;
 }
 const settings=Object.create(context.window.Settings.prototype),section=new Node();Object.assign(settings,{sectionOf:()=>section,cellOf:()=>new Node(),inputs:{basalt:{value:c.address||''}},catalog:{},hand:{},onKeyInput(){},checkKey(){},saveCatalog(){},changed(){}});settings.initBasalt();const f=settings.basaltFixture;
 if(c.kind==='number')return f.fmtNum(c.value,c.digits||0);
 if(c.kind==='bytes')return f.fmtBytes(c.value);
 if(c.kind==='models'){f.paintServerModels('owned',c.response);return section.querySelector('.basalt-models-list').children.map(row=>({id:row.children[0].textContent,state:row.children[1].textContent,loaded:row.children[2].textContent==='settings.basalt.unload',disabled:row.children[2].disabled}));}
 f.paintMetrics(c.response);if(section.querySelector('.basalt-telemetry-dot').dataset.state!=='live')return{live:false};
 const text=key=>section.querySelector(`[data-metric="${key}"]`).textContent;
 return{live:true,values:Object.fromEntries(['tps','req','cache','tokens','gpu','ram'].map(key=>[key,text(key)])),sub:Object.fromEntries(['tps-sub','req-sub','cache-sub','tokens-sub','gpu-sub','ram-sub'].map(key=>[key,text(key)])),bars:Object.fromEntries(['gpu-bar','ram-bar'].map(key=>[key,section.querySelector(`[data-metric="${key}"]`).style.width]))};
}));process.stdout.write(JSON.stringify(out));})().catch(error=>{console.error(error);process.exitCode=1});
