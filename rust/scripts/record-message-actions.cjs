'use strict';
// Evaluate actual source methods with inert adapters; no providers or credentials.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
(async()=>{
 const root=process.argv[2],source=fs.readFileSync(path.join(root,'src/chat/chat.js'),'utf8');
 const begin=source.indexOf(' regenerable(conv, entry)'),end=source.indexOf(' // The history is cut back',begin);
 if(begin<0||end<begin)throw Error('Original message methods moved');
 const scope={I18n:{t:key=>key},Glyphs:{refresh:'REFRESH'}};vm.createContext(scope);
 vm.runInContext('class Reference{'+source.slice(begin,end)+'};this.reference=new Reference;',scope);
 const cases=[
  {role:'user',text:'Question 火🦀',at:7},
  {role:'user',text:'Image question',attachments:[{name:'photo.png',image:true}],content:[{type:'image_url',image_url:{url:'data:image/png;base64,SGk='}}],at:8},
  {role:'user',text:'Two images',attachments:[{name:'explicit.png',image:true,url:'data:image/png;base64,QQ=='},{name:'fallback.png',image:true}],content:[{type:'image_url',image_url:{url:'data:image/png;base64,Qg=='}}]},
  {role:'user',text:'File question',attachments:[{name:'report.pdf',image:false}]},
 ];
 const output=[];
 for(const entry of cases){const prompt=scope.reference.resendPrompt(entry);output.push({entry,resendable:scope.reference.resendable(entry),prompt:{text:prompt.text,at:prompt.at,attachments:await Promise.all(prompt.attachments.map(async item=>({name:item.name,image:item.image,ready:await item.ready})))}});}
 const user=cases[0],assistant={role:'assistant',content:'Assistant response'};
 const ordinary={messages:[user,assistant]};
 console.log(JSON.stringify({cases:output,ordinaryRegenerateMarkup:scope.reference.regenerable(ordinary,assistant),ordinaryAssistantIndex:ordinary.messages.indexOf(assistant)},null,2));
})().catch(error=>{console.error(error);process.exitCode=1});
