'use strict';
module.exports=async({js,wait,shot,report,win})=>{
 const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto'),root=path.resolve(__dirname,'../..');
 report.headerSourceHashes=Object.fromEntries(['index.html','src/ui/icon-button.js','src/ui/search-button.js','src/ui/add-button.js','src/ui/temp-button.js','src/ui/sidebar-toggle.js','src/ui/browser-toggle.js','src/settings/settings-button.js','src/ui/usage-button.js','src/ui/workspace-mode.js','src/ui/side-panels.js','src/ui/notepad.js','src/styles/overlays.css','src/styles/shell.css','src/styles/diagrams.css','src/styles/chat-mode.css'].map(file=>[file,crypto.createHash('sha256').update(fs.readFileSync(path.join(root,file))).digest('hex')]));
 report.headerStates={};
 const geometry=()=>js(`(()=>{const rect=e=>{if(!e)return null;const r=e.getBoundingClientRect();return{x:r.x,y:r.y,width:r.width,height:r.height}},style=e=>{if(!e)return null;const s=getComputedStyle(e);return{rect:rect(e),color:s.color,background:s.background,fill:s.getPropertyValue('--glass-fill'),rim:s.getPropertyValue('--glass-rim'),backdrop:s.getPropertyValue('--glass-backdrop'),padding:s.padding,font:s.font,hidden:e.hidden}};return{sidebar:style(document.querySelector('.sidebar')),header:style(document.querySelector('.sidebar-header')),main:style(document.querySelector('.main')),tools:style(document.querySelector('.top-tools')),notes:style(document.querySelector('.notes-pill')),browser:style(document.querySelector('.browser-tools')),tabs:[...document.querySelectorAll('.workspace-tab')].map(style),icons:[...document.querySelectorAll('search-button,add-button,temp-button,settings-button,usage-button,sidebar-toggle,browser-toggle')].map(e=>({tag:e.tagName,host:style(e),button:style(e.shadowRoot?.querySelector('button')),icon:style(e.shadowRoot?.querySelector('.icon')),svg:e.shadowRoot?.querySelector('svg')?.outerHTML}))}})()`);
 await js(`workspaceMode.set('ghost',{animate:false});void 0`);
 for(const theme of ['basalt','dark','light']){
  await js(`Theme.set(${JSON.stringify(theme)}).then(()=>null)`);
  await shot(theme+'-header-empty');report.headerStates[theme+'-empty']=await geometry();
 }
 await js(`(async()=>{await Theme.set('basalt');const record=library.create({text:'Header owner',attachments:[]});library.update(record.id,{title:'Header owner',named:true});await ChatStore.write('chats/'+record.id,{version:1,messages:[{role:'user',text:'Owned header prompt',content:'Owned header prompt'},{role:'assistant',text:'Owned header answer',content:'Owned header answer'}],tokens:4});await ChatStore.write('notes/'+record.id,{version:1,items:[{id:'one',text:'First unfinished note'},{id:'two',text:'Second unfinished note'},{id:'done',text:'Completed note',done:true}],next:4});await chat.open(record.id);syncAll();return null})()`);
 await wait(`!document.querySelector('.notes-pill').hidden && document.querySelector('.notes-pill-count').textContent==='2'`);
 await js(`(async()=>{const now=Date.now();for(const [title,locked,offset]of [['Other owner',false,0],['Protected chat',true,-1]]){const record=library.create({text:title,attachments:[]});library.update(record.id,{title,named:true,updated:now+offset,...(locked?{lock:{owned:'invalid fixture cannot unlock'}}:{})});await ChatStore.write('chats/'+record.id,{version:1,messages:[{role:'user',text:'Owned header prompt',content:'Owned header prompt'},{role:'assistant',text:'Owned header answer',content:'Owned header answer'}],tokens:4});}library.update(chat.activeId,{updated:now+2});syncAll();return null})()`);
 win.webContents.debugger.attach('1.3');
 try {
  await win.webContents.debugger.sendCommand('DOM.enable');await win.webContents.debugger.sendCommand('CSS.enable');
  const tree=await win.webContents.debugger.sendCommand('DOM.getDocument',{depth:-1,pierce:true});report.headerFonts={};
  for(const selector of ['.notes-pill','.workspace-tab-label','.sidebar-footer']){
   const {nodeId}=await win.webContents.debugger.sendCommand('DOM.querySelector',{nodeId:tree.root.nodeId,selector});
   report.headerFonts[selector]=await win.webContents.debugger.sendCommand('CSS.getPlatformFontsForNode',{nodeId});
  }
 }finally{win.webContents.debugger.detach();}
 for(const theme of ['basalt','dark','light']){
  await js(`Theme.set(${JSON.stringify(theme)}).then(()=>null)`);
  await shot(theme+'-header-notes');report.headerStates[theme+'-notes']=await geometry();
 }
 await js(`Theme.set('basalt').then(()=>null)`);
 await js(`workspaceMode.set('chat',{animate:false});void 0`);
 await shot('basalt-header-chat');report.headerStates.chat=await geometry();
 await js(`workspaceMode.set('ghost',{animate:false});void 0`);
 win.setContentSize(660,840);
 await shot('basalt-header-narrow');report.headerStates.narrow=await geometry();
 await js(`document.querySelector('sidebar-toggle').click();void 0`);
 // The custom element dispatches through its shadow button, not host click.
 await js(`document.querySelector('sidebar-toggle').shadowRoot.querySelector('button').click();void 0`);
 await shot('basalt-header-peek');report.headerStates.peek=await geometry();
 report.headerScreens='Actual original application controls, notes store and SidePanels. Disposable profile; no provider calls or effects. Narrow sidebar is opened through its actual shadow button.';
};
