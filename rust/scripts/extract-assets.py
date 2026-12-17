"""Copy Scoria's original SVG artwork into build-time native assets."""
from pathlib import Path
import re

root = Path(__file__).resolve().parents[2]
out = root / 'rust' / 'assets'
out.mkdir(exist_ok=True)
source = (root / 'index.html').read_text()
marks=(root / 'src/settings/provider-marks.js').read_text()
for name,svg in re.findall(r"^\s*(\w+): '(<svg.*?</svg>)',?",marks,re.M):
    svg=svg.replace('<svg ','<svg xmlns="http://www.w3.org/2000/svg" ',1).replace('currentColor','#ffffff')
    (out/f'brand-{name}.svg').write_text(svg+'\n')
for name, svg in re.findall(r'<button[^>]*class="settings-tab"[^>]*data-page="([^"]+)"[^>]*>\s*(<svg.*?</svg>)', source, re.S):
    svg = svg.replace('<svg ', '<svg xmlns="http://www.w3.org/2000/svg" ', 1).replace('currentColor', '#ffffff')
    (out / f'{name}.svg').write_text(svg + '\n')
thinking = (root / 'src/agent/ghost-thinking.js').read_text()
emblem = re.search(r'<svg viewBox="0 0 64 64".*?</svg>', thinking, re.S).group()
for theme, ink in [('basalt', '#ff7a3d'), ('dark', '#fafafa'), ('light', '#20242c')]:
    css = f'<style>.peak{{fill:{ink};opacity:.28}}.ridge{{fill:{ink};opacity:.52}}.core{{fill:#ff7a3d}}.hot,.spark{{fill:#ffb547}}</style>'
    svg = emblem.replace('<svg ', '<svg xmlns="http://www.w3.org/2000/svg" ', 1).replace('<g class="body">', css + '<g class="body">', 1)
    (out / f'welcome-{theme}.svg').write_text(svg + '\n')
frames = {
    'basalt': ('#0e1114', [('184,64,26', [.22,.1,.03]), ('110,156,201', [.18,.08,.02]), ('42,51,60', [.26,.09])]),
    'dark': ('#121317', [('62,76,106', [.5,.26,.08]), ('58,55,94', [.42,.2,.06]), ('50,64,82', [.2,.07])]),
    'light': ('#f0f3f8', [('198,213,236', [.9,.48,.13]), ('210,207,238', [.85,.42,.11]), ('250,252,255', [.75,.28])]),
}
for theme, (ground, layers) in frames.items():
    defs=[]
    for i, (color, alphas) in enumerate(layers):
        transform = ['translate(0 0) scale(742.4 604.8)', 'translate(0 840) scale(665.6 537.6)', 'translate(76.8 420) scale(332.8 302.4)'][i]
        offsets = ['0', '.38', '.68'] if i < 2 else ['0', '.5']
        stops=''.join(f'<stop offset="{at}" stop-color="rgb({color})" stop-opacity="{alpha}"/>' for at,alpha in zip(offsets,alphas)) + f'<stop offset="1" stop-color="rgb({color})" stop-opacity="0"/>'
        defs.append(f'<radialGradient id="g{i}" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1" gradientTransform="{transform}">{stops}</radialGradient>')
    rects=f'<rect width="1280" height="840" fill="{ground}"/>' + ''.join(f'<rect width="1280" height="840" fill="url(#g{i})"/>' for i in [2,1,0])
    (out / f'frame-{theme}.svg').write_text(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 840" preserveAspectRatio="none"><defs>{"".join(defs)}</defs>{rects}</svg>\n')
