'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const root=process.argv[2],tests=JSON.parse(fs.readFileSync(0,'utf8'));
const context={window:{openghost:{platform:process.platform,mcp:{list:async()=>({tools:[]}),onChange(){}}}},console,URL,setTimeout,clearTimeout,Library:{samePath:(a,b)=>a===b}};vm.createContext(context);
const load=file=>vm.runInContext(fs.readFileSync(path.join(root,file),'utf8'),context);
load('src/agent/agent-tool-schemas.js');load('src/agent/agent-tools.js');context.AgentTools=context.window.AgentTools;
load('src/core/file-kinds.js');context.FileKinds=context.window.FileKinds;
load('src/chat/chat-helpers.js');load('src/settings/rules.js');context.Rules=context.window.Rules;load('src/agent/agent-plan.js');context.AgentPlan=context.window.AgentPlan;
load('src/agent/plan-proof.js');context.PlanProof=context.window.PlanProof;load('src/chat/chat.js');
load('src/agent/plan-island.js');
load('src/chat/chat-preview.js');
for(const language of ['it','fr','pt','ru','uk','zh'])load(`src/i18n/i18n-${language}.js`);
(async()=>{const out=[];for(const test of tests){
 const chat=Object.create(context.window.Chat.prototype),conv={messages:test.messages||[]},turn={controller:{signal:{aborted:!!test.cancelled}},config:{vision:true},parts:[],approvals:new Set(),quiet:!!test.quiet};
 chat.isPlainChat=()=>false;chat.jobsRunning=()=>false;chat.cwd=()=>'/owned';
 let result;
 if(test.op==='warmLimit'){out.push(context.window._ChatHelpers.WARM_CHATS);continue;}
 if(test.op==='preview'){out.push(context.window.ChatPreview.of(test.messages,entry=>chat.promptOf(entry)));continue;}
 if(test.op==='proofSeen'){context.localStorage={getItem:()=>test.lang,setItem(){},length:1};context.navigator={languages:[test.lang]};load('src/i18n/i18n.js');context.I18n=context.window.I18n;out.push(context.window.PlanIsland.seen(test.step));continue;}
 if(test.op==='view'){conv.turn=test.running?turn:null;conv.ask=test.asking?{}:null;if(test.approving)turn.approvals.add('owned');result=chat.planView(conv);}
 else if(test.op==='seen')result=chat.planSeen(test.messages);
 else if(test.op==='back'){conv.planAnswered=!!test.answered;turn.planBack=test.returns||0;result=chat.planBack(conv,turn,test.finish||'stop');}
 else if(test.op==='nudge'){turn.work=test.work;turn.nudged=!!test.nudged;turn.planned=!!test.planned;result=chat.planNudge(conv,turn);}
 else if(test.op==='rulePlan'){const seen=[];chat.rules=async(_conv,_turn,event,facts)=>{seen.push({event,facts});return test.got||null;};result={text:await chat.rulePlan(conv,turn,test.args,test.plan),seen};}
 else throw Error('Unknown live plan operation');
 out.push(result);
 }process.stdout.write(JSON.stringify(out));})().catch(error=>{console.error(error);process.exitCode=1;});
