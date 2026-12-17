'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const context={window:{}};vm.createContext(context);vm.runInContext(fs.readFileSync(path.join(process.argv[2],'src/chat/chat-helpers.js'),'utf8'),context);
const cases=JSON.parse(fs.readFileSync(0,'utf8'));process.stdout.write(JSON.stringify(cases.map(test=>context.window._ChatHelpers.sharedKinds(test.name,test.args).server)));
