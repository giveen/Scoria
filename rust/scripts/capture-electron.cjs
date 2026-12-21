'use strict';

// Characterize the real Electron front end with a disposable home and profile.
// This script never uses the user's saved accounts and blocks external requests.
const { app, BrowserWindow, session, shell } = require('electron');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const root = path.resolve(__dirname, '../..');
const output = path.resolve(process.env.SCORIA_VISUAL_OUTPUT || path.join(root, 'rust/visual/baseline'));
const sandbox = fs.mkdtempSync(path.join(os.tmpdir(), 'scoria-visual-'));
for (const dir of ['home', 'profile', 'session', 'workspace']) fs.mkdirSync(path.join(sandbox, dir), { recursive: true });
fs.mkdirSync(output, { recursive: true });
// Evaluate the trusted original dictionary with inert platform adapters.
const dictionary = {window:{},localStorage:{getItem:()=> 'en',setItem:()=>{},length:1},navigator:{languages:['en']}};
for (const language of ['it','fr','pt','ru','uk','zh']) vm.runInNewContext(fs.readFileSync(path.join(root,`src/i18n/i18n-${language}.js`),'utf8'), dictionary);
vm.runInNewContext(fs.readFileSync(path.join(root,'src/i18n/i18n.js'),'utf8').replace('window.I18n =', 'window.__STRINGS = STRINGS; window.I18n ='), dictionary);
for (const [language, strings] of Object.entries(dictionary.window.__STRINGS)) fs.writeFileSync(path.join(output, `i18n-${language}.json`), JSON.stringify(strings,null,2)+'\n');
if (process.argv.includes('--dictionary-only')) process.exit(0);
if (process.argv.includes('--schema-from-report')) {
 const previous = JSON.parse(fs.readFileSync(path.join(output,'report.json'),'utf8'));
 fs.writeFileSync(path.join(output,'settings-schema.json'),JSON.stringify({tabs:previous.settingsTabs,settings:previous.settings,providers:previous.providers},null,2)+'\n');
 process.exit(0);
}
process.env.HOME = path.join(sandbox, 'home');
process.env.DBUS_SYSTEM_BUS_ADDRESS = `unix:path=${path.join(sandbox, 'no-system-bus')}`;
process.env.DBUS_SESSION_BUS_ADDRESS = `unix:path=${path.join(sandbox, 'no-session-bus')}`;
app.setName('Scoria visual baseline');
app.setPath('home', path.join(sandbox, 'home'));
app.setPath('userData', path.join(sandbox, 'profile'));
app.setPath('sessionData', path.join(sandbox, 'session'));
shell.writeShortcutLink = () => true;
shell.openExternal = async () => { throw Error('External navigation disabled in visual capture'); };
const report = { source: 'Electron desktop/main.js and index.html', viewport: { width: 1280, height: 840 }, screenshots: [], errors: [], blockedRequests: [], settings: {}, screens: {} };
let finished = false;
function finish(error) {
 if (finished) return;
 finished = true;
 if (error) report.error = String(error.stack || error);
 if (report.settingsTabs) fs.writeFileSync(path.join(output, 'settings-schema.json'), JSON.stringify({tabs:report.settingsTabs,settings:report.settings,providers:report.providers},null,2)+'\n');
 fs.writeFileSync(path.join(output, 'report.json'), JSON.stringify(report, null, 2) + '\n');
 console.log(JSON.stringify({ output, screenshots: report.screenshots.length, error: report.error || null }));
 app.exit(error ? 1 : 0);
}
process.on('uncaughtException', finish);
process.on('unhandledRejection', finish);
setTimeout(() => finish(Error('Screenshot capture timeout')), 240000);
app.on('browser-window-created', (_event, win) => win.webContents.on('console-message', event => {
 if (event.level === 'error') report.errors.push(event.message);
}));
const Update = require(path.join(root, 'desktop/update.js'));
const originalSetup = Update.setup;
let mainWindow = () => null;
Update.setup = host => { mainWindow = host.window; return originalSetup(host); };
app.whenReady().then(() => {
 session.defaultSession.webRequest.onBeforeRequest({ urls: ['http://*/*', 'https://*/*'] }, (details, callback) => {
  report.blockedRequests.push(details.url);
  callback({ cancel: true });
 });
});
require(path.join(root, 'desktop/main.js'));

