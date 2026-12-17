#!/usr/bin/env node
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=path.resolve(__dirname,'../..'),context={window:{}};vm.createContext(context);
vm.runInContext(fs.readFileSync(path.join(root,'src/settings/rules.js'),'utf8'),context);
const r=context.window.Rules;
fs.writeFileSync(path.join(root,'rust/assets/rules-schema.json'),JSON.stringify({events:r.EVENTS,foreign:r.FOREIGN_EVENTS,can:r.CAN,ops:Object.keys(r.OPS)},null,2)+'\n');
