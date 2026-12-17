'use strict';
const fs=require('node:fs'),vm=require('node:vm'),path=require('node:path');
(async()=>{
 const root=process.argv[2],cases=JSON.parse(fs.readFileSync(process.argv[3],'utf8')),out=[];
 for(const item of cases){
  const commands=[],fakeFs={existsSync:()=>item.restore!==undefined,readFileSync:()=>JSON.stringify(item.restore),rmSync:()=>{}};
  const context={module:{exports:{}},process:{pid:item.pid||4711,platform:'win32'},Buffer,setTimeout:fn=>fn(),
   require:name=>name==='electron'?{app:{getPath:()=>item.profile}}:name==='node:fs'?fakeFs:name==='node:path'?path.win32:name==='node:child_process'?{execFile:(name,args,options,cb)=>{if(name!=='powercfg')throw Error('Unexpected command '+name);commands.push(args);cb();}}:require(name)};
  vm.runInNewContext(fs.readFileSync(path.join(root,'desktop/awake.js'),'utf8')+'\nmodule.exports._script=windowsScript;module.exports._restore=restoreLeft;module.exports._dry=value=>{dry=value};',context);
  context.module.exports._dry(item.dry||'');
  const script=context.module.exports._script(item.lid,item.flag);
  await context.module.exports._restore();out.push({script,commands});
 }
 process.stdout.write(JSON.stringify(out));
})().catch(error=>{console.error(error);process.exitCode=1;});
