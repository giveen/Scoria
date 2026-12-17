'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=path.resolve(process.argv[2]),cases=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
const context={window:{},console,localStorage:{getItem:()=>null},I18n:{t:(key,params={})=>JSON.stringify({key,...params}),has:()=>false},Glyphs:{eye:'<svg></svg>'},setTimeout,clearTimeout};vm.createContext(context);
const providers=fs.readFileSync(path.join(root,'src/settings/providers.js'),'utf8').replace('window.Providers =','window.providerExplain=explain;window.Providers =');vm.runInContext(providers,context);context.Providers=context.window.Providers;
const source=fs.readFileSync(path.join(root,'src/settings/settings.js'),'utf8').replace('window.Settings = Settings;','window.Settings = Settings;window.cardHelpers={keyRow,handRow,localRows,customRows,SERVICES,PLACEHOLDERS,LINKS};');vm.runInContext(source,context);
const h=context.window.cardHelpers;
(async()=>{const out=await Promise.all(cases.map(async c=>{
 if(c.kind==='deepseekError'){
  const keys=new Set([...fs.readFileSync(path.join(root,'src/i18n/i18n.js'),'utf8').matchAll(/'([^']+)'\s*:/g)].map(match=>match[1]));
  const ctx={window:{},I18n:{t:key=>JSON.stringify({key}),has:key=>keys.has(key)},fetch:async()=>{if(c.code==='network')throw Error('owned network');return {ok:false,status:c.status,json:async()=>({error:{message:'owned error'}})};}};
  vm.runInNewContext(fs.readFileSync(path.join(root,'src/settings/deepseek.js'),'utf8'),ctx);
  try{await ctx.window.DeepSeek.listModels('owned-fixture');throw Error('expected source rejection');}catch(error){try{return JSON.parse(error.message)}catch{return {message:error.message}};}
 }
 if(c.kind==='cramped'){const settings=Object.create(context.window.Settings.prototype);settings.catalog={[c.provider]:c.models};const text=settings.cramped(c.provider);return text?JSON.parse(text):null;}
 if(c.kind==='contextWarning'){
  const listener=source.match(/if \(name === 'context'\) input.addEventListener\('change', \(\) => \{([\s\S]*?)\n\s*\}\);/)[1];context.input={value:c.raw};context.provider='custom';context.__warning=false;
  vm.runInContext('(function(){'+listener+'}).call({setStatus(){__warning=true}})',context);return context.__warning;
 }
 if(c.kind==='error'){
  if(c.provider==='custom'&&c.status===401&&c.keyless)return {key:'settings.custom.needsKey'};
  const value=context.window.providerExplain(c.provider,c);
  try{return JSON.parse(value)}catch{return {message:value}};
 }
 const service=h.SERVICES.find(row=>row.id===c.provider);
 const html=c.provider==='local'?h.localRows():c.provider==='custom'?h.customRows():h.keyRow(c.provider)+(c.provider==='anthropic'?h.handRow(c.provider,'models','claude-…'):'');
 const inputs=[...html.matchAll(/<input\s+([^>]+)>/g)].map(match=>{const out={};for(const attr of match[1].matchAll(/([\w-]+)="([^"]*)"/g))out[attr[1]]=attr[2];return out;});
 return {service,inputs,presets:[...html.matchAll(/class="settings-preset" data-address="([^"]+)">([^<]+)/g)].map(m=>[m[2],m[1]]),links:[...html.matchAll(/<a href="([^"]+)"[^>]+>([^<]+)/g)].map(m=>({url:m[1],host:m[2]}))};
}));process.stdout.write(JSON.stringify(out));})().catch(error=>{console.error(error);process.exitCode=1;});
