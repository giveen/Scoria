'use strict';
// Evaluate the actual Electron implementation; append exports in memory only.
const fs=require('node:fs'),path=require('node:path');
const root=path.resolve(process.argv[2]),cases=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
const moduleObject={exports:{}};
const source=fs.readFileSync(path.join(root,'desktop/opencode.js'),'utf8');
new Function('require','module','exports',source+'\nmodule.exports.oracle={isPaidChat,pickRoute,pricingOf,effortsOf,describe,sessionIdOf,chatConvert,cleanGeminiSchema,geminiConvert};')(
 name=>name==='./anthropic'||name==='./openai'?{}:name==='../package.json'?require(path.join(root,'package.json')):require(name),moduleObject,moduleObject.exports);
const o=moduleObject.exports.oracle;
(async()=>{const output=[];for(const c of cases){let value;switch(c.kind){
 case 'stream': {
  const seen=[];let replies=[...c.replies];
  global.fetch=async(url,options)=>{seen.push({url,body:options?.body?JSON.parse(options.body):null,headers:options?.headers||{}});const reply=replies.shift();if(!reply)throw Error('unexpected source request');return new Response(reply.body,{status:reply.status||200,headers:{'content-type':'text/event-stream'}});};
  try{value={result:await moduleObject.exports.stream(c.request,{origin:'http://fixture.invalid'})};}catch(error){value={error:error.message};}
  value.bodies=seen.map(row=>row.body);break;
 }
 case 'describe':value=o.describe(c.provider,c.model);break;
 case 'paid':value=o.isPaidChat(c.model);break;
 case 'route':value=o.pickRoute(c.model);break;
 case 'pricing':value=o.pricingOf(c.cost);break;
 case 'efforts':value=o.effortsOf(c.model,c.route);break;
 case 'session':value=o.sessionIdOf(c.request);break;
 case 'chat':value=o.chatConvert(c.request.messages,{...c.request,...c.route});break;
 case 'schema':value=o.cleanGeminiSchema(c.schema);break;
 case 'gemini':value=o.geminiConvert(c.request.messages,c.request);break;
 default:throw Error('unknown case '+c.kind);
}output.push(value);}process.stdout.write(JSON.stringify(output));})().catch(error=>{console.error(error);process.exitCode=1});
