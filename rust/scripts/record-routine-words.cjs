'use strict';
const fs=require('node:fs'),path=require('node:path');const rule=require(path.join(process.argv[2],'src/settings/routine-rule.js'));const cases=JSON.parse(fs.readFileSync(0,'utf8'));
console.log(JSON.stringify(cases.map(input=>{const t=(key,params={})=>Object.entries(params).reduce((text,[name,value])=>text.replaceAll('{'+name+'}',String(value)),input.dictionary[key]||key);const original=Date.now;Date.now=()=>input.now;try{const words=rule.say(input.rule,t,input.locale);return words.charAt(0).toLocaleUpperCase(input.locale)+words.slice(1)}finally{Date.now=original}})));
