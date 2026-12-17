'use strict';
// Public compatibility vector generated with the exact original ChatLock primitives.
const fs=require('node:fs'),path=require('node:path'),{webcrypto}=require('node:crypto');
(async()=>{
 const password='Cafe\u0301 火山 🦆',salt=Uint8Array.from({length:16},(_,i)=>i),iv=Uint8Array.from({length:12},(_,i)=>i+24),iterations=600000;
 const value={title:'A private chat 火山 🦆',messages:[{role:'user',text:'Keep café private'}],tokens:42};
 const base=await webcrypto.subtle.importKey('raw',new TextEncoder().encode(password.normalize('NFC')),'PBKDF2',false,['deriveKey']);
 const key=await webcrypto.subtle.deriveKey({name:'PBKDF2',salt,iterations,hash:'SHA-256'},base,{name:'AES-GCM',length:256},false,['encrypt','decrypt']);
 const data=await webcrypto.subtle.encrypt({name:'AES-GCM',iv},key,new TextEncoder().encode(JSON.stringify(value)));
 const fixture={password:password.normalize('NFC'),salt:Buffer.from(salt).toString('base64'),sealed:{iv:Buffer.from(iv).toString('base64'),data:Buffer.from(data).toString('base64')},value};
 fs.writeFileSync(path.join(__dirname,'../app/tests/fixtures/webcrypto.json'),JSON.stringify(fixture,null,2)+'\n');
})().catch(error=>{console.error(error);process.exitCode=1});
