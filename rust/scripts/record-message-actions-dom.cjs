'use strict';
// Actual original renderer/event methods, disposable profile, no provider requests.
const {app,session,shell}=require('electron');
const fs=require('node:fs'),path=require('node:path'),os=require('node:os'),assert=require('node:assert/strict');
const root=path.resolve(__dirname,'../..'),output=path.resolve(process.env.SCORIA_VISUAL_OUTPUT||path.join(root,'rust/visual/baseline-message-actions'));
const scratch=fs.mkdtempSync(path.join(os.tmpdir(),'scoria-message-actions-source-'));
for(const folder of ['home','profile','session','workspace'])fs.mkdirSync(path.join(scratch,folder));
fs.mkdirSync(output,{recursive:true});
process.env.HOME=path.join(scratch,'home');process.env.DBUS_SYSTEM_BUS_ADDRESS=`unix:path=${scratch}/no-system-bus`;process.env.DBUS_SESSION_BUS_ADDRESS=`unix:path=${scratch}/no-session-bus`;
app.setPath('home',path.join(scratch,'home'));app.setPath('userData',path.join(scratch,'profile'));app.setPath('sessionData',path.join(scratch,'session'));
shell.writeShortcutLink=()=>true;shell.openExternal=async()=>{throw Error('External navigation disabled')};
let main=()=>null;const update=require(path.join(root,'desktop/update.js')),setup=update.setup;update.setup=host=>{main=host.window;return setup(host)};
const report={source:'Actual original Chat renderer + regenerate method; provider dispatch intercepted',cases:[],errors:[]};
let finished=false;const finish=error=>{if(finished)return;finished=true;if(error)report.error=String(error.stack||error);fs.writeFileSync(path.join(output,'report.json'),JSON.stringify(report,null,2)+'\n');console.log(JSON.stringify(report));app.exit(error?1:0)};
process.on('uncaughtException',finish);process.on('unhandledRejection',finish);setTimeout(()=>finish(Error('Source characterization timed out')),120000);
app.whenReady().then(()=>session.defaultSession.webRequest.onBeforeRequest({urls:['http://*/*','https://*/*']},(_,callback)=>callback({cancel:true})));
require(path.join(root,'desktop/main.js'));
app.whenReady().then(async()=>{
 const pause=ms=>new Promise(resolve=>setTimeout(resolve,ms));let win;
 for(let i=0;i<500;i++){win=main();if(win&&!win.webContents.isLoading())break;await pause(40)}assert(win);
 win.setContentSize(1280,840);win.webContents.setAudioMuted(true);win.webContents.setBackgroundThrottling(false);win.show();
 const js=code=>win.webContents.executeJavaScript(code);
 for(let i=0;i<500;i++){if(await js('typeof chat!=="undefined"&&!!library.home').catch(()=>false))break;await pause(40)}
 await js(`(async()=>{await library.ready;library.home.path=${JSON.stringify(path.join(scratch,'workspace'))};document.querySelector('.tour')?.querySelector('button[data-action="skip"]')?.click();await Theme.set('basalt');return null})()`);
 for(let i=0;i<500;i++){if(await js(`!document.documentElement.classList.contains('is-splash')`))break;await pause(40)}
 await pause(300);await js(`document.querySelector('.tour-skip')?.click();void 0`);
 for(let i=0;i<100;i++){if(await js(`!document.querySelector('.tour')`))break;await pause(40)}
 report.initialState=await js(`({classes:document.documentElement.className,tour:document.querySelector('.tour')?.innerText})`);
 assert(await js(`!document.documentElement.classList.contains('is-splash')&&!document.querySelector('.tour')`),'Splash and tour must finish before observing message controls');
 for(const kind of ['plain','image','file']){
  const user={role:'user',text:'ORIGINAL_QUESTION',content:'ORIGINAL_QUESTION',at:1797379200000,attachments:kind==='plain'?[]:[{name:kind==='image'?'photo.png':'report.pdf',image:kind==='image'}]};
  if(kind==='image')user.content=[{type:'text',text:user.text},{type:'image_url',image_url:{url:'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVQIHWP4z8DwHwAFgAI/ScLbtAAAAABJRU5ErkJggg=='}}];
  const messages=[user,{role:'assistant',content:'OLD_ASSISTANT_RESPONSE',text:'OLD_ASSISTANT_RESPONSE',steps:[{role:'assistant',content:'OLD_ASSISTANT_RESPONSE'}],at:1797379201000}];
  if(kind==='plain')messages.push({role:'user',text:'LATER_QUESTION',content:'LATER_QUESTION'},{role:'assistant',content:'LATER_ASSISTANT_RESPONSE'});
  const result=await js(`(async()=>{const item=library.create({folder:null,text:'Message actions fixture',attachments:[]});await ChatStore.write('chats/'+item.id,{messages:${JSON.stringify(messages)},tokens:9});await chat.open(item.id);syncAll();const conv=chat.active,el=conv.list.querySelector('.message.is-assistant'),entry=el.__entry;const selected=[];const original=chat.resendFrom;chat.resendFrom=async(_conv,question,prompt)=>{selected.push({index:conv.messages.indexOf(question),role:question.role,text:prompt.text});return true};try{await chat.regenerate(el)}finally{chat.resendFrom=original}return {kind:${JSON.stringify(kind)},renderedMessageCount:conv.list.querySelectorAll('.message').length,entryIdentityIndex:conv.messages.indexOf(entry),entryRole:entry.role,regenerateButtons:el.querySelectorAll('.message-regenerate').length,editButtons:conv.list.querySelectorAll('.message-edit').length,selected};})()`);
  report.cases.push(result);assert.equal(result.entryIdentityIndex,1);assert.equal(result.entryRole,'assistant');assert.equal(result.regenerateButtons,0);
  if(kind==='plain'){
   win.webContents.sendInputEvent({type:'mouseMove',x:760,y:180});await pause(300);fs.writeFileSync(path.join(output,'electron-plain-message-actions.png'),(await win.webContents.capturePage()).toPNG());
   report.editor=await js(`(()=>{const user=chat.active.list.querySelector('.message.is-user');chat.editMessage(user);const area=user.querySelector('textarea');return {focused:document.activeElement===area,text:area.value,selected:area.selectionStart===0&&area.selectionEnd===area.value.length}})()`);
   assert(report.editor.focused&&report.editor.selected);await pause(200);fs.writeFileSync(path.join(output,'electron-inline-message-editor.png'),(await win.webContents.capturePage()).toPNG());
   await js(`chat.active.list.querySelector('.message-edit-row button:last-child').click();void 0`);
  }
 }
 assert.equal(report.cases[0].selected[0].role,'assistant');assert.equal(report.cases[0].selected[0].index,1);
 assert.equal(report.cases[1].editButtons,1);assert.equal(report.cases[2].editButtons,0);
 finish();
});
