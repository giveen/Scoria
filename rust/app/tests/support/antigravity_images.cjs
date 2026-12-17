'use strict';
// Run the actual original collector, with only an in-memory RPC supplied.
const path=require('node:path');
const agy=require(path.resolve(process.argv[2]));
const images=JSON.parse(process.argv[3]);
const runtime={agent:{},sessions:new Map(),loadedSessions:new Set(),chatSessions:new Map()};
runtime.rpc={closed:false,notify(){},async sendRequest(method,params){
 if(method==='session/new')return{sessionId:'fixture'};
 if(method==='session/prompt'){
  for(const image of images)runtime.sessions.get('fixture').onUpdate({sessionUpdate:'agent_message_chunk',content:{type:'image',data:image,mimeType:'image/png'}});
  return{stopReason:'end_turn'};
 }
 return{};
}};
agy.stream({messages:[{role:'user',content:'pictures'}],cwd:process.cwd(),temporary:true},{runtime}).then(result=>process.stdout.write(JSON.stringify(result.images))).catch(error=>{console.error(error);process.exitCode=1});
