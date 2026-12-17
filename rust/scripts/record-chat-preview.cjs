'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const source=fs.readFileSync(path.join(process.argv[2],'src/chat/chat-preview.js'),'utf8');const scope={window:{}};vm.createContext(scope);vm.runInContext(source,scope);
const cases=JSON.parse(fs.readFileSync(0,'utf8'));
if(!Array.isArray(cases)){
 const multi=fs.readFileSync(path.join(process.argv[2],'src/chat/multi-chat.js'),'utf8');const picked=/function pickedResponse\([^]*?\n\}/.exec(multi)?.[0];if(!picked)throw Error('Original pickedResponse moved');vm.runInContext(picked+';window.MultiChat={pickedResponse};',scope);
 const media=fs.readFileSync(path.join(process.argv[2],'src/blocks/media-embed.js'),'utf8');const start=media.indexOf('const TRUSTED ='),end=media.indexOf('const LOAD_TIMEOUT',start);if(start<0||end<start)throw Error('Original MediaEmbed trust rules moved');vm.runInContext(media.slice(start,end)+';window.MediaEmbed={trusted:url=>TRUSTED.some(rule=>rule.test(url))};',scope);
 const chat=fs.readFileSync(path.join(process.argv[2],'src/chat/chat.js'),'utf8');const prompt=/ promptOf\(entry\) \{[^]*?\n \}/.exec(chat)?.[0];if(!prompt)throw Error('Original promptOf moved');scope.FileKinds={describe:()=>({})};vm.runInContext('class Ref{'+prompt+'};this.ref=new Ref;',scope);
 console.log(JSON.stringify(cases.messages.map(messages=>scope.window.ChatPreview.of(messages,entry=>scope.ref.promptOf(entry)))));
}else console.log(JSON.stringify(cases.map(text=>scope.window.ChatPreview.plain(text))));
