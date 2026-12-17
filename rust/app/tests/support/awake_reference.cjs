'use strict';
const fs=require('node:fs'),vm=require('node:vm'),path=require('node:path');
(async()=>{
 const root=process.argv[2],cases=JSON.parse(fs.readFileSync(process.argv[3],'utf8')),out=[];
 for(const item of cases){
  const commands=[],fakeFs={existsSync:()=>item.restore!==undefined,readFileSync:()=>JSON.stringify(item.restore),rmSync:()=>{},writeFileSync:()=>{}};
  let authorization;
  const native={execFile:(name,args,...rest)=>{const cb=rest.at(-1);if(name==='ioreg')return cb(null,item.hasLid?'AppleClamshellState = Yes':'');if(name!=='powercfg')throw Error('Unexpected command '+name);commands.push(args);cb();},
   spawn:(name,args)=>{commands.push({name,args});authorization=new(require('node:events').EventEmitter)();authorization.unref=()=>{};return authorization;}};
  const context={module:{exports:{}},process:{pid:item.pid||4711,platform:item.platform||'win32'},Buffer,setTimeout:fn=>fn(),
   require:name=>name==='electron'?{app:{getPath:()=>item.profile},powerSaveBlocker:{start:()=>1,stop:()=>{}}}:name==='node:fs'?fakeFs:name==='node:path'?(item.platform==='darwin'?path.posix:path.win32):name==='node:child_process'?native:require(name)};
  vm.runInNewContext(fs.readFileSync(path.join(root,'desktop/awake.js'),'utf8')+'\nmodule.exports._script=windowsScript;module.exports._restore=restoreLeft;module.exports._dry=value=>{dry=value};module.exports._mac=()=>{config.lid=true;held=true;startHelper()};',context);
  if(item.platform==='darwin'){
   context.module.exports._mac();await Promise.resolve();await Promise.resolve();
   if(item.refused&&authorization)authorization.emit('exit',1);
   out.push({commands,lid:context.module.exports.state.lid});continue;
  }
  context.module.exports._dry(item.dry||'');
  const script=context.module.exports._script(item.lid,item.flag);
  await context.module.exports._restore();out.push({script,commands});
 }
 process.stdout.write(JSON.stringify(out));
})().catch(error=>{console.error(error);process.exitCode=1;});
