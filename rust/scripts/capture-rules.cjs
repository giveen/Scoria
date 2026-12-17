'use strict';
module.exports=async({js,wait,shot,schema,report,fixture,win})=>{
 const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto'),root=path.resolve(__dirname,'../..');
 report.rulesSourceHashes=Object.fromEntries(['src/settings/rules.js','src/settings/settings-rules.js','src/styles/settings-rules.css','src/i18n/i18n.js','rust/visual/fixtures/rules-editor.json'].map(file=>[file,crypto.createHash('sha256').update(fs.readFileSync(path.join(root,file))).digest('hex')]));
 const capture=async name=>{await shot('basalt-rules-'+name);report.screens[name]=await schema('#settings-rules');};
 await js(`(async()=>{await Theme.set('basalt');settings.freshen=()=>{};settings.catalog={custom:[{id:'custom:rules-fixture',api:'rules-fixture',provider:'custom',name:'Owned rules model',context:128000,tools:true,efforts:['none','medium','high'],defaultEffort:'high'}]};settings.hand.custom.address='http://127.0.0.1:1';settings.collect();settings.connected=()=>true;settings.model='custom:rules-fixture';await Rules.ready;await Rules.save(${JSON.stringify(fixture.rules)});settings.open();settings.page('rules',true);window.rulesVisual=RulesSettings.current;rulesVisual.wall({enter:false});settings.scroller.scrollTop=0;return null})()`);
 await wait(`!!document.querySelector('.rules-grid')`);await capture('wall');
 await js(`rulesVisual.pickModel(rulesVisual.root.querySelector('[data-action="model"]'));void 0`);await shot('basalt-rules-menu-model');await js(`rulesVisual.menu.hidePopover();void 0`);
 await js(`settings.scroller.scrollTop=settings.scroller.scrollHeight;void 0`);await capture('wall-bottom');
 await js(`rulesVisual.edit(${JSON.stringify(fixture.editor)});settings.scroller.scrollTop=0;void 0`);await capture('editor');
 report.rulesTypography=await js(`(()=>{const out={};for(const selector of ['.rules-name','.rules-tok.is-code','input.rules-tok.is-value','.rules-line','.rules-ask','.rules-revise-input','.rules-tile-name']){const el=document.querySelector(selector);if(!el)continue;const s=getComputedStyle(el);out[selector]={font:s.font,fontSize:s.fontSize,lineHeight:s.lineHeight,fontWeight:s.fontWeight,fontFamily:s.fontFamily,padding:s.padding,height:s.height};}return out})()`);
 win.webContents.debugger.attach('1.3');
 try{
  await win.webContents.debugger.sendCommand('DOM.enable');await win.webContents.debugger.sendCommand('CSS.enable');
  const doc=await win.webContents.debugger.sendCommand('DOM.getDocument');report.rulesFonts={};
  for(const selector of ['.rules-name','.rules-tok.is-code','input.rules-tok.is-value','.rules-line']){
   const node=await win.webContents.debugger.sendCommand('DOM.querySelector',{nodeId:doc.root.nodeId,selector});
   if(node.nodeId)report.rulesFonts[selector]=await win.webContents.debugger.sendCommand('CSS.getPlatformFontsForNode',{nodeId:node.nodeId});
  }
 }finally{win.webContents.debugger.detach();}
 for(const part of ['when','steps','field','op']){
  await js(`(()=>{const button=rulesVisual.root.querySelector('button[data-part="${part}"]');if(!button)throw Error('Missing Rules ${part} token');rulesVisual.pickToken(button)})()`);await shot('basalt-rules-menu-'+part);
  if(part==='when')report.rulesMenuStyles=await js(`(()=>{const out={};for(const selector of ['.rules-menu','.rules-menu-list','.rules-menu .lang-option','.rules-menu .rules-seg','.rules-menu .lang-name']){const el=document.querySelector(selector);if(!el)continue;const s=getComputedStyle(el),r=el.getBoundingClientRect();out[selector]={backgroundColor:s.backgroundColor,boxShadow:s.boxShadow,backdropFilter:s.backdropFilter,border:s.border,borderRadius:s.borderRadius,padding:s.padding,font:s.font,fontWeight:s.fontWeight,lineHeight:s.lineHeight,rect:{x:r.x,y:r.y,width:r.width,height:r.height},offsetTop:el.offsetTop};}return out})()`);
  await js(`rulesVisual.menu.hidePopover();void 0`);
 }
 await js(`rulesVisual.pickStep(rulesVisual.root.querySelector('.rules-add'));settings.scroller.scrollTop=settings.scroller.scrollHeight;void 0`);await capture('library');
 await js(`rulesVisual.switchLibrary(rulesVisual.root.querySelector('.rules-lib'),'if');void 0`);await capture('library-conditions');
 await js(`rulesVisual.closeLibrary();rulesVisual.edit(${JSON.stringify(fixture.handlers)});settings.scroller.scrollTop=0;void 0`);await capture('handlers');
 await js(`settings.scroller.scrollTop=settings.scroller.scrollHeight;void 0`);await capture('handlers-bottom');
 await js(`settings.scroller.scrollTop=0;rulesVisual.pickToken(rulesVisual.root.querySelector('button[data-part="shell"]'));void 0`);await shot('basalt-rules-menu-shell');
 await js(`rulesVisual.menu.hidePopover();rulesVisual.edit(${JSON.stringify(fixture.rules.at(-1))},{draft:true,pasted:'claude'});settings.scroller.scrollTop=0;void 0`);await capture('invalid-import');
 await js(`rulesVisual.projectOf=()=>'/owned/Example';rulesVisual.scope='project';rulesVisual.projectData={cwd:'/owned/Example',trusted:false,rules:${JSON.stringify(fixture.rules)}};rulesVisual.wall({enter:false});settings.scroller.scrollTop=0;void 0`);await capture('project-held');
 report.rulesScreens='Actual Source RulesSettings wall/editor/pickers/library and CSS. Rules files use the disposable home; catalogue/status values are inert owned fixtures, external requests are blocked, and no hook actions or authoring calls are executed.';
};
