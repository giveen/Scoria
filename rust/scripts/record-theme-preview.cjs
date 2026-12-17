#!/usr/bin/env node
const fs = require('node:fs'), path = require('node:path'), vm = require('node:vm');
const root = path.resolve(__dirname, '../..');
const context = { window: {} }; vm.createContext(context);
vm.runInContext(fs.readFileSync(path.join(root, 'src/core/glyphs.js'), 'utf8'), context);
fs.writeFileSync(path.join(root, 'rust/assets/preview-ghost.svg'), context.window.Glyphs.ghost.replace('<svg ', '<svg xmlns="http://www.w3.org/2000/svg" ')+'\n');
