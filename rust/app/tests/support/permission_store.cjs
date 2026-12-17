'use strict';
// Invoke the unchanged original Library methods on inert in-memory store adapters.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm'),{webcrypto}=require('node:crypto');
const root=process.argv[2],input=JSON.parse(fs.readFileSync(0,'utf8'));
const context=vm.createContext({window:{openghost:{platform:'linux'}},crypto:webcrypto,TextEncoder,TextDecoder,btoa,atob});
vm.runInContext(fs.readFileSync(path.join(root,'src/chat/chat-lock.js'),'utf8'),context);
context.ChatLock=context.window.ChatLock;
vm.runInContext(fs.readFileSync(path.join(root,'src/ui/library.js'),'utf8'),context);
(async()=>{
 const key=await webcrypto.subtle.importKey('raw',Buffer.from(input.key,'base64'),'AES-GCM',false,['encrypt','decrypt']);
 const result=[];
 for(const c of input.cases){
  const files=new Map();if(c.before!==null)files.set('permissions/owner',structuredClone(c.before));
  const store={read:async id=>structuredClone(files.get(id)??null),write:async(id,value)=>{if(c.failure)throw Error('Owned write failure');files.set(id,structuredClone(value));},remove:async id=>{files.delete(id);}};
  const lib=Object.create(context.window.Library.prototype);Object.assign(lib,{store,chats:c.gone?[]:[{id:'owner',...(c.protected?{lock:{salt:'fixture'}}:{})}],keys:new Map(c.protected&&!c.locked?[['owner',key]]:[]),writes:new Map()});
  let value,error=false;
  try{
   if(c.operation==='read')value=await lib.permissions('owner');
   else if(c.operation==='reset')value=await lib.resetPermissions('owner');
   else {const signal=new AbortController();if(c.cancelled)signal.abort();value=await lib.allowPermission('owner',c.rule,signal.signal);}
  }catch{error=true;}
  let after=files.get('permissions/owner')??null;
  if(after?.sealed)after={version:after.version,body:await context.ChatLock.open(key,after.sealed)};
  result.push({value:value??null,error,after});
 }
 const nativeOpened=await context.ChatLock.open(key,input.native.sealed);
 const originalSealed={version:1,sealed:await context.ChatLock.seal(key,{rules:['ORIGINAL_WEBCRYPTO_GRANT']})};
 console.log(JSON.stringify({cases:result,nativeOpened,originalSealed}));
})().catch(error=>{console.error(error);process.exitCode=1;});
