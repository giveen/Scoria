'use strict';

const { spawn } = require('node:child_process');
const fs = require('node:fs');
const fsp = require('node:fs/promises');
const path = require('node:path');
const { dialog, net } = require('electron');

const STORE_KEY = 'basalt';
const WINDOWS = process.platform === 'win32';
const BINARY = WINDOWS ? 'basalt.exe' : 'basalt';
const MAX_LOGS = 40;
const READY_TIMEOUT_MS = 90000;
const POLL_MS = 400;

function parsePrometheus(text) {
 const raw = new Map();
 const maxMap = new Map();
 const lines = String(text || '').split(/\r?\n/);
 let sampleCount = 0;
 for (const line of lines) {
  const trimmed = line.trim();
  if (!trimmed || trimmed.startsWith('#')) continue;
  const match = trimmed.match(/^([a-zA-Z_:][a-zA-Z0-9_:]*)(?:\{([^}]*)\})?\s+([+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?|NaN|[+-]?Inf)(?:\s+\S+)?$/);
  if (!match) continue;
  const [, name, , valStr] = match;
  const val = Number(valStr);
  if (!Number.isFinite(val)) continue;
  sampleCount++;
  raw.set(name, (raw.get(name) || 0) + val);
  maxMap.set(name, Math.max(maxMap.has(name) ? maxMap.get(name) : -Infinity, val));
 }
 const get = (name, fallback = null) => (raw.has(name) ? raw.get(name) : fallback);
 const getMax = (name, fallback = null) => (maxMap.has(name) ? maxMap.get(name) : fallback);
 const ttftCount = get('basalt_time_to_first_token_seconds_count', 0);
 const ttftSum = get('basalt_time_to_first_token_seconds_sum', 0);
 return {
  sampleCount,
  decodeTps: get('basalt_decode_tokens_per_second'),
  prefillTps: get('basalt_prefill_tokens_per_second'),
  running: get('basalt_requests_running'),
  waiting: get('basalt_requests_waiting'),
  promptTokens: get('basalt_prompt_tokens_total'),
  genTokens: get('basalt_generation_tokens_total'),
  prefixHitTokens: get('basalt_prefix_cache_hit_tokens_total'),
  cacheParked: get('basalt_conversation_cache_parked'),
  cacheBytes: get('basalt_conversation_cache_bytes'),
  gpuMemUsedBytes: get('basalt_gpu_memory_used_bytes'),
  gpuMemTotalBytes: get('basalt_gpu_memory_total_bytes'),
  gpuUtilRatio: getMax('basalt_gpu_utilization_ratio'),
  gpuTempC: getMax('basalt_gpu_temperature_celsius'),
  gpuPowerWatts: get('basalt_gpu_power_watts'),
  ramUsedBytes: get('basalt_ram_used_bytes'),
  ramTotalBytes: get('basalt_ram_total_bytes'),
  ttftAvgMs: ttftCount > 0 ? (ttftSum / ttftCount) * 1000 : null,
 };
}

function exePath(dir) {
 if (!dir) return '';
 const candidates = [
  path.join(dir, 'bin', BINARY),
  path.join(dir, 'build', 'bin', BINARY),
  path.join(dir, BINARY),
 ];
 if (WINDOWS) candidates.push(path.join(dir, 'bin', 'basalt.cmd'), path.join(dir, 'basalt.cmd'));
 return candidates.find(p => fs.existsSync(p)) || '';
}

async function readConfigMeta(file) {
 try {
  const raw = await fsp.readFile(file, 'utf8');
  const data = JSON.parse(raw);
  if (!data || typeof data !== 'object') return null;
  if (!Array.isArray(data.models) && !data.server) return null;
  const host = String(data.server?.host || '127.0.0.1').trim() || '127.0.0.1';
  const connectHost = host === '0.0.0.0' || host === '::' ? '127.0.0.1' : host;
  const port = Number(data.server?.port) || 8080;
  const models = Array.isArray(data.models) ? data.models : [];
  const maxContext = models.reduce((max, m) => Math.max(max, Number(m['max-context'] || m.context || 0)), 0);
  return {
   file,
   name: path.basename(file),
   address: `http://${connectHost}:${port}`,
   host,
   port,
   modelsCount: models.length,
   maxContext,
  };
 } catch {
  return null;
 }
}

