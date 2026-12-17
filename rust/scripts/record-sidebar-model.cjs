'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const source=fs.readFileSync(path.join(process.argv[2],'src/chat/chat-list.js'),'utf8');
function method(start,end){const a=source.indexOf(start),b=source.indexOf(end,a);if(a<0||b<a)throw Error('Original sidebar method moved: '+start);return source.slice(a,b);}
const scope={SHOWN:5,MINUTE:60000,HOUR:3600000,DAY:86400000,WEEK:604800000,I18n:{lang:'en',t:(key,params)=>({key,n:params?.n})},Date:class extends Date{toLocaleDateString(){return{key:'date'}}}};vm.createContext(scope);
vm.runInContext(method('function ago(', '\nfunction spring(')+'\nclass Reference{'+method(' heads(chats,',' // A chat with its forks,')+method(' family(chats,',' // A group of more than SHOWN')+method(' trim(group,',' moreRow(group) {')+'};this.reference=new Reference;this.ago=ago;',scope);
const cases=JSON.parse(fs.readFileSync(0,'utf8'));
console.log(JSON.stringify(cases.map(input=>{
 if(input.age)return scope.ago(input.age.time,input.age.now);
 const chats=input.depths.map((depth,index)=>({id:String(index)})),group={moreRow:{dataset:{},setAttribute(){},querySelector(){return{}}}};
 scope.reference.depths=new Map(input.depths.map((depth,index)=>[String(index),depth]));scope.reference.opened=new Set(input.opened?[group]:[]);scope.reference.isShown=chat=>input.shown.includes(Number(chat.id));
 const result=scope.reference.trim(group,chats,input.searching);return{indices:result.filter(chat=>chat!==group.moreRow).map(chat=>Number(chat.id)),more:result.includes(group.moreRow),hidden:result.includes(group.moreRow)&&!input.opened?chats.length-result.length+1:0};
})));
