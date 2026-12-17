'use strict';
// Capture only the source Intl fields used by ChatList's dates and next-run labels.
const fs=require('node:fs'),path=require('node:path');const root=path.resolve(__dirname,'../..');const source=fs.readFileSync(path.join(root,'src/chat/chat-list.js'),'utf8');
for(const expression of ["{ hour: 'numeric', minute: '2-digit' }","{ weekday: 'short' }","{ month: 'short', day: 'numeric' }"])if(!source.includes(expression))throw Error('Original sidebar date fields moved: '+expression);
const result={};for(const locale of ['en','it','fr','pt','ru','uk','zh']) {
 const month=new Intl.DateTimeFormat(locale,{month:'short',day:'numeric'}),clock=new Intl.DateTimeFormat(locale,{hour:'numeric',minute:'2-digit'}),weekday=new Intl.DateTimeFormat(locale,{weekday:'short'});
 result[locale]={months:Array.from({length:12},(_,m)=>month.format(new Date(2000,m,13,12,13)).replace('13','{day}')),weekdays:Array.from({length:7},(_,d)=>weekday.format(new Date(2024,0,7+d,12,13))),hours:Array.from({length:24},(_,h)=>clock.format(new Date(2000,0,1,h,13)).replace(/13(?=\D*$)/,'{minute}'))};
}
if(process.argv.includes('--samples')){
 const samples=[];for(const locale of Object.keys(result)){
  const date=new Intl.DateTimeFormat(locale,{month:'short',day:'numeric'}),clock=new Intl.DateTimeFormat(locale,{hour:'numeric',minute:'2-digit'}),weekday=new Intl.DateTimeFormat(locale,{weekday:'short'});
  for(let month=1;month<=12;month++)for(const day of [1,7,13,28])samples.push({locale,kind:'date',month,day,text:date.format(new Date(2000,month-1,day,12,13))});
  for(let day=0;day<7;day++)samples.push({locale,kind:'weekday',day,text:weekday.format(new Date(2024,0,7+day,12,13))});
  for(let hour=0;hour<24;hour++)for(const minute of [0,7,59])samples.push({locale,kind:'clock',hour,minute,text:clock.format(new Date(2000,0,1,hour,minute))});
 }console.log(JSON.stringify(samples));
}else console.log(JSON.stringify(result,null,2));
