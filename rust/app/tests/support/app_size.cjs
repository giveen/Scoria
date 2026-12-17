'use strict';
// Run the unchanged module with inert Electron/fs boundaries; no windows or writes.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const source=fs.readFileSync(path.join(process.argv[2],'desktop/size.js'),'utf8');
const cases=JSON.parse(fs.readFileSync(0,'utf8'));
const results=cases.map(c=>{
 let choice='auto';
 const display={workAreaSize:c.room,workArea:{x:-100,y:20,...c.room}};
 const electron={BrowserWindow:{getAllWindows:()=>[]},app:{getPath:()=>'/owned-fixture'},ipcMain:{handle(){},on(){}},screen:{getPrimaryDisplay:()=>display,getDisplayMatching:()=>display}};
 const module={exports:{}};
 const mockfs={readFileSync:()=>JSON.stringify({choice:c.choice}),promises:{writeFile:()=>Promise.resolve()}};
 vm.runInNewContext(source,{module,exports:module.exports,require:id=>id==='electron'?electron:id==='node:fs'?mockfs:require(id),process});
 const size=module.exports;
 size.setup(()=>true);
 let rendered=c.now, adjusted=null, min=[];
 const bounds={x:c.room.width-300,y:c.room.height-200,width:600,height:400};
 const win={getBounds:()=>bounds,webContents:{getZoomFactor:()=>rendered,setZoomFactor:value=>{rendered=value},send(){}},isDestroyed:()=>false,isMaximized:()=>false,isFullScreen:()=>false,setMinimumSize:(...value)=>{min=value},getMinimumSize:()=>min,setBounds:value=>{adjusted=value}};
 const valid=c.choice==='auto'||[.8,.9,1,1.1,1.25,1.5,1.75,2,2.5,3].includes(c.choice);
 const before=size.zoom(display);
 const minimum=size.minimum(c.now,c.room,c.split);
 const initial=size.initial(c.width,c.height);
 size.step(win,c.direction);
 const titleBar=size.titleBar(win),after=size.zoom(display);
 size.setSplit(win,c.split);
 return {valid,before,fit:size.fit(display),minimum,initial,after,titleBar,adjusted};
});
console.log(JSON.stringify(results));
