'use strict';
// Runs the unchanged Source pointer method against inert DOM geometry. No effects.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],context={window:{matchMedia:()=>({matches:true})},I18n:{t:key=>key},console,URL};
vm.createContext(context);vm.runInContext(fs.readFileSync(path.join(root,'src/settings/rules.js'),'utf8'),context);context.Rules=context.window.Rules;
vm.runInContext(fs.readFileSync(path.join(root,'src/settings/settings-rules.js'),'utf8'),context);
const cases=JSON.parse(fs.readFileSync(0,'utf8'));
const values=cases.map(test=>{
 const handlers=new Map();context.window.addEventListener=(name,fn)=>handlers.set(name,fn);context.window.removeEventListener=name=>handlers.delete(name);
 const flags=()=>{const values=new Set();return {add:name=>values.add(name),remove:name=>values.delete(name),contains:name=>values.has(name)};};
 let top=0;const blocks=test.heights.map((height,index)=>{const box={top,height,left:0,width:544};top+=height+14;return {dataset:{kind:'cond',index:String(index)},style:{},classList:flags(),getBoundingClientRect:()=>box};});
 const rule={if:test.heights.map((_,index)=>index)},block=blocks[test.from],rootNode={classList:flags(),querySelectorAll:()=>blocks,querySelector:()=>block};
 const self={root:rootNode,editing:{rule},redraw:()=>{}};const y0=block.getBoundingClientRect().top+block.getBoundingClientRect().height/2;
 context.window.RulesSettings.prototype.onPointerDown.call(self,{button:0,clientY:y0,target:{closest:selector=>selector==='input, textarea, button'?(test.excluded?{}:null):block}});
 const lifted=[];for(const move of test.moves){handlers.get('pointermove')?.({clientY:y0+move.dy,clientX:move.dx||0});lifted.push(rootNode.classList.contains('is-dragging'));}
 handlers.get('pointerup')?.();return {order:rule.if,lifted,listeners:handlers.size};
});process.stdout.write(JSON.stringify(values));
