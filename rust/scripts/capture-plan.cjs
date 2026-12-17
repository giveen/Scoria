'use strict';
module.exports=async({js,wait,shot,report,fixture,win})=>{
 const click=async selector=>{const point=await js(`(()=>{const r=document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()`);win.webContents.sendInputEvent({type:'mouseDown',button:'left',clickCount:1,...point});win.webContents.sendInputEvent({type:'mouseUp',button:'left',clickCount:1,...point});};
 await js(`(async()=>{await Theme.set('basalt');window.planFixture=${JSON.stringify(fixture)};const item=library.create({folder:null,text:planFixture.prompt,attachments:[]});library.update(item.id,{title:'Owned plan',named:true});await ChatStore.write('chats/'+item.id,{version:1,messages:[{role:'user',text:planFixture.prompt,content:planFixture.prompt},{role:'assistant',text:planFixture.reply,content:planFixture.reply,plan:planFixture.plan}],tokens:12});await chat.open(item.id);syncAll();window.setOwnedPlan=next=>{chat.active.messages.at(-1).plan=next;planIsland.sync();};return null})()`);
 await wait(`!!document.querySelector('.plan-island:not([hidden])')`);await shot('basalt-plan-active');
 await click('.plan-cap');await wait(`planIsland.state==='open'`);await shot('basalt-plan-panel');
 await js(`planIsland.unfold(document.querySelector('.plan-step.is-long'));void 0`);await shot('basalt-plan-proof');
 await js(`planIsland.close({instant:true});setOwnedPlan({...planFixture.plan,wait:'Please choose the next owned check.'});void 0`);await shot('basalt-plan-waiting');
 await js(`planIsland.open();void 0`);await shot('basalt-plan-waiting-panel');
 await js(`planIsland.close({instant:true});setOwnedPlan({...planFixture.plan,steps:planFixture.plan.steps.map(step=>step.state==='open'?{...step,state:'done',proof:'Read the result and checked the expected value.',by:'check',saw:[{k:'check',command:'owned check'}]}:step)});void 0`);await shot('basalt-plan-finished');
 await js(`planIsland.open();void 0`);await shot('basalt-plan-finished-panel');
 report.planStyles=await js(`(()=>{const out={};for(const selector of ['.plan-island','.plan-sheet','.plan-head','.plan-step','.plan-step-name','.plan-step-proof','.plan-step-seen']){const el=document.querySelector(selector);if(!el)continue;const s=getComputedStyle(el),r=el.getBoundingClientRect();out[selector]={font:s.font,color:s.color,padding:s.padding,rect:{x:r.x,y:r.y,width:r.width,height:r.height}};}return out})()`);
 report.planScreens='Actual Source PlanIsland sync/open/close/unfold with the same owned saved plan fixture. No model requests, proof IO or effects execute.';
};
