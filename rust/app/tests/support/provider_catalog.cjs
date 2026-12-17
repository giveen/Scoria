'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=path.resolve(process.argv[2]),cases=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
const router={module:{exports:{}},exports:{},require,console};
vm.runInNewContext(fs.readFileSync(path.join(root,'desktop/openrouter.js'),'utf8').replace('module.exports = {','module.exports = { described,'),router);
(async()=>{const output=[];for(const c of cases){if(c.provider==='openrouter'){output.push(router.module.exports.described(c.body.data));continue;}const ctx={window:{},I18n:{t:key=>key,has:()=>false},fetch:async()=>({ok:true,json:async()=>c.body})};vm.runInNewContext(fs.readFileSync(path.join(root,'src/settings/deepseek.js'),'utf8'),ctx);output.push(await ctx.window.DeepSeek.listModels('owned-fixture'));}process.stdout.write(JSON.stringify(output));})().catch(error=>{console.error(error);process.exitCode=1;});