async function scanConfigs(dir) {
 if (!dir) return [];
 const dirs = [dir, path.join(dir, 'configs')];
 const found = [];
 const seen = new Set();
 for (const folder of dirs) {
  let entries;
  try { entries = await fsp.readdir(folder, { withFileTypes: true }); } catch { continue; }
  for (const entry of entries) {
   if (!entry.isFile() || !entry.name.endsWith('.json') || entry.name.endsWith('.totals.json')) continue;
   const full = path.join(folder, entry.name);
   if (seen.has(full)) continue;
   const meta = await readConfigMeta(full);
   if (meta) {
    seen.add(full);
    found.push(meta);
   }
  }
 }
 return found.sort((a, b) => a.name.localeCompare(b.name));
}

class BasaltManager {
 constructor() {
  this.store = null;
  this.onChanged = () => {};
  this.dir = '';
  this.config = '';
  this.child = null;
  this.pid = 0;
  this.state = 'stopped'; // 'stopped' | 'starting' | 'running' | 'error'
  this.address = '';
  this.error = '';
  this.logs = [];
  this.pollTimer = 0;
 }

 async setup({ store, onChanged }) {
  this.store = store;
  if (typeof onChanged === 'function') this.onChanged = onChanged;
  const saved = await this.store.read(STORE_KEY).catch(() => null);
  if (saved && typeof saved === 'object') {
   this.dir = String(saved.dir || '').trim();
   this.config = String(saved.config || '').trim();
  }
 }

 async persist() {
  if (!this.store) return;
  await this.store.write(STORE_KEY, { dir: this.dir, config: this.config }).catch(() => {});
 }

 emit() {
  this.status().then(s => this.onChanged(s)).catch(() => {});
 }

 async inspect(dir = this.dir, config = this.config) {
  const cleanDir = String(dir || '').trim();
  let cleanConfig = String(config || '').trim();
  const binary = exePath(cleanDir);
  const configs = await scanConfigs(cleanDir);
  if (cleanConfig && !path.isAbsolute(cleanConfig) && cleanDir) {
   cleanConfig = path.join(cleanDir, cleanConfig);
  }
  const selected = (cleanConfig && await readConfigMeta(cleanConfig)) || configs[0] || null;
  return {
   dir: cleanDir,
   binary,
   hasBinary: !!binary,
   configs,
   selected,
   config: selected ? selected.file : cleanConfig,
   address: selected ? selected.address : this.address,
  };
 }

 async setPaths({ dir, config }) {
  if (dir !== undefined) this.dir = String(dir || '').trim();
  if (config !== undefined) this.config = String(config || '').trim();
  await this.persist();
  const info = await this.inspect(this.dir, this.config);
  if (info.selected && !this.config) {
   this.config = info.selected.file;
   await this.persist();
  }
  this.emit();
  return this.status();
 }

 async status() {
  const info = await this.inspect(this.dir, this.config);
  return {
   state: this.state,
   running: this.state === 'running',
   starting: this.state === 'starting',
   pid: this.pid,
   dir: this.dir,
   config: info.config,
   hasBinary: info.hasBinary,
   binary: info.binary,
   configs: info.configs,
   selected: info.selected,
   address: this.state === 'running' || this.state === 'starting' ? this.address : (info.address || ''),
   error: this.error,
   logs: this.logs.slice(-12),
  };
 }

 async pickDir(parentWindow) {
  const res = await dialog.showOpenDialog(parentWindow || undefined, {
   properties: ['openDirectory'],
   defaultPath: this.dir || undefined,
  });
  if (res.canceled || !res.filePaths?.[0]) return null;
  const nextDir = res.filePaths[0];
  const info = await this.inspect(nextDir, '');
  this.dir = nextDir;
  this.config = info.selected ? info.selected.file : '';
  await this.persist();
  this.emit();
  return this.status();
 }

