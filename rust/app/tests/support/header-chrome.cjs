// Executes the original IconButton and subclasses. No application, accounts or effects.
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const root = path.resolve(__dirname, '../../../..');
const files = {
  search:'src/ui/search-button.js', add:'src/ui/add-button.js', temporary:'src/ui/temp-button.js',
  sidebar:'src/ui/sidebar-toggle.js', browser:'src/ui/browser-toggle.js', close:'src/ui/close-button.js',
  settings:'src/settings/settings-button.js', usage:'src/ui/usage-button.js',
};
const classes = {}, captured = {};
let reduced = false;
class Node {
  constructor() { this.attrs = {}; this.style = {}; this.disabled = false; }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  addEventListener() {}
}
class Element extends Node {
  constructor() { super(); this.isConnected = false; }
  attachShadow() {
    const nodes = {};
    this.shadowRoot = {innerHTML:'', querySelector:key => nodes[key] ||= new Node()};
    return this.shadowRoot;
  }
  hasAttribute(k) { return Object.hasOwn(this.attrs, k); }
  getAttribute(k) { return this.attrs[k] ?? null; }
}
const context = { HTMLElement:Element, performance:{now:()=>0}, requestAnimationFrame:()=>1,
  cancelAnimationFrame:()=>{}, I18n:{t:s=>s}, customElements:{get:k=>classes[k], define:(k,v)=>classes[k]=v} };
context.window = Object.assign(context, {addEventListener(){},removeEventListener(){},matchMedia:()=>({matches:reduced})});
vm.createContext(context);
vm.runInContext(fs.readFileSync(path.join(root,'src/ui/icon-button.js'),'utf8'),context);
for (const [id, file] of Object.entries(files)) {
  vm.runInContext(fs.readFileSync(path.join(root,file),'utf8'),context);
  const name = {temporary:'temp-button', sidebar:'sidebar-toggle', browser:'browser-toggle'}[id] || `${id}-button`;
  const instance = new classes[name]();
  captured[id] = instance.shadowRoot.innerHTML.match(/<svg[\s\S]*?<\/svg>/)[0];
}
const input = process.argv.includes('--templates') ? {templates:true} : JSON.parse(fs.readFileSync(0,'utf8') || '{}');
if(input.workspace) {
  vm.runInContext(fs.readFileSync(path.join(root,'src/ui/workspace-mode.js'),'utf8'),context);
  const obj=Object.create(context.WorkspaceMode.prototype);
  Object.assign(obj,{x:[0,0],w:[30,0],magnet:[0,0],press:[0,0],bar:{style:{}},mode:'chat',lastTime:0,hoverMode:'',pressed:false,tabs:{chat:{offsetLeft:0,offsetWidth:30},ghost:{offsetLeft:46,offsetWidth:44}}});
  let now=0;
  process.stdout.write(JSON.stringify(input.steps.map(step=>{
    reduced=!!step.reduced;obj.mode=step.active?'ghost':'chat';obj.hoverMode=step.hover===undefined?'':step.hover?'ghost':'chat';obj.pressed=!!step.down;
    now+=step.dt*1000;
    if(reduced){obj.wake();obj.lastTime=now;}else obj.tick(now);
    return JSON.parse(JSON.stringify({x:obj.x,width:obj.w,magnet:obj.magnet,press:obj.press,style:obj.bar.style}));
  })));
}else if (input.templates) {
  // The split glyph is supplied by the unchanged shared Source glyph table.
  vm.runInContext(fs.readFileSync(path.join(root,'src/core/glyphs.js'),'utf8'),context);
  captured.split = context.Glyphs.split;
  process.stdout.write(JSON.stringify(captured));
} else {
  const result = input.cases.map(test => {
    const id = test.icon;
    const name = {temporary:'temp-button', sidebar:'sidebar-toggle', browser:'browser-toggle'}[id] || `${id}-button`;
    const instance = new classes[name]();
    if(test.active) instance.setAttribute(id==='sidebar'?'collapsed':id==='browser'?'open':'active','');
    instance.snap();
    let now = 0;
    return test.steps.map(step => {
      reduced = !!step.reduced;
      instance.hover = !!step.hover; instance.down = !!step.down; instance.button.disabled = !!step.disabled;
      if(step.active !== undefined) {
        const key = id==='sidebar'?'collapsed':id==='browser'?'open':'active';
        if(step.active) instance.setAttribute(key,''); else delete instance.attrs[key];
      }
      now += step.dt*1000; instance.tick(now);
      return JSON.parse(JSON.stringify({s:instance.s, glyph:instance.glyph.attrs, opacity:instance.glyph.style.opacity}));
    });
  });
  process.stdout.write(JSON.stringify(result));
}
