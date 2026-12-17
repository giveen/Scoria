const fs = require('node:fs'), vm = require('node:vm'), path = require('node:path');
const source = fs.readFileSync(path.join(process.argv[2], 'src/settings/settings-about.js'), 'utf8');
const context = { window: {}, I18n: { lang: 'en', t: key => key }, navigator: {}, setTimeout: () => 0, clearTimeout: () => {} };
vm.createContext(context);
const marker = 'window.AboutSettings = AboutSettings;';
if (source.split(marker).length !== 2) throw new Error('About export moved');
vm.runInContext(source.replace(marker, marker + 'window.systemName = systemName; window.links = LINKS;'), context);
let input = '';
process.stdin.on('data', part => input += part);
process.stdin.on('end', async () => {
  const output = [];
  for (const test of JSON.parse(input)) {
    let clipboard = null;
    context.I18n.lang = test.language;
    context.navigator.clipboard = { writeText: async text => { clipboard = text; } };
    context.window.openghost = { basalt: { status: async () => test.basalt }, mcp: { list: async () => test.servers } };
    const view = Object.create(context.window.AboutSettings.prototype);
    view.info = { ...test.info, electron: 'fixture-e', chrome: 'fixture-c' };
    view.copy = { textContent: '' };
    await view.copyDetails();
    await Promise.resolve();
    output.push({ name: context.window.systemName(view.info), details: clipboard });
  }
  process.stdout.write(JSON.stringify({ links: context.window.links, cases: output }));
});
