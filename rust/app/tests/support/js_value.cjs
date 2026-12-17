process.stdin.setEncoding('utf8');let input='';process.stdin.on('data',part=>input+=part);process.stdin.on('end',()=>{
 process.stdout.write(JSON.stringify(JSON.parse(input).map(value=>({text:String(value),json:JSON.stringify(value)}))));
});
