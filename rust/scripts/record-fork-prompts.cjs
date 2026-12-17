'use strict';
// Execute actual original cached-body generation; adapters have no filesystem/network access.
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const source=fs.readFileSync(path.join(process.argv[2],'src/chat/chat-helpers.js'),'utf8');
function section(a,b){const start=source.indexOf(a),end=source.indexOf(b,start);if(start<0||end<start)throw Error('Original prompt helpers moved');return source.slice(start,end)}
const scope={PDF_PICTURES:16,FileKinds:{formatSize:size=>`${size} B`},AgentTools:{runs:pages=>pages.join(', ')}};vm.createContext(scope);
vm.runInContext(section('const attr =','// Pictures from the settings')+section('const slim =','const join =')+';this.slimReference=slim;',scope);
const image={name:'one.png',size:1,image:true,payload:{type:'image',url:'data:image/png;base64,AA=='}};
const file={name:'saved.txt',size:10,note:'A & B',payload:{type:'text',text:'CACHED_FILE_BYTES'}};
const pdf={name:'document.pdf',size:99,payload:{type:'text',pdf:true,pages:3,text:'CACHED_PDF_TEXT',path:'/never/reopen.pdf',pictures:[{page:2,url:'data:image/png;base64,BB=='}],seen:[]}};
const video={name:'clip.mp4',size:123,payload:{type:'video',path:'/never/reopen.mp4',duration:3,width:640,height:360}};
const specs=[['plain','Question',[]],['image','Question',[image]],['image-only','',[image]],['document','Question',[file]],['document-empty','',[file]],['mixed-pdf','Question',[image,pdf]],['mixed-pdf-empty','',[image,pdf]],['video','Question',[video]],['caption-equals-label','Image one.png',[image]]];
(async()=>{const cases=[];for(const agent of [false,true])for(const [name,text,items]of specs){const attachments=items.map(item=>({...item,ready:Promise.resolve(item.payload)}));const content=await scope.userContent({text,attachments},agent);const changed=await scope.userContent({text:'Changed question',attachments},agent);cases.push({name,agent,entry:{role:'user',text,content,attachments:items.map(item=>scope.slimReference(item))},changed})}console.log(JSON.stringify(cases,null,2))})().catch(error=>{console.error(error);process.exit(1)});
