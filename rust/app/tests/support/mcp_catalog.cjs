'use strict';
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const [root, input] = process.argv.slice(2);
const data = JSON.parse(fs.readFileSync(input, 'utf8'));
let reply;
const window = { openghost: {
  platform: process.platform, tools: {},
  mcp: {
    list: async () => ({ tools: [{
      fullName: 'mcp__readonly__echo', name: 'echo', inputSchema: { type: 'object' },
      annotations: { readOnlyHint: true, destructiveHint: false },
    }], resources: data.resources, prompts: data.prompts }),
    onChange() {},
    readResource: async () => reply,
    getPrompt: async () => reply,
  },
} };
const context = vm.createContext({ window, URL, AbortController, setTimeout, clearTimeout, console });
for (const file of ['agent-tool-schemas.js', 'agent-tools.js']) {
  vm.runInContext(fs.readFileSync(path.join(root, 'src/agent', file), 'utf8'), context);
}
(async () => {
  await Promise.resolve();
  const schemas = window.AgentTools.schemas.filter(tool => [
    'mcp_list_resources', 'mcp_read_resource', 'mcp_list_prompts', 'mcp_get_prompt',
  ].includes(tool.function.name));
  const results = [];
  for (const test of data.cases) {
    reply = test.reply;
    results.push(await window.AgentTools.run(test.tool, test.args, {}));
  }
  const approvals = ['ask', 'auto', 'full'].map(mode => window.AgentTools.needsApproval(
    'mcp__readonly__echo', {}, { mode, cwd: root },
  ));
  console.log(JSON.stringify({ schemas, results, approvals }));
})().catch(error => { console.error(error); process.exitCode = 1; });
