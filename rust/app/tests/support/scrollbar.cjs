'use strict';
// Executes the unchanged browser class against owned inert geometry and time.
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');
const input = JSON.parse(fs.readFileSync(0, 'utf8'));
let now = 0, reduced = false, nextId = 0;
const timers = new Map(), frames = new Map();
function node() {
  const classes = new Set();
  return { style: {}, clientHeight: 200, scrollHeight: 1000, scrollTop: input.scroll || 0,
    classList: { toggle(k, on) { on ? classes.add(k) : classes.delete(k); }, add(k) { classes.add(k); }, remove(k) { classes.delete(k); }, contains(k) { return classes.has(k); } },
    addEventListener() {}, getBoundingClientRect() { return { top: 0 }; },
    setPointerCapture() { this.captured = true; }, hasPointerCapture() { return this.captured; }, releasePointerCapture() { this.captured = false; },
    scrollBy(request) { this.effect = request; },
  };
}
const viewport = node(), track = node(), thumb = node();
track.querySelector = () => thumb;
const sandbox = { window: { matchMedia: () => ({ matches: reduced }) }, performance: { now: () => now },
  ResizeObserver: class { observe() {} },
  requestAnimationFrame(fn) { frames.set(++nextId, fn); return nextId; },
  setTimeout(fn, delay) { timers.set(++nextId, { fn, at: now + delay }); return nextId; },
  clearTimeout(id) { timers.delete(id); },
};
vm.runInNewContext(fs.readFileSync(path.resolve(__dirname, '../../../../src/core/scrollbar.js'), 'utf8'), sandbox);
const bar = new sandbox.window.Scrollbar(viewport, track, { autoHide: input.autoHide || false });
const out = [];
for (const action of input.actions) {
  now = action.now ?? now;
  reduced = action.reduced ?? reduced;
  viewport.effect = null;
  for (const [id, timer] of timers) if (timer.at <= now) { timers.delete(id); timer.fn(); }
  switch (action.type) {
    case 'update': viewport.clientHeight = action.viewport; viewport.scrollHeight = action.content; track.clientHeight = action.track; viewport.scrollTop = action.scroll; bar.update(); break;
    case 'scroll': viewport.scrollTop = action.scroll; bar.onScroll(); break;
    case 'wheel': bar.onWheel({ deltaY: action.delta, deltaMode: action.mode || 0 }); break;
    case 'trackWheel': bar.onTrackWheel({ deltaY: action.delta, deltaMode: action.mode || 0, preventDefault() {} }); break;
    case 'down': bar.onPointerDown({ button: action.right ? 2 : 0, target: action.thumb ? thumb : track, clientY: action.y, pointerId: 1 }); break;
    case 'move': bar.onPointerMove({ clientY: action.y }); break;
    case 'up': bar.onPointerUp({ pointerId: 1 }); break;
    case 'tick': { const pending = [...frames.values()]; frames.clear(); for (const frame of pending) frame(now); break; }
    case 'time': break;
    default: throw new Error('unknown action ' + action.type);
  }
  bar.render(now);
  out.push({ target: bar.target, size: bar.size.slice(), visible: bar.visible,
    active: track.classList.contains('is-scroll-active'), drag: bar.drag,
    geometry: [Number(/translateY\((.*)px\)/.exec(thumb.style.transform)[1]), parseFloat(thumb.style.height)],
    scroll: viewport.scrollTop, effect: viewport.effect,
  });
}
process.stdout.write(JSON.stringify(out));
