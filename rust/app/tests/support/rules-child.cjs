'use strict';
const [mode,...args]=process.argv.slice(2),fs=require('node:fs');
if(mode==='inspect'){
 let input='';process.stdin.setEncoding('utf8');process.stdin.on('data',chunk=>input+=chunk);process.stdin.on('end',()=>process.stdout.write(JSON.stringify({input,cwd:process.cwd(),args,env:process.env})));
}else if(mode==='streams'){
 process.stdout.write('\x1b[31mraw\x1b[0m\r\n');const emoji=Buffer.from('😀');process.stdout.write(emoji.subarray(0,2));setTimeout(()=>{process.stdout.write(emoji.subarray(2));process.stdout.write('x'.repeat(70000));process.stderr.write('e'.repeat(70000));process.exitCode=2;},20);
}else if(mode==='descendant'){
 const child=require('node:child_process').spawn(process.execPath,args[2]?[__filename,'finite',args[2]]:[__filename,'sleep'],{stdio:args[0]==='pipes'?'inherit':'ignore'});
 fs.writeFileSync(args[1],String(child.pid));process.exit(0);
}else if(mode==='sleep'){if(args[0])fs.writeFileSync(args[0],String(process.pid));setInterval(()=>{},1000);}
else if(mode==='finite'){setTimeout(()=>{},Number(args[0]));}
else throw Error('Unknown child fixture');
