const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const context={window:{_ChatHelpers:{}},I18n:{t:(key,params)=>JSON.stringify({key,params})}};
vm.createContext(context);vm.runInContext(fs.readFileSync(path.join(process.argv[2],'src/chat/chat.js'),'utf8'),context);
const cases=JSON.parse(fs.readFileSync(0,'utf8'));
process.stdout.write(JSON.stringify(cases.map(test=>{
 const lines=[],turn={},conv={turn:{part:{view:{el:{isConnected:true,append:text=>lines.push(text)}}}}};
 const self={ruleNote:text=>text};
 context.window.Chat.prototype.ruleLine.call(self,conv,turn,test.event,test.outcome);
 context.window.Chat.prototype.ruleLine.call(self,conv,turn,test.event,test.outcome);
 return lines;
})));
