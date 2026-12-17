'use strict';
const {app}=require('electron'),fs=require('fs'),path=require('path'),vm=require('vm');
const root=path.resolve(__dirname,'../..'),owned=process.argv[2];
if(!owned||!path.isAbsolute(owned)||!fs.statSync(owned).isDirectory())throw Error('owned root required');
for(const name of ['profile','session','cache','downloads']){fs.mkdirSync(path.join(owned,'source-'+name),{recursive:true});app.setPath(name==='profile'?'userData':name==='session'?'sessionData':name,path.join(owned,'source-'+name));}
app.setPath('home',process.env.HOME);app.disableHardwareAcceleration();app.commandLine.appendSwitch('disable-gpu');app.commandLine.appendSwitch('disable-dev-shm-usage');app.commandLine.appendSwitch('disable-background-networking');
const Pdf=require('../../desktop/pdf'),Proof=require('../../desktop/proof');
const context={window:{},URL};vm.createContext(context);for(const name of ['agent-plan','plan-proof'])vm.runInContext(fs.readFileSync(path.join(root,'src/agent',name+'.js'),'utf8'),context);
app.whenReady().then(async()=>{
 const request=JSON.parse(fs.readFileSync(path.join(owned,'request.json'),'utf8')),file=path.join(owned,'project',request.file),api=context.window.PlanProof;
 const study=await Pdf.study(file).catch(error=>({error:error.message}));const facts=await Proof.facts(file);
 const pages=await Pdf.look(file,'1-2').catch(error=>({error:error.message}));
 const conv={},observed=[];api.begin(conv);api.note(conv,[{kind:'change',path:file,shown:path.basename(file),how:'added',by:'tool',lines:3}]);
 const io={project:()=>Proof.project(path.dirname(file)),facts:file=>Proof.facts(file),pdf:async file=>{const got=await Pdf.look(file,'1-2');return{images:got.pages.map(p=>({label:`Page ${p.page} of ${path.basename(file)}`,url:p.url}))};},servers:async()=>[],judge:async docs=>{observed.push(docs);return{unmet:[]}}};
 const rounds=[];for(let k=0;k<2;k++)rounds.push(await api.gate(conv,1,{io,last:true,texts:[],given:[],vision:true}).catch(error=>({error:error.message})));
 fs.writeFileSync(path.join(owned,'source-result.json'),JSON.stringify({study,facts,pages,rounds,observed}));Pdf.cancelAll();Proof.cancelAll();app.quit();
}).catch(error=>{console.error(error);Pdf.cancelAll();Proof.cancelAll();app.exit(1);});
