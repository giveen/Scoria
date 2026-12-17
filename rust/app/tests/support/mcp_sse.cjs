'use strict';
// The actual client/transport used by desktop/mcp.js, against an owned loopback fixture.
const {Client}=require('@modelcontextprotocol/sdk/client/index.js');
const {SSEClientTransport}=require('@modelcontextprotocol/sdk/client/sse.js');
(async()=>{
 const client=new Client({name:'Scoria',version:'1.6.2'},{capabilities:{roots:{listChanged:true}}});
 client.onerror=()=>{};
 try {
  await client.connect(new SSEClientTransport(new URL(process.argv[2]),{requestInit:{headers:{'X-Fixture-Token':'owned-token'}}}),{timeout:5000});
  const echo=await client.callTool({name:'echo',arguments:{text:'火山 🦆'}});
  const resource=await client.readResource({uri:'fixture://notes'});
  const prompt=await client.getPrompt({name:'greet',arguments:{name:'Duck'}});
  const resumed=await client.callTool({name:'reconnect',arguments:{}});
  process.stdout.write(JSON.stringify({echo,resource,prompt,resumed}));
 } finally {await client.close();}
})().catch(error=>{console.error(error);process.exitCode=1});
