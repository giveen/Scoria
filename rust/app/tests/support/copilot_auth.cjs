'use strict';
// Actual unchanged acquire/status/stop over the original test's in-memory
// protocol child. No executable, credential file, account or network is used.
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const readline = require('node:readline');
const {createRequire} = require('node:module');
const root = path.resolve(__dirname, '../../../..');
const source = path.join(root, 'desktop/copilot.js');
const originalFixture = fs.readFileSync(path.join(root, 'tests/copilot.cjs'), 'utf8');
const factorySource = originalFixture.slice(originalFixture.indexOf('function makeFakeSpawner('), originalFixture.indexOf('const SAMPLE_MODELS'));

async function characterize(steps) {
 const fixture = {EventEmitter:require('node:events'), PassThrough:require('node:stream').PassThrough, Buffer, setImmediate};
 vm.createContext(fixture);
 vm.runInContext(factorySource + ';this.fixtureSpawner=makeFakeSpawner;', fixture);
 const spawner = fixture.fixtureSpawner(request => ({result:request.method==='auth.getStatus'?{isAuthenticated:true,login:'owned-fixture'}:{}}));
 const context = {module:{exports:{}}, require:createRequire(source), process, Buffer, console, setTimeout, clearTimeout};
 vm.createContext(context);
 vm.runInContext(fs.readFileSync(source,'utf8')+'\nmodule.exports.fixtureSignature=()=>runtime?.signature||null;',context,{filename:source});
 const api = context.module.exports, results = [];
 try {
  for (const step of steps) {
   if (step.stop) await api.stop();
   else {
    const info = await api.status(step, {findCli:()=>step.address, spawn:spawner});
    if (!info.connected) throw Error(JSON.stringify(info));
   }
   results.push({signature:api.fixtureSignature(), spawned:spawner.launched.length,
    stopped:spawner.launched.filter(entry=>entry.child.killed).length});
  }
 } finally {await api.stop();}
 return results;
}
(async()=>{
 for await (const line of readline.createInterface({input:process.stdin})) {
  try {console.log(JSON.stringify(await characterize(JSON.parse(line))));}
  catch(error) {console.log(JSON.stringify({error:String(error.stack||error)}));process.exitCode=1;}
 }
})();
