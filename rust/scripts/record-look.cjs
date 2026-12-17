#!/usr/bin/env node
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=path.resolve(__dirname,'../..');
const context={window:{addEventListener(){}},document:{documentElement:{dataset:{theme:'dark'},style:{removeProperty(){},setProperty(){}}}},localStorage:{getItem(){return null}}};
vm.createContext(context);
const source=fs.readFileSync(path.join(root,'src/core/look.js'),'utf8').replace('window.Look = {','window.LookData = { bubbles:BUBBLES, grounds:GROUNDS, moved:MOVED, suits:SUITS }; window.Look = {');
vm.runInContext(source,context);
fs.writeFileSync(path.join(root,'rust/assets/look.json'),JSON.stringify(context.window.LookData,null,2)+'\n');