 async pickConfig(parentWindow, dir) {
  const base = String(dir || this.dir || '').trim();
  const res = await dialog.showOpenDialog(parentWindow || undefined, {
   properties: ['openFile'],
   defaultPath: base || undefined,
   filters: [{ name: 'Basalt Config', extensions: ['json'] }],
  });
  if (res.canceled || !res.filePaths?.[0]) return null;
  this.config = res.filePaths[0];
  if (!this.dir) this.dir = path.dirname(this.config);
  await this.persist();
  this.emit();
  return this.status();
 }

 async probe(address) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 3000);
  try {
   const res = await net.fetch(`${address}/v1/models`, { method: 'GET', signal: controller.signal });
   return res.ok;
  } catch {
   return false;
  } finally {
   clearTimeout(timer);
  }
 }

 async fetchText(url) {
  const fetcher = typeof net?.fetch === 'function' ? net.fetch.bind(net) : fetch;
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 3000);
  try {
   const res = await fetcher(url, {
    method: 'GET',
    headers: { Accept: 'text/plain; version=0.0.4, text/plain' },
    signal: controller.signal,
   });
   if (!res.ok) throw new Error(`HTTP ${res.status}`);
   return await res.text();
  } finally {
   clearTimeout(timer);
  }
 }

 async metrics(address) {
  const target = String(address || this.address || '').trim().replace(/\/+$/, '');
  if (!target) return { ok: false, error: 'no-address' };
  try {
   const text = await this.fetchText(`${target}/metrics?format=prometheus`);
   const metrics = parsePrometheus(text);
   return { ok: true, address: target, metrics };
  } catch (err) {
   return { ok: false, address: target, error: err?.message || 'unreachable' };
  }
 }

 async requestJson(address, route, { method = 'GET', body, timeoutMs = 5000 } = {}) {
  const target = String(address || this.address || '').trim().replace(/\/+$/, '');
  if (!target) return { ok: false, error: 'no-address' };
  const fetcher = typeof net?.fetch === 'function' ? net.fetch.bind(net) : fetch;
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
   const init = { method, headers: { Accept: 'application/json' }, signal: controller.signal };
   if (body !== undefined) {
    init.headers['Content-Type'] = 'application/json';
    init.body = JSON.stringify(body);
   }
   const res = await fetcher(`${target}${route}`, init);
   const data = await res.json().catch(() => null);
   if (!res.ok) return { ok: false, status: res.status, error: data?.error?.message || `HTTP ${res.status}`, data };
   return { ok: true, address: target, data };
  } catch (err) {
   return { ok: false, address: target, error: err?.message || 'unreachable' };
  } finally {
   clearTimeout(timer);
  }
 }

 async serverStatus(address) {
  return this.requestJson(address, '/v1/status', { timeoutMs: 3000 });
 }

 async loadModel(address, model) {
  const body = model ? { model } : {};
  return this.requestJson(address, '/v1/load', { method: 'POST', body, timeoutMs: 120000 });
 }

 async unloadModel(address, model) {
  const body = model ? { model } : {};
  return this.requestJson(address, '/v1/unload', { method: 'POST', body, timeoutMs: 15000 });
 }

 async setVram(address, reserveMib) {
  const value = reserveMib === null || reserveMib === '' ? null : Math.max(0, Math.round(Number(reserveMib)));
  if (value !== null && !Number.isFinite(value)) return { ok: false, error: 'invalid-vram' };
  return this.requestJson(address, '/v1/vram', { method: 'POST', body: { reserve_mib: value }, timeoutMs: 10000 });
 }

 async tokenize(address, content) {
  const res = await this.requestJson(address, '/tokenize', { method: 'POST', body: { content: String(content || '') }, timeoutMs: 3000 });
  if (!res.ok || !Array.isArray(res.data?.tokens)) return { ok: false, error: res.error || 'tokenize-failed' };
  return { ok: true, count: res.data.tokens.length };
 }

 async launch({ dir, config } = {}) {
  if (dir !== undefined) this.dir = String(dir || '').trim();
  if (config !== undefined) this.config = String(config || '').trim();
  await this.persist();

  const info = await this.inspect(this.dir, this.config);
  if (!info.hasBinary) {
   this.state = 'error';
   this.error = `Basalt binary not found in ${this.dir || '(no directory)'} (expected bin/${BINARY}).`;
   this.emit();
   return this.status();
  }
  if (!info.config || !fs.existsSync(info.config)) {
   this.state = 'error';
   this.error = 'Select a valid Basalt config.json file before launching.';
   this.emit();
   return this.status();
  }

  await this.stop(true);
  this.logs = [];
  this.error = '';
  this.address = info.selected?.address || 'http://127.0.0.1:8080';
  this.state = 'starting';

  let child;
  try {
   child = spawn(info.binary, ['serve', '--config', info.config], {
    cwd: this.dir,
    stdio: ['ignore', 'pipe', 'pipe'],
    windowsHide: true,
    shell: WINDOWS && /\.cmd$/i.test(info.binary),
    detached: !WINDOWS,
   });
  } catch (err) {
   this.state = 'error';
   this.error = err?.message || String(err);
   this.emit();
   return this.status();
  }

  this.child = child;
  this.pid = child.pid || 0;
  this.emit();

  const pushLog = chunk => {
   const lines = String(chunk).split(/\r?\n/).filter(Boolean);
   if (lines.length) this.logs = [...this.logs, ...lines].slice(-MAX_LOGS);
  };
  child.stdout?.on('data', pushLog);
  child.stderr?.on('data', pushLog);
  child.on('exit', (code, signal) => {
   if (this.child !== child) return;
   this.child = null;
   this.pid = 0;
   clearTimeout(this.pollTimer);
   if (this.state === 'starting' || (code !== 0 && code !== null && this.state === 'running')) {
    this.state = 'error';
    const tail = this.logs.slice(-3).join('\n');
    this.error = `Basalt exited (${signal || code})${tail ? `:\n${tail}` : ''}`;
   } else if (this.state !== 'error') {
    this.state = 'stopped';
   }
   this.emit();
  });

  const deadline = Date.now() + READY_TIMEOUT_MS;
  const poll = async () => {
   if (this.child !== child || this.state !== 'starting') return;
   // The deadline is checked before waiting on the server, so a probe cannot pass it unnoticed.
   if (Date.now() >= deadline) {
    this.state = 'error';
    this.error = `Timed out waiting for Basalt at ${this.address}`;
    this.emit();
    return;
   }
   if (await this.probe(this.address)) {
    this.state = 'running';
    this.error = '';
    this.emit();
    return;
   }
   this.pollTimer = setTimeout(poll, POLL_MS);
  };
  this.pollTimer = setTimeout(poll, POLL_MS);

  return this.status();
 }

 async stop(silent = false) {
  clearTimeout(this.pollTimer);
  const child = this.child;
  this.child = null;
  this.pid = 0;
  if (child && child.exitCode === null) {
   await new Promise(resolve => {
    let done = false;
    const finish = () => { if (!done) { done = true; resolve(); } };
    const timer = setTimeout(() => {
     try {
      if (WINDOWS) spawn('taskkill', ['/pid', String(child.pid), '/T', '/F'], { windowsHide: true, stdio: 'ignore' });
      else process.kill(-child.pid, 'SIGKILL');
     } catch {
      try { child.kill('SIGKILL'); } catch {}
     }
     finish();
    }, 3000);
    child.once('exit', () => { clearTimeout(timer); finish(); });
    try {
     if (!WINDOWS) process.kill(-child.pid, 'SIGTERM');
     else child.kill('SIGTERM');
    } catch {
     clearTimeout(timer);
     finish();
    }
   });
  }
  this.state = 'stopped';
  if (!silent) this.emit();
  return this.status();
 }

 async shutdown() {
  await this.stop(true);
 }
}

module.exports = new BasaltManager();
module.exports.BasaltManager = BasaltManager;
module.exports.scanConfigs = scanConfigs;
module.exports.readConfigMeta = readConfigMeta;
module.exports.parsePrometheus = parsePrometheus;
