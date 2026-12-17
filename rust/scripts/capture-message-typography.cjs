'use strict';
// Actual Electron Chat/Markdown renderer; disposable profile, no model calls.
const {app, session, shell} = require('electron');
const fs = require('node:fs'), path = require('node:path'), os = require('node:os');
const assert = require('node:assert/strict'), crypto = require('node:crypto');
const root = path.resolve(__dirname, '../..');
const output = path.resolve(process.env.SCORIA_VISUAL_OUTPUT || path.join(root, 'rust/visual/message-typography-original'));
const scratch = fs.mkdtempSync(path.join(os.tmpdir(), 'scoria-message-typography-'));
for (const name of ['home','profile','session','workspace']) fs.mkdirSync(path.join(scratch,name));
fs.mkdirSync(output,{recursive:true});
process.env.HOME = path.join(scratch,'home');
process.env.DBUS_SYSTEM_BUS_ADDRESS = `unix:path=${scratch}/no-system-bus`;
process.env.DBUS_SESSION_BUS_ADDRESS = `unix:path=${scratch}/no-session-bus`;
app.setPath('home',path.join(scratch,'home')); app.setPath('userData',path.join(scratch,'profile')); app.setPath('sessionData',path.join(scratch,'session'));
shell.writeShortcutLink=()=>true; shell.openExternal=async()=>{throw Error('External navigation disabled')};
let main=()=>null; const update=require(path.join(root,'desktop/update.js')),setup=update.setup;
update.setup=host=>{main=host.window;return setup(host)};
const fixture={user:'Owned user text: Aa Bb 0123456789.\nA second line preserves spaces   and a literal **marker**.',assistant:'# Heading one\n\nOwned assistant paragraph: Aa Bb 0123456789. This sentence checks the regular message weight and line spacing.\n\nA second paragraph has **strong words** and *italic words*.\n\n```text\nconst owned = 123;\n```'};
const report={scope:'Actual Source transcript typography; no full UI parity attestation',fixture,states:[],errors:[],source_hashes:Object.fromEntries(['src/chat/chat.js','src/chat/stream-view.js','src/styles/shell.css','src/styles/tokens.css'].filter(name=>fs.existsSync(path.join(root,name))).map(name=>[name,crypto.createHash('sha256').update(fs.readFileSync(path.join(root,name))).digest('hex')]))};
let finished=false;
function finish(error){if(finished)return;finished=true;if(error)report.error=String(error.stack||error);fs.writeFileSync(path.join(output,'report.json'),JSON.stringify(report,null,2)+'\n');app.exit(error?1:0)}
process.on('uncaughtException',finish);process.on('unhandledRejection',finish);setTimeout(()=>finish(Error('Source typography capture timed out')),120000);
app.whenReady().then(()=>session.defaultSession.webRequest.onBeforeRequest({urls:['http://*/*','https://*/*']},(_,callback)=>callback({cancel:true})));
require(path.join(root,'desktop/main.js'));
app.whenReady().then(async()=>{
 const pause=ms=>new Promise(resolve=>setTimeout(resolve,ms));let win;
 for(let i=0;i<500;i++){win=main();if(win&&!win.webContents.isLoading())break;await pause(40)}assert(win);
 win.setContentSize(1280,840);win.webContents.setAudioMuted(true);win.webContents.setBackgroundThrottling(false);win.show();
 const js=code=>win.webContents.executeJavaScript(code);
 for(let i=0;i<500;i++){if(await js('typeof chat!=="undefined"&&!!library.home').catch(()=>false))break;await pause(40)}
 await js(`(async()=>{await library.ready;library.home.path=${JSON.stringify(path.join(scratch,'workspace'))};document.querySelector('.tour')?.querySelector('button[data-action="skip"]')?.click();return null})()`);
 for(let i=0;i<500;i++){if(await js(`!document.documentElement.classList.contains('is-splash')`))break;await pause(40)}
 await pause(300);await js(`document.querySelector('.tour-skip')?.click();void 0`);
 for(let i=0;i<100;i++){if(await js(`!document.querySelector('.tour')`))break;await pause(40)}
 assert(await js(`!document.documentElement.classList.contains('is-splash')&&!document.querySelector('.tour')`));
 const messages=[{role:'user',text:fixture.user,content:fixture.user},{role:'assistant',text:fixture.assistant,content:fixture.assistant,steps:[{role:'assistant',content:fixture.assistant}]}];
 await js(`(async()=>{const record=library.create({folder:null,text:'Transcript typography',attachments:[]});library.update(record.id,{title:'Transcript typography',named:true});await ChatStore.write('chats/'+record.id,{version:1,messages:${JSON.stringify(messages)},tokens:0});await chat.open(record.id);syncAll();return null})()`);
 for(const theme of ['basalt','dark','light']){
  await js(`Theme.set(${JSON.stringify(theme)}).then(()=>null)`);await pause(550);
  const state=await js(`(()=>{const style=selector=>{const el=chat.active.list.querySelector(selector);if(!el)return null;const s=getComputedStyle(el),r=el.getBoundingClientRect();return{font_size:s.fontSize,line_height:s.lineHeight,weight:s.fontWeight,family:s.fontFamily,radius:s.borderRadius,max_width:s.maxWidth,padding:s.padding,rect:{x:r.x,y:r.y,width:r.width,height:r.height}}};return{user:style('.message-bubble'),assistant:style('.message-content'),paragraph:style('.message-content p'),heading:style('.md-h'),code:style('.md-code pre')}})()`);
  assert.equal(state.user.font_size,'16px');assert.equal(state.user.weight,'400');assert.equal(state.user.radius,'20px');assert.equal(state.user.max_width,'80%');
  assert.equal(state.assistant.weight,'600');assert.equal(state.paragraph.line_height,'26.4px');assert.equal(state.heading.font_size,'24px');assert.equal(state.code.weight,'400');
  report.states.push({theme,...state});fs.writeFileSync(path.join(output,`electron-${theme}-transcript.png`),(await win.webContents.capturePage()).toPNG());
 }
 win.webContents.debugger.attach('1.3');
 try{await win.webContents.debugger.sendCommand('DOM.enable');await win.webContents.debugger.sendCommand('CSS.enable');const {root:dom}=await win.webContents.debugger.sendCommand('DOM.getDocument');report.platform_fonts={};for(const selector of ['.message-bubble','.message-content p','.md-code pre']){const {nodeId}=await win.webContents.debugger.sendCommand('DOM.querySelector',{nodeId:dom.nodeId,selector});report.platform_fonts[selector]=await win.webContents.debugger.sendCommand('CSS.getPlatformFontsForNode',{nodeId});}}finally{win.webContents.debugger.detach();}
 finish();
});
