'use strict';
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const [root, cwd, profile] = process.argv.slice(2);
const moduleStub = { exports: {} };
const context = vm.createContext({
  require(name) {
    if (name === 'electron') return { app: { getPath: () => profile }, net: {} };
    if (name.startsWith('./')) return {};
    return require(name);
  },
  module: moduleStub, exports: moduleStub.exports, process, Buffer,
  setTimeout, clearTimeout, URL, AbortController,
});
vm.runInContext(fs.readFileSync(path.join(root, 'desktop/tools.js'), 'utf8'), context);
const promptContext = vm.createContext({ window: { openghost: { platform: process.platform } } });
vm.runInContext(fs.readFileSync(path.join(root, 'src/agent/agent-prompt.js'), 'utf8'), promptContext);
(async () => {
  const guide = await moduleStub.exports.guide(cwd);
  console.log(JSON.stringify({ guide, prompt: guide ? promptContext.window.AgentPrompt.guide(guide) : null }));
})().catch(error => { console.error(error); process.exitCode = 1; });
