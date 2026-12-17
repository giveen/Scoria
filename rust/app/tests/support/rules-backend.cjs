'use strict';
const fs=require('node:fs'), path=require('node:path'), vm=require('node:vm');
const [root,home,raw]=process.argv.slice(2), request=JSON.parse(raw);
if(!home.startsWith(require('node:os').tmpdir()+path.sep)||!path.basename(home).startsWith('scoria-rules-'))throw Error('Owned temporary fixture required');
function load(platform='linux',env={},exists){
 const module={exports:{}};
 const fakefs=exists?{...fs,existsSync:p=>exists.includes(p)}:fs;
 const context={module,exports:module.exports,Buffer,URL,AbortController,fetch,setTimeout,clearTimeout,process:{platform,env,pid:process.pid},console,
 require(name){if(name==='electron')return {ipcMain:{handle(){}},BrowserWindow:{getAllWindows(){return[]}}};if(name==='node:os')return{homedir:()=>home};if(name==='node:fs')return fakefs;if(name==='node:path'&&platform==='win32')return path.win32;return require(name);}};
 vm.runInNewContext(fs.readFileSync(path.join(root,'desktop/rules.js'),'utf8')+'\nObject.assign(module.exports,{trust,writeProject,log,journal,fill,timeout:h=>Math.max(1,Math.min(3600,Number(h.timeout)||600))});',context);
 return module.exports;
}
const api=load(request.platform,request.env,request.exists);
function clean(value){const copy=JSON.parse(JSON.stringify(value));delete copy.file;if(copy.error)copy.error=true;return copy;}
if(request.mode==='compressed'){
 const zlib=require('node:zlib'),bytes=Buffer.from(request.text??((request.prefix||'')+'x'.repeat(request.count||0)));
 process.stdout.write(JSON.stringify({gzip:zlib.gzipSync(bytes).toString('base64'),deflate:zlib.deflateSync(bytes).toString('base64'),br:zlib.brotliCompressSync(bytes).toString('base64')}));
}else if(request.mode==='helpers'){
 process.stdout.write(JSON.stringify({launchers:request.handlers.map(h=>api.launcher(h)),fills:request.fills.map(text=>api.fill(text,request.env)),timeouts:request.handlers.map(h=>api.timeout(h))}));
}else if(request.mode==='storage'){
 const file=path.join(home,'Scoria/rules.json'), project=path.join(home,'project'), pfile=path.join(project,'.openghost/rules.json');
 fs.mkdirSync(path.dirname(file),{recursive:true});fs.mkdirSync(path.dirname(pfile),{recursive:true});
 const out=[];
 for(const test of request.users){fs.writeFileSync(file,test);const before=clean(api.read());api.write([{id:'saved',unknown:{deep:7}}]);out.push({before,written:JSON.parse(fs.readFileSync(file))});}
 fs.rmSync(pfile,{force:true});out.push(clean(api.project(project)));out.push(clean(api.writeProject(project,[{id:'new'}])));
 fs.writeFileSync(pfile,JSON.stringify({rules:[{id:'external'}],hooks:{Stop:[]},unknown:[1,2]}));out.push(clean(api.project(project)));out.push(clean(api.writeProject(project,[{id:'edited'}])));api.trust(project);out.push(clean(api.project(project)));out.push(clean(api.writeProject(project,[{id:'trusted edit'}])));
 fs.appendFileSync(pfile,' ');out.push(clean(api.project(project)));
 api.log({at:7,name:'older'});api.log({at:9,name:'newer'});fs.appendFileSync(path.join(home,'Scoria/rules.log'),'bad\n{"at":"8","name":"coerced"}\n');out.push(api.journal(8));
 process.stdout.write(JSON.stringify(out));
}else if(request.mode==='run'){
 api.runHandler('owned-source-fixture',request.handler,request.input,request.options||{}).then(result=>process.stdout.write(JSON.stringify(result))).catch(error=>{console.error(error);process.exitCode=1;});
}else throw Error('Unknown fixture');
