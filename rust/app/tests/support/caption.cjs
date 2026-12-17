'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],css=fs.readFileSync(path.join(root,'src/styles/tokens.css'),'utf8');
const cases=JSON.parse(fs.readFileSync(0,'utf8'));
const names=['dark','light','basalt'],colors={};
const fields={background:'app-bg',symbols:'titlebar-symbols',foreground:'fg-rgb'};
for(const name of names){
 const block=css.slice(css.indexOf('[data-theme="'+name+'"] {')).split('\n}')[0];colors[name]={};
 for(const [field,key]of Object.entries(fields)){
  const raw=new RegExp('--'+key+':\\s*([^;]+);').exec(block)[1];
  const parts=raw.replace(/^rgb\(|\)$/g,'').split(',').map(Number);colors[name][field]=(parts[0]<<16)|(parts[1]<<8)|parts[2];
 }
}
const source=fs.readFileSync(path.join(root,'desktop/size.js'),'utf8');
const moduleFixture={exports:{}};
const electron={BrowserWindow:{},app:{getPath:()=>'/owned-fixture'},ipcMain:{},screen:{}};
vm.runInNewContext(source,{module:moduleFixture,exports:moduleFixture.exports,require:id=>id==='electron'?electron:id==='node:fs'?{}:require(id),process});
const output=cases.map(c=>({colors:colors[c.choice==='system'?(c.systemDark?'dark':'light'):names.includes(c.choice)?c.choice:'basalt'],height:moduleFixture.exports.titleBar({isDestroyed:()=>false,webContents:{getZoomFactor:()=>c.zoom}})}));
console.log(JSON.stringify(output));
