'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=path.resolve(process.argv[2]),cases=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
(async()=>{const output=[];for(const c of cases){const seen=[];const context={module:{exports:{}},exports:{},require,console,Buffer,URL,AbortSignal,TextDecoder,fetch:async(url,init={})=>{const at=new URL(url).pathname;const body=init.body?JSON.parse(init.body):null;seen.push({path:at,body});const key=body?.model?at+'#'+body.model:at;const response=c.routes?.[key]||c.routes?.[at]||{status:404,body:{error:{message:'owned missing endpoint'}}};return {ok:response.status>=200&&response.status<300,status:response.status,json:async()=>response.body};}};const source=fs.readFileSync(path.join(root,'desktop/local.js'),'utf8')+'\nmodule.exports.nativeHelpers={chosen,windowOf,described,serverProblem,refusedTools,refusedPictures,refusedThinking,refusedQuiet};';vm.runInNewContext(source,context);const api=context.module.exports;
 if(c.kind==='place'){const where=api.place({provider:c.provider,key:c.provider==='custom'?c.key:c.address,address:c.address});output.push({id:where.id,bases:where.bases,root:where.root,token:where.token});}
 else if(c.kind==='chosen')output.push(api.nativeHelpers.chosen(c.values,c.standard));
 else if(c.kind==='window')output.push(api.nativeHelpers.windowOf(c.model));
 else if(c.kind==='describe'){for(const [name,on] of Object.entries(c.refused||{}))if(on)api.nativeHelpers['refused'+name[0].toUpperCase()+name.slice(1)].add('owned '+c.model.id);output.push(api.nativeHelpers.described(c.provider,'owned',c.model));}
 else if(c.kind==='problem'){const error=api.nativeHelpers.serverProblem(c.body,c.status);output.push({status:error.status,code:error.code,message:error.message});}
 else{try{const models=await api.models({provider:c.provider,key:c.provider==='custom'?c.key:'http://owned',address:'http://owned/service'});output.push({models});}catch(error){output.push({error:{status:error.status,code:error.code,message:error.message}});}}
 }process.stdout.write(JSON.stringify(output));})().catch(error=>{console.error(error);process.exitCode=1});
