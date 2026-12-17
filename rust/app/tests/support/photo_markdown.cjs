const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');
const root = process.argv[2];
const context = { window: {}, I18n: { t: key => key }, Tex: { render: () => '' }, Highlight: { code: () => '' } };
vm.createContext(context);
vm.runInContext(fs.readFileSync(path.join(root, 'src/blocks/markdown.js'), 'utf8'), context);
let input = '';
process.stdin.on('data', part => input += part);
process.stdin.on('end', () => {
  const decode = text => text.replace(/&quot;/g, '"').replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&');
  const result = JSON.parse(input).map(text => {
    if (process.argv.includes('--inline')) {
      const html = context.window.Markdown.inline(text);
      return { text: decode(html.replace(/<[^>]*>/g, '')), links: [...html.matchAll(/<a href="([^"]*)"[^>]*>(.*?)<\/a>/g)].map(match => [decode(match[1]), decode(match[2].replace(/<[^>]*>/g, ''))]) };
    }
    const html = context.window.Markdown.render(text);
    return [...html.matchAll(/data-media="([^"]*)"/g)].flatMap(match => JSON.parse(decode(match[1])))
      .filter(item => item.k === 'i').map(item => ({ url: item.src, name: item.alt, href: item.href }));
  });
  process.stdout.write(JSON.stringify(result));
});
