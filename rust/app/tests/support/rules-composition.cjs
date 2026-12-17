'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm'),crypto=require('node:crypto');
const root=process.argv[2],source=fs.readFileSync(path.join(root,'src/settings/rules.js'),'utf8');
function load(platform){const context={window:{openghost:{platform}},console,URL,Promise,setTimeout,clearTimeout};vm.createContext(context);vm.runInContext(source,context);return context.window.Rules;}
const valid=JSON.stringify({name:'Fixture rule',event:'PreToolUse',then:[{type:'ask'}]});
async function main(){
 if(process.argv[3]==='--record'){
  const platforms={};
  for(const platform of ['win32','darwin','linux']){
   const api=load(platform),got={shape:api.SHAPE};
   for(const kind of ['compose','adapt','revise']){const complete=async messages=>{got[kind]=messages[0].content;return valid;};if(kind==='compose')await api.compose('',complete);else if(kind==='adapt')await api.adapt(JSON.parse(valid),complete);else await api.revise(JSON.parse(valid),'',complete);}
   platforms[platform]=got;
  }
  const asset={source:'src/settings/rules.js',source_sha256:crypto.createHash('sha256').update(source).digest('hex'),platforms};
  fs.writeFileSync(path.join(root,'rust/assets/rules-composition.json'),JSON.stringify(asset,null,2)+'\n');
  process.stdout.write(JSON.stringify({platforms:Object.keys(platforms),source_sha256:asset.source_sha256})+'\n');return;
 }
 const cases=JSON.parse(fs.readFileSync(0,'utf8')),results=[];
 for(const test of cases){
  const api=load(test.platform),calls=[];let attempt=0;
  if(test.op==='shape'){results.push({result:{shape:api.SHAPE},calls});continue;}
  const complete=async messages=>{calls.push(JSON.parse(JSON.stringify(messages)));const next=test.replies[attempt++];if(next&&typeof next==='object'&&Object.hasOwn(next,'throw'))throw Error(next.throw);return next;};
  try{let result;if(test.op==='compose')result=await api.compose(test.words,complete,test.lang,test.places);else if(test.op==='adapt')result=await api.adapt(test.rule,complete,test.lang,test.places);else if(test.op==='revise')result=await api.revise(test.rule,test.words,complete,test.lang,test.places);else if(test.op==='chain'){const first=await api.compose(test.words,complete,test.lang,test.places);result=await api.revise(first.rule,test.words,complete,test.lang,test.places);if(result.rule.id!==first.rule.id)throw Error('Chained identity changed');}else throw Error('Unknown fixture');
   if(result.rule&&(test.op==='compose'||!test.rule?.id))result.rule.id='<generated>';
   results.push({result,calls});
  }catch(error){results.push({error:error.message,calls});}
 }
 process.stdout.write(JSON.stringify(results));
}
main().catch(error=>{console.error(error);process.exitCode=1;});
