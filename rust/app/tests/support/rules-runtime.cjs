'use strict';
const fs=require('node:fs'),[mode,marker,done]=process.argv.slice(2);
if(!marker||!marker.includes('scoria-rules-runtime-'))throw Error('Owned fixture path required');
if(mode==='inspect'){
 let input='';process.stdin.setEncoding('utf8');process.stdin.on('data',chunk=>input+=chunk);process.stdin.on('end',()=>fs.writeFileSync(marker,JSON.stringify({pid:process.pid,input:JSON.parse(input),env:process.env,cwd:process.cwd()})));
}else if(mode==='wait'){fs.writeFileSync(marker,String(process.pid));setInterval(()=>{},1000);}
else if(mode==='delayed'){fs.writeFileSync(marker,String(process.pid));setTimeout(()=>fs.writeFileSync(done,'completed'),150);}
else throw Error('Unknown fixture mode');
