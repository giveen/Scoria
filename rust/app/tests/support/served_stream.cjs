'use strict';
// Real unchanged source transport against owned ephemeral loopback HTTP peers.
const fs=require('node:fs'),path=require('node:path'),http=require('node:http');
const original=require(path.join(process.argv[2],'desktop/local.js'));
const cases=JSON.parse(fs.readFileSync(0,'utf8'));
const timeout=setTimeout(()=>{console.error('Owned source stream fixture timed out');process.exit(1);},30000);
(async()=>{
 const output=[];
 for(const c of cases){
  const requests=[];let at=0;
  const server=http.createServer(async(req,res)=>{
   const pieces=[];for await(const piece of req)pieces.push(piece);const raw=Buffer.concat(pieces).toString('utf8');
   if(req.method==='GET'){
    if(c.protocol==='ollama'&&['/api/tags','/api/ps'].includes(req.url)){res.writeHead(200,{'Content-Type':'application/json','Connection':'close'});res.end('{"models":[]}');}
    else{res.writeHead(404,{'Content-Type':'application/json','Connection':'close'});res.end('{}');}return;
   }
   requests.push({path:req.url,body:JSON.parse(raw),authorization:req.headers.authorization??null,session:req.headers['x-session-id']??null,conversations:req.headers['x-session-conversations']??null});
   const response=c.responses[Math.min(at++,c.responses.length-1)];
   res.writeHead(response.status??200,{'Content-Type':c.protocol==='ollama'?'application/x-ndjson':'text/event-stream','Connection':'close'});
   for(const bytes of response.chunks){res.write(Buffer.from(bytes));await new Promise(resolve=>setTimeout(resolve,1));}res.end();
  });
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));const root='http://127.0.0.1:'+server.address().port;
  const results=[];
  try{
   for(const input of c.requests){
    const request={...input,provider:c.protocol==='ollama'?'local':input.provider||'custom',address:root,key:c.protocol==='ollama'||input.provider==='basalt'?root:'owned-token'};
    const events=[];
    try{const result=await original.stream(request,{onEvent:event=>events.push(event)});results.push({result,events,error:null});}
    catch(error){results.push({result:null,events,error:{message:error.message,status:error.status??0,code:error.code??''}});}
   }
  }finally{await new Promise(resolve=>{server.close(resolve);server.closeAllConnections();});}
  output.push({results,requests});
 }
 clearTimeout(timeout);console.log(JSON.stringify(output));
})().catch(error=>{clearTimeout(timeout);console.error(error);process.exitCode=1;});
