'use strict';
// Execute the unchanged owning Source; only Electron/PDF host services are inert.
const Module=require('module'),fs=require('fs'),path=require('path');
const load=Module._load;
Module._load=function(id,parent,...rest){
 if(id==='electron')return {BrowserWindow:class{constructor(){throw Error('No fixture browser was requested');}}};
 if(id==='./pdf'&&parent?.filename.endsWith(path.join('desktop','proof.js')))return {study:async()=>{throw Error('PDF oracle requires a separate owned viewer fixture');}};
 return load.call(this,id,parent,...rest);
};
const source=require(path.resolve(__dirname,'../../../../desktop/proof.js'));
(async()=>{
 const jobs=JSON.parse(fs.readFileSync(0,'utf8'));
 const results=[];
 for(const job of jobs){
  if(job.kind==='factsUnits'){
   const result=await source.facts(...job.args);
   results.push({textUnits:String(result.text||'').split('').map(c=>c.charCodeAt(0)),words:result.words});continue;
  }
  if(!['facts','project','allowed'].includes(job.kind))throw Error('Unknown observation');
  results.push(await source[job.kind](...(job.args||[])));
 }
 process.stdout.write(JSON.stringify(results));
})().catch(e=>{console.error(e);process.exitCode=1;});