app.whenReady().then(async () => {
 const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
 let win;
 for (let attempt = 0; attempt < 400; attempt++) {
  win = mainWindow();
  if (win && !win.webContents.isLoading()) break;
  await pause(50);
 }
 assert.ok(win, 'Real main window exists');
 win.setContentSize(1280, 840);
 win.webContents.setZoomFactor(1);
 win.webContents.setBackgroundThrottling(false);
  win.webContents.setAudioMuted(true);
 win.show();
 const js = code => { report.lastScript = code.slice(0, 500); return win.webContents.executeJavaScript(code); };
 const wait = async expression => {
  for (let attempt = 0; attempt < 400; attempt++) {
   if (await js(expression).catch(() => false)) return;
   await pause(40);
  }
  throw Error('Not ready: ' + expression);
 };
 const settle = async () => {
  await pause(150);
  await js(`Promise.race([Promise.all(document.getAnimations().filter(a => a.effect?.getTiming().iterations !== Infinity && a.playState === 'running').map(a => a.finished.catch(() => {}))),new Promise(resolve => setTimeout(resolve, 1600))]).then(() => null)`);
  await pause(140);
 };
 const shot = async name => {
  await settle();
  const file = `electron-${name}.png`;
  const image = await win.webContents.capturePage();
  report.actualCaptureSize = image.getSize();
  report.actualViewport = await js(`({width:innerWidth,height:innerHeight,dpr:devicePixelRatio,zoom:visualViewport.scale})`);
  fs.writeFileSync(path.join(output, file), image.toPNG());
  report.screenshots.push(file);
 };
 const schema = selector => js(`(() => {
  const root = document.querySelector(${JSON.stringify(selector)});
  if (!root) return null;
  const visible = el => !!(el.getClientRects().length && !el.closest('[hidden]'));
  const box = el => { const r = el.getBoundingClientRect(); return {x:r.x,y:r.y,width:r.width,height:r.height}; };
  const text = el => (el.innerText || el.textContent || '').trim().replace(/\\s+/g, ' ');
  const controls = [...root.querySelectorAll('input,textarea,select,button,[role="switch"],[role="radio"],a')].filter(visible).map(el => ({
   tag:el.tagName.toLowerCase(),type:el.getAttribute('type') || '',role:el.getAttribute('role') || '',
   id:el.id,class:el.className,label:el.getAttribute('aria-label') || el.getAttribute('aria-labelledby')?.split(/\\s+/).map(id => document.getElementById(id)?.textContent?.trim() || '').join(' ') || root.querySelector('label[for="' + el.id + '"]')?.textContent?.trim() || text(el),
   dataset:{...el.dataset},name:el.getAttribute('name') || '',title:el.title || '',min:el.min || '',max:el.max || '',step:el.step || '',maxLength:el.maxLength,
   text:text(el),placeholder:el.getAttribute('placeholder') || '',value:el.value ?? '',checked:el.getAttribute('aria-checked'),
   disabled:!!el.disabled,visible:visible(el),options:el.tagName === 'SELECT' ? [...el.options].map(o => ({value:o.value,text:o.textContent,selected:o.selected})) : undefined,
   rect:box(el)
  }));
  return {text:root.innerText,rect:box(root),controls,blocks:[...root.querySelectorAll('section,.settings-row,.general-block,.settings-lead,.settings-hint,.settings-label')].filter(visible).map(el => ({tag:el.tagName.toLowerCase(),class:el.className,text:text(el),visible:visible(el),rect:box(el)}))};
 })()`);
 await wait(`typeof chat !== 'undefined' && !!chatList && !!library.home`);
 await js(`library.ready.then(() => null)`);
 await wait(`!document.documentElement.classList.contains('is-splash')`);
 await js(`document.querySelector('.tour')?.querySelector('button[data-action="skip"]')?.click(); void 0`);
 if (await js(`!!document.querySelector('.tour')`)) {
  await js(`(()=>{const tour=document.querySelector('.tour');[...tour?.querySelectorAll('button') || []].find(b => /skip|pass|ignorer|salta/i.test(b.textContent))?.click()})()`);
 }
 await wait(`!document.querySelector('.tour')`);
 await js(`library.home.path = ${JSON.stringify(path.join(sandbox, 'workspace'))}; void 0`);
 if(process.argv.includes('--plan-screens')){
  const fixture=JSON.parse(fs.readFileSync(path.join(root,'rust/visual/fixtures/live-plan.json'),'utf8'));
  await require('./capture-plan.cjs')({js,wait,shot,report,fixture,win});assert.deepEqual(report.errors,[]);finish();return;
 }
 if(process.argv.includes('--ask-screens')){
   const fixture=JSON.parse(fs.readFileSync(path.join(root,'rust/visual/fixtures/ask-user.json'),'utf8'));
   await require('./capture-ask.cjs')({js,wait,shot,report,fixture,win});assert.deepEqual(report.errors,[]);finish();return;
  }
  if(process.argv.includes('--header-screens')){
   await require('./capture-header-chrome.cjs')({js,wait,shot,report,win});assert.deepEqual(report.errors,[]);finish();return;
  }
  if(process.argv.includes('--settings-scroll-screens')){
   const fixture=JSON.parse(fs.readFileSync(path.join(root,'rust/visual/fixtures/settings-scroll.json'),'utf8'));
   await require('./capture-settings-scroll.cjs')({js,wait,shot,report,fixture,win});assert.deepEqual(report.errors,[]);finish();return;
  }
  if(process.argv.includes('--rules-screens')){
   const fixture=JSON.parse(fs.readFileSync(path.join(root,'rust/visual/fixtures/rules-editor.json'),'utf8'));
   await require('./capture-rules.cjs')({js,wait,shot,schema,report,fixture,win});assert.deepEqual(report.errors,[]);finish();return;
  }
  if (process.argv.includes('--approval-screens')) {
   const project=path.join(sandbox,'owned-project');fs.mkdirSync(project);
   await js(`(async()=>{await Theme.set('basalt');settings.models=[{id:'approval-fixture',api:'approval-fixture',provider:'custom',name:'Owned approval peer',context:128000,tools:true}];settings.model='approval-fixture';settings.connected=()=>true;const item=library.create({folder:{path:${JSON.stringify(project)},name:'Owned project'},text:'Check the owned fixture',attachments:[]});library.update(item.id,{model:'approval-fixture',mode:'ask',title:'Approval fixture',named:true});await ChatStore.write('chats/'+item.id,{version:1,messages:[{role:'user',text:'Check the owned fixture',content:'Check the owned fixture'}],tokens:5});await chat.open(item.id);syncAll();window.approvalDeckFixture=new ApprovalDeck(document.querySelector('.composer'));window.approvalFixtureCwd=${JSON.stringify(project)};window.showApprovalFixture=(name,args,fail=false)=>{approvalDeckFixture.hide();document.querySelectorAll('.approvals').forEach(el=>el.remove());document.querySelector('.composer').classList.remove('is-approving');const rule=AgentTools.approvalRule(name,args,{cwd:approvalFixtureCwd});window.approvalFixture=new ApprovalCard({...AgentTools.describe(name,args,approvalFixtureCwd),always:rule?{hint:rule.hint,save:async()=>{if(fail)throw Error('Owned storage failure');if(!await library.allowPermission(chat.activeId,rule.key))throw Error('Grant not saved');}}:null});approvalDeckFixture.show([approvalFixture]);};localStorage.setItem('openghost.approval.details','closed');showApprovalFixture(AgentTools.shell,{command:'rm owned.txt',description:'Inspect one owned fixture'});return null})()`);
   await shot('basalt-approval-command');report.approvalCommand=await schema('.approval');
   await js(`approvalFixture.reveal.click();void 0`);await shot('basalt-approval-command-details');
   await js(`showApprovalFixture('edit_file',{path:'owned.txt',old_string:'old line\\nold second line',new_string:'new line\\nnew second line',description:'Update the owned fixture'});void 0`);await shot('basalt-approval-file-details');
   await js(`showApprovalFixture(AgentTools.shell,{command:'rm owned.txt',description:'Inspect one owned fixture'},true);approvalFixture.always.click();void 0`);await wait(`!!approvalFixture.error`);await shot('basalt-approval-save-error');
   report.approvalScreens='Actual original AgentTools.describe, approvalRule and ApprovalCard/Deck in the original composer. Owned profile; external requests blocked; no tool commands executed. Storage failure is an explicitly rejecting fixture callback.';finish();return;
  }
   if (process.argv.includes('--antigravity-card-screens')) {
    const nativeCard=process.env.SCORIA_AGY_NATIVE_REPORT?JSON.parse(fs.readFileSync(process.env.SCORIA_AGY_NATIVE_REPORT,'utf8')):null;
    await js(`(async()=>{await Theme.set('basalt');settings.freshen=()=>{};settings.syncAntigravity=()=>{};settings.refresh=async()=>true;settings.open();settings.page('providers',true);settings.catalog.antigravity=[{id:'antigravity:fixture-model',provider:'antigravity',api:'fixture-model',name:'Fixture',context:128000,tools:true}];settings.antigravityEnabled=false;settings.antigravity={connected:false};settings.collect();settings.service('antigravity',true);settings.paint();settings.scroller.scrollTop=0;return null})()`);
    if(nativeCard?.fixture_address)await js(`settings.hand.antigravity={...settings.hand.antigravity,address:${JSON.stringify(nativeCard.fixture_address)}};settings.sectionOf('antigravity').querySelector('[data-hand="antigravity.address"]').value=${JSON.stringify(nativeCard.fixture_address)};void 0`);
    await shot('basalt-antigravity-card-idle');report.screens.antigravityIdle=await schema('#settings-providers');
    await js(`window.agyMetrics=()=>Object.fromEntries(Object.entries({back:settings.back,hero:settings.sectionOf('antigravity').querySelector('.provider-hero'),row:settings.antigravityBox.querySelector('.settings-account-row'),keyRow:settings.antigravityBox.querySelector('.antigravity-apikey'),who:settings.antigravityBox.querySelector('.settings-account-who'),status:settings.antigravityBox.querySelector('.settings-status')}).map(([key,node])=>{const r=node.getBoundingClientRect(),s=getComputedStyle(node);return[key,{x:r.x,y:r.y,width:r.width,height:r.height,minHeight:s.minHeight,fontSize:s.fontSize,lineHeight:s.lineHeight,padding:s.padding,color:s.color,textAlign:s.textAlign,maxWidth:s.maxWidth,margin:s.margin,animationDuration:s.animationDuration,animationTimingFunction:s.animationTimingFunction,backgroundImage:s.backgroundImage,backgroundSize:s.backgroundSize}]}));void 0`);report.antigravityMetrics={idle:await js('agyMetrics()')};
    await js(`settings.antigravityEnabled=true;settings.setAntigravity({connected:true,tier:{name:'Owned tier'}});void 0`);await shot('basalt-antigravity-card-connected');
    await js(`settings.antigravityEnabled=false;settings.antigravityBox.querySelector('.antigravity-key').value='owned-delayed-key';settings.antigravity={connected:false,waiting:true};settings.paint();void 0`);await shot('basalt-antigravity-card-waiting');report.antigravityMetrics.waiting=await js('agyMetrics()');
    report.accountWave=await js(`(async()=>{const who=settings.antigravityBox.querySelector('.settings-account-who'),animation=who.getAnimations().find(item=>item.animationName==='compact-wave');if(!animation)throw Error('Original compact-wave animation missing');animation.pause();await animation.ready;const samples=[];for(const milliseconds of [0,1,95,190,285,380,475,570,665,760,855,950,1045,1140,1235,1330,1425,1520,1615,1710,1805,1899,1900,1995,2850]){animation.currentTime=milliseconds;const style=getComputedStyle(who);samples.push({milliseconds,position:parseFloat(style.backgroundPositionX)/100});}const style=getComputedStyle(who);return{duration:style.animationDuration,easing:style.animationTimingFunction,image:style.backgroundImage,size:style.backgroundSize,samples}})()`);
    await js(`settings.antigravityBox.querySelector('.antigravity-key').value='';settings.antigravityEnabled=false;settings.antigravity={connected:false};settings.setAntigravity({connected:false,code:'antigravity_not_logged_in'},true);void 0`);await shot('basalt-antigravity-card-refused');
    await js(`settings.antigravityBox.querySelector('.antigravity-key').value='owned-rejected-key';settings.paint();void 0`);await shot('basalt-antigravity-card-key-masked');
    report.accountColors=await js(`(()=>{const root=document.documentElement,before=root.dataset.theme,colors={};for(const theme of ['light','dark','basalt']){root.dataset.theme=theme;const style=getComputedStyle(root);colors[theme]={foreground:style.getPropertyValue('--fg-rgb').trim(),success:style.getPropertyValue('--success-rgb').trim(),danger:style.getPropertyValue('--danger-rgb').trim()};}root.dataset.theme=before;return colors})()`);
    report.antigravityScreens='Actual original antigravityRows, setAntigravity and paint with owned account/catalogue values. Status/model transport callbacks inert; no CLI, credentials, auth or external requests invoked.';finish();return;
   }
   if (process.argv.includes('--copilot-card-screens')) {
    await js(`(async()=>{await Theme.set('basalt');settings.freshen=()=>{};settings.syncCopilot=()=>{};settings.refresh=async()=>true;settings.open();settings.page('providers',true);settings.catalog.copilot=[{id:'copilot:gpt-fixture',provider:'copilot',api:'gpt-fixture',name:'GPT fixture',context:128000,tools:true}];settings.keys.copilot='';settings.inputs.copilot.value='';settings.copilotEnabled=false;settings.copilot={connected:false,login:''};settings.accepted.delete('copilot');settings.checked.delete('copilot');settings.collect();settings.service('copilot',true);settings.paint();settings.scroller.scrollTop=0;return null})()`);
    await shot('basalt-copilot-card-idle');report.screens.copilotIdle=await schema('#settings-providers');
    await js(`settings.copilotEnabled=true;settings.setCopilot({connected:true,login:'fixture-user'});void 0`);await shot('basalt-copilot-card-cli-connected');
    await js(`settings.copilot={connected:false,login:'',waiting:true};settings.paint();void 0`);await shot('basalt-copilot-card-cli-waiting');
    await js(`settings.copilotEnabled=false;settings.copilot={connected:false,login:''};settings.keys.copilot='fixture-card-pat';settings.inputs.copilot.value='fixture-card-pat';settings.accepted.add('copilot');settings.checked.add('copilot');settings.setStatus('copilot','');settings.paint();void 0`);await shot('basalt-copilot-card-token-accepted');
    await js(`settings.accepted.delete('copilot');settings.setStatus('copilot',I18n.t('error.key',{provider:Providers.NAMES.copilot}),'error');settings.paint();void 0`);await shot('basalt-copilot-card-token-rejected');
    report.copilotScreens='Actual original Copilot card markup, setCopilot, paint and translated rejection with owned account/catalogue values. Status/model transport callbacks are inert; no CLI, account, auth or external requests were invoked.';finish();return;
   }
   if (process.argv.includes('--basalt-card-screens')) {
   const file=path.join(root,'rust/visual/native/basalt-card-smoke/report.json'),fixture=fs.existsSync(file)?JSON.parse(fs.readFileSync(file,'utf8')).fixture:null;
   const f=fixture||{dir:'/tmp/scoria-owned-engine',config:'/tmp/scoria-owned-engine/Alpha.json',address:'http://127.0.0.1:44444',port:44444};
   const metrics={decodeTps:127.5,prefillTps:2400,running:2,waiting:1,promptTokens:20000,genTokens:3000,prefixHitTokens:5000,cacheParked:4,cacheBytes:2147483648,gpuMemUsedBytes:8589934592,gpuMemTotalBytes:17179869184,gpuUtilRatio:.875,gpuTempC:60.5,gpuPowerWatts:345.5,ramUsedBytes:1073741824,ramTotalBytes:4294967296,ttftAvgMs:250};
   const original={window:{},localStorage:{getItem:()=>null},I18n:{t:key=>key,has:()=>false},setTimeout,clearTimeout};vm.runInNewContext(fs.readFileSync(path.join(root,'src/settings/settings.js'),'utf8').replace('window.Settings = Settings;','window.Settings = Settings;window.basaltEscape = escapeHtml;'),original);const init='function '+original.window.Settings.prototype.initBasalt.toString().replace('this.onBasaltViewChange = syncTelemetryPolling;','this.basaltFixture={paintBasalt,paintMetrics,paintServerModels};this.onBasaltViewChange = syncTelemetryPolling;');
   await js(`(async()=>{await Theme.set('basalt');settings.freshen=()=>{};settings.onBasaltViewChange=()=>{};settings.open();settings.page('providers',true);settings.basaltContext=262144;const escapeHtml=(${original.window.basaltEscape.toString()});const init=(${init});init.call(settings);settings.onBasaltViewChange=()=>{};await new Promise(resolve=>setTimeout(resolve,200));const f=${JSON.stringify(f)};settings.keys.basalt=f.address;settings.inputs.basalt.value=f.address;settings.catalog.basalt=[{id:'basalt:owned-basalt',provider:'basalt',api:'owned-basalt',name:'owned-basalt',context:262144,vision:true,tools:true}];settings.accepted.add('basalt');settings.checked.add('basalt');settings.collect();settings.basaltFixture.paintBasalt({state:'stopped',dir:f.dir,config:f.config,hasBinary:true,configs:[{file:f.config,name:'Alpha.json',port:f.port},{file:f.dir+'/Beta.json',name:'Beta.json',port:f.port}],selected:{maxContext:262144},address:f.address,logs:[]});settings.basaltFixture.paintMetrics({ok:true,metrics:${JSON.stringify(metrics)}});settings.basaltFixture.paintServerModels(f.address,{ok:true,data:{models:[{id:'owned-loaded',status:{value:'loaded'}},{id:'owned-unloaded',status:{value:'unloaded'}},{id:'owned-loading',status:{value:'loading'}}]}});settings.service('basalt',true);settings.paint();settings.scroller.scrollTop=0;return null})()`);
   await shot('basalt-basalt-card-top');report.screens.basalt=await schema('#settings-providers');
   await js(`settings.scroller.scrollTop=400;void 0`);await shot('basalt-basalt-card-middle');
   await js(`settings.scroller.scrollTop=settings.scroller.scrollHeight;void 0`);await shot('basalt-basalt-card-bottom');
   report.basaltCardScreens='Original Settings.initBasalt closures paint owned status/metrics/model fixtures; no launch/model actions or host services. Native physical proof uses owned HTTP/mock child.';finish();return;
  }
  if (process.argv.includes('--ordinary-provider-screens')) {
   const origin=process.env.SCORIA_PROVIDER_FIXTURE_ORIGIN||'http://127.0.0.1:44444';
   await js(`(async()=>{await Theme.set('basalt');for(const id of ['anthropic','deepseek','openrouter','local','custom']){settings.keys[id]='';settings.accepted.delete(id);settings.checked.delete(id);if(settings.inputs[id])settings.inputs[id].value='';}settings.hand.custom.address='';settings.freshen=()=>{};settings.open();settings.page('providers',true);return null})()`);
   for(const id of ['anthropic','deepseek','openrouter','local','custom']){
    if(id==='local')await js(`(()=>{settings.keys.local=${JSON.stringify(origin+'/local/v1')};settings.inputs.local.value=settings.keys.local;settings.catalog.local=[{id:'local:owned-local',provider:'local',api:'owned-local',name:'owned-local',context:65536,limit:262144,output:0,vision:true,tools:true,efforts:['none'],defaultEffort:'none',thinking:'none'}];settings.accepted.add('local');settings.checked.add('local');settings.collect();settings.setStatus('local',settings.cramped('local'),'error');})()`);
    if(id==='custom')await js(`(()=>{settings.hand.custom.address=${JSON.stringify(origin+'/custom')};settings.list.querySelector('[data-hand="custom.address"]').value=settings.hand.custom.address;settings.setStatus('custom',I18n.t('settings.custom.needsKey'),'error');})()`);
    await js(`settings.service(${JSON.stringify(id)},true);settings.paint();settings.scroller.scrollTop=0;void 0`);await shot('basalt-provider-'+id+'-card');
    report.screens[id]=await schema('#settings-providers');
    const overflow=await js(`settings.scroller.scrollHeight>settings.scroller.clientHeight+4`);
    if(overflow){await js(`settings.scroller.scrollTop=settings.scroller.scrollHeight;void 0`);await shot('basalt-provider-'+id+'-card-bottom');}
   }
   report.providerCardScreens='Original Settings key/hand rows, source translations/brand marks, matching native disconnected API cards, accepted small-window local catalogue and keyless custom401 state; isolated profile, external requests blocked.';finish();return;
  }
  if (process.argv.includes('--model-picker-screens')) {
   const row=(api,name,group='Alpha',context=128000)=>({id:'custom:'+api,api,name,provider:'custom',group,context,output:8192,vision:true,tools:true,unknownMetadata:{keep:true}});
   const models=[...Array.from({length:7},(_,i)=>row('alpha'+(i+1),i===0?'AlphaOne':'Alpha'+(i+1))),...Array.from({length:6},(_,i)=>row('beta'+(i+1),i===5?'BetaSix':'Beta'+(i+1),'Beta')),row('small','TooSmall','Other',65536)];
   await js(`(async()=>{await Theme.set('basalt');settings.catalog={custom:${JSON.stringify(models)}};settings.hand.custom.address='http://127.0.0.1:1';settings.collect();settings.freshen=()=>{};settings.model='custom:alpha1';if(chat.active)chat.active.model='custom:alpha1';settings.shown='';syncAll();modelStage.open(true);return null})()`);
   await shot('basalt-model-groups');report.modelGroups=await schema('.model-stage');
   await js(`modelStage.close();void 0`);await wait(`modelStage.state==='closed'`);await settle();
   const switching=[row('old','OldReader','Alpha',128000),row('new','NewWriter','Alpha',256000)];
   await js(`(async()=>{settings.catalog={custom:${JSON.stringify(switching)}};settings.collect();settings.model='custom:old';const item=library.create({text:'PICKER_ORIGINAL_USER',attachments:[]});library.update(item.id,{model:'custom:old',title:'Switching model fixture',named:true});await ChatStore.write('chats/'+item.id,{version:1,messages:[{role:'user',text:'PICKER_ORIGINAL_USER',content:'PICKER_ORIGINAL_USER'},{role:'assistant',content:'PICKER_ORIGINAL_ASSISTANT'}],tokens:77});await chat.open(item.id);syncAll();modelStage.open();return null})()`);
   await wait(`modelStage.rows.some(row=>row.dataset.model==='custom:new')`);await settle();await js(`modelStage.pick(modelStage.rows.find(row=>row.dataset.model==='custom:new'));void 0`);await shot('basalt-model-switch-confirm');
   report.modelPickerScreens='Actual original model-stage rendering and confirmation, matching isolated native catalogue/history fixtures; all external requests blocked.';finish();return;
  }
   if (process.argv.includes('--sidebar-screens')) {
    const fixture=JSON.parse(fs.readFileSync(path.join(root,'rust/visual/native/sidebar-sections-smoke/report.json'),'utf8')).fixture;if(!fixture)throw Error('Run the native sidebar fixture first');
    for(const folder of fixture.index.folders)folder.path=path.join(sandbox,folder.name);
    fixture.index.chats=fixture.index.chats.map(chat=>({...chat,named:true,folder:typeof chat.space==='string'?path.join(sandbox,'private',chat.id):path.join(sandbox,path.basename(chat.folder))}));
    await js(`(async()=>{await Theme.set('basalt');settings.models=[{id:'sidebar-fixture',api:'sidebar-fixture',provider:'custom',name:'Owned sidebar peer',context:128000,tools:true}];settings.model='sidebar-fixture';settings.connected=provider=>provider==='custom';const fixture=${JSON.stringify(fixture)};await ChatStore.write('index',fixture.index);for(const [id,body]of Object.entries(fixture.bodies))await ChatStore.write('chats/'+id,body);await library.reload();workspaceMode.set('ghost',{restore:false,animate:false});Routines.take(fixture.routines.items);chatList.routinesFolded=true;await chat.open('home-1');await chat.fillPreviews();chatList.query='';chatList.render();syncAll();return null})()`);
    await wait(`chat.activeId==='home-1'&&chatList.homeGroup&&library.chat('home-1').preview?.text==='PREVIEW_ANSWER words'`);await shot('basalt-sidebar-home-previews');
    report.sidebarInitial=await js(`({home:library.home,folders:library.folders,preview:library.chat('home-1').preview,visibleIds:[...document.querySelectorAll('.chat-row')].filter(row=>row.offsetParent&&!row.closest('[inert]')).map(row=>row.dataset.id),protectedSaid:chatList.rows.get('protected')?.said.textContent,protectedPhoto:chatList.rows.get('protected')?.photo.hidden})`);
    assert.equal(report.sidebarInitial.protectedSaid,'');assert.equal(report.sidebarInitial.protectedPhoto,true);assert(!report.sidebarInitial.visibleIds.includes('home-6'));
    await js(`(()=>{chatList.toggleMore(chatList.homeGroup);return null})()`);await js(`chat.open('home-6')`);await js(`(()=>{chatList.toggleMore(chatList.homeGroup);return null})()`);await wait(`chatList.rows.get('home-child')?.row.isConnected`);await shot('basalt-sidebar-active-family');
    await js(`(()=>{library.toggleFolder(null);chatList.toggleGroup(chatList.routinesGroupEl);const folder=library.folders.find(folder=>folder.name==='AlphaProject');library.toggleFolder(folder.path);return null})()`);await shot('basalt-sidebar-projects-routines');
    report.sidebarScreens='Actual source ChatList.render/preview/trim/collapse and Library folder methods, using the native source-format fixture and owned profile; scheduled fixtures supplied through actual Routines.take without running any schedule. No provider requests.';finish();return;
   }
   if (process.argv.includes('--chat-tree-screens')) {
     const fixture=JSON.parse(fs.readFileSync(path.join(root,'rust/visual/chat-tree-fixtures.json'),'utf8'));
     fixture.chats=fixture.chats.map(chat=>({...chat,kind:'chat',space:'tree-space',folder:path.join(sandbox,'workspace'),named:true,model:'tree-fixture',created:0}));
     await js(`(async()=>{await Theme.set('basalt');settings.models=[{id:'tree-fixture',api:'tree-fixture',provider:'custom',name:'Tree peer',context:128000,tools:false}];settings.model='tree-fixture';settings.connected=provider=>provider==='custom';const fixture=${JSON.stringify(fixture)};await ChatStore.write('index',fixture);for(const item of fixture.chats)await ChatStore.write('chats/'+item.id,{version:1,messages:[{role:'user',text:'Tree fixture',content:'Tree fixture'}],tokens:1});await library.reload();workspaceMode.set('chat',{restore:false,animate:false});await chat.open('pinned-root');chatList.query='';chatList.render();syncAll();return null})()`);
     await wait(`chat.activeId==='pinned-root'&&chatList.rows.size===14`);await shot('basalt-chat-tree-families');
     report.treeRows=await js(`([...chatList.rows].filter(([,item])=>item.row.isConnected).map(([id,item])=>({id,title:item.row.querySelector('.chat-title')?.textContent,depth:chatList.depths.get(id)||0,top:item.row.getBoundingClientRect().top,paddingLeft:getComputedStyle(item.row).paddingLeft,forked:item.row.classList.contains('is-forked')})).sort((a,b)=>a.top-b.top))`);
     assert.deepEqual(report.treeRows.map(row=>row.id),['pinned-root','pinned-fork','cross-pin','ancestor','branch','grand','deep','sibling','separate','orphan','archived-new','archived-old','trashed-new','trashed-old']);
     await js(`(()=>{const scroll=document.querySelector('.chats-scroll');scroll.scrollTop=scroll.scrollHeight;scroll.dispatchEvent(new Event('scroll'));return null})()`);await shot('basalt-chat-tree-archive-trash');
     report.treeScreens='Actual original ChatList.render/tree/paint over the same source-format fixture as native; no provider request or host profile.';finish();return;
    }
   if (process.argv.includes('--fork-screens')) {
    const user={role:'user',text:'FORK_QUESTION',content:'<file name="saved.txt">\nCACHED_FORK_DOCUMENT\n</file>\n\nFORK_QUESTION',attachments:[{name:'saved.txt',size:20,image:false,opaqueProviderMetadata:{signature:'keep'}},{name:'video.mp4',size:123,video:{path:'/never/reopen',duration:3}}],native:{opaque:'retain'},at:9};
    const origin=await js(`(async()=>{await Theme.set('basalt');workspaceMode.set('chat',{animate:false});settings.models=[{id:'fork-fixture',api:'fork-fixture',provider:'custom',name:'Owned fork peer',context:128000,tools:true}];settings.model='fork-fixture';const item=library.create({text:'ForkOrigin',attachments:[],kind:'chat'});library.update(item.id,{model:'fork-fixture',title:'ForkOrigin',named:true});window.fork_origin=item.id;return item.id})()`);
    const pictureDir=path.join(app.getPath('userData'),'pictures',origin);fs.mkdirSync(pictureDir,{recursive:true});fs.copyFileSync(path.join(root,'rust/visual/photo-fixtures/photo-one.png'),path.join(pictureDir,'0123456789abcdef0123.webp'));
    await js(`(async()=>{await ChatStore.write('chats/'+fork_origin,{version:1,messages:[${JSON.stringify(user)},{role:'assistant',content:${JSON.stringify('FORK_ORIGINAL_ANSWER\n\n![picture](ogpic://chat/'+origin+'/0123456789abcdef0123.webp)')}}],tokens:99});await chat.open(fork_origin);syncAll();return null})()`);
    await wait(`chat.activeId===fork_origin&&chat.nodes.get(chat.active.messages[0])?.isConnected`);await shot('basalt-fork-initial');
    await js(`chat.forkAt(chat.nodes.get(chat.active.messages[0]));void 0`);await wait(`chat.activeId!==fork_origin&&!chat.forking`);await shot('basalt-fork-user-question');
    report.forkUser=await js(`({id:chat.activeId,kind:chat.active.record.kind,messages:chat.active.messages.map(entry=>({role:entry.role,text:entry.text})),draft:composerText.text()})`);
    await js(`(async()=>{await chat.open(fork_origin);chat.forkAt(chat.nodes.get(chat.active.messages[1]));return null})()`);await wait(`chat.activeId!==fork_origin&&!chat.forking`);await shot('basalt-fork-assistant');
    report.forkAssistant=await js(`({id:chat.activeId,kind:chat.active.record.kind,messages:chat.active.messages.map(entry=>({role:entry.role,forked:entry.forked,content:entry.content}))})`);
    assert.equal(report.forkUser.draft,'FORK_QUESTION');assert.equal(report.forkAssistant.messages.length,3);
    report.forkScreens='Actual source Chat.forkAt and Library.fork in an isolated profile; original user fork restores only text/data-images, while native also retains opaque cached-file/video metadata until submission.';finish();return;
   }
  if (process.argv.includes('--workspace-screens')) {
   const project=path.join(sandbox,'owned-project');fs.mkdirSync(project);
   const pictureBytes=fs.readFileSync(path.join(root,'rust/visual/photo-fixtures/photo-one.png'));const pictureUrl='data:image/png;base64,'+pictureBytes.toString('base64');
   const workspacePicture={name:'draft-photo.png',image:true,size:pictureBytes.length,width:96,height:64,url:pictureUrl,payload:{type:'image',url:pictureUrl}};
   await js(`(async()=>{await Theme.set('basalt');settings.models=[{id:'workspace-fixture',api:'workspace-fixture',provider:'custom',name:'Workspace peer',context:128000,tools:true}];settings.model='workspace-fixture';settings.connected=provider=>provider==='custom';
    for(const kind of ['agent','plain']){const item=library.create({folder:{path:${JSON.stringify(project)},name:'Owned project'},text:'Imported '+kind,attachments:[],kind:kind==='plain'?'chat':''});library.update(item.id,{model:'workspace-fixture',title:'Imported '+kind,named:true});await ChatStore.write('chats/'+item.id,{messages:[{role:'user',text:'IMPORTED_'+kind.toUpperCase()+'_HISTORY',content:'IMPORTED_'+kind.toUpperCase()+'_HISTORY'},{role:'assistant',content:'IMPORTED_'+kind.toUpperCase()+'_ANSWER'}],tokens:9});window['workspace_'+kind]=item.id;}await chat.open(workspace_agent);syncAll();return null})()`);
   await wait('chat.activeId===workspace_agent');await shot('basalt-workspace-agent');
   report.workspaceAgent=await js(`({mode:workspaceMode.mode,plain:chat.isPlainChat(),agent:chat.agent(chat.active),visible:[...chatList.rows].filter(([,value])=>value.row.isConnected&&value.row.getClientRects().length).map(([id])=>id)})`);
   await js(`(async()=>{workspaceMode.set('chat',{animate:false});await chat.open(workspace_plain);syncAll();return null})()`);
   await wait('chat.activeId===workspace_plain');await js(`window.workspace_picture=${JSON.stringify(workspacePicture)};attachments.give([workspace_picture]);void 0`);await shot('basalt-workspace-plain');
   report.workspacePlain=await js(`({mode:workspaceMode.mode,kind:chat.active.record.kind,plain:chat.isPlainChat(),agent:chat.agent(chat.active),visible:[...chatList.rows].filter(([,value])=>value.row.isConnected&&value.row.getClientRects().length).map(([id])=>id)})`);
   await js(`(()=>{attachments.take();chat.clearListContent(chat.active.list);chat.active.messages.push({role:'user',text:'Plain imported question',content:[{type:'text',text:'Plain imported question'},{type:'image_url',image_url:{url:workspace_picture.url}}],attachments:[{name:'draft-photo.png',image:true}]},{role:'assistant',content:'WORKSPACE_RESPONSE_1'});chat.restore(chat.active);composerInput.value='Saved plain draft';composerText.refresh();workspaceMode.set('ghost',{animate:false});return null})()`);await wait('chat.activeId===workspace_agent');
   await js(`workspaceMode.set('chat',{animate:false});void 0`);await wait(`chat.activeId===workspace_plain&&composerText.text()==='Saved plain draft'`);await shot('basalt-workspace-restored-draft');
   assert.equal(report.workspacePlain.agent,false);assert.equal(report.workspacePlain.kind,'chat');assert.equal(report.workspaceAgent.agent,true);
   report.workspaceScreens='Actual original workspace switching, record classification, filtered lists and draft restoration; private profile and external requests blocked.';finish();return;
  }
   if (process.argv.includes('--mcp-card-screens')) {
    const fixture=JSON.parse(fs.readFileSync(process.env.SCORIA_MCP_VISUAL_FIXTURE,'utf8'));
    const manager=require(path.join(root,'desktop/mcp.js'));
    manager.servers=fixture.servers.map(server=>({...server}));
    for(const server of fixture.servers) manager.runtimes.set(server.id,fixture.runtimes[server.id]);
    manager.emitChanged();
    for(const [file,value] of Object.entries(fixture.discovery||{})) {
     const target=path.join(sandbox,'home',file);assert(target.startsWith(path.join(sandbox,'home')+path.sep));fs.mkdirSync(path.dirname(target),{recursive:true});fs.writeFileSync(target,JSON.stringify(value));
    }
    await js("settings.open();settings.page('mcp',true);void 0");
    await wait("!!document.querySelector('.mcp-act-inspect')");
    await shot('basalt-mcp-cards');
    report.mcpComputed=await js(`Object.fromEntries(['.mcp-toolbar','.mcp-server','.mcp-server-head','.mcp-server-name','.mcp-server-target','.mcp-server-actions','.mcp-toggle','.mcp-pill'].map(selector=>{const element=document.querySelector(selector),style=getComputedStyle(element),rect=element.getBoundingClientRect();return[selector,{rect:{x:rect.x,y:rect.y,width:rect.width,height:rect.height},fontFamily:style.fontFamily,fontSize:style.fontSize,fontWeight:style.fontWeight,lineHeight:style.lineHeight,padding:style.padding,margin:style.margin,background:style.backgroundColor,border:style.border,borderRadius:style.borderRadius}]}))`);
    await js("document.querySelector('.mcp-act-inspect').click();void 0");
    await shot('basalt-mcp-tools');
    await js("document.querySelector('.mcp-subtab[data-tab=resources]').click();void 0");
    await shot('basalt-mcp-resources');
    await js("document.querySelector('.mcp-subtab[data-tab=prompts]').click();void 0");
    await shot('basalt-mcp-prompts');
    await js("document.querySelector('.mcp-act-inspect').click();document.querySelector('.mcp-btn-discover').click();void 0");
    await wait("!!document.querySelector('.mcp-discover-add')");
    await shot('basalt-mcp-discovery');
    await js("document.querySelector('.mcp-discover-close').click();void 0");
    const emptyRuntime={status:'disconnected',activeTransport:'',error:'',stderr:[],serverInfo:null,capabilities:null,tools:[],resources:[],resourceTemplates:[],prompts:[]};
    manager.servers[0].enabled=false;manager.runtimes.set(manager.servers[0].id,{...emptyRuntime});manager.emitChanged();
    await wait("document.querySelector('.mcp-toggle').getAttribute('aria-checked')==='false'");await shot('basalt-mcp-disabled');
    manager.servers[0].enabled=true;manager.runtimes.set(manager.servers[0].id,{...emptyRuntime,status:'connecting'});manager.emitChanged();
    await wait("document.querySelector('.mcp-dot').dataset.status==='connecting'");await shot('basalt-mcp-connecting');
    // Real Source SDK error formatting against an explicitly copied private executable.
    const peer=path.join(sandbox,'owned-mcp');fs.copyFileSync(path.join(root,'rust/app/tests/fixtures/mcp_manager_server.py'),peer);fs.chmodSync(peer,0o700);
    assert(fs.realpathSync(peer)===peer && fs.statSync(peer).isFile());
    manager.servers[0]={...manager.servers[0],command:peer,args:[],cwd:sandbox,env:{HOME:path.join(sandbox,'home'),SCORIA_MCP_MANAGER_LOG:path.join(sandbox,'mcp-events'),SCORIA_MCP_MANAGER_ID:'source-error',SCORIA_MCP_MANAGER_FAIL:'1'}};
    await manager.connect(manager.servers[0].id).catch(()=>{});
    await wait("document.querySelector('.mcp-dot').dataset.status==='error'");await shot('basalt-mcp-error');
    await manager.shutdown();
    report.mcpCards='Actual Source settings renderer and manager snapshots supplied from an owned native fixture; no source server started, external requests blocked. Native trust approval intentionally retained.';
    return finish();
   }
   if (process.argv.includes('--mcp-form-screens')) {
    await js("settings.open();settings.page('mcp',true);void 0");
    await wait("!!document.querySelector('.mcp-btn-add')");
    await js("document.querySelector('.mcp-btn-add').click();void 0");
    await wait("document.querySelector('.mcp-editor').hidden===false");
    await shot('basalt-mcp-add-stdio');
    await js("document.querySelector('.mcp-in-name').value='Owned MCP form';document.querySelector('.mcp-seg-btn[data-transport=\"auto\"]').click();void 0");
    await shot('basalt-mcp-add-http');
    await js("document.querySelector('.mcp-cancel').click();document.querySelector('.mcp-btn-import').click();void 0");
    await wait("document.querySelector('.mcp-import').hidden===false");
    await shot('basalt-mcp-import');
    report.mcpScreens='Actual original MCP add/import controls; disposable profile, no server saved or connected, external requests blocked.';
    finish();return;
   }
   if (process.argv.includes('--main-photo-screens')) {
    const item=(name,width,height)=>{const bytes=fs.readFileSync(path.join(root,'rust/visual/photo-fixtures',name));const url=`data:image/png;base64,${bytes.toString('base64')}`;return {name,image:true,size:bytes.length,width,height,url,payload:{type:'image',url,width,height}}};
    const items=[item('photo-one.png',96,64),item('photo-two.png',640,360)];
    await js(`(async()=>{await Theme.set('basalt');attachments.give(${JSON.stringify(items)});return null})()`);
    await wait(`!!document.querySelector('.attachment-preview')`);
    await js(`document.querySelector('.attachment-preview').click();void 0`);
    await wait(`!!document.querySelector('dialog.viewer .viewer-img')&&document.querySelector('dialog.viewer .viewer-img').naturalWidth===96`);
    const bounds=()=>js(`(()=>{const d=document.querySelector('dialog.viewer'),r=e=>{const b=e.getBoundingClientRect();return {x:b.x,y:b.y,width:b.width,height:b.height}};return {frame:r(d.querySelector('.viewer-frame')),image:r(d.querySelector('.viewer-img')),head:getComputedStyle(d.querySelector('.viewer-frame')).backgroundColor,backdrop:getComputedStyle(d,'::backdrop').backgroundColor,titlebar:getComputedStyle(document.documentElement).getPropertyValue('--titlebar-height')}})()`);
    await settle();report.photoBounds=[await bounds()];await shot('basalt-main-photo-first-small');
    await js(`document.querySelector('.viewer .is-next').click();void 0`);
    await wait(`document.querySelector('.viewer-img').naturalWidth===640`);await settle();report.photoBounds.push(await bounds());await shot('basalt-main-photo-second-large');
    win.setContentSize(960,640);await settle();report.photoBounds.push(await bounds());await shot('basalt-main-photo-resized');
    await js(`document.querySelector('.viewer-close').click();void 0`);await wait(`!document.querySelector('dialog.viewer')`);
    const source={...items[0],href:'https://www.example.com/photo-source',name:''};
    await js(`PhotoViewer.open({items:${JSON.stringify([source])}});void 0`);await wait(`document.querySelector('.viewer-img')?.naturalWidth===96`);
    await shot('basalt-main-photo-source-link');
    await js(`document.querySelector('.viewer-close').click();void 0`);await wait(`!document.querySelector('dialog.viewer')`);win.setContentSize(1280,840);
    const greenBytes=fs.readFileSync(path.join(root,'rust/visual/photo-fixtures/photo-private.webp'));
    await js(`PhotoViewer.open({items:[{url:${JSON.stringify('data:image/webp;base64,'+greenBytes.toString('base64'))},name:'Protected-source-photo',width:480,height:300}]});void 0`);await wait(`document.querySelector('.viewer-img')?.naturalWidth===480`);
    await shot('basalt-main-photo-protected-fixture');report.photoScreens='Actual original main in-page PhotoViewer, disposable profile and public fixtures; all external requests blocked. Green is a renderer fixture; native encrypted loading is separately exercised with real OGPS1 media.';finish();return;
   }
   if (process.argv.includes('--photo-screens')) {
   const Quick=require(path.join(root,'desktop/quick.js'));
   Quick.show();
   for(let attempt=0;attempt<400;attempt++){
    if(Quick.window&&await Quick.window.webContents.executeJavaScript('!!window.quickChat').catch(()=>false))break;
    await pause(40);
   }
   assert(Quick.window,'Original Quick window did not appear');const quickWindow=Quick.window;win=quickWindow;
   win.webContents.setZoomFactor(1);win.setContentSize(380,540);await wait('!!window.quickChat');
   const item=(name,width,height)=>{const bytes=fs.readFileSync(path.join(root,'rust/visual/photo-fixtures',name));return {name,image:true,size:bytes.length,width,height,url:`data:image/${name.endsWith('.webp')?'webp':'png'};base64,${bytes.toString('base64')}`,info:{name:'Image'},payload:{type:'image',width,height}}};
   const items=[item('photo-one.png',96,64),item('photo-two.png',640,360)];for(const item of items)item.payload.url=item.url;
   await js(`(async()=>{await Theme.set('basalt');await library.ready;settings.models=[{id:'photo-fixture',api:'photo-fixture',provider:'custom',name:'Owned photo peer',context:128000,efforts:['low','medium','high'],defaultEffort:'high',tools:true}];settings.model='photo-fixture';settings.connected=p=>p==='custom';quickChat.attachments.give(${JSON.stringify(items)});quickChat.sync();return null;})()`);
   report.viewport={width:380,height:540};await shot('basalt-photo-draft-thumbnails');
   await js(`document.querySelector('.attachment-preview').click();void 0`);
   for(let attempt=0;attempt<400;attempt++){
    const candidate=BrowserWindow.getAllWindows().find(w=>w.webContents.getURL().endsWith('/quick-photo.html'));
    if(candidate){win=candidate;if(await js(`document.querySelector('.photo')?.naturalWidth>0&&document.querySelector('.frame')?.classList.contains('is-in')`).catch(()=>false))break;}
    await pause(40);
   }
   await wait(`document.querySelector('.photo').naturalWidth>0&&document.querySelector('.frame').classList.contains('is-in')`);
   report.photoBounds=[win.getBounds()];await shot('basalt-photo-first-small');
   await js(`document.querySelector('.is-next').click();void 0`);
   await wait(`document.querySelector('.title').textContent==='photo-two.png'&&document.querySelector('.photo').naturalWidth===640&&document.querySelector('.frame').classList.contains('is-in')`);
   report.photoBounds.push(win.getBounds());await shot('basalt-photo-second-large');
   await js(`document.querySelector('.close').click();void 0`);await pause(300);win=quickWindow;
    report.photoScreens='Actual original Quick attachments and photo child renderer, public shared fixture pixels. Protected-media comparison uses the actual main in-page viewer in --main-photo-screens. External requests blocked.';finish();return;
  }
  if (process.argv.includes('--quick-screens')) {
   const Quick=require(path.join(root,'desktop/quick.js'));
   Quick.show();
   for(let attempt=0;attempt<400;attempt++){
    if(Quick.window && await Quick.window.webContents.executeJavaScript('!!window.quickChat').catch(()=>false))break;
    await pause(40);
   }
   assert(Quick.window,'Original quick window did not appear');win=Quick.window;
   win.webContents.setZoomFactor(1);win.webContents.setAudioMuted(true);win.setContentSize(380,540);
   await wait('!!window.quickChat');
   await js(`(async()=>{await Theme.set('basalt');await library.ready;settings.models=[{id:'quick-fixture',api:'quick-fixture',provider:'custom',name:'Owned quick peer',context:128000,efforts:['low','medium','high'],defaultEffort:'high',tools:true}];settings.model='quick-fixture';settings.connected=p=>p==='custom';quickChat.onShown();quickChat.sync();return null;})()`);
   report.viewport={width:380,height:540};await shot('basalt-quick-empty');
   await js(`(async()=>{const item=library.create({text:'quick task',folder:null,attachments:[],quick:true});library.update(item.id,{model:'quick-fixture',title:'quick task',named:true,quick:true});await ChatStore.write('chats/'+item.id,{messages:[{role:'user',content:'quick task',text:'quick task',attachments:[]},{role:'assistant',content:'Quick reply completed',text:'Quick reply completed',model:'quick-fixture',steps:[{role:'assistant',content:'Quick reply completed'}]}],tokens:3});await quickChat.chat.open(item.id);quickChat.sync();return null;})()`);
   await shot('basalt-quick-completed');await js('quickChat.renew();quickChat.sync();void 0');await shot('basalt-quick-renew-empty');report.quickScreens='Real original Quick window and renderer, stored completed-chat fixture and actual Renew UI; isolated profile and external requests blocked. Native busy-turn execution is tested separately.';finish();return;
  }
   if (process.argv.includes('--context-screens')) {
    await js(`(async()=>{
     await Theme.set('basalt');await UserContext.ready;
     await UserContext.add([new File(['GLOBAL_CONTEXT_FILE_SENTINEL_2026'],'standing-context.txt',{type:'text/plain'})]);
     settings.open();settings.page('general',true);
     const instructions=document.querySelector('#settings-instructions');
     instructions.value='GLOBAL_STANDING_INSTRUCTIONS_2026';instructions.dispatchEvent(new Event('input',{bubbles:true}));
     settings.scroller.scrollTop=370;return null;
    })()`);
    await shot('basalt-context-text');
    await js(`(async()=>{
     const canvas=document.createElement('canvas');canvas.width=96;canvas.height=64;
     const context=canvas.getContext('2d');context.fillStyle='#ff7a3d';context.fillRect(0,0,96,64);
     const blob=await new Promise(resolve=>canvas.toBlob(resolve,'image/png'));
     await UserContext.add([new File([blob],'standing-picture.png',{type:'image/png'})]);return null;
    })()`);
    await shot('basalt-context-two-files');
    await js(`UserContext.files.map(file=>file.id).forEach(id=>UserContext.remove(id));void 0`);
    await shot('basalt-context-removed');
    report.contextScreens='Real original UserContext readers and GeneralSettings, disposable profile, external requests blocked; image encoder differs from native Pillow fixture';
    finish();return;
   }
   if (process.argv.includes('--size-screens')) {
    await js(`Theme.set('basalt').then(()=>null)`);
    await js(`settings.open();settings.page('appearance',true);void 0`);
    await wait(`!!document.querySelector('.size-number')`);
    report.sizeCases=[];
    const sized=async(name,choice)=>{
     if(choice!==undefined)await js(`window.openghost.size.set(${JSON.stringify(choice)}).then(()=>null)`);
     await js(`document.querySelector('.size-row').scrollIntoView({block:'center'});void 0`);
     await shot(`basalt-size-${name}`);
     report.sizeCases.push({name,state:await js(`window.openghost.size.get()`),minimum:win.getMinimumSize(),bounds:win.getBounds(),controls:await schema('.size-row')});
    };
    await sized('auto','auto');
    await sized('125',1.25);
    await sized('80',0.8);
    win.webContents.sendInputEvent({type:'keyDown',keyCode:'=',modifiers:['control']});
    win.webContents.sendInputEvent({type:'keyUp',keyCode:'=',modifiers:['control']});
    await wait(`window.openghost.size.get().then(state=>state.choice===0.9)`);
    await sized('keyboard-90');
    win.webContents.sendInputEvent({type:'keyDown',keyCode:'0',modifiers:['control']});
    win.webContents.sendInputEvent({type:'keyUp',keyCode:'0',modifiers:['control']});
    await wait(`window.openghost.size.get().then(state=>state.choice==='auto')`);
    await sized('reset-auto');
    report.sizeScreens='Original real whole-page zoom, Appearance buttons, native minimum and Ctrl+=/Ctrl0; disposable profile/private display/external network blocked';
    finish();return;
   }
   if (process.argv.includes('--backdrop-screens')) {
    await js(`(async()=>{
     await Theme.set('basalt');await Backdrops.ready();
     const canvas=document.createElement('canvas');canvas.width=160;canvas.height=100;
     const context=canvas.getContext('2d');context.fillStyle='#ff2020';context.fillRect(0,0,160,100);
     const blob=await new Promise(resolve=>canvas.toBlob(resolve,'image/png'));
     await Backdrops.add([new File([blob],'backdrop.png',{type:'image/png'})]);
     settings.open();settings.page('appearance',true);settings.scroller.scrollTop=400;return null;
    })()`);
    await shot('basalt-backdrop-settings');
    await js(`settings.dialog.close();void 0`);
    await shot('basalt-backdrop-visible');
    await js(`Theme.set('light').then(()=>null)`);
    await shot('light-backdrop-unselected');
    await js(`Backdrops.pick(Backdrops.items[0].id);void 0`);
    await shot('light-backdrop-selected');
    await js(`Backdrops.remove(Backdrops.items[0].id).then(()=>null)`);
    await shot('light-backdrop-removed');
    report.backdropScreens='Real original Backdrops fitting, pick/remove and Appearance control; original lossy WebP differs from native lossless encoder';
    finish();return;
   }
   if (process.argv.includes('--awake-screens')) {
    await js(`Theme.set('basalt').then(()=>null)`);
    await js(`settings.open();settings.page('general',true);settings.scroller.scrollTop=settings.scroller.scrollHeight;void 0`);
    await wait(`!document.querySelector('.general-awake').hidden && document.querySelector('.awake-switch').getAttribute('aria-checked')==='true'`);
    await shot('basalt-awake-on');
    await js(`document.querySelector('.awake-switch').click();void 0`);
    await wait(`document.querySelector('.awake-switch').getAttribute('aria-checked')==='false'`);
    await shot('basalt-awake-off');
    await js(`document.querySelector('.awake-switch').click();void 0`);
    await wait(`document.querySelector('.awake-switch').getAttribute('aria-checked')==='true'`);
    await js(`document.querySelector('.awake-lid-switch').click();void 0`);
    await wait(`document.querySelector('.awake-lid-switch').getAttribute('aria-checked')==='false'`);
    await shot('basalt-awake-lid-off');
    report.awakeScreens='Real original AwakeSettings switches with disposable profile; no live routines and system bus isolated';
    finish();return;
   }
   if (process.argv.includes('--notification-screens')) {
    await js(`Theme.set('basalt').then(()=>null)`);
    await js(`settings.open();settings.page('notifications',true);void 0`);
    await wait(`document.querySelector('.notify-switch').getAttribute('aria-checked')==='true'`);
    await shot('basalt-notification-on');
    await js(`document.querySelector('.notify-sound-switch').click();void 0`);
    await wait(`document.querySelector('.notify-sound-switch').getAttribute('aria-checked')==='false'`);
    await shot('basalt-notification-sound-off');
    await js(`document.querySelector('.notify-switch').click();void 0`);
    await wait(`document.querySelector('.notify-switch').getAttribute('aria-checked')==='false'`);
    await shot('basalt-notification-off');
    report.notificationScreens='Real original NotifySettings switches, disposable profile and renderer audio muted; desktop buses isolated';
    finish();return;
   }
   if (process.argv.includes('--agent-compaction-screens')) {
    const material='ordinary material about the current task '.repeat(1400);
    fs.writeFileSync(path.join(sandbox,'workspace','large.txt'),material);
    await js(`(async()=>{
     await Theme.set('basalt');window.Transparency?.set(false);
     settings.models=[{id:'loop-fixture',api:'loop-fixture',provider:'custom',name:'Loop mock',context:8000,efforts:['low','medium','high'],defaultEffort:'high',tools:true}];
     settings.model='loop-fixture';settings.connected=provider=>provider==='custom';
     const item=library.create({folder:null,text:'Read the file and finish the task',attachments:[]});
     library.update(item.id,{model:'loop-fixture',effort:'high',title:'Read the file and finish the task',named:true});
     const working={role:'assistant',content:'Reading the requested file',text:'Reading the requested file',model:'loop-fixture',steps:[{role:'assistant',content:'Reading the requested file',tool_calls:[{id:'loop-read',type:'function',function:{name:'read_file',arguments:JSON.stringify({path:'large.txt'})}}]},{role:'tool',tool_call_id:'loop-read',name:'read_file',content:JSON.stringify({path:${JSON.stringify(path.join(sandbox,'workspace','large.txt'))},text:${JSON.stringify(material)}})}]};
     await ChatStore.write('chats/'+item.id,{messages:[{role:'user',content:'Read the file and finish the task',text:'Read the file and finish the task',attachments:[]},working,{role:'compact',summary:'LOOP_SUMMARY: Read large.txt; preserve the completed read and continue the task.',resume:true,model:'loop-fixture',turns:2,room:800,count:2},{role:'assistant',content:'Completed resumed loop',text:'Completed resumed loop',model:'loop-fixture',steps:[{role:'assistant',content:'Completed resumed loop'}]}],tokens:40});
     await chat.open(item.id);syncAll();await library.flush();return null;
    })()`);
    await shot('basalt-agent-compaction-completed');
    report.agentCompactionScreens='Real original renderer of a stored compacted tool-turn fixture; native execution is verified separately';
    finish();return;
   }
   if (process.argv.includes('--password-screens')) {
   await js(`(async()=>{
    await Theme.set('basalt');
    settings.models=[{id:'visual-model',api:'visual-model',provider:'custom',name:'Visual model',context:128000,efforts:['low','medium','high'],defaultEffort:'high',tools:true}];
    settings.model='visual-model';settings.connected=provider=>provider==='custom';
    const item=library.create({folder:null,text:'Private creation fixture',attachments:[]});
    library.update(item.id,{model:'visual-model',effort:'high',title:'Private creation fixture',named:true});window.visualChat=item.id;
    await ChatStore.write('chats/'+item.id,{messages:[{role:'user',text:'Private creation fixture',content:'Private creation fixture',attachments:[]},{role:'assistant',content:'Native private reply fixture',text:'Native private reply fixture'}],tokens:3});
    await chat.open(item.id);syncAll();await library.flush();return null;
   })()`);
   await js(`lockCard.open(visualChat,chatList.rows.get(visualChat).row);void 0`);
   await shot('basalt-password-set');
   await js(`lockCard.field.input.value='Native-cipher-fixture-42';lockCard.submit();void 0`);
   await wait(`lockCard.step===2`);
   await shot('basalt-password-confirm');
   await js(`lockCard.close(true);void 0`);
   assert.equal(await js(`chat.protect(visualChat,'Native-cipher-fixture-42')`),true);
   await shot('basalt-password-locked');
   assert.equal(await js(`chat.unlock(visualChat,'Native-cipher-fixture-42')`),true);
   await js(`lockCard.open(visualChat,chatList.rows.get(visualChat).row);void 0`);
   await shot('basalt-password-guard');
   report.passwordScreens='Real original LockCard and Chat.protect/unlock, disposable profile, external requests blocked';
   finish();return;
  }
 report.settingsTabs = await js(`[...document.querySelectorAll('.settings-tab')].map(el => ({id:el.dataset.page,label:el.textContent.trim()}))`);
  if (process.argv.includes('--usage-screens')) {
   const fixture=JSON.parse(fs.readFileSync(path.join(root,'rust/visual/native/usage-smoke/public-usage-fixture.json'),'utf8'));
   await js(`(async()=>{await Theme.set('basalt');settings.hand.custom.address='http://127.0.0.1:9';await ChatStore.write('usage',${JSON.stringify(fixture)});await Usage.load();settings.open();settings.page('usage',true);return null;})()`);
   await wait(`document.querySelector('#settings-usage .usage-provider')!==null`);
   await shot('basalt-settings-usage');
   const titles=[await js(`document.querySelector('#settings-usage .usage-range-title').textContent`)];
   await js(`document.querySelector('#settings-usage [data-step="1"]').click();void 0`);
   await shot('basalt-settings-usage-current-month');
   titles.push(await js(`document.querySelector('#settings-usage .usage-range-title').textContent`));
   await js(`document.querySelector('#settings-usage [data-step="1"]').click();void 0`);
   await shot('basalt-settings-usage-previous-month');
   titles.push(await js(`document.querySelector('#settings-usage .usage-range-title').textContent`));
   assert.equal(new Set(titles).size,3);
   report.usageScreens={fixture:'Native public original-format ledger, actual original UsageSettings renderer and month buttons',titles};
   finish();return;
  }
  if (process.argv.includes('--usage-account-screens')) {
   const accounts=JSON.parse(fs.readFileSync(path.join(root,'rust/fixtures/accounts.json'),'utf8'));
   await js(`(()=>{const values=${JSON.stringify(accounts)};UsageSettings.prototype.refresh=function(){this.accounts=values;this.balance=values.deepseek;this.credits=values.openrouter;this.limits={state:'ready',data:values.chatgpt};this.render(false);};settings.account.connected=true;settings.connected=provider=>Object.hasOwn(values,provider);settings.open();settings.page('usage',true);return null;})()`);
   await wait(`document.querySelector('#settings-usage .usage-provider')!==null`);
   await shot('basalt-usage-accounts-top');
   for (const provider of ['openai','anthropic','deepseek','openrouter','opencode-go','copilot','antigravity']) {
    await js(`document.querySelector('#settings-usage [data-provider="${provider}"]').scrollIntoView({block:'center'});void 0`);
    await shot('basalt-usage-accounts-'+provider);
   }
   report.accountScreens='Actual original UsageSettings rendering of public accounts.json result shapes; refresh adapter supplies fixture results and never calls vendor accounts.';
   finish();return;
  }
  for (const theme of process.argv.some(arg=>['--notes-screens','--notes-rich-screens','--export-screens'].includes(arg)) ? [] : ['basalt', 'dark', 'light']) {
  await js(`Theme.set(${JSON.stringify(theme)}).then(() => null)`);
  await shot(`${theme}-empty`);
  await js(`settings.open(); void 0`);
  for (const tab of report.settingsTabs) {
   await js(`settings.page(${JSON.stringify(tab.id)}, true); void 0`);
   await settle();
   if (theme === 'basalt') report.settings[tab.id] = await schema(`#settings-${tab.id}`);
   await shot(`${theme}-settings-${tab.id}`);
   const height = await js(`({height:settings.scroller.clientHeight,scroll:settings.scroller.scrollHeight})`);
   if (height.scroll > height.height + 4) {
    await js(`settings.scroller.scrollTop = settings.scroller.scrollHeight; void 0`);
    await shot(`${theme}-settings-${tab.id}-bottom`);
   }
  }
  await js(`settings.dialog.close(); void 0`);
 }
 await js(`Theme.set('basalt').then(() => null)`);
 await js(`settings.open(); settings.page('providers', true); void 0`);
 const providers = await js(`[...document.querySelectorAll('.provider-cell[data-open]')].map(el => ({id:el.dataset.open,label:el.innerText}))`);
 report.providers = {};
   for (const provider of process.argv.some(arg=>['--notes-screens','--notes-rich-screens','--export-screens'].includes(arg)) ? [] : providers) {
  await js(`settings.service(${JSON.stringify(provider.id)}, true); settings.scroller.scrollTop = 0; void 0`);
  await shot(`basalt-provider-${provider.id}`);
  report.providers[provider.id] = await schema('#settings-providers');
  const height = await js(`({height:settings.scroller.clientHeight,scroll:settings.scroller.scrollHeight})`);
  if (height.scroll > height.height + 4) {
   await js(`settings.scroller.scrollTop = settings.scroller.scrollHeight; void 0`);
   await shot(`basalt-provider-${provider.id}-bottom`);
  }
  await js(`settings.service('', true); void 0`);
 }
 await js(`settings.dialog.close(); void 0`);
 await js(`(async () => {
  settings.models = [{id:'visual-model',api:'visual-model',provider:'custom',name:'Visual model',context:128000,efforts:['low','medium','high'],defaultEffort:'high',tools:true,vision:true}];
  settings.model='visual-model';settings.shown='';settings.connected=provider=>provider==='custom';
  settings.hand.custom.address='http://127.0.0.1:1';
  const item=library.create({folder:null,text:'Planning a native workspace',attachments:[]});
  library.update(item.id,{model:'visual-model',effort:'high',title:'Planning a native workspace',named:true});
  window.visualChat=item.id;
  await ChatStore.write('chats/'+item.id,{messages:[{role:'user',text:'Help me plan a native workspace.',content:'Help me plan a native workspace.',attachments:[]},{role:'assistant',content:'## A focused workspace\\n\\nKeep your conversations, notes, and tools close at hand.\\n\\n- Review the project\\n- Choose the next task\\n- Check the result\\n\\n~~~rust\\nfn main() { println!("Hello, Scoria!"); }\\n~~~',text:'A focused workspace'}],tokens:174});
  await chat.open(item.id);syncAll();await library.flush();return null;
 })()`);
   if (process.argv.includes('--export-screens')) {
    const messages=[{role:'user',text:'EXPORT_USER_SENTINEL: Preserve <tags> & names.',content:'EXPORT_USER_SENTINEL: Preserve <tags> & names.',attachments:[]},{role:'assistant',content:'EXPORT_ASSISTANT_SENTINEL: Final answer.',steps:[{role:'assistant',content:'Reading selected file',tool_calls:[{id:'export-read',function:{name:'read_file',arguments:'{}'}}]},{role:'tool',content:'PRIVATE_RAW_TOOL_NOT_EXPORTED',name:'read_file',tool_call_id:'export-read'},{role:'assistant',content:'EXPORT_ASSISTANT_SENTINEL: Final answer.'}]},{role:'compact',summary:'PRIVATE_SUMMARY_NOT_EXPORTED',resume:true,count:2},{role:'assistant',content:'Continued after summary.'}];
    await js(`(async()=>{await Theme.set('basalt');await chat.open(visualChat);chat.clearListContent(chat.active.list);chat.active.messages=${JSON.stringify(messages)};chat.restore(chat.active);return null;})()`);
    assert.equal(await js(`chat.active.list.textContent.includes('A focused workspace')`),false,'Previous conversation DOM was disposed');
    assert(await js(`chat.active.list.textContent.includes('EXPORT_ASSISTANT_SENTINEL')`),'Export fixture is actually rendered');
    await shot('basalt-message-export-controls');
    const exported=await js(`({md:chat.transcriptOf(chat.active.messages,'Planning a native workspace'),message:chat.transcriptOf([chat.active.messages[1]])})`);
    fs.writeFileSync(path.join(output,'original-chat.md'),exported.md);
    fs.writeFileSync(path.join(output,'original-message.md'),exported.message);
    const html=await js(`chat.transcriptHtml(${JSON.stringify(exported.md)})`);
    fs.writeFileSync(path.join(output,'original-chat.html'),html);
    const printer=new BrowserWindow({show:false,webPreferences:{sandbox:true,contextIsolation:true,nodeIntegration:false}});
    try {await printer.loadURL('data:text/html;charset=utf-8,'+encodeURIComponent(html));fs.writeFileSync(path.join(output,'original-chat.pdf'),await printer.webContents.printToPDF({printBackground:true}));}finally{printer.destroy();}
    await js(`(()=>{const row=chatList.rows.get(visualChat).row;return chatList.menu.open(visualChat,row,row.querySelector('[data-action="more"]'))})()`);
    await shot('basalt-chat-export-menu');
    report.exportScreens='Actual original renderer, transcriptOf/transcriptHtml output, original PDF print options, isolated sandbox profile; native save-picker evidence is captured separately.';
    finish();return;
   }
   if (process.argv.includes('--notes-rich-screens')) {
   const richHtml='<h1>Native rich note</h1><p>Review <b>bold</b>, <i>italic</i>, <u>underlined</u> and <mark data-tone="pink">coloured words</mark>.</p><h2>Approved checklist</h2><ul class="notepad-checks"><li>Keep <b>exact names</b></li><li data-done="true">Already reviewed</li></ul><pre>let exact = "🦀";</pre><blockquote><p>Quoted context stays.</p></blockquote>';
   const richText='Native rich note\nReview bold, italic, underlined and coloured words.\nApproved checklist\n[ ] Keep exact names\n[x] Already reviewed\nlet exact = "🦀";\nQuoted context stays.';
   await js(`Theme.set('basalt').then(()=>null)`);
   await js(`(()=>{chat.active.pad.items=[{id:'n1',html:${JSON.stringify(richHtml)},text:${JSON.stringify(richText)},at:1797379200000,by:'user'}];chat.active.pad.next=2;notepad.layout='grid';notepad.open();return null;})()`);
   await shot('basalt-notes-rich-gallery');
   await js(`notepad.openNote('n1');void 0`);await shot('basalt-notes-rich-page');
   await js(`notepad.page.querySelector('.notepad-checks li').click();void 0`);await shot('basalt-notes-rich-ticked');
   report.notesRichScreens='Actual original Notes renderer and checklist event, stored rich-note fixture, disposable profile';finish();return;
  }
  if (process.argv.includes('--notes-screens')) {
   await js(`Theme.set('basalt').then(()=>null)`);
   await js(`notepad.open();void 0`);await shot('basalt-notes-empty');
   await js(`notepad.close();void 0`);await settle();
   await js(`(async()=>{
    chat.active.pad.items=[{id:'n1',text:'Pinned followup\\nKeep the approved scope',pinned:true,at:1797379200000,by:'user'},{id:'n2',text:'Older completed\\nAlready reviewed',done:true,at:1797379201000,by:'user'},{id:'n3',text:'Latest draft\\nCompare the native screens',at:1797379202000,by:'user'}];
    chat.active.pad.next=4;notepad.layout='grid';notepad.open();return null;
   })()`);await shot('basalt-notes-gallery');
   await js(`notepad.root.querySelector('[data-layout="list"]').click();void 0`);await shot('basalt-notes-list');
   report.notesScreens='Actual original Notes panel, stored transcript fixture; isolated profile';finish();return;
  }
  for (const theme of ['basalt','dark','light']) {
  await js(`Theme.set(${JSON.stringify(theme)}).then(() => null)`);
  await shot(`${theme}-conversation`);
 }
 await js(`Theme.set('basalt').then(() => null)`);
 report.screens.conversation = await schema('.app');
 const extras = [
  ['model-picker', `modelStage.open(); void 0`, `modelStage.close(); void 0`],
  ['notes', `notepad.open(); void 0`, `notepad.close(); void 0`],
  ['search', `spotlight.show(); void 0`, `spotlight.close(); void 0`],
  ['skills', `spotlight.showSkills(); void 0`, `spotlight.close(); void 0`],
  ['effort', `effortSlider.open(); void 0`, `effortSlider.close(); void 0`],
  ['economy', `economyArc.open(); void 0`, `economyArc.close(); void 0`],
  ['routine', `routineMaker.open({anchor:document.querySelector('[data-action="new-routine"]') || document.querySelector('.sidebar-new-chat')}); void 0`, `routineMaker.close({instant:true}); void 0`],
  ['calendar', `calendarPage.open(); void 0`, `calendarPage.close(); void 0`],
 ];
 for (const [name, open, close] of extras) {
  try { await js(open); await shot(`basalt-${name}`); report.screens[name] = await schema('body'); }
  catch (error) { report.screens[name] = {captureError:String(error)}; }
  finally { await js(close).catch(() => {}); await settle(); }
 }
 await js(`settings.dialog.close(); void 0`);
 await js(`(()=>{const row=chatList.rows.get(visualChat).row;return chatList.menu.open(visualChat,row,row.querySelector('[data-action="more"]'))})()`).then(() => shot('basalt-chat-menu')).catch(error => { report.screens['chat-menu'] = {captureError:String(error)}; });
 await js(`chatList.menu.close(true); void 0`);
 await js(`(async () => {
  const item=library.create({folder:null,text:'A second conversation',attachments:[]});
  library.update(item.id,{model:'visual-model',effort:'high',title:'A second conversation',named:true});
  await ChatStore.write('chats/'+item.id,{messages:[{role:'user',text:'Keep two conversations in view.',content:'Keep two conversations in view.',attachments:[]},{role:'assistant',content:'Both conversations stay independent.',text:'Both conversations stay independent.'}],tokens:42});
  await splitView.open(item.id); syncAll(); return null;
 })()`);
 await shot('basalt-split');
 report.screens.split = await schema('.app');
 await js(`splitView.close({animate:false}); chat.newTemporary(); syncAll(); void 0`);
 await shot('basalt-temporary');
 report.screens.temporary = await schema('.app');
 await js(`Promise.resolve(library.flush()).then(() => null)`);
 fs.writeFileSync(path.join(output, 'settings-schema.json'), JSON.stringify({tabs:report.settingsTabs,settings:report.settings,providers:report.providers},null,2)+'\n');
 assert.deepEqual(report.errors, [], 'No renderer errors during baseline capture');
 assert.equal(Object.values(report.screens).filter(screen => screen?.captureError).length, 0, 'All requested auxiliary screens captured');
 finish();
}).catch(finish);
