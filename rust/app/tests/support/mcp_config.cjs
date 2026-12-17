'use strict';
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const { createRequire } = require('node:module');
const [root,input] = process.argv.slice(2);
const data = JSON.parse(fs.readFileSync(input,'utf8'));
const moduleStub = { exports:{} };
const context = vm.createContext({
  require:createRequire(path.join(root,'desktop/mcp.js')), module:moduleStub,
  process,Buffer,URL,AbortController,console,setTimeout,clearTimeout,
});
vm.runInContext(fs.readFileSync(path.join(root,'desktop/mcp.js'),'utf8') +
  '\nmodule.exports.normalizeServer = normalizeServer;\n',context);
const window = {};
const uiContext = vm.createContext({window});
vm.runInContext(fs.readFileSync(path.join(root,'src/settings/settings-mcp.js'),'utf8')
  .replace('class McpSettings {','window.parseMapLines = parseMapLines;\nclass McpSettings {'),uiContext);
const original = moduleStub.exports;
const results = data.map(test => {
  try {
    if (test.kind==='args') return original.parseArgs(test.value);
    if (test.kind==='normalize') return original.normalizeServer(test.value,'fixture-id');
    if (test.kind==='maps') return window.parseMapLines(test.value,test.sep);
    if (test.kind==='import_text') return original.parseImportJson(test.value);
    return original.parseImportJson(JSON.stringify(test.value));
  } catch {
    return {error:true};
  }
});
console.log(JSON.stringify(results));
