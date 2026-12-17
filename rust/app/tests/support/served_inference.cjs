'use strict';
// The actual source module; only its public pure builders run in this fixture.
const fs=require('node:fs'),path=require('node:path');
const original=require(path.join(process.argv[2],'desktop/local.js'));
const input=JSON.parse(fs.readFileSync(0,'utf8'));
console.log(JSON.stringify(input.map(c=>({
 convert:original.convert(c.request.messages,{vision:c.request.vision===true}),
 body:original.build(c.request,{tools:c.asked.tools,effort:c.effort}),
 ollama:original.ollamaBody(c.request,c.asked),
}))));
