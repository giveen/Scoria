(() => {
'use strict';
const { GOAL_ROUNDS, userContent, ANCHOR_GAP, ASK, BOTTOM_SHOW, COMPACT, CONTEXT, COPIED_TIME, Conversation, DESK, Desk, FINISH_NOTES, FOLLOW_DISTANCE, FOLLOW_SPRING, FORMAT_GUIDE, FOR_MESSAGE, FUSE_NOTE, HOLD, JUMP, LATER, LEAVE, LINE, LOCK_FADE, MEMORY, PAD, PICTURES, PIN_TIME, RECORD, ROUTINE, RULE_ANSWER, RULE_FREE, RULE_NOTES, SCROLL_MEMORY, SKILL, STACK, SWITCH, TASK_SHOWN, THINK, TITLE_INPUT, TITLE_PROMPT, TOOL_NOTES, TRIM_DELAY, UNDONE, VISUAL_CHECK, WARM_CHATS, addUp, assistantStep, blocks, collapse, compactRoom, cut, cuttable, drop, dropped, estimate, exact, flat, imageStep, join, keptSpan, keptTurns, messagesCount, parts, pieces, reducedMotion, replyText, ruleError, samePath, settle, sharedKinds, slim, snapshot, spend, splitQuotes, stamp, sweeps, tailOf, tokens, transcript, unsigned, withNote, withPictures, nextUseSeq } = window._ChatHelpers;
class Chat {
 constructor({ main, thread, bottom, settings, library, onChange, onList, onUnload = null, onRecall = null, onNotes = null, onLeave = null, onPredict = null, onPlan = null }) {
  this.main = main;
  this.thread = thread;
  this.bottom = bottom;
  this.settings = settings;
  this.library = library;
  this.onChange = onChange;
  this.onList = onList;
  this.onUnload = onUnload;
  this.onRecall = onRecall;
  this.onNotes = onNotes;
  // Told when what the top of a chat shows of its plan may have changed: the plan itself, or the agent waiting for the user.
  this.onPlan = onPlan;
  // Told of a chat about to leave the screen or to lock, while its key is still at hand.
  this.onLeave = onLeave;
  // Told when a chat's prediction of the next message has come or gone; a chat with nobody to tell asks for none.
  this.onPredict = onPredict;
  this.conversations = new Map();
  this.scrollMemory = new Map();
  this.nodes = new WeakMap();
  this.warmLimit = WARM_CHATS;
  this.trimTimer = 0;
  this.active = null;
  this.draft = null;
  this.opening = 0;
  this.tools = 0;
  this.follow = true;
  this.lastTop = 0;
  this.followFrame = 0;
  this.followLast = 0;
  this.followPos = 0;
  this.followVel = 0;
  this.followMoving = false;
  this.jumpFrame = 0;
  this.followStep = this.followStep.bind(this);
  this.pinUntil = 0;
  const resized = () => {
   if (this.follow && this.busy) this.followBottom();
   else if (this.follow && performance.now() < this.pinUntil) this.pin();
   this.syncBottom();
  };
  this.resize = new ResizeObserver(resized);
  // While a reply of the chat on screen is being written out, the chat glides after it to its end by itself.
  window.ThreadWindow?.follow(thread, () => this.follow && !!this.active?.list?.querySelector(':scope > .is-streaming'));
  // The room under the list is the composer's (composer-space.js): it grows and shrinks without the list changing size.
  main.addEventListener('composer-space', resized);
  thread.addEventListener('scroll', () => this.onScroll());
  thread.addEventListener('click', event => this.onClick(event));
  // Live widgets in the replies (blocks.js): what a widget keeps goes into its message; its words go to the agent as
  // the user's own; its links open in the built-in browser.
  thread.addEventListener('block-state', event => this.onWidget(event));
  thread.addEventListener('block-say', event => { const text = String(event.detail?.text || '').trim(); if (text && this.active && !this.active.locked) this.send(text); });
  thread.addEventListener('block-link', event => {
   const url = String(event.detail?.url || '');
   if (!/^https?:\/\//i.test(url)) return;
   const panel = this.browserOf(this.active);
   if (panel?.newTab) { panel.setOpen(true); panel.newTab(url); }
   else window.open(url, '_blank', 'noopener');
  });
  thread.addEventListener('diagram-edit', event => this.onDiagramEdit(event));
  thread.addEventListener('stats-remove', event => this.onStatsRemove(event));
  bottom.addEventListener('scroll-bottom', () => this.scrollToBottom());
  this.rowGlide = new RowGlide(thread);
  this.workspaceMode = 'ghost';
  this.unsubBrowser = window.BrowserPanel?.subscribe?.((panel, event) => {
   if (event.type === 'control') this.onBrowserControl(panel, event);
  }) || null;
  this.activate(this.newDraft(thread.querySelector('.thread-list') || undefined));
  // Another window (or a browser on the network, through web-bridge) wrote this chat: while no reply
  // is running here, its saved words are read back the same as a reopening would. Own saves compare
  // equal by fingerprint and are let be — no flicker for writing here.
  this.library.store?.onChange?.(key => this.mirrorChanged(key));
 }

 mirrorChanged(key) {
  if (!String(key || '').startsWith('chats/')) return;
  const conv = this.conversations.get(key.slice(6));
  if (!conv || conv.turn || conv.locked || conv.loading || conv.helperOf) return;
  clearTimeout(conv.mirrorTimer);
  conv.mirrorTimer = setTimeout(() => this.mirrorReload(conv).catch(() => {}), 500);
 }

 async mirrorReload(conv) {
  if (conv.turn || conv.locked || conv.helperOf) return;
  const held = await this.library.conversation(conv.id).catch(() => null);
  if (!held || conv.turn) return;
  const fingerprint = messages => { try { return JSON.stringify(messages || []); } catch { return ''; } };
  if (fingerprint(held.messages) === fingerprint(conv.messages)) return;
  conv.messages = held.messages;
  conv.tokens = held.tokens;
  conv.real = held.tokens;
  conv.goal = held.goal || null;
  this.hydrateSlotStates?.(conv);
  this.restore(conv);
  this.onChange?.();
 }

 isPlainChat(conv = this.active) {
  if (conv?.record) return conv.record.kind === 'chat';
  return this.workspaceMode === 'chat';
 }

 chatTools(conv = this.active) {
  return this.chatToolsFor(conv, this.config(conv));
 }

 chatToolsFor(conv, config) {
  if (!config?.tools) return [];
  const allow = new Set();
  if (AgentTools.available) { allow.add('web_search'); allow.add('fetch_url'); }
  if (conv?.pad || this.library?.notes) allow.add('notepad');
  if (Routines.available) allow.add('routine');
  if (window.CalendarAgent && AgentTools.schemas.some(tool => tool.function.name === 'calendar')) allow.add('calendar');
  if (Memory.on) allow.add('memory');
  for (const tool of AgentTools.schemas) {
   if (tool.function.name.startsWith('mcp__') || tool.function.name.startsWith('mcp_')) allow.add(tool.function.name);
  }
  return AgentTools.schemas.filter(tool => allow.has(tool.function.name));
 }

 // Active model slots in Chat mode: empty array when single-model, 2..MAX_MODELS objects `{ id, model, effort, speed }` when multi-model.
 slotsOf(conv = this.active) {
  if (!conv || !this.isPlainChat(conv) || window.openghost?.quick || !window.MultiChat) return [];
  const raw = conv.record ? conv.record.models : conv.models;
  return MultiChat.normalizeSlots(raw, this.settings);
 }

 isMulti(conv = this.active) {
  return this.slotsOf(conv).length >= 2;
 }


 activeTools(conv) {
  if (this.agent(conv)) return this.toolSchemas(conv);
  if (this.isPlainChat(conv)) {
   const list = this.chatTools(conv);
   return list.length ? list : null;
  }
  return null;
 }

 get busy() {
  return !!this.active?.turn;
 }

 get mode() { return this.modeOf(this.active); }

 modeOf(conv) {
  const mode = conv?.record?.mode || conv?.mode || this.settings.mode;
  return ['ask', 'auto', 'full'].includes(mode) ? mode : 'ask';
 }

 setMode(mode) {
  const conv = this.active;
  if (!conv || conv.locked || !['ask', 'auto', 'full'].includes(mode)) return false;
  conv.mode = mode;
  if (conv.record) this.library.update(conv.id, { mode });
  this.onModeChange(conv);
  this.onChange();
  return true;
 }

 get model() {
  return this.modelOf(this.active);
 }

 modelOf(conv) {
  return this.settings.resolve(conv?.record?.model || conv?.model);
 }

 config(conv) {
  // Existing chats without the field keep their pre-update preference until it is migrated by load().
  const preferred = conv?.record?.effort || conv?.effort || (conv?.record ? this.settings.legacyEffort : '') || '';
  const config = this.settings.configFor(this.modelOf(conv), preferred);
  const wanted = conv?.record?.speed || conv?.speed || 'standard';
  return { ...config, speed: config.fast && wanted === 'fast' ? 'fast' : 'standard', cwd: this.library?.cwdOf ? this.cwd(conv) : '', mode: this.modeOf(conv), temporary: !!conv.record?.temporary };
 }

 get speed() { return this.config(this.active).speed; }

 setSpeed(value) {
  const conv = this.active;
  if (!conv || conv.turn || conv.locked || !['standard', 'fast'].includes(value)) return false;
  if (value === 'fast' && !this.config(conv).fast) return false;
  if (conv.record) {
   if (conv.record.speed === value) return true;
   this.library.update(conv.id, { speed: value });
  } else conv.speed = value;
  this.onChange();
  return true;
 }

 get effort() {
  return this.config(this.active).effort;
 }

 setEffort(value) {
  const conv = this.active;
  if (!conv || conv.turn || conv.locked) return false;
  const config = this.settings.configFor(this.modelOf(conv), value);
  if (!config.efforts?.includes(value)) return false;
  if (conv.record) {
   if (conv.record.effort === value) return true;
   this.library.update(conv.id, { effort: value });
  } else {
   if (conv.effort === value) return true;
   conv.effort = value;
  }
  this.onChange();
  return true;
 }

 // How far the chat saves (economy.js): the size in tokens it is summarized at, 0 when it doesn't. A chat keeps the size
 // it was given; one not sent yet has the size new chats get, and a chat from before economy saves nothing.
 economyOf(conv = this.active) {
  const own = conv?.record ? conv.record.economy : conv?.economy ?? window.Economy?.value;
  return Math.max(0, Math.round(Number(own) || 0));
 }

 // The chat on screen saves down to `value` tokens (0: not at all), and new chats will too.
 setEconomy(value) {
  const conv = this.active, size = Math.max(0, Math.round(Number(value) || 0));
  if (!conv || conv.locked || !Number.isFinite(Number(value))) return false;
  window.Economy?.set(size);
  if (this.economyOf(conv) === size && !this.ghostOf(conv)) return true;
  if (conv.record) this.library.update(conv.id, { economy: size, ghost: 0 });
  else Object.assign(conv, { economy: size, ghost: 0 });
  this.onChange();
  return true;
 }

 // What every request of this chat carries before anything said in it, which no summary makes smaller: the instructions
 // and the tools, the user's own instructions and files, the project's AGENTS.md, the memory and the chat's private
 // record. Economy (economy.js) keeps the chat's limit far enough above it to leave room for the work. Counted as the
 // app counts, corrected by how its counts of this chat compared with the provider's.
 countBase(conv, system) {
  const tools = this.activeTools(conv);
  const size = estimate(system) + estimate(this.notes(conv, [])) + Math.ceil(JSON.stringify(tools || []).length / CONTEXT.chars) + UserContext.pictures().length * CONTEXT.image;
  return Math.ceil(size * (conv.ratio || 1));
 }

 async baseOf(conv) {
  const system = (await this.system(conv)).map(content => ({ role: 'system', content }));
  conv.base = this.countBase(conv, system);
  const cfg = this.config(conv);
  if (cfg.provider === 'basalt' && window.openghost?.basalt?.tokenize) {
   const addr = this.settings.keys?.basalt || '';
   if (addr) {
    const text = [...system, ...this.notes(conv, [])].map(m => m.content).filter(Boolean).join('\n\n');
    const tok = await window.openghost.basalt.tokenize(addr, text).catch(() => null);
    if (tok?.ok && Number.isFinite(tok.count)) {
     const tools = this.activeTools(conv);
     const toolTokens = Math.ceil(JSON.stringify(tools || []).length / CONTEXT.chars);
     conv.base = tok.count + toolTokens + UserContext.pictures().length * CONTEXT.image;
    }
   }
  }
  return conv.base;
 }

 // How much of its model's window the chat may fill before it is summarized, and why (economy.js). `room` is the window
 // everything about a summary is measured by: the model's own, or in economy the one its limit is the usual share of.
 span(conv, config = this.config(conv)) {
  const size = this.settings.windowOf(config.id), value = this.economyOf(conv);
  const plan = window.Economy?.limit(this.settings.find(config.id), value, size, conv.base || 0) || { limit: Math.floor(size * (1 - CONTEXT.reserve)), window: size, on: false };
  plan.room = plan.on ? Math.floor(plan.limit / (1 - CONTEXT.reserve)) : size;
  return plan;
 }

 // How large the next request will be, as far as the app can tell. It knows the size of the last one from the provider;
 // what came after it (tool results, notes) it counts itself, by characters, and corrects that by how its counts of this
 // chat's requests compared with the provider's. Only economy asks: it has a price step to stay under.
 ahead(conv, used, plan) {
  if (!plan.on) return used;
  const guessed = Math.max(0, used - (conv.real || 0));
  return Math.ceil(used + guessed * ((conv.ratio || 1) - 1));
 }

 // Whether the chat has turns no summary covers yet: a new model would need them compacted first.
 hasHistory(conv = this.active) {
  const messages = conv?.messages || [], last = messages.findLastIndex(entry => entry.role === 'compact' && !entry.slot);
  return messages.slice(last + 1).some(entry => entry.role === 'user' || entry.role === 'assistant' || entry.role === 'multi');
 }

 setModel(id) {
  const conv = this.active;
  if (!conv || conv.turn || id === this.modelOf(conv)) return;
  const from = this.modelOf(conv);
  if (conv.record) this.library.update(conv.id, { model: id });
  else conv.model = id;
  this.settings.setModel(id);
  this.onChange();
  this.ruleModel(conv, from, id);
 }

 // Who writes the summary when a chat moves to another model. The new one, when it reads at least as much as the one in
 // use: the one in use may be out of credit, which is often why the chat moves. Otherwise the one in use, which the chat
 // already fits.
 summarizerFor(id, conv = this.active) {
  const now = this.modelOf(conv);
  return this.settings.windowOf(id) >= this.settings.windowOf(now) ? id : now;
 }

 // The chat moves to another model through a summary. On a failed summary it stays with the model it had.
 switchModel(id) {
  const conv = this.active;
  if (!conv?.record || conv.turn || id === this.modelOf(conv)) return;
  if (!this.hasHistory(conv)) { this.setModel(id); return; }
  const previous = this.modelOf(conv);
  const turn = this.begin(conv, this.settings.configFor(this.summarizerFor(id, conv), this.config(conv).effort));
  turn.switch = previous;
  this.library.update(conv.id, { model: id });
  this.settings.setModel(id);
  this.summarize(conv, turn);
  this.ruleModel(conv, previous, id);
 }

 // Whether the chat on screen can be compacted now: it has turns no summary covers yet, and nothing is being written.
 get canCompact() {
  const conv = this.active;
  return !!conv?.record && !conv.turn && !conv.locked && this.hasHistory(conv);
 }

 // Whether the chat on screen has anything to count: a message in it, and no reply being written.
 get canStats() {
  const conv = this.active;
  return !!conv?.record && !conv.turn && !conv.locked && conv.messages.some(entry => entry.role === 'user' || entry.role === 'assistant' || entry.role === 'multi');
 }

 // How full the chat's context is, out of its model's window, from 0 to 1.
 get fill() {
  const conv = this.active;
  if (!conv?.record) return 0;
  const slots = this.slotsOf(conv);
  if (slots.length >= 2) {
   return Math.max(0, ...slots.map(slot => this.slotContextInfo(conv, slot).fill));
  }
  return Math.min(1, (conv.tokens || 0) / this.span(conv).room);
 }

 // Compacts the chat on screen on the user's word: the same summary a full window brings, shown the same way.
 compactNow() {
  const conv = this.active;
  if (!this.canCompact) return false;
  let config = this.config(conv);
  const slots = this.slotsOf(conv);
  if (slots.length >= 2) {
   const ready = slots.map(s => this.slotConfig(conv, s)).filter(c => c.ready);
   ready.sort((a, b) => this.settings.windowOf(b.id) - this.settings.windowOf(a.id));
   if (ready.length) config = ready[0];
  }
  if (!config.ready) {
   this.settings.open(I18n.t('settings.key.needed'), config.provider);
   return false;
  }
  const turn = this.begin(conv, config);
  turn.compacting = true;
  this.summarize(conv, turn);
  return true;
 }

 // A turn with nothing of its own to say, only the summary's line in the chat. Messages sent meanwhile wait and go right after it.
 summarize(conv, turn) {
  turn.quiet = true;
  this.openPart(conv, turn);
  const view = turn.part.view;
  view.status.remove();
  view.el.hidden = true;
  this.follow = true;
  this.onChange();
  this.drive(conv, turn);
  this.followBottom();
 }

 get activeId() {
  return this.active?.id || '';
 }

 get folder() {
  return this.active && !this.active.record ? this.active.folder : null;
 }

 // A new chat not written in yet: it has no place in the list until its first message, only a stand-in row.
 get isDraft() {
  return !!this.active && !this.active.record;
 }

 isBusy(id) {
  return !!this.conversations.get(id)?.turn;
 }

 // A reply came while the chat was not on screen. Kept with the chat in the list too, so it is still marked after a restart.
 isUnread(id) {
  return !!(this.conversations.get(id)?.unread || this.library.chat(id)?.unread);
 }

 setFolder(folder) {
  if (!this.active || this.active.record) return;
  this.active.folder = folder;
  this.onChange();
 }

 newDraft(list) {
  const draft = this.draft = new Conversation(null, list);
  draft.kind = this.workspaceMode === 'chat' ? 'chat' : '';
  draft.mode = this.modeOf(draft);
  draft.model = this.settings.resolve();
  return draft;
 }

 // A temporary chat: a draft that is never kept. Its record stays off the library index, so nothing of it
 // reaches the disk (every save path keys off the index), and memory stays off for it by construction.
 newTemporary() {
  const plain = this.workspaceMode === 'chat';
  const draft = this.draft && (this.draft.kind || '') === (plain ? 'chat' : '') && !this.draft.record ? this.draft : this.newDraft();
  draft.kind = plain ? 'chat' : '';
  draft.folder = null;
  draft.temporaryDraft = true;
  draft.model = this.settings.resolve();
  draft.effort = '';
  draft.speed = 'standard';
  draft.models = null;
  draft.slotState = new Map();
  this.opening++;
  this.activate(draft);
  this.onChange();
 }

 // Keeping a temporary chat gives it the index place it never took, and saves what it holds so far.
 keepTemporary() {
  const conv = this.active;
  if (!conv?.record?.temporary) return;
  const first = conv.messages.find(message => message.role === 'user');
  if (first?.text) conv.record.title = first.text.trim().split(/\s+/).slice(0, 8).join(' ').slice(0, 60);
  conv.record.named = !!conv.record.title;
  this.library.adopt(conv.record);
  conv.temporaryDraft = false;
  this.save(conv);
  this.onChange();
 }

 removeAllChats() {
  for (const chat of [...this.library.chats]) this.remove(chat.id);
  this.library.removeAll();
  this.newChat(null);
 }

 newChat(folder = null) {
  const plain = this.workspaceMode === 'chat', wantKind = plain ? 'chat' : '';
  const draft = this.draft && (this.draft.kind || '') === wantKind ? this.draft : this.newDraft();
  draft.kind = wantKind;
  draft.temporaryDraft = false;
  draft.folder = plain ? null : folder;
  draft.model = this.settings.resolve();
  draft.effort = '';
  draft.speed = 'standard';
  draft.models = null;
  draft.slotState = new Map();
  this.opening++;
  this.activate(draft);
  this.onChange();
 }

 open(id, { pane = false } = {}) {
  if (this.workspace && !pane) return this.workspace.select(id);
  const shown = this.workspace?.viewOfId(id);
  if (shown && shown !== this) { this.workspace.focus(shown); return Promise.resolve(); }
  if (this.active?.id === id) return Promise.resolve();
  const token = ++this.opening;
  let conv = this.conversations.get(id);
  if (!conv) {
   const record = this.library.chat(id);
   if (!record) return Promise.resolve();
   conv = new Conversation(record);
   const remembered = this.scrollMemory.get(id);
   if (remembered) { conv.scrollTop = remembered.scrollTop; conv.follow = remembered.follow; }
   this.conversations.set(id, conv);
   // A locked chat opens onto its lock screen; its messages are read only once the password is in.
   if (this.library.isLocked(id)) conv.locked = true;
   else {
    conv.loading = true;
    conv.ready = Promise.resolve(this.load(conv)).finally(() => {
     conv.loading = false;
     if (!this.viewOf(conv)) this.scheduleTrim();
    });
   }
  }
  // A chat that takes its time to be read does not leave the old one standing as if nothing was asked.
  const slow = conv.ready && setTimeout(() => { if (token === this.opening) this.showWait(true); }, HOLD.wait);
  return Promise.resolve(conv.ready).then(() => {
   clearTimeout(slow);
   if (token !== this.opening) return;
   const shown = this.workspace?.viewOfId(id);
   if (shown && shown !== this) { this.showWait(false); this.workspace.focus(shown); return; }
   this.activate(conv);
   this.onChange();
  });
 }

 // The ghost in the middle of the chat while a chat is on its way; what is on screen meanwhile steps back.
 showWait(on) {
  if (on === !!this.waitEl) return;
  this.main.classList.toggle('is-waiting', on);
  if (on) {
   this.waitEl = document.createElement('div');
   this.waitEl.className = 'thread-wait';
   this.waitEl.innerHTML = '<ghost-thinking></ghost-thinking>';
   this.thread.after(this.waitEl);
   return;
  }
  this.waitEl.remove();
  this.waitEl = null;
 }

 // A chat shown for the first time stays out of sight until it stands still: its drawings are laid out for the width
 // they now have, its pictures are in and its long messages are folded. Then it comes, already at its place.
 hold(conv, show) {
  const list = conv.list, started = performance.now();
  let height = -1, calm = 0;
  const pictures = () => [...list.querySelectorAll('img')].every(img => img.complete || img.loading === 'lazy');
  list.classList.add('is-settling');
  const step = () => {
   if (this.active !== conv) { list.classList.remove('is-settling'); return; }
   const now = list.offsetHeight, waited = performance.now() - started;
   calm = now === height ? calm + 1 : 0;
   height = now;
   if (conv.follow) this.pin();
   else this.thread.scrollTop = conv.scrollTop;
   this.lastTop = this.thread.scrollTop;
   if ((calm >= HOLD.calm && pictures()) || waited > HOLD.most) {
    list.classList.remove('is-settling');
    conv.seen = true;
    this.showWait(false);
    show();
    this.syncBottom();
    return;
   }
   if (waited > HOLD.wait) this.showWait(true);
   requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
 }

 // A chat's messages come with the notes kept beside it; a mini chat has none of its own.
 load(conv) {
  conv.mode = this.modeOf(conv);
  const plain = this.isPlainChat(conv);
   return Promise.all([this.library.conversation(conv.id), this.library.notes?.(conv.id), plain ? null : this.library.record?.(conv.id)]).then(([{ messages, tokens, goal }, pad, brief]) => {
   conv.messages = messages;
   conv.tokens = tokens;
   conv.real = tokens;
   conv.goal = goal || null;
   conv.pad = pad || null;
   conv.brief = plain ? '' : (brief || '');
   // Freeze the old application-wide preference once for a legacy chat. Never replace another chat's choice.
   if (conv.record && !conv.record.effort && this.settings.legacyEffort) this.library.update(conv.id, { effort: this.settings.legacyEffort });
   this.hydrateSlotStates?.(conv);
   this.restore(conv);
  });
 }

 isLocked(id) {
  const conv = this.conversations.get(id);
  return conv ? !!conv.locked : this.library.isLocked(id);
 }

 // Locks a protected chat: its view closes at once, and its messages leave memory as soon as no reply is being written into them.
 seal(conv, delay = 0) {
  conv.locked = true;
  const drop = () => {
   if (!conv.locked || conv.turn) return;
   this.disposeBrowserCard(conv, true);
   window.BrowserPanel?.releaseHeld?.(conv);
   this.library.relock(conv.id);
   conv.messages = [];
   conv.tokens = 0;
   conv.slotState?.clear?.();
   conv.pad = null;
   conv.brief = null;
   conv.ready = null;
   this.clearListContent(conv.list);
   if (!this.viewOf(conv)) this.scheduleTrim();
  };
  if (delay && !reducedMotion()) setTimeout(drop, delay);
  else drop();
 }

 lock(id) {
  const shown = this.workspace?.viewOfId(id);
  if (shown && shown !== this) return shown.lock(id);
  const conv = this.conversations.get(id);
  if (!conv || conv.locked || !this.library.isProtected(id)) return;
  if (conv === this.active) this.onLeave?.(conv);
  this.seal(conv, conv === this.active ? LOCK_FADE : 0);
  this.onChange();
 }

 // The password opens the chat; its messages are read again unless a reply still running kept them in memory.
 async unlock(id, password) {
  const shown = this.workspace?.viewOfId(id);
  if (shown && shown !== this) return shown.unlock(id, password);
  const conv = this.conversations.get(id);
  if (!conv?.locked) return true;
  if (!(await this.library.unlock(id, password))) return false;
  if (!conv.ready) {
   conv.loading = true;
   try {
    await (conv.ready = this.load(conv));
   } catch (error) {
    // Messages that would not open must never pass for an empty chat: a reply saved into it would overwrite them.
    conv.ready = null;
    this.library.relock(id);
    throw error;
   } finally {
    conv.loading = false;
   }
  }
  conv.locked = false;
  if (conv === this.active) {
   this.main.classList.toggle('is-empty', !conv.list.childElementCount);
   this.follow = true;
   this.pin();
   this.pinUntil = performance.now() + PIN_TIME;
  }
  this.onChange();
  return true;
 }

 // Setting a password locks the chat straight away, so the first thing its owner does is open it with the new password.
 async protect(id, password) {
  const shown = this.workspace?.viewOfId(id);
  if (shown && shown !== this) return shown.protect(id, password);
  const conv = this.conversations.get(id);
  if (conv?.turn || conv?.locked) return false;
  const loaded = conv?.ready ? { messages: conv.messages, tokens: conv.tokens } : null;
  if (!(await this.library.protect(id, password, loaded))) return false;
  if (conv === this.active) this.onLeave?.(conv);
  if (conv) this.seal(conv, conv === this.active ? LOCK_FADE : 0);
  this.onChange();
  return true;
 }

 async unprotect(id) {
  const shown = this.workspace?.viewOfId(id);
  if (shown && shown !== this) return shown.unprotect(id);
  const conv = this.conversations.get(id);
  if (!conv || conv.locked) return false;
  const done = await this.library.unprotect(id, conv.ready ? { messages: conv.messages, tokens: conv.tokens } : null);
  this.onChange();
  return done;
 }

 remove(id) {
  const shown = this.workspace?.viewOfId(id);
  if (shown && shown !== this) return shown.remove(id);
  const conv = this.conversations.get(id), record = this.library.chat(id);
  if (conv) {
   this.abort(conv);
   this.disposeBrowserCard(conv, true);
   window.BrowserPanel?.releaseHeld?.(conv);
   this.conversations.delete(id);
   Desk.forget(conv);
  }
  this.scrollMemory.delete(id);
  if (this.active?.id === id) {
   const folder = record && !this.library.isHome(record) && this.library.folders.find(item => samePath(item.path, record.folder));
   this.newChat(folder ? { path: folder.path, name: folder.name } : null);
  }
  if (conv) this.disposeList(conv);
 }

 removeFolder(path, ids) {
  for (const id of ids) this.remove(id);
  const gone = folder => folder && samePath(folder.path, path);
  if (this.active && !this.active.record && gone(this.active.folder)) this.newChat(null);
  if (this.draft && gone(this.draft.folder)) this.draft.folder = null;
 }

 attach(conv) {
  if (conv.list.isConnected) return;
  conv.list.classList.add('is-parked');
  this.thread.append(conv.list);
  this.onList?.(conv.list);
 }

 activate(conv) {
  const prev = this.active;
  if (prev === conv) return;
  this.stopFollow();
  this.rowGlide?.hide?.();
  this.anchor = null;
  if (prev) {
   this.onLeave?.(prev);
   prev.follow = this.follow;
   prev.scrollTop = this.thread.scrollTop;
   if (prev.record) {
    prev.usedAt = nextUseSeq();
    this.rememberScroll(prev);
   }
   prev.list.classList.add('is-parked');
   prev.browserCard?.syncPreviewRegistration?.();
   this.resize.unobserve(prev.list);
   // A protected chat locks again as soon as it is left.
   if (prev.record && !prev.locked && this.library.isProtected(prev.id)) this.seal(prev);
  }
  if (this.workspace && conv.list.parentElement !== this.thread) conv.list.remove();
  this.attach(conv);
  this.syncForks(conv);
  this.active = conv;
  conv.viewed = true;
  conv.usedAt = nextUseSeq();
  conv.unread = false;
  queueMicrotask(() => window.Notify?.look());
  // Once the chat is on screen: the list is drawn again when the mark goes.
  if (conv.record?.unread) queueMicrotask(() => this.library.update(conv.id, { unread: false }));
  conv.list.classList.remove('is-parked');
  this.resize.observe(conv.list);
  const empty = !conv.list.childElementCount;
  this.main.classList.toggle('is-empty', empty && !conv.locked);
  this.follow = conv.follow;
  if (conv.follow) this.pin();
  else this.thread.scrollTop = conv.scrollTop;
  this.lastTop = this.thread.scrollTop;
  this.pinUntil = performance.now() + PIN_TIME;
  const show = () => { if (prev?.list?.childElementCount && !empty && !reducedMotion()) conv.list.animate([{ opacity: 0, transform: 'translateY(8px)' }, { opacity: 1, transform: 'none' }], SWITCH); };
  // Seen before, empty, or being written into right now: it is there at once.
  if (empty || conv.seen || conv.turn || conv.locked) {
   if (!conv.locked) conv.seen = true;
   this.showWait(false);
   show();
  } else this.hold(conv, show);
  this.syncAsk();
  this.syncBottom();
  conv.browserCard?.onActivate?.();
  this.scheduleTrim();
 }

 // Lightweight scroll position cache so reopening an evicted chat restores where the user was reading.
 rememberScroll(conv) {
  if (!conv?.record || conv.locked || !conv.viewed) return;
  const id = conv.id;
  if (!id) return;
  this.scrollMemory.delete(id);
  this.scrollMemory.set(id, { scrollTop: conv.scrollTop || 0, follow: conv.follow !== false });
  if (this.scrollMemory.size > SCROLL_MEMORY) {
   const oldest = this.scrollMemory.keys().next().value;
   if (oldest !== undefined) this.scrollMemory.delete(oldest);
  }
 }

 // Whether a conversation is completely dormant and safe to unload from RAM and DOM.
 canEvict(conv) {
  if (!conv || !conv.record || !conv.id) return false;
  if (conv === this.active || this.viewOf(conv)) return false;
  if (this.workspace && [...this.workspace.views].some(view => view.active === conv)) return false;
  if (conv.loading || conv.pinnedByRoutine > 0) return false;
  if (conv.turn || conv.ask || Desk.seats.has(conv)) return false;
  if (this.jobsRunning(conv) || (conv.jobs || []).length > 0) return false;
  if (window.Helpers?.working?.(conv)?.length > 0) return false;
  if (window.Helpers?.unread?.(conv)?.length > 0) return false;
  if (conv.helperSave || (conv.helperOwed || []).length > 0) return false;
  if (window.MiniChat?.all?.().some(mini => mini.origin === conv && !mini.destroyed)) return false;
  if (window.BrowserPanel?.holdsFor?.(conv)) return false;
  if (conv.unsent?.files?.length > 0) return false;
  return true;
 }

 // Releases heavy observers, diagram views and closures inside a thread list before detaching it.
 clearListContent(list) {
  if (!list) return;
  for (const node of list.querySelectorAll('.md-diagram')) {
   node.__view?.dispose?.();
   node.__view = null;
  }
  for (const child of list.children) {
   child.__multiView?.dispose?.();
   child.__multiView = null;
   child.__fill = null;
   child.__entry = null;
  }
  list.replaceChildren();
 }

 disposeList(conv) {
  const list = conv?.list;
  if (!list) return;
  window.ThreadWindow?.drop?.(list);
  this.clearListContent(list);
  window.MessageDates?.unwatch?.(list);
  if (this.workspace) {
   for (const view of this.workspace.views) {
    view.resize?.unobserve?.(list);
    view.onUnload?.(list);
   }
  } else {
   this.resize?.unobserve?.(list);
   this.onUnload?.(list);
  }
  list.remove();
  list.__conversation = null;
 }

 // Unloads one dormant conversation from memory and DOM; reopening reloads it cleanly from disk.
 unload(conv) {
  if (!this.canEvict(conv)) return false;
  this.disposeBrowserCard(conv, true);
  this.rememberScroll(conv);
  conv.guess?.controller?.abort?.();
  conv.guess = null;
  Desk.forget(conv);
  this.disposeList(conv);
  conv.messages = [];
  conv.tokens = 0;
  conv.real = 0;
  conv.slotState?.clear?.();
  conv.pad = null;
  conv.brief = null;
  conv.helpers = null;
  conv.ready = null;
  conv.unsent = null;
  conv.thumb = null;
  conv.thumbing = '';
  conv.list = null;
  conv.evicted = true;
  this.conversations.delete(conv.id);
  return true;
 }

 // Keeps active chat(s) plus the `limit` most recently visited dormant chats warm in RAM; unloads older idle chats.
 trim(limit = this.warmLimit) {
  if (!Number.isFinite(limit) || limit < 0) return 0;
  const host = this.workspace?.chat || this;
  clearTimeout(host.trimTimer);
  host.trimTimer = 0;
  const idle = [];
  for (const conv of this.conversations.values()) {
   if (this.canEvict(conv)) idle.push(conv);
  }
  if (idle.length <= limit) return 0;
  idle.sort((a, b) => (b.usedAt || 0) - (a.usedAt || 0));
  let evicted = 0;
  for (const conv of idle.slice(limit)) {
   if (this.unload(conv)) evicted++;
  }
  return evicted;
 }

 scheduleTrim(delay = TRIM_DELAY) {
  if (!Number.isFinite(this.warmLimit)) return;
  const host = this.workspace?.chat || this;
  // Rapid clicking across many chats trims immediately once the backlog exceeds a small buffer.
  let idleCount = 0;
  for (const conv of this.conversations.values()) if (this.canEvict(conv)) idleCount++;
  if (idleCount <= this.warmLimit) {
   clearTimeout(host.trimTimer);
   host.trimTimer = 0;
   return;
  }
  if (idleCount > this.warmLimit + 3) {
   host.trim(this.warmLimit);
   return;
  }
  clearTimeout(host.trimTimer);
  host.trimTimer = setTimeout(() => {
   host.trimTimer = 0;
   host.trim(host.warmLimit);
  }, delay);
 }

 // A conversation has one shared state and can be visible in one split pane at a time.
 viewOf(conv) {
  return this.workspace ? this.workspace.viewOf(conv) : this.active === conv ? this : null;
 }

 browserOf(conv = this.active) {
  if (this.isPlainChat(conv)) return null;
  return conv?.turn?.browser || this.viewOf(conv)?.browser || this.browser || window.browserPanel;
 }

 // Holds the end of the chat in view. A card taller than the room over the composer (postStats) holds its own top in view
 // instead, clear of the buttons over the chat.
 pin() {
  const thread = this.thread, anchor = this.anchor?.isConnected ? this.anchor : null;
  let top = thread.scrollHeight;
  if (anchor) top = Math.min(top, anchor.getBoundingClientRect().top - thread.getBoundingClientRect().top + thread.scrollTop - ANCHOR_GAP);
  thread.scrollTop = top;
  this.lastTop = thread.scrollTop;
 }

 stopFollow() {
  cancelAnimationFrame(this.followFrame);
  cancelAnimationFrame(this.jumpFrame);
  this.followFrame = 0;
  this.jumpFrame = 0;
  this.followMoving = false;
 }

 send(text, attachments = []) {
  const conv = this.active, slots = this.slotsOf(conv), multi = slots.length >= 2;
  const config = this.config(conv), saving = this.economyOf(conv), ghost = this.ghostOf(conv);
  if (conv.locked) return false;
  if (conv.turn?.multi) return false;
  // /goal <task>: a mission the agent keeps working on until it verifies done (goalContinue at the
  // turn's end). /goal alone with a goal open clears it; with none open it sends nothing and leaves
  // the word in the box to finish. Multi-model turns and helpers take no goal.
  if (!multi && !conv.helperOf) {
   const goalMatch = /^\/goal(\s+[\s\S]*)?$/.exec(String(text || '').trim());
   if (goalMatch) {
    const rest = (goalMatch[1] || '').trim();
    if (!rest) {
     if (!conv.goal?.active) return false;
     conv.goal = null;
     text = 'Goal cleared.';
    } else {
     conv.goal = { text: rest.slice(0, 4000), rounds: 0, verifying: false, active: true };
     text = `/goal ${rest}`;
    }
   }
  }
  const pending = this.pendingMulti?.(conv);
  if (pending) {
   this.onNeedPick?.(conv, pending);
   return false;
  }
  this.forget(conv, true);
  this.anchor = null;
  if (multi) {
   const configs = slots.map(slot => this.slotConfig(conv, slot));
   if (!configs.some(item => item.ready)) {
    this.settings.open(I18n.t('settings.key.needed'), configs[0]?.provider || config.provider);
    return false;
   }
  } else if (!config.ready) {
   this.settings.open(I18n.t('settings.key.needed'), config.provider);
   return false;
  }
  if (!conv.record) {
   const plain = this.workspaceMode === 'chat';
   conv.record = conv.temporaryDraft ? this.library.createTemporary({ kind: plain ? 'chat' : '' }) : this.library.create({ folder: plain ? null : conv.folder, text, attachments, kind: plain ? 'chat' : '' });
   this.library.update(conv.id, { model: this.modelOf(conv), effort: config.effort, speed: config.speed, ...(multi ? { models: slots } : {}), ...(plain ? {} : { mode: this.modeOf(conv), ghost }), economy: saving });
   this.conversations.set(conv.id, conv);
   conv.usedAt = nextUseSeq();
   if (this.library.notes) conv.pad = { items: [], next: 1 };
   this.draft = null;
   this.scheduleTrim();
  } else {
   this.library.update(conv.id, { updated: Date.now(), ...(!conv.record.effort ? { effort: config.effort } : {}) });
  }
  for (const actions of conv.list.querySelectorAll('.message-actions')) {
   if (!actions.closest('.multi-card')) actions.remove();
  }
  const prompt = { text, attachments, at: window.MessageDates?.now() ?? Date.now() };
  this.follow = true;
  if (conv.turn) {
   this.interject(conv, prompt);
  } else {
   const bubble = this.userMessage(prompt);
   conv.list.append(bubble);
   MessageFold.settle(bubble);
   this.main.classList.remove('is-empty');
   if (multi) this.runMulti(conv, prompt, bubble, slots);
   else this.run(conv, prompt, config, bubble);
  }
  this.followBottom();
  return true;
 }

 stop() {
  if (this.active?.turn) this.abort(this.active);
 }

 abort(conv) {
  window.BrowserPanel?.releaseHeld?.(conv);
  const turn = conv.turn;
  if (!turn) return;
  this.stopJobs?.(conv);
  turn.controller.abort();
  turn.release?.('abort');
  for (const id of turn.tools || []) AgentTools.cancel(id);
  if (turn.tool) AgentTools.cancel(turn.tool);
  if (turn.lanes) {
   for (const lane of turn.lanes.values()) {
    lane.controller?.abort();
    if (lane.tool) AgentTools.cancel(lane.tool);
   }
  }
  for (const pending of turn.approvals) pending.card.settle('deny');
  turn.skillCard?.settle('deny');
  conv.ask?.settle(TOOL_NOTES.cancelled);
 }

 // The steps that wait for the user's OK in a chat: its agent's, and its helpers' while the agent itself is not at work.
 pending(conv) {
  return [...(conv?.turn?.approvals || []), ...(conv?.helperApprovals || [])];
 }

 onModeChange(conv = this.active) {
  if (!conv) return;
  const mode = this.modeOf(conv);
  for (const pending of this.pending(conv)) {
   if (!AgentTools.needsApproval(pending.name, pending.args, { mode, cwd: pending.cwd, attached: this.attachedFiles(conv), apart: pending.apart, panel: pending.panel })) pending.card.settle('allow');
  }
 }

 onScroll() {
  const top = this.thread.scrollTop, distance = this.thread.scrollHeight - top - this.thread.clientHeight;
  if (distance <= FOLLOW_DISTANCE) this.follow = true;
  else if (top < this.lastTop - 1) this.follow = false;
  this.lastTop = top;
  this.syncBottom();
 }

 syncBottom() {
  const thread = this.thread, distance = thread.scrollHeight - thread.scrollTop - thread.clientHeight;
  this.bottom.classList.toggle('is-shown', !this.follow && distance > BOTTOM_SHOW);
 }

 scrollToBottom() {
  const thread = this.thread, start = thread.scrollTop;
  this.follow = true;
  this.syncBottom();
  cancelAnimationFrame(this.followFrame);
  cancelAnimationFrame(this.jumpFrame);
  this.followFrame = 0;
  this.followMoving = false;
  const gap = thread.scrollHeight - thread.clientHeight - start;
  // An instant jump notes where it landed, like every animated step does, so scrolling away right after it still lets go.
  if (reducedMotion() || gap < 2) { thread.scrollTop = thread.scrollHeight; this.lastTop = thread.scrollTop; return; }
  const duration = Math.min(JUMP.max, JUMP.base + gap * JUMP.perPixel), begin = performance.now();
  const step = now => {
   this.jumpFrame = 0;
   if (!this.follow) return;
   const p = Math.min(1, Math.max(0, (now - begin) / duration)), max = thread.scrollHeight - thread.clientHeight;
   thread.scrollTop = start + (max - start) * (1 - (1 - p) ** 4);
   this.lastTop = thread.scrollTop;
   if (p < 1) { this.jumpFrame = requestAnimationFrame(step); return; }
   this.followPos = thread.scrollTop;
   this.followBottom();
  };
  this.jumpFrame = requestAnimationFrame(step);
 }

 onWidget(event) {
  const card = event.target, multiCard = card.closest?.('.multi-card'), message = card.closest?.('.message');
  const entry = multiCard?.__response || message?.__entry;
  const root = multiCard || message;
  const ownerEntry = multiCard?.__entry || message?.__entry;
  const conv = card.closest?.('.thread-list')?.__conversation;
  if (!entry || !conv || typeof entry.content !== 'string') return;
  const { data, changed } = event.detail || {};
  if (data?.id) Blocks.Alarms.own(data.id, conv.id);
  if (!changed) return;
  const n = Blocks.fenceOf(entry.content, [...root.querySelectorAll('og-block')].indexOf(card));
  this.keepWidget(conv, entry, n, data, ownerEntry);
 }

 // A widget's data written into its message (its fence n), and the chat saved.
 keepWidget(conv, entry, n, data, ownerEntry = entry) {
  if (n < 0 || !data) return;
  Blocks.keep(entry, n, data);
  if (conv?.record && conv.messages.includes(ownerEntry)) this.library.saveMessages(conv.id, conv.messages, conv.tokens);
 }

 onDiagramEdit(event) {
  const multiCard = event.target.closest?.('.multi-card');
  const entry = multiCard?.__response || event.target.closest('.message')?.__entry;
  const ownerEntry = multiCard?.__entry || entry;
  const { from, to } = event.detail;
  if (!entry || !from || !entry.content.includes(from)) return;
  entry.content = entry.content.replace(from, to);
  const conv = event.target.closest('.thread-list')?.__conversation;
  if (conv?.record && conv.messages.includes(ownerEntry)) this.library.saveMessages(conv.id, conv.messages, conv.tokens);
 }

 followBottom() {
  if (!this.follow || this.followFrame || this.jumpFrame) return;
  if (!this.followMoving) {
   this.followPos = this.thread.scrollTop;
   this.followVel = 0;
  }
  this.followLast = performance.now();
  this.followFrame = requestAnimationFrame(this.followStep);
 }

 followStep(now) {
  this.followFrame = 0;
  const thread = this.thread, max = thread.scrollHeight - thread.clientHeight;
  if (!this.follow || reducedMotion()) {
   if (this.follow) { thread.scrollTop = max; this.lastTop = thread.scrollTop; }
   this.followMoving = false;
   return;
  }
  if (Math.abs(thread.scrollTop - this.followPos) > 1.5) {
   this.followPos = thread.scrollTop;
   this.followVel = 0;
  }
  const dt = Math.min(Math.max((now - this.followLast) / 1000, 0), 0.05), [k, c] = FOLLOW_SPRING;
  this.followLast = now;
  const steps = Math.max(1, Math.ceil(dt / 0.004)), h = dt / steps;
  for (let i = 0; i < steps; i++) {
   this.followVel += ((max - this.followPos) * k - this.followVel * c) * h;
   this.followPos += this.followVel * h;
  }
  if (this.followPos >= max) {
   this.followPos = max;
   this.followVel = Math.min(0, this.followVel);
  }
  if (max - this.followPos < 0.5 && Math.abs(this.followVel) < 4) {
   thread.scrollTop = max;
   this.followPos = thread.scrollTop;
   this.lastTop = thread.scrollTop;
   this.followMoving = false;
   return;
  }
  thread.scrollTop = this.followPos;
  this.lastTop = thread.scrollTop;
  this.followMoving = true;
  this.followFrame = requestAnimationFrame(this.followStep);
 }

 async onClick(event) {
  const fork = event.target.closest('.message-fork'), back = event.target.closest('.thread-fork-name');
  if (fork) { this.forkAt(fork.closest('.message')); return; }
  const second = event.target.closest('.message-second');
  if (second) { this.askSecond(second); return; }
  const editBtn = event.target.closest('.message-edit');
  if (editBtn) { this.editMessage(editBtn.closest('.message')); return; }
  const regen = event.target.closest('.message-regenerate');
  if (regen) { this.regenerate(regen.closest('.message')); return; }
  const expBtn = event.target.closest('.message-export');
  if (expBtn) { this.exportMessage(expBtn.closest('.message')); return; }
  if (back) { this.open(back.dataset.chat); return; }
  const button = event.target.closest('.md-copy');
  if (!button) return;
  const own = button.classList.contains('message-copy');
  const text = own ? this.copyText(button.closest('.message')) : button.closest('.md-code, .md-calc').querySelector('pre').textContent;
  try {
   await navigator.clipboard.writeText(text);
  } catch {
   return;
  }
  button.classList.add('is-copied');
  button.setAttribute('aria-label', I18n.t('code.copied'));
  clearTimeout(button.copiedTimer);
  button.copiedTimer = setTimeout(() => {
   button.classList.remove('is-copied');
   button.setAttribute('aria-label', I18n.t(own ? 'message.copy' : 'code.copy'));
  }, COPIED_TIME);
 }

 copyText(el) {
  const entry = el.__entry;
  if (!entry?.turn) return entry?.content ?? '';
  const messages = el.closest('.thread-list')?.__conversation?.messages || [];
  const parts = messages.filter(item => item.role === 'assistant' && item.turn === entry.turn && item.content?.trim());
  return parts.length ? parts.map(item => item.content.trim()).join('\n\n') : entry.content;
 }

 // The folder the agent of a chat works in: its project folder, or the chat's own folder when it has none.
 cwd(conv) {
  return conv?.record ? this.library.cwdOf(conv.record) : '';
 }

 // A chat is an agent's when the app can run tools, the chat has a folder to work in, and its model calls tools at all.
 agent(conv) {
  if (this.isPlainChat(conv)) return false;
  return AgentTools.available && /^([a-zA-Z]:[\\/]|\\\\|\/)/.test(this.cwd(conv)) && this.config(conv).tools;
 }

 begin(conv, config) {
  const id = `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
  // An answer counts as the work of open steps only in the turn it was given.
  conv.planAnswered = false;
  return conv.turn = { id, controller: new AbortController(), config, browser: this.browserOf(conv), part: null, parts: [], next: null, queue: [], pills: [], approvals: new Set(), tool: '', tools: new Set(), text: false, writing: false, retryBudget: { used: 0 }, reconnecting: false };
 }

 run(conv, prompt, config, bubble) {
  const turn = this.begin(conv, config);
  const entry = { role: 'user', text: prompt.text, attachments: prompt.attachments.map(slim), content: prompt.text, at: prompt.at ?? Date.now() };
  conv.messages.push(entry);
  if (bubble) {
   this.nodes.set(entry, bubble);
   bubble.__entry = entry;
   const bar = bubble.querySelector('.message-tools');
   if (bar) bar.replaceWith(this.toolbar(!!entry.text, entry.at, false, entry));
  }
  this.openPart(conv, turn);
  this.onChange();
  // The message counts once its attachments are read, before the first request: a long text or a file pasted in is
  // what could carry the chat past its limit at once.
  return this.drive(conv, turn, async () => {
   const ruled = await this.rulePrompt(conv, turn, entry);
   await this.compose(conv, entry, prompt);
   if (ruled) entry.content = withNote(entry.content, ruled);
   conv.tokens += estimate([entry]);
  });
 }

 // The message as the model gets it, once every attachment is read; a video's place and frame are known only then.
 async compose(conv, entry, prompt) {
  const base = await userContent(prompt, this.agent(conv));
  entry.content = this.isPlainChat(conv) ? base : await this.withSkills(conv, base, prompt.text);
  entry.attachments = prompt.attachments.map(slim);
 }

 // The skills the user picked with /name go to the model at the head of their message, with their instructions; one
 // already in the conversation is only named again.
 async withSkills(conv, content, text) {
  const folder = this.cwd(conv), names = Skills.mentions(text, folder);
  if (!names.length) return content;
  const had = Skills.loaded(this.history(conv)), fresh = [], again = [];
  for (const name of names) {
   if (had.has(name)) { again.push(name); continue; }
   const block = await Skills.content(name, folder).catch(() => null);
   if (block) fresh.push(block);
  }
  const head = [...(fresh.length ? [TOOL_NOTES.picked, ...fresh] : []), ...(again.length ? [`${TOOL_NOTES.pickedAgain} ${again.join(', ')}.`] : [])].join('\n\n');
  if (!head) return content;
  if (typeof content === 'string') return `${head}\n\n${content}`;
  return [{ type: 'text', text: head }, ...content];
 }

 // Where the videos and the PDFs the user attached to the chat lie on the disk, each kind apart: the agent may watch
 // the ones and read the others without asking.
 attachedFiles(conv) {
  const paths = kind => conv.messages.flatMap(entry => entry.role === 'user' ? (entry.attachments || []).map(item => item[kind]?.path).filter(Boolean) : []);
  return { videos: paths('video'), pdfs: paths('pdf') };
 }

 resume(conv, config) {
  const turn = this.begin(conv, config);
  this.openPart(conv, turn);
  this.onChange();
  return this.drive(conv, turn);
 }

 interject(conv, prompt) {
  const turn = conv.turn, bubble = this.userMessage(prompt);
  if (turn.multi) {
   conv.list.append(bubble);
   MessageFold.settle(bubble);
   turn.queue.push({ prompt, bubble });
   QueuedRing.put(bubble, { now: () => this.sendNow(conv, bubble), remove: () => this.withdraw(conv, bubble, true) });
   return;
  }
  if (turn.next) {
   turn.next.el.before(bubble);
  } else {
   turn.next = this.assistantMessage(conv);
   conv.list.append(bubble, turn.next.el);
  }
  conv.browserCard?.ensureBottom?.();
  MessageFold.settle(bubble);
  turn.queue.push({ prompt, bubble });
  // Under it: send it now, or take it back into the field, words, quotes and files, to send later or put another way.
  QueuedRing.put(bubble, { now: () => this.sendNow(conv, bubble), remove: () => this.withdraw(conv, bubble, true) });
  this.dismissGhost(turn.part.view);
  // The ghost waits under the message now, and still says what the agent does: the message is read once that is done.
  if (turn.deed && !turn.writing) this.say(turn, turn.next, turn.deed);
  for (const pending of turn.approvals) pending.card.settle(TOOL_NOTES.message);
  conv.ask?.settle(ASK.message);
  turn.release?.('message');
 }

 // A message still waiting has not been read by the agent, so the user can take it away, or take it back into the field
 // to rewrite it (`back`). The place kept under it for the reply stays where it is, with the ghost in it: the reply moves
 // on into it at its next step (see loop), so nothing in the chat has to change places.
 withdraw(conv, bubble, back = false) {
  const turn = conv.turn, at = turn ? turn.queue.findIndex(item => item.bubble === bubble) : -1;
  if (at < 0) return;
  const [{ prompt }] = turn.queue.splice(at, 1);
  const gone = QueuedRing.pull(bubble, back);
  if (turn.next && !turn.queue.length && turn.writing) this.dismissGhost(turn.next);
  if (back) this.onRecall?.({ ...prompt, ...splitQuotes(prompt.text) });
  // Pictures of a message thrown away are let go once it no longer shows them.
  else gone.then(() => { for (const item of prompt.attachments) if (item.image && item.url) URL.revokeObjectURL(item.url); });
 }

 // Send now: the user will not wait for the agent's work to go on. An answer the model is writing, its words or a call
 // of a tool, is let finish, so nothing it wrote is lost; one it has not begun to write (it only thinks yet) is stopped,
 // as there is nothing of it to keep. Then the waiting messages are read, in the same turn: of the calls in that answer
 // only the quick ones that change something are made (see cuttable), the others are not started. An action under way
 // is cut as End cuts it, or a command goes on in the background (keepRunning). Nothing else of the work ends.
 sendNow(conv, bubble) {
  const turn = conv.turn;
  if (!turn || turn.controller.signal.aborted || !turn.queue.some(item => item.bubble === bubble)) return;
  if (turn.multi) {
   turn.urgent = true;
   turn.sendQueuedAfter = true;
   for (const lane of turn.lanes?.values?.() || []) {
    if (lane.state === 'streaming' || lane.state === 'compacting') {
     lane.controller?.abort();
     if (lane.tool) AgentTools.cancel(lane.tool);
    }
   }
   return;
  }
  turn.urgent = true;
  if (turn.writing || turn.calling) return;
  turn.step?.abort();
  if (turn.tool && turn.toolName !== AgentTools.shell && cuttable(turn.toolName)) AgentTools.cancel(turn.tool);
 }

 // A command under way when a message is sent now goes on by itself, as in Claude Code: stopped halfway, an install or a
 // build would be left broken. Its end is kept with the chat and told to the agent in a note at its next request, this
 // turn's or a later one's (backgroundNotes). End stops it with the rest. Once it has ended, `finish` adds what the app
 // saw it do (its files, its ports) and it counts for the plan as a command that ended in its turn does; `after` runs.
 keepRunning(conv, { id, name = AgentTools.shell, args, running, finish = null, after }) {
  const job = { id, command: String(args.command || '').trim(), output: '', done: false };
  (conv.jobs ||= []).push(job);
  const ended = running.then(output => String(output ?? ''), error => `Error: ${error.message}`).then(async output => {
   if (job.stopped) return output;
   try { output = finish ? await finish(output) : output; } catch {}
   this.proveStep(conv, name, JSON.stringify(args), output);
   return output;
  });
  ended.then(output => { job.output = output; }).finally(() => {
   job.done = true;
   after?.();
   if (!this.wakeForJobs(conv)) this.onChange();
  });
  return TOOL_NOTES.background;
 }

 // While a command goes on in the background the chat is at work, as while helpers are: End is there to stop it.
 jobsRunning(conv) {
  return (conv?.jobs || []).some(job => !job.done);
 }

 // End stops the commands left running in the background too. Nobody is woken for them; the agent is told at its next
 // request that they were stopped, so it does not count on them.
 stopJobs(conv) {
  const running = (conv?.jobs || []).filter(job => !job.done);
  if (!running.length) return;
  for (const job of running) {
   job.stopped = job.done = true;
   AgentTools.cancel(job.id);
  }
  this.onChange();
 }

 // A command left in the background that ends while the agent is not at work brings it back, as finished helpers do:
 // it gets a turn with the note of how the command ended, as if it had waited for it. Not in a chat locked or gone.
 wakeForJobs(conv) {
  if (conv.turn || !(conv.jobs || []).some(job => job.done && !job.stopped) || !conv.record || conv.locked || !this.library.chat(conv.id) || !this.agent(conv)) return false;
  const config = this.config(conv);
  if (!config.ready) return false;
  this.resume(conv, config);
  return true;
 }

 // The commands left running in the background that have ended since: told once each, the command and how it ended.
 // Taken by the agent's request alone (request), which keeps what it sent with the reply.
 backgroundNotes(conv) {
  const ended = (conv.jobs || []).filter(job => job.done);
  if (!ended.length) return [];
  conv.jobs = conv.jobs.filter(job => !job.done);
  return ended.map(job => ({ role: 'user', content: job.stopped ? `${TOOL_NOTES.backgroundStopped}\n${job.command}` : `${TOOL_NOTES.backgroundDone}\n${job.command}\n\n${job.output}` }));
 }

 // Formats the before/after page details when the user hands browser control back to the agent.
 describeHandback(info) {
  if (!info) return '';
  const from = info.fromUrl && info.fromUrl !== 'about:blank' ? info.fromUrl : '';
  const to = info.toUrl && info.toUrl !== 'about:blank' ? info.toUrl : '';
  const title = info.toTitle ? ` (${info.toTitle})` : '';
  if (from && to && from !== to) return `Page before takeover: ${from}\nCurrent page: ${to}${title}`;
  if (to) return `Current page: ${to}${title}`;
  return '';
 }

 // One-shot notes for browser control handbacks, consumed only by request() (never by token-counting notes()).
 browserControlNotes(conv) {
  const out = (conv.browserNotes || []).splice(0);
  if (!this.agent(conv)) return out;
  const panel = this.browserOf(conv), seat = this.seat(conv);
  const info = panel?.consumeHandback?.(seat, conv);
  if (info) {
   const detail = this.describeHandback(info);
   out.push({ role: 'user', content: [TOOL_NOTES.browserHandback, detail].filter(Boolean).join('\n\n') });
  }
  return out;
 }

 // Wakes an idle conversation when the user clicks Hand back after taking control during a turn that ended.
 async wakeForBrowser(conv, panel, info) {
  if (conv.turn || !conv.record || conv.locked || !this.library.chat(conv.id) || !this.agent(conv)) return false;
  const config = this.config(conv);
  if (!config.ready) return false;
  const apart = info.seat || this.seat(conv);
  panel?.consumeHandback?.(apart, conv);
  let snap = '';
  const tab = info.tab || panel?.current?.(apart) || panel?.active;
  if (tab?.id && tab.url && tab.url !== 'about:blank') {
   try {
    const id = `${conv.id}-${++this.tools}`;
    const res = await AgentTools.run('browser_snapshot', {}, { id, cwd: this.cwd(conv), apart, panel });
    if (typeof res === 'string' && !res.startsWith('Error:')) snap = res;
   } catch {}
  }
  if (conv.turn || conv.locked || !this.library.chat(conv.id)) return false;
  const detail = this.describeHandback(info);
  const body = [TOOL_NOTES.browserResumed, detail, snap].filter(Boolean).join('\n\n');
  (conv.browserNotes ||= []).push({ role: 'user', content: body });
  const view = this.viewOf(conv);
  if (view) view.follow = true;
  this.resume(conv, config);
  view?.followBottom();
  return true;
 }

 // Reacts immediately when the user takes or hands back control of the built-in browser.
 onBrowserControl(panel, event) {
  if (this.workspace && this.workspace.chat !== this) return;
  if ((window.SideChat && this instanceof window.SideChat) && !this.main?.isConnected) {
   this.unsubBrowser?.();
   this.unsubBrowser = null;
   return;
  }
  const candidate = event.conv;
  const conv = candidate && (this.conversations.get(candidate.id) === candidate || this.active === candidate) ? candidate : null;
  if (!conv) return;
  AgentTools.invalidateBrowser?.(event.seat, panel);
  if (event.action === 'take') {
   if (conv.turn && !conv.turn.writing) {
    const waitView = conv.turn.next || conv.turn.part?.view;
    if (!conv.turn.deed?.browserWait) conv.turn.prevDeed = conv.turn.deed || null;
    if (waitView) this.say(conv.turn, waitView, { verb: I18n.t('deed.browserWait'), what: '', browserWait: true });
   }
   conv.browserCard?.sync?.();
   return;
  }
  if (event.action === 'handback') {
   if (conv.turn) {
    // Wake any yielded browser step immediately and clear the waiting status line even if the agent was thinking.
    if (conv.turn.waitingBrowser) conv.turn.release?.('back');
    if (!conv.turn.writing && conv.turn.deed?.browserWait) {
     const resumeView = conv.turn.next || conv.turn.part?.view;
     const nextDeed = conv.turn.waitingBrowser
      ? AgentLine.deed('browser_snapshot', {}, this.cwd(conv), event.seat)
      : (conv.turn.prevDeed && !conv.turn.prevDeed.browserWait ? conv.turn.prevDeed : AgentLine.deed('browser_snapshot', {}, this.cwd(conv), event.seat));
     if (resumeView && nextDeed) this.say(conv.turn, resumeView, nextDeed);
    }
    conv.turn.prevDeed = null;
   }
   conv.browserCard?.sync?.();
   if (event.heldAfterTurn && !conv.turn) this.wakeForBrowser(conv, panel, event);
  }
 }

 ensureBrowserCard(conv, panel, seat = null) {
  if (!window.BrowserLiveCard || !panel || !conv?.list || window.openghost?.quick || this.isPlainChat(conv)) return null;
  if (conv.browserCard && !conv.browserCard.disposed && conv.browserCard.panel === panel) {
   conv.browserCard.seat = seat || null;
   conv.browserCard.sync();
   return conv.browserCard;
  }
  conv.browserCard?.dispose(true);
  conv.browserCard = new BrowserLiveCard({
   conv,
   panel,
   seat: seat || null,
   onVisible: shown => { if (shown) this.viewOf(conv)?.followBottom(); },
  });
  return conv.browserCard;
 }

 disposeBrowserCard(conv, immediate = false) {
  if (!conv?.browserCard) return;
  conv.browserCard.dispose(immediate);
  conv.browserCard = null;
 }

 // What a step did, for the plan's proofs: that something was done and how the last check ended (agent-plan.js), and
 // what the app itself sees of it, for the step to be closed on (plan-proof.js). Whether it counts as work done.
 proveStep(conv, name, rawArgs, output) {
  // A command gone on in the background has shown nothing yet: it is proved once it has ended (keepRunning).
  if (output === TOOL_NOTES.background) return false;
  const worked = !/^Error\b/.test(output) && !UNDONE.has(output);
  const saw = AgentPlan.saw(conv, { name, shell: name === AgentTools.shell, args: rawArgs, output, worked });
  if (this.planWatch(conv)) {
   const cwd = this.cwd(conv);
   PlanProof.note(conv, PlanProof.read(name, rawArgs, output, { place: shown => AgentTools.place(cwd, shown), worked, shell: AgentTools.shell, check: AgentPlan.PLAN.check }));
  }
  return saw;
 }

 // A message sent now waits to be read: the step under way was cut for it, or the answer it let finish is out.
 forMessage(turn) {
  return (!!turn.step?.signal.aborted && !turn.controller.signal.aborted) || !!(turn.urgent && turn.queue.length);
 }

 // The calls of an answer that are not started for a message sent now: those in the browser and on the internet, quick
 // to give again. What the agent wrote that changes something is made all the same, so none of it is lost: a file
 // written, a note, the plan; and a command, which goes on in the background at once (useTool, keepRunning).
 heldForMessage(turn, name) {
  return this.forMessage(turn) && cuttable(name) && name !== AgentTools.shell;
 }

 // What stops the agent's step: End, or a message sent now. The step's own signal is stopped by End too (newStep).
 stepSignal(turn) {
  return turn.step?.signal || turn.controller.signal;
 }

 // Each step of the turn can be cut short on its own, for a message sent now; End cuts it as it cuts the turn.
 newStep(turn) {
  const step = turn.step = new AbortController(), stop = () => step.abort();
  if (turn.controller.signal.aborted) stop();
  else turn.controller.signal.addEventListener('abort', stop, { once: true });
  turn.unstep?.();
  turn.unstep = () => turn.controller.signal.removeEventListener('abort', stop);
 }

 // The step was cut for a message sent now, and only that: the turn goes on.
 wasCut(turn, error) {
  return error?.name === 'AbortError' && !!turn.step?.signal.aborted && !turn.controller.signal.aborted;
 }

 async drive(conv, turn, prepare) {
  let error = null, finish = null;
  Desk.enter(conv, this);
  try {
   if (prepare) await prepare();
   turn.controller.signal.throwIfAborted();
   finish = await this.loop(conv, turn);
  } catch (e) {
   error = e;
  }
  await this.end(conv, turn, error, finish);
  this.keepFacts(conv, turn, error, finish).catch(() => {}).finally(() => this.tidyMemory(conv, turn.config));
 }

 async loop(conv, turn) {
  if (turn.switch) {
   if (!(await this.compact(conv, turn, this.switchLabels(turn.switch, this.modelOf(conv))))) return null;
   turn.switch = '';
   turn.config = this.config(conv);
   if (!turn.queue.length) return null;
   turn.quiet = false;
   await this.takeQueue(conv, turn);
  } else if (turn.compacting) {
   if (!(await this.compact(conv, turn))) return null;
   turn.compacting = false;
   if (!turn.queue.length) return null;
   turn.quiet = false;
   await this.takeQueue(conv, turn);
  }
  for (;;) {
   turn.controller.signal.throwIfAborted();
   await this.compactIfNeeded(conv, turn);
   // A message sent now while there was no step to cut (the chat was being summed up, a rule was at work) is read first.
   if (turn.urgent && turn.queue.length) await this.takeQueue(conv, turn);
   turn.urgent = false;
   this.newStep(turn);
   let response;
   try {
    response = await this.request(conv, turn);
   } catch (error) {
    if (!this.wasCut(turn, error)) throw error;
    // The reply was cut where it stood for a message sent now: what it had written stays, and the message comes next.
    const step = { role: 'user', content: turn.queue.length ? TOOL_NOTES.cutReply : TOOL_NOTES.withdrawn };
    turn.part.entry.steps.push(step);
    conv.tokens += estimate([step]);
    turn.urgent = false;
    if (turn.queue.length) await this.takeQueue(conv, turn);
    this.save(conv);
    continue;
   }
   if (!response) continue; // A temporary stream failure opened the next part of this same turn.
   const { part, calls, finish } = response;
   const images = [];
   let told = false;
   // Reads in a row that need no approval run at once; every other call waits for the one before it. Results
   // keep the calls' order, and the rules and proofs still read them one by one in that order.
   for (let k = 0; k < calls.length;) {
    const group = [calls[k++]];
    if (this.quietRead(conv, group[0])) while (k < calls.length && this.quietRead(conv, calls[k])) group.push(calls[k++]);
    const results = await Promise.all(group.map(call => turn.controller.signal.aborted ? TOOL_NOTES.cancelled
     : this.heldForMessage(turn, call.function.name) ? TOOL_NOTES.notDone
     : this.useTool(conv, turn, part.view, call)));
    for (let j = 0; j < group.length; j++) {
     const call = group[j], result = results[j];
     const output = await this.ruleAfter(conv, turn, turn.ruleSteps?.get(call.id), typeof result === 'string' ? result : result.text);
     part.entry.steps.push({ role: 'tool', tool_call_id: call.id, content: output });
     conv.tokens += Math.ceil(output.length / CONTEXT.chars);
     if (this.proveStep(conv, call.function.name, call.function.arguments, output)) turn.work = (turn.work || 0) + 1;
     if (result.images?.length) images.push(...result.images);
     told ||= FOR_MESSAGE.has(output);
    }
   }
   if (images.length) {
    const step = imageStep(images);
    part.entry.steps.push(step);
    conv.tokens += estimate([step]);
   }
   if (calls.length) {
    turn.stopKept = 0;
    await this.ruleBatch(conv, turn, calls, part.entry.steps);
   }
   // A rule ended the turn (continue: false, or a stop of its own): it ends here, with a line that says which.
   if (turn.ruleStop) {
    this.save(conv);
    return null;
   }
   // A step was put off for a message the user then took back: the agent is told there is nothing to read after all.
   if (told && !turn.queue.length) {
    const step = { role: 'user', content: TOOL_NOTES.withdrawn };
    part.entry.steps.push(step);
    conv.tokens += estimate([step]);
   }
   // A task that has taken a good many steps with no plan: the agent is reminded, once, that a task of parts gets one.
   const nudge = calls.length && !turn.queue.length ? this.planNudge(conv, turn) : '';
   if (nudge) {
    const step = { role: 'user', content: nudge };
    part.entry.steps.push(step);
    conv.tokens += estimate([step]);
   }
   if (calls.length && conv.goal) conv.goal.verifying = false;
   this.save(conv);
   turn.controller.signal.throwIfAborted();
   if (turn.queue.length) { await this.takeQueue(conv, turn); continue; }
   if (!calls.length) {
    // A turn that ends with the agent's answer while plan steps are open: the answer is the work of the steps it gives
    // (a summary, a choice), so they close on it and the answer is not asked for again.
    const said = [...part.entry.steps].reverse().find(step => step.role === 'assistant')?.content;
    // The user's rules may not let the agent finish yet (Stop): what they say goes back to it, and it goes on.
    const kept = await this.ruleStopping(conv, turn, typeof said === 'string' ? said : '');
    if (kept) {
     const step = { role: 'user', content: kept };
     part.entry.steps.push(step);
     conv.tokens += estimate([step]);
     this.save(conv);
     this.showGhost(turn.next || part.view);
     continue;
    }
    if (turn.ruleStop) return finish;
    // /goal: the mission is not done until the agent verifies it and says so exactly; anything else
    // sends it back to work (bounded — goalContinue pauses the goal rather than burning forever).
    const goalStep = this.goalContinue(conv, turn, part);
    if (goalStep) {
     part.entry.steps.push({ role: 'user', content: goalStep });
     conv.tokens += estimate([{ role: 'user', content: goalStep }]);
     this.save(conv);
     this.showGhost(turn.next || part.view);
     continue;
    }
    if (AgentPlan.open(this.planOf(conv)).length && AgentPlan.answer(typeof said === 'string' ? said : '')) conv.planAnswered = true;
    const back = this.planBack(conv, turn, finish) || this.proofAudit(conv, turn, finish);
    if (!back) return finish;
    const step = { role: 'user', content: back };
    part.entry.steps.push(step);
    conv.tokens += estimate([step]);
    this.save(conv);
    this.showGhost(turn.next || part.view);
    continue;
   }
   // A place was kept for the reply to a message the user then took back, or the agent brought a note up: the reply
   // moves on, into that place or under the note.
   if (turn.next || turn.pills.length) await this.takeQueue(conv, turn);
  }
 }

 // The system prompt, in two parts. The first is the same in every chat on this computer, so a provider serves it from its
 // cache whichever chat asks. The second is what a chat has of its own: its folder and the user's instructions and files
 // from the settings, and the project's AGENTS.md. Both are rebuilt for every request, so the user's own words are always
 // there, whatever compaction did to the history. Neither holds anything that changes as a chat goes on: that comes in
 // notes, see `notes`. (AGENTS.md is read anew every time and seldom changes; when it does, the agent has it at once.)
 async systemFor(conv, config) {
  await Promise.all([UserContext.ready, Memory.ready]);
  const own = UserContext.prompt(), check = VISUAL_CHECK, style = AgentPrompt.styleFor?.({ ...conv.record, ...(this.library.styleOf?.(conv.record) || {}) });
  const names = new Set(this.chatToolsFor(conv, config).map(tool => tool.function.name));
  const prompt = `${AgentPrompt.chat({ search: names.has('web_search'), notepad: names.has('notepad'), routines: names.has('routine'), calendar: names.has('calendar'), memory: names.has('memory') })}\n\n# Formatting\n${FORMAT_GUIDE}`;
  return [prompt, [AgentPrompt.language?.(), style, own, check].filter(Boolean).join('\n\n')].filter(Boolean);
 }

 async system(conv) {
  await Promise.all([UserContext.ready, Memory.ready]);
  const own = UserContext.prompt(), check = VISUAL_CHECK, style = AgentPrompt.styleFor?.({ ...conv.record, ...(this.library.styleOf?.(conv.record) || {}) });
  if (this.isPlainChat(conv)) return this.systemFor(conv, this.config(conv));
  if (!this.agent(conv)) return [FORMAT_GUIDE, [AgentPrompt.language?.(), style, own, check].filter(Boolean).join('\n\n')].filter(Boolean);
  const env = await AgentTools.environment();
  const home = this.library.isHome(conv.record), place = AgentPrompt.environment({ folder: this.cwd(conv), own: home, env });
  // A chat's own folder is no project: nobody keeps instructions there.
  const guide = home ? null : await AgentTools.guide(this.cwd(conv));
  const prompt = `${AgentPrompt.build({ env })}\n\n# Formatting\n${FORMAT_GUIDE}`, most = this.recordLimit((window.SideChat && this instanceof window.SideChat) ? this.origin : conv);
  return [most === RECORD.chars ? prompt : prompt.replace(RECORD.rule(RECORD.chars), RECORD.rule(most)), [AgentPrompt.language?.(), place, guide?.text && AgentPrompt.guide(guide), style, own, check].filter(Boolean).join('\n\n')];
 }

 // What the model has to be told before this request: the notes whose latest word in the chat no longer holds. A note goes
 // into the chat with the reply it was sent for and stays there, so every request starts with the one before it, word for
 // word, and that is what lets a provider reuse its cache. Told in the system prompt, or in a message taken back after
 // the request, every change would make the provider read the whole chat anew.
 notes(conv, messages) {
  if (this.isPlainChat(conv)) {
   const told = head => messages.findLast(message => message.role === 'user' && typeof message.content === 'string' && message.content.startsWith(head))?.content || '';
   const out = [], state = `${TOOL_NOTES.state}\n${AgentPrompt.chatState()}`;
   if (state !== told(TOOL_NOTES.state)) out.push({ role: 'user', content: state });
   if (conv.pad) {
    const lines = this.padLines(conv), had = told(TOOL_NOTES.pad), pad = lines || had ? `${TOOL_NOTES.pad}\n${lines ? `${lines}\n${TOOL_NOTES.ids}` : TOOL_NOTES.padEmpty}` : '';
    if (pad && pad !== had) out.push({ role: 'user', content: pad });
   }
   if (this.routinable(conv)) {
    const lines = Routines.lines(conv.id), had = told(TOOL_NOTES.routines), note = lines || had ? `${TOOL_NOTES.routines}\n${lines ? `${lines}\n${TOOL_NOTES.ids}` : TOOL_NOTES.routinesNone}` : '';
    if (note && note !== had) out.push({ role: 'user', content: note });
   }
   if (window.CalendarAgent && AgentTools.schemas.some(tool => tool.function.name === 'calendar')) {
    const note = CalendarAgent.note(told(CalendarAgent.HEAD));
    if (note) out.push({ role: 'user', content: note });
   }
   const kept = Memory.on && !conv.record?.memoryOff && !conv.record?.temporary ? Memory.lines() : '', known = told(TOOL_NOTES.memory);
   const memory = kept || known ? `${TOOL_NOTES.memory}\n${kept || ((Memory.on && !conv.record?.memoryOff && !conv.record?.temporary) ? TOOL_NOTES.memoryEmpty : TOOL_NOTES.memoryOff)}` : '';
   if (memory && memory !== known) out.push({ role: 'user', content: memory });
   const goalSeen = told(TOOL_NOTES.goal), goalNow = conv.goal?.active ? `${TOOL_NOTES.goal}\n${conv.goal.text}` : '';
   if (goalNow && goalNow !== goalSeen) out.push({ role: 'user', content: goalNow });
   return out;
  }
  if (!this.agent(conv)) return [];
  const told = head => messages.findLast(message => message.role === 'user' && typeof message.content === 'string' && message.content.startsWith(head))?.content || '';
  const out = [], state = `${TOOL_NOTES.state}\n${AgentPrompt.state({ mode: this.modeOf(conv) })}`;
  if (state !== told(TOOL_NOTES.state)) out.push({ role: 'user', content: state });
  // A browser that holds nothing gets no note, unless an earlier note says it held something.
  const held = this.browserOf(conv)?.context(this.seat(conv)) || '', before = told(TOOL_NOTES.browser);
  const browser = held || before ? `${TOOL_NOTES.browser}\n${held || TOOL_NOTES.browserEmpty}` : '';
  if (browser && browser !== before) out.push({ role: 'user', content: browser });
  // The user's notepad, the same way: an empty one gets no note, unless an earlier note says it held something.
  if (conv.pad) {
   const lines = this.padLines(conv), had = told(TOOL_NOTES.pad), pad = lines || had ? `${TOOL_NOTES.pad}\n${lines ? `${lines}\n${TOOL_NOTES.ids}` : TOOL_NOTES.padEmpty}` : '';
   if (pad && pad !== had) out.push({ role: 'user', content: pad });
  }
  // The chat's routines, the same way: none gets no note, unless an earlier note named some.
  if (this.routinable(conv)) {
   const lines = Routines.lines(conv.id), had = told(TOOL_NOTES.routines), note = lines || had ? `${TOOL_NOTES.routines}\n${lines ? `${lines}\n${TOOL_NOTES.ids}` : TOOL_NOTES.routinesNone}` : '';
   if (note && note !== had) out.push({ role: 'user', content: note });
  }
  // The user's calendar (calendar-agent.js), the same way: one with nothing in the coming week gets no note, unless an
  // earlier note told of something.
  if (window.CalendarAgent && AgentTools.schemas.some(tool => tool.function.name === 'calendar')) {
   const note = CalendarAgent.note(told(CalendarAgent.HEAD));
   if (note) out.push({ role: 'user', content: note });
  }
  // What is remembered of the user from all chats, the same way; switched off, a chat that was told of it is told so.
  const kept = Memory.on && !conv.record?.memoryOff && !conv.record?.temporary ? Memory.lines() : '', known = told(TOOL_NOTES.memory);
  const memory = kept || known ? `${TOOL_NOTES.memory}\n${kept || ((Memory.on && !conv.record?.memoryOff && !conv.record?.temporary) ? TOOL_NOTES.memoryEmpty : TOOL_NOTES.memoryOff)}` : '';
  if (memory && memory !== known) out.push({ role: 'user', content: memory });
  // The /goal mission, the same way: told when it is set or changes, silent once it is done or cleared.
  const goalSeen = told(TOOL_NOTES.goal), goalNow = conv.goal?.active ? `${TOOL_NOTES.goal}\n${conv.goal.text}` : '';
  if (goalNow && goalNow !== goalSeen) out.push({ role: 'user', content: goalNow });
  // The skills the agent can use, the same way: none gets no note, unless an earlier note named some.
  const skills = Skills.lines(this.cwd(conv)), listed = told(TOOL_NOTES.skills), shelf = skills || listed ? `${TOOL_NOTES.skills}\n${skills || TOOL_NOTES.skillsNone}` : '';
  if (shelf && shelf !== listed) out.push({ role: 'user', content: shelf });
  // Other agents at work in the same folder, the same way: nobody gets no note, unless an earlier note named somebody.
  const lines = this.peerLines(conv), named = told(TOOL_NOTES.peers), peers = lines || named ? `${TOOL_NOTES.peers}\n${lines || TOOL_NOTES.peersNone}` : '';
  if (peers && peers !== named) out.push({ role: 'user', content: peers });
  // Servers other agents keep running, the same way: none gets no note, unless an earlier note named some.
  const running = this.serverLines(conv), heard = told(TOOL_NOTES.servers), servers = running || heard ? `${TOOL_NOTES.servers}\n${running || TOOL_NOTES.serversNone}` : '';
  if (servers && servers !== heard) out.push({ role: 'user', content: servers });
  // The plan of the task under way, while steps of it are open. What the agent saw of it last, in a note or in the answer
  // to its own plan call, is not told again; after a summary it is told anew.
  const plan = this.planOf(conv);
  if (AgentPlan.open(plan).length) {
   const now = AgentPlan.lines(plan);
   if (now !== this.planSeen(messages)) out.push({ role: 'user', content: `${TOOL_NOTES.plan}\n${now}` });
  }
  // This chat's private record. The mini chat over this same chat sees it too; another chat does not. Unread yet, it is not
  // claimed empty: an empty note would invite the agent to write over facts still on the way from the disk.
  const brief = (window.SideChat && this instanceof window.SideChat) && typeof this.origin?.brief === 'string' ? this.origin.brief : conv.brief;
  if (typeof brief === 'string') {
   const had = told(TOOL_NOTES.record), note = brief || had ? `${TOOL_NOTES.record}\n${brief || TOOL_NOTES.recordEmpty}` : '';
   if (note && note !== had && !this.wroteRecord(messages, brief)) out.push({ role: 'user', content: note });
  }
  return out;
 }

 // The agent that works in a tab of the browser of its own, apart from the one on screen: a chat's agent works in the tab
 // on screen, unless the agent of another chat is at work there (BrowserPanel.seatOf).
 seat(conv) {
  return this.browserOf(conv)?.seatOf(conv) || null;
 }

 // What this conversation's agent is doing, in the user's own words: the latest thing they asked of it.
 taskOf(conv) {
  const text = (conv.messages.findLast(entry => entry.role === 'user')?.text || '').replace(/\s+/g, ' ').trim();
  return text.length > TASK_SHOWN ? `${text.slice(0, TASK_SHOWN)}…` : text;
 }

 // How another agent is called when this conversation's agent is told of it.
 peerName(conv, peer) {
  if ((window.SideChat && this instanceof window.SideChat) && peer.conv === this.origin) return 'the agent of the main conversation';
  if ((window.SideChat && peer.chat instanceof window.SideChat)) return peer.chat.origin === conv ? 'the agent of this conversation\'s mini chat (a side window the user asks other things in)' : 'the agent of another conversation\'s mini chat';
  const title = peer.chat.library.titleOf?.(peer.conv.record) || peer.conv.record?.title || '';
  return title ? `the agent of the chat “${title}”` : 'the agent of another chat';
 }

 peerLines(conv) {
  const cwd = this.cwd(conv), peers = Desk.others(conv, cwd), done = Desk.finished(conv, cwd);
  if (!peers.length && !done.length) return '';
  const lines = peers.map(peer => {
   const name = this.peerName(conv, peer), files = [...peer.files.values()], task = peer.chat.taskOf(peer.conv);
   return `- ${name[0].toUpperCase()}${name.slice(1)} is working${task ? ` on: “${task}”` : ''}. ${files.length ? `Files it is changing: ${files.slice(-12).join(', ')}.` : 'It has changed no files so far.'}`;
  });
  // Finished a while ago: its files are free again, but what it changed is fresh work not to be undone by mistake.
  for (const item of done) lines.push(`${TOOL_NOTES.peersRecent(this.peerName(conv, item))} Files it changed: ${item.files.slice(-12).join(', ')}. Do not undo that work by mistake.`);
  return peers.length ? `${lines.join('\n')}\n${TOOL_NOTES.peersRule}` : lines.join('\n');
 }

 // Servers other agents started that still listen, anywhere on this computer: a port is the whole computer's.
 serverLines(conv) {
  return [...Desk.servers].filter(([, server]) => server.conv !== conv && (!conv?.id || server.conv?.id !== conv.id)).map(([port, server]) => {
   const task = server.task ?? (server.conv?.messages ? server.chat.taskOf(server.conv) : '');
   return `- Port ${port}: ${this.peerName(conv, server)}${task ? `, for its task “${task}”` : ''}.`;
  }).join('\n');
 }

 // The message the request before this one ended with: a provider that caches up to marked places (Claude) reads its
 // cache from exactly there, however much has come after it since. Counted from the start of the request, which only
 // grows between two summaries.
 seam(conv, messages) {
  return (conv.sent || 0) - 1;
 }

 // A chat goes to the model from its latest summary on. The last messages before the summary go along once more as text,
 // so the agent has the user's own words and its own last answers, not only what the summary says of them.
 history(conv) {
  const messages = conv.messages, start = messages.findLastIndex(entry => entry.role === 'compact' && !entry.slot), entry = messages[start];
  const hasChosen = messages.some(item => item?.chosen);
  const reader = hasChosen ? (this.settings?.resolve ? this.modelOf(conv) : (conv.record?.model || conv.model || undefined)) : undefined;
  const flatten = items => hasChosen ? this.flatForReader(items, reader) : flat(items);
  if (!entry) return flatten(messages);
  const out = [{ role: 'system', content: `${COMPACT.head}\n\n${entry.summary}` }];
  if (entry.skills) out.push({ role: 'user', content: `${COMPACT.skills}\n\n${entry.skills}` });
  // A summary made in economy while the agent worked keeps the task's latest steps (`tail`): they are the entry just
  // before it, and the turns kept as text end before that entry.
  // Those steps go without their signed thinking: a thinking block is bound to everything before it, and before them
  // now stands the summary, so the API turns them down (Claude Haiku 5.5: "bound to a different conversation"). Their
  // text and commands stay; steps made after the summary keep their thinking.
  const tail = entry.tail ? flat([messages[start - 1]], entry.model).slice(-entry.tail).map(unsigned) : [];
  const kept = entry.turns ? keptTurns(messages.slice(0, tail.length ? start - 1 : start).slice(-entry.turns), entry.room) : [];
  if (kept.length) out.push({ role: 'user', content: COMPACT.kept }, ...kept);
  // A summary made by an earlier version kept its last steps with their commands.
  else if (entry.keep) out.push({ role: 'user', content: COMPACT.keptSteps }, ...flat(messages.slice(0, start), entry.model).slice(-entry.keep).map(unsigned));
  if (tail.length) out.push({ role: 'user', content: COMPACT.tail }, ...tail);
  if (entry.resume) out.push({ role: 'user', content: COMPACT.resume });
  return [...out, ...flatten(messages.slice(start + 1))];
 }

 // Cross-model safe flattening for multi-model chosen turns: the model that actually authored a reply keeps its
 // exact `steps` (preserving signed thinking & prompt cache); any other model sees only the clean chosen reply text
 // so foreign tool_call_id formats and provider-bound thinking signatures never cause API rejections.
 flatForReader(entries, reader) {
  const out = [];
  for (const entry of entries) {
   if (entry.role === 'user') out.push({ role: 'user', content: entry.content ?? entry.text ?? '' });
   else if (entry.role !== 'assistant') continue;
   else if (entry.steps?.length && (!reader || !entry.model || entry.model === reader)) out.push(...entry.steps);
   else {
    const text = replyText(entry);
    if (text) out.push({ role: 'assistant', content: text });
   }
  }
  return out;
 }

 // Returns an unfinished/unpicked multi-model turn waiting for the user to choose the winning answer, or null.
 async request(conv, turn) {
  const part = turn.part, view = part.view, base = part.entry.content;
  if (this.agent(conv)) await Skills.refresh(this.cwd(conv)).catch(() => {});
  const system = (await this.system(conv)).map(content => ({ role: 'system', content }));
  const messages = [...system, ...withPictures(this.history(conv), UserContext.pictures())];
  conv.base = this.countBase(conv, system);
  if (this.agent(conv)) await Desk.refresh().catch(() => {});
  // How commands left in the background ended is told here, in the request itself, and only once: the size of the chat
  // is counted with notes() too, and must not take them.
  const notes = [...this.notes(conv, messages), ...this.backgroundNotes(conv), ...this.browserControlNotes(conv)], at = this.seam(conv, messages);
  if (messages[at]) messages[at] = { ...messages[at], cache: true };
  messages.push(...notes);
  const counted = estimate(messages);
  // What was sent stays in the chat with the reply to it, the notes included, and the next request is told where this one ended.
  const keep = step => {
   part.entry.steps.push(...notes, ...(step ? [step] : []));
   conv.sent = messages.length;
  };
  let result;
  try {
   result = await Providers.stream(turn.config, {
    messages,
    tools: this.activeTools(conv),
    signal: this.stepSignal(turn),
    session: this.session(conv),
    agySessionId: conv.record?.agySessionId || '', agyHash: conv.record?.agyHash || '', agyCount: conv.record?.agyCount || 0, agySystemHash: conv.record?.agySystemHash || '',
    retryBudget: turn.retryBudget ||= { used: 0 },
    // The model thinks before it acts: said beside the ghost, where the last step's words would stay otherwise, with
    // what it thinks about (agent-line.js).
    // The thinking as it streams (cumulative, providers.js) is kept on the entry for the transparency panel
    // (transparency.js); it is the app's record only — history is built from content and steps, never this.
    onReasoning: (delta, stream) => { if (stream.reasoning) part.entry.reasoning = stream.reasoning.slice(0, window.Transparency?.MOST.reasoning || 100000); this.think(turn, view, stream.reasoning); },
    onContent: (delta, stream) => {
     if (!stream.content.trim()) return;
     turn.text = true;
     // While words are coming the ghost stays away, also from a place kept for a message that was then taken back.
     turn.writing = true;
     part.entry.content = join(base, stream.content);
     this.dismissGhost(view);
     if (turn.next && !turn.queue.length) this.dismissGhost(turn.next);
     view.stream.push(part.entry.content);
    },
    // A call being written counts as writing: a message sent now waits for it (sendNow).
    onCalling: () => { turn.calling = true; },
    // What the harness (Antigravity) calls inside itself, kept on the entry for the transparency
    // panel only — never in the history sent anywhere (see transparency.js).
    onActivity: event => {
     const tool = event?.tool;
     if (!tool || (!tool.name && !tool.title)) return;
     const list = part.entry.agyTools ||= [];
     list.push({ name: String(tool.name || '').slice(0, 80), title: String(tool.title || '').slice(0, 160), status: String(tool.status || '').slice(0, 40) });
     if (list.length > 200) list.splice(0, list.length - 200);
    },
    onRetry: () => this.showRetry(view),
   });
  } catch (error) {
   // Only plain visible text is safe to keep from a failed stream. Its tool arguments and signed/native thinking
   // may be incomplete; completed blocks from earlier successful requests stay in history unchanged.
   const content = error.partial?.content || '';
   keep(content.trim() ? assistantStep({ content }) : null);
   if (content.trim()) {
    turn.text = true;
    part.entry.content = join(base, content);
    view.stream.push(part.entry.content);
   }
   conv.tokens = estimate(messages) + estimate(content ? [{ role: 'assistant', content }] : []);
   turn.writing = false;
   if (!this.wasCut(turn, error) && await this.reconnect(conv, turn, error)) return null;
   throw error;
  } finally {
   turn.writing = false;
   turn.calling = false;
   // Its thinking is over: a thought still waiting its turn is not shown any more.
   clearTimeout(turn.thoughtTimer);
   turn.thoughtTimer = 0;
   turn.thinkingNext = null;
  }
  // Some compatible services deliver text in the terminal packet only. Keep that text visible too, including
  // native figures before a tool call; streaming deltas remain the normal path.
  if (typeof result.content === 'string' && result.content.trim()) {
   turn.text = true;
   const content = join(base, result.content);
   if (content !== part.entry.content) {
    part.entry.content = content;
    this.dismissGhost(view);
    view.stream.push(content);
   }
  }
  keep(assistantStep(result));
  spend(part.entry, result.usage);
  const usage = result.usage;
  conv.tokens = result.contextUsed || (usage ? usage.total_tokens || usage.prompt_tokens + usage.completion_tokens : estimate(messages) + estimate([part.entry.steps.at(-1)]));
  conv.real = usage ? conv.tokens : (result.contextUsed || 0);
  // How the provider's count of this request compares with the app's own: the app's next counts are corrected by it.
  if (usage?.prompt_tokens > 0 && counted > 0) conv.ratio = Math.min(3, Math.max(0.8, usage.prompt_tokens / counted));
  const calls = part.entry.steps.at(-1).tool_calls || [];
  if (calls.length) {
   view.stream.checkpoint?.();
   this.showGhost(turn.next || view);
  }
  // Pictures a harness made itself (Antigravity's image generator) arrive on the result, not as a tool
  // call: they join the reply as a picture step, the way a tool's pictures do. A temporary chat keeps none.
  if (result.images?.length && !conv.record?.temporary) {
   const step = imageStep(result.images);
   part.entry.steps.push(step);
   conv.tokens += estimate([step]);
  }
  // Antigravity's kept session for this chat, by its fingerprint: stored on the record so a later
  // process resumes it instead of flattening the whole history again (desktop/antigravity.js).
  if (result.agySessionId && conv.record && !conv.record.temporary && this.library.chat?.(conv.id) === conv.record
   && (conv.record.agySessionId !== result.agySessionId || conv.record.agyHash !== result.agyHash || conv.record.agyCount !== result.agyCount || conv.record.agySystemHash !== result.agySystemHash)) {
   this.library.update(conv.id, { agySessionId: result.agySessionId, agyHash: result.agyHash || '', agyCount: result.agyCount || 0, agySystemHash: result.agySystemHash || '' });
  }
  return { part, calls, finish: result.finishReason };
 }

  // /goal at a would-be turn end: the mission is done only when the agent, asked to verify it
  // against reality, answers with exactly GOAL DONE. Anything else sends it back to work — bounded
  // by GOAL_ROUNDS, after which the goal pauses (its text kept) instead of burning on. End any time
  // stops the turn itself, as always.
  goalContinue(conv, turn, part) {
   const goal = conv.goal;
   if (!goal?.active || conv.helperOf) return null;
   const said = [...part.entry.steps].reverse().find(step => step.role === 'assistant')?.content;
   const text = typeof said === 'string' ? said : '';
   if (goal.verifying && /^\s*GOAL DONE\b/.test(text)) {
    conv.goal = null;
    this.save(conv);
    return null;
   }
   if ((goal.rounds || 0) >= GOAL_ROUNDS) {
    goal.active = false;
    this.say(turn, turn.next || part.view, { verb: I18n.t('goal.paused'), what: goal.text });
    this.save(conv);
    return null;
   }
   goal.rounds = (goal.rounds || 0) + 1;
   if (!goal.verifying) {
    goal.verifying = true;
    return TOOL_NOTES.goalVerify;
   }
   goal.verifying = false;
   return TOOL_NOTES.goalContinue;
  }

  // Called only for Providers.stream failures, never for tool, compaction or storage errors. Waiting keeps the
 // current turn/controller alive, so End, queued recommendations and other conversations keep their normal behavior.
 async reconnect(conv, turn, error) {
  try {
   const again = await Providers.retry(turn.config, error, {
    signal: turn.controller.signal,
    retryBudget: turn.retryBudget,
    onRetry: () => {
     turn.reconnecting = true;
     turn.part.view.stream.checkpoint?.();
     this.save(conv);
     this.showRetry(turn.next || turn.part.view);
    },
   });
   if (!again) return false;
   turn.controller.signal.throwIfAborted();
   const step = { role: 'user', content: TOOL_NOTES.reconnect };
   turn.part.entry.steps.push(step);
   conv.tokens += estimate([step]);
   await this.takeQueue(conv, turn);
   this.save(conv);
   return true;
  } finally {
   turn.reconnecting = false;
  }
 }

 // --- The user's rules (rules.js) ----------------------------------------------------------------------------------

 // What a moment of this chat's work goes with to the rules: its folder, mode and effort; a question to its model, for
 // a rule that asks one; a notification; the journal. `agent`: a helper, for its own steps.
 ruleContext(conv, turn, agent = null) {
  const config = turn?.config || this.config(conv);
  return {
   cwd: this.cwd(conv), chat: conv.id, mode: this.modeOf(conv), effort: config.effort || '', agent, lang: I18n.lang,
   ask: messages => Providers.complete(config, { messages, maxTokens: RULE_ANSWER, signal: turn?.controller?.signal, waited: true }),
   notify: (rule, text) => { window.Notify?.replied(`rule:${conv.id}:${rule.id}`, rule.name, text); },
   log: line => { window.openghost?.rules?.log(line).catch(() => {}); },
  };
 }

 // A moment of the work, for the rules that wait for it. null when none does: a chat with no rules does nothing more.
 async rules(conv, turn, event, facts, agent = null) {
  if (!window.Rules || !conv || this.isPlainChat(conv)) return null;
  try {
   if (!(await Rules.watched(event, this.cwd(conv)))) return null;
   const got = await Rules.fire(event, facts, this.ruleContext(conv, turn, agent));
   if (got) this.ruleLine(conv, turn, event, got, agent);
   return got;
  } catch {
   return null;
  }
 }

 // What a rule did, in a quiet line under the reply: so the user sees the app, not the model, held the work. Not where
 // it shows already (the card a rule asks with, a message a rule held back, a turn a rule ended), nor a rule that only
 // notified or wrote the journal. The same line is not said twice in a turn.
 ruleLine(conv, turn, event, got, agent = null) {
  const view = (conv.helperOf ? conv.helperOf.turn : conv.turn || turn)?.part?.view;
  if (!view?.el?.isConnected) return;
  const first = text => String(text || '').split('\n').map(line => line.trim()).find(Boolean)?.slice(0, 140) || '';
  const lines = [];
  for (const item of got.acted) {
   const name = item.name || '';
   if (item.decision === 'deny' && (event === 'PreToolUse' || event === 'PermissionRequest')) lines.push(I18n.t('rule.line.blocked', { name }));
   else if (item.decision === 'allow' && event === 'PermissionRequest') lines.push(I18n.t('rule.line.answered', { name }));
   else if (item.decision === 'allow' && event === 'PreToolUse') lines.push(I18n.t('rule.line.allowed', { name }));
   else if (item.block && (event === 'Stop' || event === 'SubagentStop')) {
    const check = String(got.blockReason || '').match(/^The check `([^`]*)`/);
    lines.push(I18n.t('rule.line.kept', { name, why: check ? I18n.t('rule.line.check', { command: check[1].slice(0, 60) }) : first(got.blockReason) }));
   }
   else if (item.block && (event === 'TaskCreated' || event === 'TaskCompleted')) lines.push(I18n.t('rule.line.plan', { name }));
   else if (item.block && event === 'PreCompact') lines.push(I18n.t('rule.line.compact', { name }));
  }
  if (got.input && (event === 'PreToolUse' || event === 'PermissionRequest')) lines.push(I18n.t('rule.line.changed', { name: got.acted[0]?.name || '' }));
  if (got.context.length && ['PostToolUse', 'PostToolUseFailure', 'PostToolBatch', 'PreToolUse'].includes(event)) lines.push(I18n.t('rule.line.told', { name: got.acted.find(item => !item.decision && !item.block)?.name || got.acted[0]?.name || '' }));
  const said = (turn && (turn.ruleSaid ||= new Set())) || new Set();
  for (const text of lines) {
   const key = `${agent?.id || ''}|${text}`;
   if (said.has(key)) continue;
   said.add(key);
   view.el.append(this.ruleNote(agent ? I18n.t('rule.line.helper', { helper: agent.name || '', text }) : text));
  }
 }

 ruleNote(text, action = null) {
  const note = document.createElement('div');
  note.className = 'message-rule';
  note.innerHTML = '<svg viewBox="26.6 30 60 60" fill="none" stroke="currentColor" stroke-width="6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="43" cy="60" r="7"/><path d="M50 60h28"/><path d="M69 51l9 9-9 9"/></svg>';
  const words = document.createElement('span');
  words.className = 'message-rule-text';
  words.textContent = text;
  note.append(words);
  if (action) note.append(action);
  return note;
 }

 // A step as the rules see it: the tool both ways, what it is about, and in the browser what it acts on.
 stepFacts(name, args, { cwd, apart, panel, id = '' } = {}) {
  const target = AgentTools.browserTarget?.(name, args, apart, panel) || {};
  const facts = Rules.stepFacts(name, args, { cwd, place: shown => AgentTools.place(cwd, shown) || shown, element: target.element, risky: target.risky });
  if (id) facts.tool_use_id = id;
  return facts;
 }

 // Before a step (PreToolUse). → null when no rule acted; { deny } (the step does not run: what the agent is told);
 // else { args (maybe changed), asks (true: ask the user whatever the mode, false: don't ask, null: as the mode says),
 // rule (the rule that asks), notes (for the agent, with the step's result) }.
 async ruleBefore(conv, turn, { name, args, cwd, apart, panel, id, agent = null }) {
  if (!window.Rules || RULE_FREE.has(name)) return null;
  const got = await this.rules(conv, turn, 'PreToolUse', this.stepFacts(name, args, { cwd, apart, panel, id }), agent);
  if (!got) return null;
  const names = got.acted.map(item => item.name);
  if (got.stop) turn.ruleStop ||= RULE_NOTES.stopped(names, got.stopReason);
  if (got.decision === 'deny') return { deny: RULE_NOTES.denied(got.acted.filter(item => item.decision === 'deny').map(item => item.name), got.reason) };
  return {
   args: got.input ? Rules.fromClaude(name, got.input, args) : null,
   asks: got.decision === 'ask' ? true : got.decision === 'allow' ? false : null,
   rule: got.decision === 'ask' ? got.acted.find(item => item.decision === 'ask')?.name || '' : '',
   notes: got.context.length ? RULE_NOTES.context(names, got.context) : '',
  };
 }

 // The user is about to be asked about a step (PermissionRequest): a rule may answer for them. → null, { allow, args }
 // or { deny }.
 async rulePermission(conv, turn, { name, args, cwd, apart, panel, agent = null }) {
  if (!window.Rules || RULE_FREE.has(name)) return null;
  const got = await this.rules(conv, turn, 'PermissionRequest', this.stepFacts(name, args, { cwd, apart, panel }), agent);
  if (!got) return null;
  const names = got.acted.map(item => item.name);
  if (got.stop) turn.ruleStop ||= RULE_NOTES.stopped(names, got.stopReason);
  if (got.decision === 'deny') return { deny: RULE_NOTES.denied(names, got.reason) };
  if (got.decision === 'allow') return { allow: true, args: got.input ? Rules.fromClaude(name, got.input, args) : null };
  return null;
 }

 // After a step (PostToolUse, or PostToolUseFailure for one that failed: an error, a command's exit code other than 0).
 // → what the agent gets as the step's result: as it was, replaced by a rule, or with a rule's note after it.
 async ruleAfter(conv, turn, step, output, agent = null) {
  if (!step || !window.Rules || typeof output !== 'string') return output;
  const notes = step.notes ? `\n\n${step.notes}` : '';
  if (output === TOOL_NOTES.cancelled || UNDONE.has(output)) return output + notes;
  const failed = /^Error\b/.test(output) || /^Exit code (?!0\b)/.test(output);
  const facts = this.stepFacts(step.name, step.args, step);
  const shell = /^(Bash|PowerShell)$/.test(facts.tool_name);
  facts.extra = failed
   ? { error: output.slice(0, 4000) }
   : { tool_response: shell ? { stdout: output.replace(/^Exit code 0[^\n]*\n?/, ''), stderr: '', interrupted: false, isImage: false } : facts.path ? { filePath: facts.path, output: output.slice(0, 4000) } : { output: output.slice(0, 4000) } };
  const got = await this.rules(conv, turn, failed ? 'PostToolUseFailure' : 'PostToolUse', facts, agent);
  if (!got) return output + notes;
  const names = got.acted.map(item => item.name);
  let text = output;
  if (got.output !== null && got.output !== undefined) text = typeof got.output === 'string' ? got.output : typeof got.output.stdout === 'string' ? `${shell ? 'Exit code 0\n' : ''}${got.output.stdout}` : JSON.stringify(got.output);
  if (got.context.length) text += `\n\n${RULE_NOTES.context(names, got.context)}`;
  if (got.stop) turn.ruleStop ||= RULE_NOTES.stopped(names, got.stopReason);
  return text + notes;
 }

 // After all the steps of one answer (PostToolBatch): a rule may stop the turn there, or tell the agent something.
 async ruleBatch(conv, turn, calls, steps) {
  if (!window.Rules) return;
  const results = new Map(steps.filter(step => step.role === 'tool').map(step => [step.tool_call_id, step.content]));
  const list = calls.map(call => {
   let args = {};
   try { args = turn.ruleSteps?.get(call.id)?.args || JSON.parse(call.function.arguments || '{}') || {}; } catch {}
   const claude = Rules.asClaude(call.function.name, args, shown => AgentTools.place(this.cwd(conv), shown) || shown);
   return { ...claude, tool_use_id: call.id, tool_response: String(results.get(call.id) ?? '').slice(0, 4000) };
  });
  const got = await this.rules(conv, turn, 'PostToolBatch', { extra: { tool_calls: list } });
  if (!got) return;
  const names = got.acted.map(item => item.name);
  if (got.stop) turn.ruleStop ||= RULE_NOTES.stopped(names, got.stopReason);
  if (got.context.length && steps.length) {
   const last = steps.findLast(step => step.role === 'tool');
   if (last) last.content = `${last.content}\n\n${RULE_NOTES.context(names, got.context)}`;
  }
 }

 // The agent wants to finish (Stop). → a note that sends it back to work, or '' to let it finish. One sent back more than
 // Rules.STOP_CAP times in a row is let go, as Claude Code does; a step of work in between starts the count anew.
 async ruleStopping(conv, turn, said, agent = null) {
  if (!window.Rules || turn.quiet || turn.controller.signal.aborted) return '';
  const got = await this.rules(conv, turn, agent ? 'SubagentStop' : 'Stop', { extra: { stop_hook_active: (turn.stopKept || 0) > 0, last_assistant_message: String(said || '').slice(0, 20000) } }, agent);
  if (!got) return '';
  const names = got.acted.map(item => item.name);
  if (got.stop) { turn.ruleStop ||= RULE_NOTES.stopped(names, got.stopReason); return ''; }
  if (!got.block || (turn.stopKept || 0) >= Rules.STOP_CAP || (turn.stopTotal || 0) >= Rules.STOP_CAP * 6) return '';
  turn.stopKept = (turn.stopKept || 0) + 1;
  turn.stopTotal = (turn.stopTotal || 0) + 1;
  return RULE_NOTES.keep(got.acted.filter(item => item.block).map(item => item.name), got.blockReason || got.context.join('\n\n'));
 }

 // The user's message, before the model reads it (UserPromptSubmit), and at the first message of a chat its start
 // (SessionStart). → a note to go with the message, or ''; a rule that blocks the message ends the turn with its reason.
 async rulePrompt(conv, turn, entry) {
  if (!window.Rules) return '';
  const notes = [];
  const held = await Rules.untrusted(this.cwd(conv)).catch(() => null);
  if (held && !conv.rulesHeldTold) {
   conv.rulesHeldTold = true;
   const review = document.createElement('button');
   review.type = 'button';
   review.className = 'message-rule-action';
   review.textContent = I18n.t('rule.line.review');
   review.addEventListener('click', () => { this.settings.open(); this.settings.page('rules'); window.dispatchEvent(new CustomEvent('rules-project', { detail: this.cwd(conv) })); });
   turn.part?.view?.el?.before(this.ruleNote(I18n.t('rule.line.untrusted', { count: held.rules.length }), review));
  }
  if (conv.messages.filter(item => item.role === 'user').length === 1) {
   const started = await this.rules(conv, turn, 'SessionStart', { extra: { source: conv.record?.forkOf ? 'fork' : 'startup', model: turn.config.id || '' }, source: conv.record?.forkOf ? 'fork' : 'startup' });
   if (started?.context.length) notes.push(RULE_NOTES.started(started.acted.map(item => item.name), started.context));
  }
  // What a rule said when the model changed goes with this message.
  if (conv.ruleNotes?.length) notes.push(...conv.ruleNotes.splice(0));
  const got = await this.rules(conv, turn, 'UserPromptSubmit', { extra: { prompt: entry.text || '' }, prompt: entry.text || '' });
  if (got?.block || (got?.stop && !got.context.length)) {
   const names = got.acted.map(item => item.name);
   drop(conv.messages, entry);
   const error = new Error(RULE_NOTES.blocked(names, got.blockReason || got.stopReason));
   error.rule = true;
   throw error;
  }
  if (got?.context.length) notes.push(RULE_NOTES.started(got.acted.map(item => item.name), got.context));
  return notes.join('\n\n');
 }

 // Steps of the agent's plan made or closed, for the rules (TaskCreated, TaskCompleted). → what the agent is told when a
 // rule refuses them, or ''.
 async rulePlan(conv, turn, args, plan) {
  if (!window.Rules || !['start', 'add', 'done'].includes(args.action)) return '';
  const event = args.action === 'done' ? 'TaskCompleted' : 'TaskCreated';
  const subjects = args.action === 'done' ? [plan.steps[Number(args.step) - 1]?.text || ''] : (Array.isArray(args.steps) ? args.steps : []).map(String);
  for (const [k, subject] of subjects.entries()) {
   const id = args.action === 'done' ? String(args.step) : `${(plan.steps.findIndex(step => step.text === subject) + 1) || k + 1}`;
   const got = await this.rules(conv, turn, event, { extra: { task_id: id, task_subject: subject, task_description: args.action === 'done' ? String(args.proof || '') : '' }, task_subject: subject });
   if (got?.block) return `Error: the user's rule ${got.acted.filter(item => item.block).map(item => `“${item.name}”`).join(', ')} does not let this plan step ${event === 'TaskCreated' ? 'be added' : 'close'} yet: ${got.blockReason || 'no reason given'}`;
  }
  return '';
 }

 // The chat moved to another model (PostModelSwitch): what a rule says then goes to the model with the next message.
 ruleModel(conv, from, to) {
  if (!window.Rules || !conv || from === to) return;
  const name = id => String(id || '').replace(/^[a-z]+:/, '');
  this.rules(conv, null, 'PostModelSwitch', { to_model: name(to), extra: { from_model: name(from), to_model: name(to), requested_model: name(to), source: 'picker' } }).then(got => {
   if (got?.context.length) (conv.ruleNotes ||= []).push(RULE_NOTES.started(got.acted.map(item => item.name), got.context));
  }).catch(() => {});
 }

 // The app tells the user something they are waited for or should know (Notification): for rules that act on it.
 ruleNotice(conv, turn, type, message) {
  if (!window.Rules) return;
  this.rules(conv, turn, 'Notification', { extra: { message: String(message || ''), notification_type: type, title: 'Scoria' }, notification_type: type, message: String(message || '') }).catch(() => {});
 }

 // A read_file call that can run beside others: one that will not stop to ask the user.
 quietRead(conv, call) {
  if (call.function.name !== 'read_file') return false;
  let args;
  try { args = JSON.parse(call.function.arguments || '{}') || {}; } catch { return false; }
  try { return !AgentTools.needsApproval('read_file', args, { mode: this.modeOf(conv), cwd: this.cwd(conv), attached: this.attachedFiles(conv) }); }
  catch { return false; }
 }

 async useTool(conv, turn, view, call) {
  const name = call.function.name, cwd = this.cwd(conv);
  let args;
  try {
   args = JSON.parse(call.function.arguments || '{}') || {};
  } catch {
   return `Error: the arguments are not valid JSON: ${call.function.arguments.slice(0, 300)}. Call the tool again with valid JSON.`;
  }
  if (this.isPlainChat(conv)) {
   if (name === 'notepad') return this.useNotepad(conv, turn, args);
   if (name === 'routine') return this.useRoutine(conv, turn, args);
   if (name === 'calendar') return this.useCalendar(conv, turn, view, args);
   if (name === 'memory') return this.useMemory(conv, turn, args);
   if (name !== 'web_search' && name !== 'fetch_url') return 'Error: that tool is not available in Chat mode.';
   if (turn.controller.signal.aborted) return TOOL_NOTES.cancelled;
   this.say(turn, view, AgentLine.deed(name, args, cwd, null));
   const id = turn.tool = `${conv.id}-${++this.tools}`;
   (turn.tools ??= new Set()).add(id);
   turn.toolName = name;
   const stopped = new Promise(resolve => turn.controller.signal.addEventListener('abort', () => resolve(TOOL_NOTES.cancelled), { once: true }));
   try { return await Promise.race([AgentTools.run(name, args, { id, cwd }), stopped]); }
   catch (error) { return `Error: ${error.message}`; }
   finally { turn.tools?.delete(id); if (!turn.tools?.size) { turn.tool = ''; turn.toolName = ''; } else if (turn.tool === id) turn.tool = [...turn.tools].at(-1); }
  }
  // The notepad is the app's own: nothing on the computer changes, so it never waits for approval. Nor do routines:
  // what a routine does when it runs asks for approval then, step by step, as any task does.
  if (name === 'notepad') return this.useNotepad(conv, turn, args);
  if (name === 'routine') return this.useRoutine(conv, turn, args);
  if (name === 'calendar') return this.useCalendar(conv, turn, view, args);
  if (name === 'ask_user') return this.useAsk(conv, turn, view, args);
  if (name === 'memory') return this.useMemory(conv, turn, args);
  if (name === 'record') return this.useRecord(conv, turn, args);
  if (name === 'plan') return this.usePlan(conv, turn, args);
  // A file another agent is changing in its own turn is that agent's until it is done.
  if (name === 'write_file' || name === 'edit_file') {
   const path = AgentTools.place(cwd, args.path), held = path && Desk.holder(conv, path);
   if (held) {
    const task = held.chat.taskOf(held.conv);
    return `Error: ${this.peerName(conv, held)} is changing ${args.path} right now${task ? `, as part of its own task (“${task}”)` : ''}. Leave this file to it: do another part of your work first, or wait until it is done and read the file again before you change it.`;
   }
   if (path) Desk.claim(conv, path, String(args.path));
  }
  // Commands and git in a folder another agent works in: what would take or move its work is refused before anyone is
  // asked to approve it.
  const shared = name === AgentTools.shell || name === 'git' ? sharedKinds(name, args) : null;
  const refused = shared && this.sharedRefusal(conv, cwd, shared);
  if (refused) return refused;
  let apart = this.seat(conv);
  const browserPanel = this.browserOf(conv);
  // The user's rules see the step first: they may block it, ask about it whatever the mode, let it go without asking,
  // or change it (rules.js).
  const ruled = await this.ruleBefore(conv, turn, { name, args, cwd, apart, panel: browserPanel, id: call.id });
  if (ruled?.deny) return ruled.deny;
  if (ruled?.args) args = ruled.args;
  // Kept by the turn, not on the call: the call is saved with the chat, and this holds the browser and the chat.
  const stepOf = { name, args, cwd, apart, panel: browserPanel, id: call.id, notes: ruled?.notes || '' };
  (turn.ruleSteps ||= new Map()).set(call.id, stepOf);
  let asks = AgentTools.needsApproval(name, args, { mode: this.modeOf(conv), cwd, attached: this.attachedFiles(conv), apart, panel: browserPanel });
  if (asks && this.modeOf(conv) === 'ask' && ruled?.asks !== true) {
   const rule = AgentTools.approvalRule?.(name, args, { cwd, apart, panel: browserPanel });
   // Missing, locked or unreadable storage never grants access. Read on every step so a reset applies at once.
   if (rule && this.library.permissions) asks = !(await this.library.permissions(conv.id).catch(() => [])).includes(rule.key);
  }
  if (ruled?.asks === true) asks = true;
  else if (ruled?.asks === false) asks = false;
  if (asks) {
   if (turn.queue.length) return TOOL_NOTES.message;
   const permitted = await this.rulePermission(conv, turn, { name, args, cwd, apart, panel: browserPanel });
   if (permitted?.deny) return permitted.deny;
   if (permitted?.args) { args = permitted.args; stepOf.args = args; }
   if (!permitted?.allow) {
    const answer = await this.approve(conv, turn, view, { name, args, cwd, apart, panel: browserPanel, rule: ruled?.rule || '' });
    if (answer !== 'allow') return answer === 'deny' ? TOOL_NOTES.declined : answer;
   }
  }
  if (turn.controller.signal.aborted) return TOOL_NOTES.cancelled;
  if (name === 'skill') return this.useSkill(conv, turn, view, args);
  if (name === 'generate_image') return this.useGenerateImage(conv, args);
  if (name === 'show_pictures') return this.usePictures(conv, turn, view, args, { cwd, apart });
  // What the step does, in the line beside the ghost; the next step's words take its place (agent-line.js).
  this.say(turn, view, AgentLine.deed(name, args, cwd, apart));
  const panel = name.startsWith('browser_') ? browserPanel : null;
  // While the user has the browser the agent waits for it: the note to answer with if the wait ended some other way
  // than by Hand back, '' once the browser is the agent's again.
  const yielded = async () => {
   if (!panel.userHolds(apart)) return '';
   if (!turn.deed?.browserWait) turn.prevDeed = turn.deed || null;
   this.say(turn, turn.next || view, { verb: I18n.t('deed.browserWait'), what: '', browserWait: true });
   turn.waitingBrowser = true;
   const why = await new Promise(resolve => {
    let settled = false;
    const finish = reason => { if (settled) return; settled = true; resolve(reason); };
    turn.release = finish;
    panel.waitForAgent(apart).then(() => finish('back'));
   });
   turn.waitingBrowser = false;
   turn.release = null;
   turn.prevDeed = null;
   if (why === 'abort' || turn.controller.signal.aborted) return TOOL_NOTES.cancelled;
   if (why === 'message') return TOOL_NOTES.browserMessage;
   this.say(turn, turn.next || view, AgentLine.deed('browser_snapshot', {}, cwd, apart));
   return '';
  };
  let handed = '', handbackInfo = null;
  if (panel) {
   // Where it works is settled at its first step in the browser: another chat's agent may have begun there meanwhile.
   turn.browser = panel;
   apart = this.seat(conv);
   panel.drive(conv, true, !!apart);
   this.ensureBrowserCard(conv, panel, apart);
   if (panel.userHolds(apart)) {
    const note = await yielded();
    if (note) return note;
    handbackInfo = panel.consumeHandback?.(apart, conv) || null;
    handed = TOOL_NOTES.handedBack;
   } else {
    // If the user took and handed back control between two browser calls in the same assistant turn,
    // avoid blindly clicking stale refs; refresh the snapshot for action tools or prepend a note for read tools.
    const recent = panel.consumeHandback?.(apart, conv) || null;
    if (recent) {
     handbackInfo = recent;
     if (!['browser_snapshot', 'browser_read', 'browser_navigate', 'browser_tabs', 'browser_screenshot', 'browser_wait'].includes(name)) {
      handed = TOOL_NOTES.handedBack;
     }
    }
   }
  }
  const id = turn.tool = `${conv.id}-${++this.tools}`;
  (turn.tools ??= new Set()).add(id);
  const snaps = [];
  turn.toolName = name;
  // A stopped step ends at once. The tool is told to stop as well, but a page still loading or a wait in the browser
  // would otherwise hold the agent for up to a minute.
  // A message sent now cuts it short the same way.
  const stopped = new Promise(resolve => {
   turn.controller.signal.addEventListener('abort', () => resolve(TOOL_NOTES.cancelled), { once: true });
   // A command started while a message sent now waits goes to the background at once.
   if (cuttable(name)) {
    const cut = () => resolve(turn.controller.signal.aborted ? TOOL_NOTES.cancelled : TOOL_NOTES.cut);
    if (this.forMessage(turn)) cut();
    else turn.step?.signal.addEventListener('abort', cut, { once: true });
   }
  });
  try {
   if (shared) return await this.runShared(conv, turn, view, { name, args, id, cwd, apart, shared, stopped });
   if (!handed) {
    const running = AgentTools.run(name, args, { id, cwd, apart, panel });
    const done = await Promise.race([running, stopped]);
    if (done === TOOL_NOTES.cut && name === AgentTools.shell) return this.keepRunning(conv, { id, args, running });
    // A change made to a file is shown a moment under the ghost's line, then folds away (agent-line.js).
    if (name === 'edit_file' && typeof done === 'string' && done.startsWith('Edited ')) this.glanceEdit(turn.next || view, args);
    // Take control in the middle of the step: the step was cut, and the agent waits for the browser as above.
    if (!panel?.took(id) || done === TOOL_NOTES.cancelled || done === TOOL_NOTES.cut) {
     if (handbackInfo && typeof done === 'string' && !done.startsWith('Error:')) {
      const detail = this.describeHandback(handbackInfo);
      return [TOOL_NOTES.browserHandback, detail, done].filter(Boolean).join('\n\n');
     }
     return done;
    }
    const note = await yielded();
    if (note) return note;
    handbackInfo = panel.consumeHandback?.(apart, conv) || null;
    handed = TOOL_NOTES.cutShort;
   }
   for (;;) {
    const snapId = turn.tool = `${conv.id}-${++this.tools}`;
    turn.tools?.add(snapId); snaps.push(snapId);
    const now = await Promise.race([AgentTools.run('browser_snapshot', {}, { id: snapId, cwd, apart, panel }), stopped]);
    if (now === TOOL_NOTES.cancelled || now === TOOL_NOTES.cut) return now;
    if (panel?.took(snapId)) {
     const again = await yielded();
     if (again) return again;
     handbackInfo = panel.consumeHandback?.(apart, conv) || handbackInfo;
     continue;
    }
    const detail = this.describeHandback(handbackInfo);
    return [handed, detail, now].filter(Boolean).join('\n\n');
   }
  } catch (error) {
   return `Error: ${error.message}`;
  } finally {
   for (const snap of snaps) turn.tools?.delete(snap);
   turn.tools?.delete(id);
   if (!turn.tools?.size) { turn.tool = ''; turn.toolName = ''; }
   else if (turn.tool === id) turn.tool = [...turn.tools].at(-1);
  }
 }

 // A picture made to order through the user's own OpenAI key (desktop/images.js); without one, said plainly.
 async useGenerateImage(conv, args) {
  const bridge = window.openghost?.llm?.image;
  if (!bridge) return 'Error: image generation is not available here.';
  const key = this.settings.keys?.openai || '';
  if (!key) return 'Error: image generation needs an OpenAI API key in Settings \u2192 Providers (gpt-image-1). Say so plainly and stop.';
  try {
   const out = await bridge({ key, prompt: String(args.prompt || ''), size: args.size, refPath: args.ref ? String(args.ref) : '', cwd: this.cwd(conv) });
   if (!out?.dataUrl) return `Error: ${out?.error || 'the image service answered nothing'}`;
   return { text: `Generated image: ${args.prompt || ''}`, images: [{ label: String(args.prompt || 'Generated image').slice(0, 80), url: out.dataUrl }] };
  } catch (error) {
   return `Error: ${error.message}`;
  }
 }

 // The agent shows the user pictures (show_pictures): what it sees in the built-in browser, a picture from the
 // internet or an image file. Each is kept with the chat (desktop/pictures.js) and goes into the reply at once, under
 // what the agent has written so far, as pictures to leaf through; the agent goes on with its work.
 async usePictures(conv, turn, view, args, { cwd, apart }) {
  const items = (Array.isArray(args.pictures) ? args.pictures : []).filter(item => item && typeof item === 'object').slice(0, PICTURES.most);
  const bridge = window.openghost?.pictures;
  if (!items.length || !bridge) return PICTURES.none;
  // A chat with a password keeps its pictures sealed (desktop/pictures.js).
  const sealed = this.library.isProtected(conv.id);
  const shown = [], told = [];
  for (const [k, item] of items.entries()) {
   if (turn.controller.signal.aborted) return TOOL_NOTES.cancelled;
   // A temporary chat keeps nothing: pictures fetched or read from disk would be written under its id for good.
   if (conv.record?.temporary && (item.path || item.url || item.photos)) { told.push(`${k + 1}) not shown: a temporary chat keeps nothing`); continue; }
   const caption = String(item.caption || '').replace(/\s+/g, ' ').trim();
   // The main photos of the page open in the browser, several at once.
   if (item.photos && !item.ref && !item.url && !item.path) {
    let got;
    try { got = await this.browserPhotos(conv, turn, item.photos, { cwd, apart }); } catch (error) { got = { error: error.message }; }
    const list = (got?.pictures || []).filter(one => one?.url).slice(0, Math.max(0, PICTURES.most - shown.length));
    if (!list.length) { told.push(`${k + 1}) not shown: ${got?.error || PICTURES.noPhotos}`); continue; }
    for (const one of list) shown.push({ caption: caption || one.alt || one.title || '', url: one.url, page: /^https?:/i.test(one.page || '') ? one.page : '' });
    told.push(`${k + 1}) ${list.length} ${list.length === 1 ? 'photo' : 'photos'} of the page shown: ${caption}`);
    continue;
   }
   let got;
   try {
    if (item.path) got = await bridge.file(conv.id, AgentTools.place(cwd, String(item.path)) || String(item.path), sealed);
    else if (item.url) got = await bridge.web(conv.id, String(item.url), '', sealed);
    else got = await this.browserPicture(conv, turn, item, { cwd, apart });
   } catch (error) {
    got = { error: error.message };
   }
   if (!got?.url) { told.push(`${k + 1}) not shown: ${got?.error || 'it could not be taken'}`); continue; }
   shown.push({ caption: caption || got.alt || got.title || '', url: got.url, page: /^https?:/i.test(got.page || '') ? got.page : '' });
   told.push(`${k + 1}) shown${got.from === 'screen' ? ', the whole screen of the browser' : ''}: ${caption}`);
  }
  if (shown.length) {
   // Caption and page as Markdown takes them: no brackets in the one, no spaces or brackets in the other.
   const words = text => text.replace(/[[\]]/g, '').trim();
   const lines = shown.map(picture => picture.page
    ? `[![${words(picture.caption)}](${picture.url})](${picture.page.replace(/[<>()\s]/g, c => `%${c.charCodeAt(0).toString(16).toUpperCase().padStart(2, '0')}`)})`
    : `![${words(picture.caption)}](${picture.url})`);
   const part = turn.part;
   part.entry.content = join(part.entry.content || '', lines.join('\n'));
   turn.text = true;
   this.dismissGhost(view);
   view.stream.push(part.entry.content);
  }
  return [...told, shown.length ? PICTURES.done : ''].filter(Boolean).join('\n');
 }

 // A picture from the built-in browser, for show_pictures: of an element, of a part of the screen or of all of it.
 // Only looking: nothing on the page is touched, and the user may hold the browser meanwhile.
 async browserPicture(conv, turn, item, { cwd, apart }) {
  const panel = this.browserOf(conv);
  if (!panel || !panel.current(apart)) return { error: PICTURES.noBrowser };
  const args = { chat: conv.id, sealed: this.library.isProtected(conv.id) };
  for (const key of ['ref', 'x', 'y', 'width', 'height']) if (item[key] !== undefined && item[key] !== null && item[key] !== '') args[key] = item[key];
  return panel.run('browser_picture', args, { id: turn.tool || `${conv.id}-${++this.tools}`, cwd, apart });
 }

 // The main photos of the page open in the built-in browser (show_pictures with photos): how many the agent asked for.
 async browserPhotos(conv, turn, count, { cwd, apart }) {
  const panel = this.browserOf(conv);
  if (!panel || !panel.current(apart)) return { error: PICTURES.noBrowser };
  const args = { chat: conv.id, sealed: this.library.isProtected(conv.id), count: count === true ? 4 : Number(count) || 4 };
  return panel.run('browser_photos', args, { id: turn.tool || `${conv.id}-${++this.tools}`, cwd, apart });
 }

 // The agent asks the user (the ask_user tool): the composer of this chat turns into the card with the questions
 // (AskDeck), and the call waits there for as long as the user takes. Stop ends the wait, and so does a new message.
 async useAsk(conv, turn, view, args) {
  const questions = AskDeck.clean(args.questions);
  if (!questions.length) return ASK.bad;
  if (turn.queue.length) return ASK.message;
  if (!this.main.querySelector('.composer')) return ASK.side;
  this.dismissGhost(view);
  if (turn.next) this.dismissGhost(turn.next);
  const answers = await new Promise(resolve => {
   conv.ask = { questions, settle: resolve };
   this.syncAsk();
   this.onPlan?.(conv);
   // Asked in a chat that is not on screen: its row is marked, as for a reply that came in.
   if (!this.viewOf(conv) && conv.record && this.library.chat(conv.id)) this.library.update(conv.id, { unread: true });
   // The agent now waits for the user: one who is not looking is told so, as of a finished reply.
   this.replied(conv, I18n.t('notify.asks', { text: questions[0].question }));
   this.ruleNotice(conv, turn, 'agent_needs_input', questions[0].question);
  });
  conv.ask = null;
  this.syncAsk();
  this.onPlan?.(conv);
  if (typeof answers === 'string') return answers;
  turn.pills.push({ role: 'asked', items: AskDeck.record(questions, answers) });
  if (!turn.controller.signal.aborted) this.showGhost(turn.next || view);
  return AskDeck.report(questions, answers);
 }

 // The composer shows the question of the chat on screen, if it has one waiting, and else the cards that ask before
 // its agent acts (ApprovalDeck), if any wait.
 syncAsk() {
  const host = this.main.querySelector('.composer');
  if (!host) return;
  const ask = this.active?.ask || null;
  const cards = ask ? [] : this.pending(this.active).map(pending => pending.card);
  if (ask || this.deck) {
   this.deck ||= new AskDeck(host);
   if (ask) this.deck.show(ask);
   else this.deck.hide();
  }
  if (cards.length || this.approvalDeck) {
   this.approvalDeck ||= new ApprovalDeck(host);
   this.approvalDeck.show(cards);
  }
 }

 // The card that asks before the agent acts stands in the composer's place, as the agent's questions do; a chat with no
 // composer of its own keeps it in the reply, under the step it asks about.
 async approve(conv, turn, view, request) {
  this.dismissGhost(view);
  if (turn.next) this.dismissGhost(turn.next);
  const about = AgentTools.describe(request.name, request.args, request.cwd, request.apart, request.panel);
  // A helper's step (helpers.js) says whose it is.
  if (request.helper) about.title = I18n.t('helpers.asks', { name: request.helper, what: about.title });
  const rule = this.modeOf(conv) === 'ask' ? AgentTools.approvalRule?.(request.name, request.args, { cwd: request.cwd, apart: request.apart, panel: request.panel }) : null;
  const always = rule && !request.rule && this.library.allowPermission ? { hint: rule.hint, save: async () => {
   const saved = await this.library.allowPermission(conv.id, rule.key, turn.controller.signal);
   if (!saved) throw new Error('The permission could not be saved');
  } } : null;
  const card = new ApprovalCard({ ...about, always, rule: request.rule || '' });
  const pending = { ...request, card }, deck = !!this.main.querySelector('.composer');
  if (!deck) view.el.append(card.el);
  // The agent now waits for the user's OK: one who is not looking is told so, once while its steps wait together.
  if (!turn.approvals.size) this.replied(conv, I18n.t('notify.approve', { text: about.title }));
  this.announce(`${window.I18n?.t('a11y.approval') || 'Approval needed'}: ${about.title}`);
  this.ruleNotice(conv, turn, 'permission_prompt', about.title);
  turn.approvals.add(pending);
  if (deck) (this.viewOf(conv) || this).syncAsk();
  this.onPlan?.(conv);
  this.viewOf(conv)?.followBottom();
  // A step asked about by a helper that is then stopped needs no answer any more (helpers.js).
  request.signal?.addEventListener('abort', () => card.settle('deny'), { once: true });
  const answer = await card.answer;
  turn.approvals.delete(pending);
  this.onPlan?.(conv);
  if (deck) (this.viewOf(conv) || this).syncAsk();
  else card.dismiss();
  return answer;
 }

 async takeQueue(conv, turn) {
  const queued = turn.queue.splice(0), old = turn.part;
  // Taken from here on: the messages stop waiting before anything is read for them, so none can be taken back halfway.
  for (const { bubble } of queued) QueuedRing.lift(bubble);
  this.closePart(conv, old);
  this.postPills(conv, turn, old.view.el);
  for (const { prompt, bubble } of queued) {
   const entry = { role: 'user', text: prompt.text, at: prompt.at ?? Date.now() };
   await this.compose(conv, entry, prompt);
   conv.messages.push(entry);
   this.nodes.set(entry, bubble);
   conv.tokens += estimate([entry]);
  }
  this.openPart(conv, turn, turn.next);
  turn.next = null;
 }

 openPart(conv, turn, view = null) {
  view ||= this.assistantMessage(conv);
  if (!view.el.isConnected) conv.list.append(view.el);
  conv.browserCard?.ensureBottom?.();
  // Each part of a reply notes the model that wrote it, for the chat's stats and for a model that later takes over.
  const entry = { role: 'assistant', content: '', steps: [], turn: turn.id, model: turn.config.id, at: window.MessageDates?.now() ?? Date.now() };
  conv.messages.push(entry);
  view.el.__entry = entry;
  window.MessageDates?.mark(view.el, entry.at);
  turn.part = { view, entry };
  turn.parts.push(turn.part);
 }

 closePart(conv, { view, entry }) {
  this.dismissGhost(view);
  if (!entry.steps.length && !entry.content) drop(conv.messages, entry);
  view.stream.finish().then(() => {
   view.el.classList.remove('is-streaming');
   window.Transparency?.attach(view.el, entry);
   if (entry.content.trim()) view.showTools?.(entry.at, entry);
   else collapse(view.el);
  });
 }

 async end(conv, turn, error, finish) {
  if (conv.turn !== turn) return;
  const { view, entry } = turn.part, aborted = error?.name === 'AbortError';
  for (const pending of turn.approvals) pending.card.settle('deny');
  conv.turn = null;
  Desk.leave(conv);
  if (turn.switch && this.library.chat(conv.id)) {
   this.library.update(conv.id, { model: turn.switch });
   this.settings.setModel(turn.switch);
  }
  (turn.browser || this.browserOf(conv))?.drive(conv, false);
  this.disposeBrowserCard(conv);
  if (!entry.steps.length) drop(conv.messages, entry);
  this.postPills(conv, turn, view.el);
  if (turn.next) collapse(turn.next.el);
  const queued = turn.queue.splice(0).map(({ prompt, bubble }) => {
   const item = { role: 'user', text: prompt.text, attachments: prompt.attachments.map(slim), content: prompt.text, at: prompt.at ?? Date.now() };
   conv.messages.push(item);
   this.nodes.set(item, bubble);
   QueuedRing.lift(bubble);
   return this.compose(conv, item, prompt).catch(() => {});
  });
  await Promise.all(queued);
  if (conv.record && this.library.chat(conv.id)) {
   this.save(conv);
   if (turn.text && !conv.record.named) this.name(conv, turn.config);
  }
  if (!this.viewOf(conv)) {
   conv.unread = true;
   if (conv.record && this.library.chat(conv.id)) this.library.update(conv.id, { unread: true });
  }
  this.dismissGhost(view);
  this.announce((aborted ? window.I18n?.t('chat.stopped') : turn.deed ? `${turn.deed.verb} ${turn.deed.what}`.trim() : window.I18n?.t('a11y.done')) || '');
  this.onChange();
  await view.stream.finish();
  view.el.classList.remove('is-streaming');
  const text = !!entry.content.trim();
  let noted = true;
  if (error?.rule) {
   // A rule of the user's did not let the message through: said in a line, with nothing to retry.
   view.el.hidden = false;
   this.note(view, error.message);
  } else if (error && !aborted) {
   // A summary-only turn keeps its empty answer hidden until it has a real error to show.
   view.el.hidden = false;
   this.fail(conv, view, error);
   this.rules(conv, turn, 'StopFailure', { extra: { error: ruleError(error), error_details: String(error.message || '').slice(0, 2000), last_assistant_message: String(error.message || '').slice(0, 2000) }, error: ruleError(error) }).catch(() => {});
  } else if (turn.ruleStop) this.note(view, turn.ruleStop);
  else if (turn.quiet) noted = false;
  else if (aborted) this.note(view, I18n.t('chat.stopped'));
  else if (FINISH_NOTES.includes(finish)) this.note(view, I18n.t(`finish.${finish}`));
  else if (!turn.text) this.note(view, I18n.t('chat.empty'));
  else noted = false;
  const last = text ? view : turn.parts.findLast(item => item.entry.content.trim() && item.view.el.isConnected)?.view;
  if (last) {
   const tools = last.el.querySelector('.message-tools') || this.toolbar(true, last.el.__entry?.at, true), box = last === view && view.el.querySelector('.message-error, .message-note');
   if (box) box.before(tools);
   else last.el.append(tools);
  }
  if (!text && !noted) collapse(view.el);
  window.MessageDates?.sync(conv.list);
  this.viewOf(conv)?.followBottom();
  // A protected chat left while it was replying locks fully once the reply is saved.
  if (conv.locked && !conv.turn) this.seal(conv);
  // An agent that stopped to wait for the user, for its plan's sake, is told of as waiting, whatever its reply says.
  if (!error && !aborted && turn.waits) this.replied(conv, I18n.t('notify.waits', { text: turn.waits }));
  if (!error && !noted && !turn.quiet && text) {
   if (!turn.waits) this.replied(conv, turn.parts.findLast(part => part.entry.content.trim())?.entry.content || '');
   this.ruleNotice(conv, turn, 'agent_completed', turn.parts.findLast(part => part.entry.content.trim())?.entry.content?.slice(0, 400) || '');
   this.foresee(conv, turn);
  }
  // A command that ended in the background while this turn was finishing is told of in a turn of its own.
  if (!aborted) Promise.resolve().then(() => this.wakeForJobs(conv));
  if (!this.viewOf(conv)) this.scheduleTrim();
 }

 // A finished reply, for the user who may not be looking (notify.js): the chat's key and its name.
 replied(conv, text) {
  if (this.library.isLocked?.(conv.id)) {
   window.Notify?.replied(`chat:${conv.id}`, '', I18n.t('chat.locked'));
   return;
  }
  window.Notify?.replied(`chat:${conv.id}`, this.library.chat(conv.id)?.title || '', text);
 }

 // The message the user is likely to send next, asked of the chat's model once its answer stands (predictions.js). The
 // request is the one just made, word for word and with the same cache mark, the answer after it and one message from
 // the app at the end; nothing of it stays in the chat.
 async foresee(conv, turn) {
  if (!this.onPredict || conv.turn || conv.ask || conv.locked || !conv.record) return;
  // The first exchange of a chat says too little of where it is going.
  if (conv.messages.filter(entry => entry.role === 'user').length < 2 || !Predictions.due()) return;
  this.forget(conv);
  const guess = conv.guess = { controller: new AbortController(), text: '' };
  try {
   const messages = [...(await this.system(conv)).map(content => ({ role: 'system', content })), ...withPictures(this.history(conv), UserContext.pictures())];
   const at = this.seam(conv, messages);
   if (messages[at]) messages[at] = { ...messages[at], cache: true };
   messages.push({ role: 'user', content: Predictions.PROMPT });
   if (conv.guess !== guess || conv.turn) return;
   const said = await Providers.predict(turn.config, { messages, tools: this.agent(conv) ? AgentTools.schemas : this.activeTools(conv), signal: guess.controller.signal, session: this.session(conv) });
   if (conv.guess !== guess || conv.turn) return;
   guess.text = Predictions.clean(said);
   if (guess.text) this.onPredict(conv);
   else conv.guess = null;
  } catch {
   if (conv.guess === guess) conv.guess = null;
  }
 }

 // A chat's prediction is let go: asked for no longer, shown no longer. `unused`: it was there to be taken and was not.
 forget(conv, unused = false) {
  const guess = conv?.guess;
  if (!guess) return;
  conv.guess = null;
  guess.controller.abort();
  if (guess.text && unused) Predictions.left();
  if (guess.text) this.onPredict?.(conv);
 }

 // The prediction for the chat on screen, when there is one to show.
 get prediction() {
  const conv = this.active;
  return conv && !conv.turn && !conv.ask && !conv.locked ? conv.guess?.text || '' : '';
 }

 // Taken into the message field: it has done its work.
 takePrediction() {
  const conv = this.active, text = this.prediction;
  if (!text) return '';
  Predictions.used();
  this.forget(conv);
  return text;
 }

 async compactIfNeeded(conv, turn) {
  const used = conv.tokens || estimate(this.history(conv)), plan = this.span(conv, turn.config);
  if (plan.manual && !plan.on) return;
  if (this.ahead(conv, used, plan) < plan.limit) return;
  // In economy a turn makes so many summaries at most; past them it goes on over the limit, and the agent is told once
  // (COMPACT.perTurn). Outside economy the window itself is the limit, and the summary always comes.
  if (plan.on && (turn.compacts || 0) >= COMPACT.perTurn) {
   if (!turn.overflowTold) {
    turn.overflowTold = true;
    const step = { role: 'user', content: COMPACT.overflow };
    turn.part?.entry?.steps?.push(step);
   }
   return;
  }
  // Right after a summary there is little new to fold: what fills the window is the rest (the instructions, the record,
  // a huge file). Another summary would change nothing and would come again at every step, so the request goes as it is.
  const start = conv.messages.findLastIndex(entry => entry.role === 'compact');
  if (start >= 0 && estimate(flat(conv.messages.slice(start + 1))) < plan.room * COMPACT.part) {
   // In economy the task's latest steps kept word for word after the summary can be what holds the chat over its
   // limit: the summary is made again once without them (they are in it already), and no more after that.
   if (plan.on && conv.messages[start].tail) { turn.compacts = (turn.compacts || 0) + 1; await this.compact(conv, turn, null, { bare: true }); }
   return;
  }
  if (plan.on) turn.compacts = (turn.compacts || 0) + 1;
  await this.compact(conv, turn);
  // Should the next request still not fit under the limit (a heavy start of every request), the summary is made once
  // more without the task's latest steps, before anything is sent.
  const made = conv.messages.findLast(entry => entry.role === 'compact');
  if (plan.on && made?.tail && this.ahead(conv, conv.tokens, plan) >= plan.limit) await this.compact(conv, turn, null, { bare: true });
 }

 switchLabels(from, to) {
  const name = id => this.settings.find(id)?.name || id;
  return {
   running: I18n.t('compact.switch.running', { name: name(to) }),
   done: I18n.t('compact.switch.done', { name: name(to) }),
   failed: I18n.t('compact.switch.failed', { name: name(from) }),
  };
 }

 async compact(conv, turn, labels = null, { bare = false } = {}) {
  const messages = conv.messages;
  let at = messages.length;
  while (at > 0 && (messages[at - 1].role === 'user' || (messages[at - 1].steps && !messages[at - 1].steps.length))) at--;
  if (!at) return true;
  const middle = at === messages.length;
  // The user's rules may hold the summary back (PreCompact), or say what it must keep.
  const trigger = turn.compacting || turn.switch ? 'manual' : 'auto';
  const held = await this.rules(conv, turn, 'PreCompact', { extra: { trigger, custom_instructions: null }, trigger });
  if (held?.block) return false;
  const keepAlso = held?.instructions || (held?.context.length ? held.context.join(' ') : '');
  const notice = this.compactNotice(true, labels);
  if (middle) {
   // A place still kept for a message the user took back would be left above the summary's line: it is let go.
   if (turn.next && !turn.queue.length) {
    collapse(turn.next.el);
    turn.next = null;
   }
   this.closePart(conv, turn.part);
   conv.list.append(notice);
  } else {
   const first = this.nodes.get(messages[at]);
   if (first?.isConnected) first.before(notice);
   else turn.part.view.el.before(notice);
  }
  this.viewOf(conv)?.followBottom();
  let summary = '';
  const costs = [];
  // In economy the summary and what stays after it are measured by the chat's limit, and the request that writes the
  // summary stays under it too, so it never costs the higher price the chat is kept from.
  const plan = this.span(conv, turn.config), ghost = window.Economy?.ghost(this.ghostOf(conv)), level = this.ghostOf(conv);
  const room = compactRoom(plan.on ? { ...turn.config, window: plan.room } : turn.config);
  // The transcript the summary is written from fits the request that carries it: under the chat's limit in economy,
  // within the window of the model that writes it otherwise. What does not fit is cut from its middle.
  const reach = Math.min(COMPACT.total, Math.floor((plan.on ? plan.limit : Number(turn.config.window) || this.settings.windowOf(turn.config.id)) * 0.8 * CONTEXT.chars));
  try {
   // A later summary reads the previous summary and what was said after it, not the messages that summary already folded.
   const earlier = messages.findLastIndex((item, k) => k < at && item.role === 'compact');
   const source = earlier >= 0 ? [messages[earlier], ...messages.slice(earlier + 1, at)] : messages.slice(0, at);
   // What does not fit one request is summarized part by part, each part with the summary so far: nothing is left out.
   // A whole number: OpenAI turns down a decimal one (13,200 × 1.5 is 19,800.000000000004 in floating point).
   const most = ghost ? Math.max(room, Math.min(Math.ceil(window.Economy.summaryTokens(level) * 1.5), Number(turn.config.output) || COMPACT.output * 4)) : room;
   const parts = pieces(source, Math.max(Math.floor(reach / 2), reach - Math.ceil(most * CONTEXT.chars) - 4000));
   const ask = content => Providers.complete(turn.config, {
    messages: [{ role: 'system', content: [ghost ? `${COMPACT.prompt} ${COMPACT.ghost(ghost.words)}` : COMPACT.prompt, keepAlso ? `The user's rules ask this of the summary: ${keepAlso}` : ''].filter(Boolean).join(' ') }, { role: 'user', content }],
    maxTokens: most,
    signal: turn.controller.signal,
    waited: true,
    onUsage: usage => { costs.push(usage); },
   });
   for (const part of parts) {
    // What this summary folds in: the summary so far, or for the first part the chat's previous one.
    const prior = summary || (earlier >= 0 ? messages[earlier].summary : ''), input = summary ? `[Summary of what came before]\n${summary}\n\n${part}` : part;
    let written = await ask(input);
    if (!written) { summary = ''; break; }
    const lost = prior ? dropped(prior, written) : [];
    if (lost.length) {
     const again = await ask(`${input}\n\n${COMPACT.again(written, lost)}`);
     if (again && dropped(prior, again).length < lost.length) written = again;
    }
    summary = written;
   }
  } catch (error) {
   // Never continue with another request to the same unavailable model after a failed summary. Let end() release
   // the turn, expose the provider error and roll back a failed model switch, with the original history intact.
   if (middle && error.name !== 'AbortError') this.openPart(conv, turn);
   this.finishNotice(notice, false);
   throw error;
  }
  if (middle) this.openPart(conv, turn);
  if (!summary) {
   this.finishNotice(notice, false);
   return false;
  }
  const entry = { role: 'compact', summary, resume: middle, model: turn.config.id };
  const from = messages.findLastIndex((item, k) => k < at && item.role === 'compact'), before = messages.slice(from + 1, at);
  // The skills in use go on past the summary word for word: a summary of their instructions would lose them halfway.
  const skills = Skills.blocks([...(from >= 0 && messages[from].skills ? [{ content: messages[from].skills }] : []), ...flat(before)]);
  if (skills) entry.skills = skills;
  // The last two messages and the last two replies stay word for word as text, whichever model continues: the entries
  // they are read from, and the room they may take. The previous summary's last turns still count when only one new
  // exchange followed it.
  // In economy, a summary made while the agent works keeps the task's latest steps word for word (`tail`).
  // They take no more than leaves the next request under the limit, with what every request carries, the summary just
  // written and the turns kept as text counted in.
  // In Ghost Max more stays: more turns, and the task's latest steps, within the level's room.
  const own = messages[at - 1], size = Number(turn.config.window) || this.settings.windowOf(turn.config.id);
  const keptRoom = ghost ? Math.min(Math.floor(size * ghost.kept), ghost.keptMost) : Math.floor((plan.on ? plan.room : size) * COMPACT.keptShare);
  const fit = plan.on ? Math.floor(plan.limit - (conv.base || 0) - estimate([{ content: summary }]) - plan.room * COMPACT.keptShare - COMPACT.spare) : ghost ? Math.floor(plan.limit - (conv.base || 0) - estimate([{ content: summary }]) - keptRoom - COMPACT.spare) : 0;
  const shares = plan.on ? [Math.floor(plan.limit * COMPACT.tailShare), Math.floor(plan.limit * COMPACT.tailMost)] : ghost ? [ghost.tail, ghost.tail] : [0, 0];
  const tail = (plan.on || ghost) && !bare && middle && fit > 0 && own?.role === 'assistant' && own.steps?.length ? tailOf(own.steps, Math.min(shares[0], fit), Math.min(shares[1], fit)) : 0;
  if (tail) entry.tail = tail;
  const turns = keptSpan(messages.slice(0, tail ? at - 1 : at), ghost ? { user: ghost.turns, assistant: ghost.turns } : COMPACT.turns).length;
  if (turns) {
   entry.turns = turns;
   entry.room = keptRoom;
  }
  // How many messages of the conversation went into this summary: the mark in the chat says so.
  entry.count = before.filter(item => item.role === 'user' || item.role === 'assistant').length;
  for (const cost of costs) spend(entry, cost);
  messages.splice(at, 0, entry);
  this.nodes.set(entry, notice);
  // The chat starts anew from the summary: nothing of the requests before it is in the next one.
  conv.sent = 0;
  conv.tokens = estimate([...(await this.system(conv)).map(content => ({ content })), ...this.history(conv)]);
  // In economy the tools count too: the next request is held to the limit on this count.
  if (plan.on && (this.agent(conv) || this.isPlainChat(conv))) conv.tokens += Math.ceil(JSON.stringify(this.activeTools(conv) || []).length / CONTEXT.chars);
  conv.real = 0;
  if (conv.slotState) {
   for (const st of conv.slotState.values()) {
    st.sent = 0;
    st.real = 0;
    st.tokens = conv.tokens;
   }
  }
  this.finishNotice(notice, true, entry.count);
  this.save(conv);
  this.rules(conv, turn, 'PostCompact', { extra: { trigger, compact_summary: summary.slice(0, 20000) }, trigger }).catch(() => {});
  return true;
 }

 // The mark a summary leaves in the chat: sheets put together, seen from their edge, and under them how many messages
 // went into the summary. While the summary is being written the sheets come down one onto another.
 compactNotice(live, labels = null, count = 0) {
  const el = document.createElement('div');
  el.className = `thread-compact${live ? ' is-live' : ''}`;
  el.labels = labels;
  el.innerHTML = STACK;
  const text = document.createElement('span');
  text.className = 'thread-compact-text';
  el.append(text);
  if (live) text.textContent = labels?.running || I18n.t('compact.running');
  else this.foldedWords(text, count);
  return el;
 }

 // "24 messages folded into a summary", the number said a little louder; a summary whose number was not kept says only
 // that the conversation was compacted.
 foldedWords(text, count) {
  if (!count) { text.textContent = I18n.t('compact.done'); return; }
  const many = document.createElement('b');
  many.textContent = messagesCount(count);
  text.replaceChildren(many, ` ${I18n.t('compact.folded')}`);
 }

 finishNotice(el, ok, count = 0) {
  const text = el.querySelector('.thread-compact-text');
  el.classList.remove('is-live');
  el.classList.toggle('is-failed', !ok);
  if (!ok) text.textContent = el.labels?.failed || I18n.t('compact.failed');
  else if (el.labels?.done) text.textContent = el.labels.done;
  else this.foldedWords(text, count);
  if (!reducedMotion()) text.animate([{ opacity: 0, filter: 'blur(3px)' }, { opacity: 1, filter: 'blur(0)' }], { duration: 360, easing: 'ease-out' });
 }

 save(conv) {
  if (!this.library.chat(conv.id)) return;
  this.library.saveMessages(conv.id, conv.messages, conv.tokens, conv.goal || null);
  this.library.update(conv.id, { updated: Date.now(), preview: this.preview(conv) });
 }

 // What the chat's row in the sidebar shows of it (chat-preview.js): its last message's words and its latest picture.
 // A photo of the user's is made small first, once; the row keeps the one it had meanwhile.
 preview(conv) {
  const chat = this.library.chat(conv.id);
  if (!chat || chat.lock) return null;
  const { text, mine, photo } = ChatPreview.of(conv.messages, entry => this.promptOf(entry));
  if (!/^data:/i.test(photo)) return { text, mine, photo };
  if (conv.thumb?.src === photo) return { text, mine, photo: conv.thumb.url };
  if (conv.thumbing !== photo) {
   conv.thumbing = photo;
   ChatPreview.thumb(photo).then(url => {
    if (conv.thumbing !== photo) return;
    conv.thumb = { src: photo, url };
    const now = this.library.chat(conv.id);
    if (now && !now.lock && now.preview) this.library.update(conv.id, { preview: { ...now.preview, photo: url } });
   });
  }
  return { text, mine, photo: chat.preview?.photo || '' };
 }

 // Chats saved before their rows showed their last message have nothing to show yet: it is worked out for each of
 // them once, one chat at a time, while the app has nothing else to do.
 async fillPreviews() {
  for (const chat of [...this.library.chats]) {
   if ('preview' in chat || chat.lock) continue;
   await new Promise(resolve => (window.requestIdleCallback || setTimeout)(resolve));
   if (!this.library.chat(chat.id) || 'preview' in chat || chat.lock) continue;
   const { messages } = await this.library.conversation(chat.id).catch(() => ({ messages: [] }));
   const found = ChatPreview.of(messages, entry => this.promptOf(entry));
   const photo = await ChatPreview.thumb(found.photo);
   if (this.library.chat(chat.id) && !('preview' in chat) && !chat.lock) this.library.update(chat.id, { preview: { ...found, photo } });
  }
 }

 // The notes the user keeps beside a chat, for things to come back to (notepad.js shows them). The agent reads them in a
 // note from the app, and has a tool to bring one up, tick one off or write one down. It never acts on one by itself.
 // A note with a page is read in the marks the agent writes one in (NoteFormat), so it can rewrite it keeping its look.
 padLines(conv) {
  const line = text => { const flat = text.replace(/\s*\n\s*/g, ' / '); return flat.length > PAD.max ? `${flat.slice(0, PAD.max)}…` : flat; };
  const words = note => (note.html && window.NoteFormat ? NoteFormat.toText(note.html) : '') || note.text;
  return (conv.pad?.items || []).filter(note => !note.done && String(note.text || '').trim())
   .map(note => `- [${note.id}] ${line(words(note))}${note.reminded ? PAD.reminded : ''}`).join('\n');
 }

 // Every change is saved at once and told to whoever shows the notes.
 padChanged(conv, change) {
  if (conv.record && this.library.chat(conv.id)) this.library.saveNotes(conv.id, conv.pad);
  if (change.kind === 'check') this.syncPills(conv);
  this.onNotes?.(conv, change);
 }

 // The agent writes a note as a page in a few plain marks (notepad.js, NoteFormat): its title, subheadings, points,
 // checklists and coloured words; the agent reads it back as its lines.
 addNote(conv, text, by = 'user') {
  const raw = String(text ?? '').replace(/\r\n?/g, '\n').trim();
  const page = by === 'agent' && window.NoteFormat && raw ? NoteFormat.fromText(raw.slice(0, PAD.page)) : null;
  const clean = page ? page.text.slice(0, PAD.page) : raw.replace(/\n{2,}/g, '\n').slice(0, PAD.max);
  if (!conv?.pad || !clean) return null;
  const note = { id: `n${conv.pad.next++}`, text: clean, done: false, at: Date.now(), by, reminded: 0 };
  if (page) note.html = page.html;
  conv.pad.items.push(note);
  this.padChanged(conv, { kind: 'add', note });
  return note;
 }

 // The agent rewrites a note at the user's word in the same marks it writes one in, so the note keeps a page's look.
 // Rewritten, it is a note the agent has not brought up yet.
 rewriteNote(conv, id, text) {
  const note = conv?.pad?.items.find(item => item.id === id);
  const raw = String(text ?? '').replace(/\r\n?/g, '\n').trim();
  if (!note || !raw || !window.NoteFormat) return null;
  const page = NoteFormat.fromText(raw.slice(0, PAD.page));
  if (!page.text) return null;
  note.text = page.text.slice(0, PAD.page);
  note.html = page.html;
  note.edited = Date.now();
  note.reminded = 0;
  this.padChanged(conv, { kind: 'rewrite', note });
  return note;
 }

 // A new note the user is about to write: empty until written in, and let go if left empty (notepad.js).
 createNote(conv) {
  if (!conv?.pad) return null;
  const note = { id: `n${conv.pad.next++}`, text: '', html: '', done: false, at: Date.now(), by: 'user', reminded: 0 };
  conv.pad.items.push(note);
  this.padChanged(conv, { kind: 'add', note });
  return note;
 }

 // A note written in its page (notepad.js): its page as kept (a few plain tags) and its words, line by line, which is
 // what the agent reads. Rewritten, it is a note the agent has not brought up yet.
 writeNote(conv, id, { text, html }) {
  const note = conv?.pad?.items.find(item => item.id === id);
  if (!note) return;
  const words = String(text ?? '').replace(/\r\n?/g, '\n').trim().slice(0, PAD.page);
  if (words !== note.text) note.reminded = 0;
  note.text = words;
  note.html = String(html ?? '');
  note.edited = Date.now();
  this.padChanged(conv, { kind: 'write', note });
 }

 pinNote(conv, id, pinned) {
  const note = conv?.pad?.items.find(item => item.id === id);
  if (!note || !!note.pinned === !!pinned) return;
  if (pinned) note.pinned = true; else delete note.pinned;
  this.padChanged(conv, { kind: 'edit', note });
 }

 // A note ticked back on waits for its moment again.
 checkNote(conv, id, done = true) {
  const note = conv?.pad?.items.find(item => item.id === id);
  if (!note || note.done === done) return;
  note.done = done;
  if (!done) note.reminded = 0;
  this.padChanged(conv, { kind: 'check', note });
 }

 removeNote(conv, id) {
  const at = conv?.pad ? conv.pad.items.findIndex(item => item.id === id) : -1;
  if (at < 0) return;
  const [note] = conv.pad.items.splice(at, 1);
  this.padChanged(conv, { kind: 'remove', note });
 }

 // The agent's hand on the notepad: it brings a note up in the chat, ticks one off, or writes one down when asked to.
 useNotepad(conv, turn, args) {
  if (!conv.pad) return PAD.elsewhere;
  const action = String(args.action || '');
  if (action === 'add') {
   const note = this.addNote(conv, args.text, 'agent');
   if (!note) return PAD.empty;
   turn.pills.push({ role: 'noted', note: note.id, text: PAD.pill(note.text) });
   return PAD.noted(note.id, note.text);
  }
  if (action !== 'remind' && action !== 'done' && action !== 'edit') return PAD.action;
  const id = String(args.id ?? '').trim().replace(/^\[|\]$/g, ''), note = conv.pad.items.find(item => item.id === id);
  if (!note) return `${PAD.none(id)} The notepad as it stands now:\n${this.padLines(conv) || TOOL_NOTES.padEmpty}`;
  if (action === 'done') {
   this.checkNote(conv, note.id, true);
   return PAD.ticked(note.text);
  }
  if (action === 'edit') {
   const rewritten = this.rewriteNote(conv, note.id, args.text);
   if (!rewritten) return PAD.empty;
   turn.pills.push({ role: 'noted', edited: true, note: note.id, text: PAD.pill(rewritten.text) });
   return PAD.rewritten(note.id, NoteFormat.toText(rewritten.html));
  }
  if (note.done) return PAD.done;
  note.reminded = Date.now();
  turn.pills.push({ role: 'reminder', note: note.id, text: PAD.pill(note.text) });
  this.padChanged(conv, { kind: 'remind', note });
  return PAD.shown(note.text);
 }

 // Whether a conversation keeps routines of its own: a chat does; a mini chat only reads its chat's (see SideChat).
 routinable(conv) {
  return Routines.available && !!conv?.record;
 }

 // The agent's hand on the chat's routines (routines.js): a new one, one changed, paused, started again or taken away.
 // Each stands in the chat as a pill, and the app keeps them and runs them on time.
 async useRoutine(conv, turn, args) {
  if (!this.routinable(conv)) return ROUTINE.elsewhere;
  if (this.library.isProtected(conv.id)) return ROUTINE.locked;
  const action = String(args.action || ''), text = String(args.text ?? '').trim(), mark = (kind, item) => turn.pills.push({ role: 'routine', kind, routine: item.id, text: item.text, say: Routines.say(item.rule) });
  const failed = error => ({ past: `${ROUTINE.past} ${ROUTINE.clock()}`, rule: ROUTINE.when, text: ROUTINE.empty, full: ROUTINE.full }[error] || ROUTINE.failed);
  if (action === 'add') {
   if (!text) return ROUTINE.empty;
   const rule = RoutineRule.clean(args.when);
   if (!rule) return ROUTINE.when;
   const { item, error } = await Routines.add({ text, rule, chat: conv.id, own: false, effort: turn.config.effort, by: 'agent' });
   if (!item) return failed(error);
   mark('set', item);
   return `${ROUTINE.added(item)} ${ROUTINE.clock()}`;
  }
  if (!['edit', 'pause', 'resume', 'remove'].includes(action)) return ROUTINE.action;
  const id = String(args.id ?? '').trim().replace(/^\[|\]$/g, ''), item = Routines.of(conv.id).find(one => one.id === id);
  if (!item) return `${ROUTINE.none(id)} The routines of this chat:\n${Routines.lines(conv.id) || TOOL_NOTES.routinesNone}`;
  if (action === 'remove') {
   await Routines.remove(item.id);
   mark('removed', item);
   return ROUTINE.removed(item);
  }
  const changes = action === 'edit' ? {} : { paused: action === 'pause' };
  if (action === 'edit') {
   if (text) changes.text = text;
   if (args.when) {
    const rule = RoutineRule.clean(args.when);
    if (!rule) return ROUTINE.when;
    changes.rule = rule;
   }
   if (!Object.keys(changes).length) return ROUTINE.empty;
  }
  const result = await Routines.update(item.id, changes);
  if (!result.item) return failed(result.error);
  mark(action === 'edit' ? 'changed' : action === 'pause' ? 'paused' : 'resumed', result.item);
  return `${(action === 'edit' ? ROUTINE.changed : action === 'pause' ? ROUTINE.paused : ROUTINE.resumed)(result.item)} ${ROUTINE.clock()}`;
 }

 // The agent's hand on the user's calendar (calendar-agent.js). A change to an entry the user made waits for their OK,
 // on the card every other step asks with.
 useCalendar(conv, turn, view, args) {
  return CalendarAgent.use({
   conv, turn, args, mode: this.isPlainChat(conv) ? 'ask' : this.modeOf(conv),
   waiting: () => (turn.queue.length ? TOOL_NOTES.message : ''),
   ask: request => this.approve(conv, turn, view, { name: 'calendar', args: request, cwd: this.cwd(conv) }),
  });
 }

 // A routine the user set up, changed or took away by hand stands in its chat as a pill, as one of the agent's does.
 // While the agent is at work there it comes after the agent's step, with the agent's own pills.
 markRoutine(conv, kind, item) {
  const entry = { role: 'routine', kind, routine: item.id, text: item.text, say: Routines.say(item.rule) };
  if (conv.turn) { conv.turn.pills.push(entry); return; }
  conv.messages.push(entry);
  const el = this.entryView(entry);
  this.nodes.set(entry, el);
  this.attach(conv);
  conv.list.append(el);
  if (conv === this.active) {
   this.main.classList.remove('is-empty');
   this.follow = true;
   this.followBottom();
  }
  RoutinePill.enter(el);
  // Saved without moving the chat up the list: nothing was said in it.
  this.library.saveMessages(conv.id, conv.messages, conv.tokens);
 }

 // The model and effort a routine runs with: the chat's model, and the effort kept with the routine when that model has it.
 routineConfig(conv, item) {
  const config = this.config(conv);
  return item.effort && config.efforts?.includes(item.effort) ? { ...config, effort: item.effort } : config;
 }

 // A routine is due (the app says so): it runs in its chat, on screen or not, once the work under way there is done.
 // A sealed chat can be neither read nor written, so a routine of a locked chat waits for its next time.
 async runRoutine({ id, at }) {
  await Routines.ready;
  const item = Routines.find(id), record = item && this.library.chat(item.chat);
  if (!item) return;
  if (!record || record.trashed) { if (!record) Routines.forget(item.chat); return; }
  if (this.library.isLocked(item.chat)) return;
  let conv = this.conversations.get(item.chat);
  if (!conv) {
   conv = new Conversation(record);
   this.conversations.set(item.chat, conv);
   conv.loading = true;
   conv.ready = Promise.resolve(this.load(conv)).finally(() => { conv.loading = false; });
  }
  if (conv.locked) return;
  conv.pinnedByRoutine = (conv.pinnedByRoutine || 0) + 1;
  try {
   try { await conv.ready; } catch { return; }
   while (conv.turn) await new Promise(resolve => setTimeout(resolve, 1500));
   if (!this.library.chat(item.chat) || conv.locked) return;
   const config = this.routineConfig(conv, item);
   const entry = { role: 'user', text: item.text, attachments: [], content: ROUTINE.run(item, at), routine: { id: item.id, at }, at: window.MessageDates?.now() ?? Date.now() };
   const el = RoutinePill.build({ kind: 'ran', routine: item.id, at, text: item.text });
   window.MessageDates?.mark(el, entry.at);
   this.attach(conv);
   conv.list.append(el);
   this.nodes.set(entry, el);
   if (conv === this.active) {
    this.main.classList.remove('is-empty');
    this.follow = true;
   }
   RoutinePill.enter(el);
   this.library.update(conv.id, { updated: Date.now() });
   // Without a model to run on, the chat says so where the reply would stand, as it does for a message.
   if (!config.ready) {
    conv.messages.push(entry);
    this.save(conv);
    const view = this.assistantMessage(conv);
    view.el.classList.remove('is-streaming');
    view.status.remove();
    conv.list.append(view.el);
    this.note(view, I18n.t('routine.noModel'));
    return;
   }
   const turn = this.begin(conv, config);
   conv.messages.push(entry);
   this.openPart(conv, turn);
   this.onChange();
   this.viewOf(conv)?.followBottom();
   await this.drive(conv, turn);
  } finally {
   conv.pinnedByRoutine = Math.max(0, (conv.pinnedByRoutine || 1) - 1);
   if (!this.viewOf(conv)) this.scheduleTrim();
  }
 }

 // A skill the agent loads, or puts in from a link. Either stands in the chat as a small pill: the user sees which
 // instructions the agent took up, and what it added for every chat.
 async useSkill(conv, turn, view, args) {
  const action = String(args.action || ''), folder = this.cwd(conv), name = String(args.name || '').trim().replace(/^\//, '');
  if (action === 'add') {
   if (!String(args.url || '').trim()) return SKILL.noLink;
   const ready = await Skills.prepare(args.url, name);
   if (!ready.token) return `Error: ${ready.error}`;
   // The user says yes to a skill before it goes in, whatever the permission mode: it is new instructions for every chat.
   const answer = turn.queue.length ? 'message' : await this.askSkill(conv, turn, view, ready.skill);
   if (answer !== 'allow') {
    await Skills.discard(ready.token);
    return answer === 'message' ? TOOL_NOTES.message : SKILL.declined(ready.skill.name);
   }
   const { skill, updated, error } = await Skills.commit(ready.token);
   if (!skill) return `Error: ${error}`;
   turn.pills.push({ role: 'skill', kind: updated ? 'updated' : 'added', name: skill.name, text: skill.description });
   return SKILL.added(skill, updated);
  }
  if (action !== 'use') return SKILL.action;
  await Skills.refresh(folder).catch(() => {});
  const all = Skills.lines(folder) || TOOL_NOTES.skillsNone;
  if (!Skills.find(name, folder)) return `${SKILL.none(name)}\n${all}`;
  if (Skills.loaded(this.history(conv)).has(name)) return SKILL.already(name);
  const block = await Skills.content(name, folder).catch(() => null);
  if (!block) return `${SKILL.none(name)}\n${all}`;
  turn.pills.push({ role: 'skill', kind: 'used', name, text: Skills.find(name, folder)?.description || '' });
  return block;
 }

 // The card that asks before a skill goes in (SkillCard in skills.js), where the approval cards stand. Stop, or a new
 // message, answers it no.
 async askSkill(conv, turn, view, skill) {
  this.dismissGhost(view);
  if (turn.next) this.dismissGhost(turn.next);
  const card = new SkillCard(skill);
  view.el.append(card.el);
  turn.skillCard = card;
  this.viewOf(conv)?.followBottom();
  const answer = await card.answer;
  turn.skillCard = null;
  card.dismiss();
  if (answer === 'allow' && !turn.controller.signal.aborted) this.showGhost(turn.next || view);
  return turn.controller.signal.aborted ? 'deny' : answer;
 }

 // Why a command or a git step is not run while another agent works in this folder, or ''.
 sharedRefusal(conv, cwd, shared) {
  const peers = Desk.others(conv, cwd);
  if (!peers.length) return '';
  const who = seat => {
   const task = seat.chat.taskOf(seat.conv);
   return `${this.peerName(conv, seat)} is working in this folder right now${task ? ` (its task: “${task}”)` : ''}`;
  };
  for (const call of shared.gits) {
   const what = sweeps(call);
   if (what) return `Error: ${who(peers[0])}. “${what}” would move, reset or sweep up its unfinished work, so it is not run while that agent works. Do the rest of your task first, stage and commit only your own files by name, or ask the user.`;
   if (call.sub === 'add' || call.sub === 'commit') {
    for (const word of call.rest.filter(word => !word.startsWith('-'))) {
     const held = Desk.holder(conv, AgentTools.place(cwd, word));
     if (held) return `Error: ${who(held)}, and ${word} is one of the files it is changing. Leave that file out: stage and commit only your own files.`;
    }
   }
  }
  const named = shared.writes && Desk.named(conv, cwd, shared.text);
  if (named) return `Error: ${who(named.seat)}, and this command names ${named.shown}, a file it is changing. Leave that file to it: do another part of your work first, or wait until it is done and read the file again before you change it.`;
  return '';
 }

 // A command or git step in a folder that may be shared: installs, builds and git that changes things wait their turn
 // behind another agent's; the files the command changed are this agent's while it works; a server it started is told
 // by its port.
 async runShared(conv, turn, view, { name, args, id, cwd, apart, shared, stopped }) {
  const holder = turn.next || view, releases = [];
  for (const kind of ['build', 'git'].filter(kind => shared[kind])) {
   // A message sent now waits: a command that would wait for another agent's build or git first is not started.
   if (this.forMessage(turn) && Desk.others(conv, cwd).some(peer => peer.running.has(kind))) { releases.forEach(done => done()); return TOOL_NOTES.notDone; }
   let line = null;
   const release = await Desk.take(conv, cwd, kind, this.stepSignal(turn), () => {
    line ||= this.showLine(holder, I18n.t('chat.waiting'));
   });
   this.hideLine(line);
   if (!release) { releases.forEach(done => done()); return turn.controller.signal.aborted ? TOOL_NOTES.cancelled : TOOL_NOTES.notDone; }
   releases.push(release);
  }
  try {
   // The folder is looked at before and after the command when another agent works in it, and while a plan stands, whose
   // steps answer for what commands made, changed and removed (plan-proof.js).
   const peers = Desk.others(conv, cwd).length > 0, planned = this.planWatch(conv);
   const token = peers || planned ? await AgentTools.mark(cwd) : '';
   const before = shared.server ? new Set(await AgentTools.ports()) : null;
   const running = AgentTools.run(name, args, { id, cwd, apart });
   const done = await Promise.race([running, stopped]);
   if (done === TOOL_NOTES.cancelled) return done;
   // Sent a message now, a command goes on in the background, and holds its place at the build or in git till it ends.
   const seen = { cwd, token, before, peers, planned };
   if (done === TOOL_NOTES.cut && name === AgentTools.shell) {
    const held = releases.splice(0);
    return this.keepRunning(conv, { id, name, args, running, finish: output => this.afterCommand(conv, turn, output, seen), after: () => held.forEach(free => free()) });
   }
   return await this.afterCommand(conv, turn, done, seen);
  } finally {
   releases.forEach(done => done());
  }
 }


 // What the app saw a command do, once it has ended: the files it changed (for the plan's proofs, and against another
 // agent's files) and the ports it opened, added to what it printed.
 async afterCommand(conv, turn, done, { cwd, token, before, peers, planned }) {
  const notes = [];
  if (token) {
   const found = await AgentTools.changes(token);
   if (planned) PlanProof.note(conv, PlanProof.changes(found, shown => AgentTools.place(cwd, shown)));
   const crossed = [];
   if (peers) {
    for (const shown of [...found.touched, ...found.removed].slice(0, 200)) {
     const full = AgentTools.place(cwd, shown), held = full && Desk.holder(conv, full);
     if (held) crossed.push(`${shown} (${this.peerName(conv, held)})`);
     else if (full) Desk.claim(conv, full, shown);
    }
   }
   if (crossed.length) notes.push(`Note from the app: this command also changed files another agent is changing right now: ${crossed.slice(0, 8).join(', ')}. Tell the user, and do not touch them again.`);
  }
  if (before) {
   let opened = [];
   for (const until = Date.now() + DESK.settle; !opened.length && Date.now() < until && !turn.controller.signal.aborted;) {
    await new Promise(resolve => setTimeout(resolve, 500));
    opened = (await AgentTools.ports()).filter(port => !before.has(port));
   }
   for (const port of opened) Desk.servers.set(port, { conv, chat: this, task: this.taskOf(conv), at: Date.now() });
   if (planned) PlanProof.note(conv, opened.map(port => ({ kind: 'server', port })));
   if (opened.length) notes.push(`Note from the app: this computer now listens on port ${opened.join(', ')}, which this command opened.`);
  }
  return notes.length ? `${done}\n\n${notes.join('\n')}` : done;
 }

 // Whether the agent itself set the whole record to `brief` after the latest note of it, with write: then the request
 // holds it already, in the agent's own call, and a note would only repeat it. After a summary that call is gone, and
 // the note comes again.
 wroteRecord(messages, brief) {
  for (let i = messages.length - 1; i >= 0; i--) {
   const message = messages[i];
   if (message.role === 'user' && typeof message.content === 'string' && message.content.startsWith(TOOL_NOTES.record)) return false;
   for (const call of [...(message.tool_calls || [])].reverse()) {
    if (call.function?.name !== 'record') continue;
    let args = null;
    try { args = JSON.parse(call.function.arguments || '{}'); } catch {}
    return args?.action === 'write' && String(args.text ?? '').replace(/\r\n/g, '\n').trim() === brief;
   }
  }
  return false;
 }

 // The schemas this chat's agent is given. The mini chat over this chat gets the same record tool.
 toolSchemas(conv = null) {
  const most = conv ? this.recordLimit(conv) : RECORD.chars;
  if (most === RECORD.chars) return AgentTools.schemas;
  return AgentTools.schemas.map(tool => tool.function.name !== 'record' ? tool : { ...tool, function: { ...tool.function, description: tool.function.description.replace(RECORD.most(RECORD.chars), RECORD.most(most)) } });
 }

 // ---- Ghost Max (economy.js)

 // The chat's level of Ghost Max: 0, 1 or 2. A chat keeps the level it was given; one not sent yet has the level new
 // chats get. Plain Chat mode keeps no private agent record, so Ghost Max is never active there.
 ghostOf(conv = this.active) {
  if (this.isPlainChat(conv)) return 0;
  const own = conv?.record ? conv.record.ghost : conv?.ghost ?? window.Economy?.ghostLevel;
  return window.Economy?.ghost(own) ? own : 0;
 }

 // The chat on screen goes to Ghost Max at `level` (0: back to none); it saves nothing meanwhile, and new chats will too.
 setGhost(level) {
  const conv = this.active, ghost = window.Economy?.ghost(level) ? level : 0;
  if (!conv || conv.locked || this.isPlainChat(conv)) return false;
  window.Economy?.set(0, ghost);
  if (this.ghostOf(conv) === ghost && this.economyOf(conv) === 0) return true;
  if (conv.record) this.library.update(conv.id, { ghost, economy: 0 });
  else Object.assign(conv, { ghost, economy: 0 });
  this.onChange();
  return true;
 }

 // How many characters the chat's private record may hold.
 recordLimit(conv) {
  return window.Economy?.ghost(this.ghostOf(conv))?.record || RECORD.chars;
 }

 // A chat's plan (agent-plan.js): the latest one kept on its replies, and where it is kept.
 planAt(conv) {
  const messages = conv?.messages || [];
  for (let i = messages.length - 1; i >= 0; i--) if (messages[i].plan) return { plan: messages[i].plan, at: i };
  return null;
 }

 planOf(conv) {
  return this.planAt(conv)?.plan || null;
 }

 // What the top of the chat shows of its plan. A finished plan stays there until the user writes again. `waiting`: the
 // agent waits for the user, for the plan's sake until they write, or for an answer to its question or for an approval.
 planView(conv) {
  const found = this.planAt(conv);
  if (!found) return null;
  const { plan, at } = found, after = conv.messages.slice(at + 1).some(entry => entry.role === 'user'), finished = AgentPlan.finished(plan);
  if (finished && after) return null;
  return { plan, finished, running: !!conv.turn, waiting: !!conv.ask || !!conv.turn?.approvals.size || (!!plan.wait && !after) };
 }

 // The plan as the agent saw it last in this request: in a note, or in the answer to its own plan call.
 planSeen(messages) {
  for (let i = messages.length - 1; i >= 0; i--) {
   const message = messages[i];
   if (message.role === 'user' && typeof message.content === 'string' && message.content.startsWith(TOOL_NOTES.plan)) return message.content.slice(TOOL_NOTES.plan.length + 1);
   const seen = message.role === 'tool' ? AgentPlan.seen(message.content) : '';
   if (seen) return seen;
  }
  return '';
 }

 // The agent's plan. Every change of it is kept on this reply, so the chat holds it from here on; the agent is answered
 // with the plan as it now stands, so no note has to tell it again. Nothing of it waits for approval.
 async usePlan(conv, turn, args) {
  const { plan, text } = AgentPlan.apply(this.planOf(conv), args, { work: conv.planWork || 0, check: conv.planCheck || null, answered: !!conv.planAnswered });
  if (!plan) return text;
  // The user's rules see the plan's steps made (TaskCreated) and closed (TaskCompleted), and may refuse either.
  const ruled = await this.rulePlan(conv, turn, args, plan);
  if (ruled) return ruled;
  // A step closes once the app has looked at its result itself (plan-proof.js): before that it may be sent back, or
  // be shown what the app found first. The step keeps how it was shown to work, for the top of the chat.
  if (args.action === 'done' && this.planWatch(conv)) {
   const n = Number(args.step);
   const gate = await PlanProof.gate(conv, n, {
    io: this.proofIO(conv, turn), last: AgentPlan.finished(plan), vision: turn.config.vision !== false,
    texts: [...turn.parts.map(part => part.entry.content || ''), ...plan.steps.map(step => step.proof || '')], given: this.userTexts(conv),
   });
   if (gate.refuse) return gate.images.length ? { text: gate.refuse, images: gate.images } : gate.refuse;
   Object.assign(plan.steps[n - 1], { by: gate.by, saw: gate.saw });
  }
  turn.part.entry.plan = plan;
  turn.planned = true;
  // A closed step uses up one piece of the work done: work done at once (five pages read together) closes as many steps
  // in a row, and a step with nothing done for it is still refused. A new plan starts with none.
  if (args.action === 'start') conv.planWork = 0;
  if (args.action === 'done') conv.planWork = Math.max(0, (conv.planWork || 0) - 1);
  if (args.action === 'start') { conv.planCheck = null; conv.planAnswered = false; PlanProof.begin(conv); }
  if (args.action === 'done') PlanProof.closed(conv);
  if (args.action === 'wait') turn.waits = plan.wait;
  this.onPlan?.(conv);
  return text;
 }

 // Whether the app notes what the agent does, for its plan's steps: while a plan of this chat has steps open. A plan that
 // came back with the chat is watched from now on.
 planWatch(conv) {
  if (!AgentPlan.open(this.planOf(conv)).length) return false;
  if (!PlanProof.watching(conv)) PlanProof.begin(conv);
  return true;
 }

 // How the app looks at the work itself before a step of the plan closes: nothing of it runs a command or changes a file.
 proofIO(conv, turn) {
  const cwd = () => this.cwd(conv);
  return {
   project: () => AgentTools.proof.project(cwd()),
   facts: file => AgentTools.proof.facts(file),
   // The first pages of a PDF as pictures, as pdf_pages gives them.
   pdf: async file => {
    const got = await AgentTools.run('pdf_pages', { path: file, pages: '1-2' }, { id: `${conv.id}-${++this.tools}`, cwd: cwd() });
    return got && typeof got === 'object' ? got : null;
   },
   // Servers this agent started that are up now.
   servers: async () => {
    await Desk.refresh();
    return [...Desk.servers].filter(([port, server]) => server.conv === conv && Desk.live.has(port)).map(([port]) => port);
   },
   glimpse: (url, shots) => AgentTools.proof.glimpse({ url, cwd: cwd(), shots }),
   judge: docs => this.judgeDocs(conv, turn, docs),
  };
 }

 // What the user wrote in this chat, the latest last.
 userTexts(conv) {
  return conv.messages.filter(entry => entry.role === 'user').map(entry => typeof entry.text === 'string' ? entry.text : typeof entry.content === 'string' ? entry.content : '').filter(Boolean).slice(-6);
 }

 // Documents the plan made, weighed against the user's request by the chat's model asked apart: it sees the request and
 // what the files hold, nothing of what the agent said of them. Null when it can't say.
 async judgeDocs(conv, turn, docs) {
  const request = this.userTexts(conv).slice(-3).join('\n\n');
  if (!request.trim() || turn.controller.signal.aborted) return null;
  const answer = await Providers.complete(turn.config, { messages: PlanProof.judgeMessages(request, docs), signal: turn.controller.signal, maxTokens: PlanProof.JUDGE.answer, waited: true });
  return PlanProof.verdict(answer);
 }

 // A model left to judge alone often does a task of several parts without a plan. Once a turn has done a good many
 // steps of work and no plan stands open, the agent is told so, once a turn; a task that is one small thing goes on.
 planNudge(conv, turn) {
  if ((window.SideChat && this instanceof window.SideChat) || this.isPlainChat(conv) || turn.nudged || turn.planned || (turn.work || 0) < AgentPlan.PLAN.nudge) return '';
  if (AgentPlan.open(this.planOf(conv)).length) return '';
  turn.nudged = true;
  return TOOL_NOTES.planNudge;
 }

 // A turn that ends while its plan has open steps goes back to them, a couple of times at most: an agent says it is done
 // far more often than it is. Not when it waits for the user, ran out of room or was stopped.
 planBack(conv, turn, finish) {
  if (this.isPlainChat(conv) || turn.quiet || FINISH_NOTES.includes(finish) || turn.controller.signal.aborted || (turn.planBack || 0) >= AgentPlan.PLAN.returns) return '';
  // Nor while a command it left in the background still runs: the turn just ends, and the command's end brings the agent
  // back to its plan (wakeForJobs), as helpers' reports do; sent back now, it would only wait for it, step after step.
  if (this.jobsRunning(conv)) return '';
  const view = this.planView(conv), left = AgentPlan.open(view?.plan);
  if (!left.length || view.waiting) return '';
  turn.planBack = (turn.planBack || 0) + 1;
  const list = left.map(step => `${view.plan.steps.indexOf(step) + 1}. ${step.text}`).join('; ');
  return conv.planAnswered ? TOOL_NOTES.planAnswered(list) : TOOL_NOTES.planBack(list);
 }

 // The answer that follows a plan finished in this turn is read once for its sources (plan-proof.js): links never opened
 // and quotations found on no page opened send the agent back to check them, with a line of correction if need be.
 proofAudit(conv, turn, finish) {
  if (turn.audited || turn.quiet || FINISH_NOTES.includes(finish) || turn.controller.signal.aborted || !turn.planned || !PlanProof.watching(conv)) return '';
  if (!AgentPlan.finished(this.planOf(conv))) return '';
  turn.audited = true;
  return PlanProof.audit(conv, turn.parts.map(part => part.entry.content || '').join('\n'), this.userTexts(conv));
 }

 // The agent's hand on this chat's private record. Nothing of it is a file in the project folder, so no other chat can
 // read it back with the file tools. add puts lines at its end, edit changes one piece of it, write sets the whole of it;
 // a record past the limit is refused rather than cut.
 async useRecord(conv, turn, args) {
  if (!conv.id || !this.library.chat?.(conv.id)) return RECORD.early;
  if (this.library.isProtected(conv.id) && !this.library.keys?.has(conv.id)) return RECORD.locked;
  if (!['add', 'edit', 'write'].includes(args.action)) return RECORD.action;
  const clean = value => String(value ?? '').replace(/\r\n/g, '\n');
  let saved, text;
  try {
   if (conv.brief == null) conv.brief = (await this.library.record(conv.id)) || '';
   const now = (window.SideChat && this instanceof window.SideChat) && typeof this.origin?.brief === 'string' ? this.origin.brief : conv.brief;
   if (args.action === 'write') text = clean(args.text).trim();
   else if (args.action === 'add') {
    const more = clean(args.text).trim();
    if (!more) return RECORD.empty;
    const line = `${RECORD.stamp()} — ${more}`;
    text = now.trim() ? `${now.trimEnd()}\n${line}` : line;
   } else {
    const old = clean(args.old_text);
    if (!old.trim()) return RECORD.missing;
    const at = now.indexOf(old);
    if (at < 0) return RECORD.missing;
    if (now.indexOf(old, at + 1) >= 0) return RECORD.twice;
    text = `${now.slice(0, at)}${clean(args.new_text)}${now.slice(at + old.length)}`.replace(/\n{3,}/g, '\n\n').trim();
   }
   const most = this.recordLimit((window.SideChat && this instanceof window.SideChat) ? this.origin : conv);
   if (text.length > most) return RECORD.big(text.length, most);
   saved = await this.library.saveRecord(conv.id, text);
  }
  catch { return RECORD.failed; }
  if (!saved) return RECORD.locked;
  conv.brief = text;
  if ((window.SideChat && this instanceof window.SideChat)) this.origin.brief = text;
  return text ? RECORD.saved(text.length) : RECORD.cleared;
 }

 // The agent's hand on the memory every chat shares: a new record, one written anew, one removed. Each stands in the
 // chat as a small pill, so the user always sees what was kept of them.
 useMemory(conv, turn, args) {
  if (conv.record?.memoryOff || conv.record?.temporary) return 'Memory is off for this chat: nothing is read from it or saved to it here.';
  if (!Memory.on) return MEMORY.off;
  if (conv.record && (this.library.guarded ? this.library.guarded() : this.library.isProtected(conv.id))) return MEMORY.locked;
  const action = String(args.action || ''), id = String(args.id ?? '').trim().replace(/^\[|\]$/g, '');
  const whole = () => `The memory as it stands now:\n${Memory.lines() || TOOL_NOTES.memoryEmpty}`;
  if (action === 'save') {
   if (!String(args.text || '').trim()) return MEMORY.empty;
   if (Memory.full) return `${MEMORY.full} ${whole()}`;
   const item = Memory.add(args.text, 'agent');
   this.markMemory(turn, 'save', item.text);
   return MEMORY.saved(item.id, item.text);
  }
  if (action !== 'update' && action !== 'forget') return MEMORY.action;
  const item = Memory.find(id);
  if (!item) return `${MEMORY.none(id)} ${whole()}`;
  if (action === 'forget') {
   Memory.remove(id);
   this.markMemory(turn, 'forget', item.text);
   return MEMORY.forgotten(item.text);
  }
  if (!String(args.text || '').trim()) return MEMORY.empty;
  const next = Memory.update(id, args.text, 'agent');
  this.markMemory(turn, 'update', next.text);
  return MEMORY.updated(next.id, next.text);
 }

 // Whatever the agent does with the memory while it writes one reply is one mark in the chat, not a mark for each
 // record: the user is shown that the memory changed and what went in, as one thing. A mark already in the chat takes
 // what comes after it (see postPills).
 markMemory(turn, kind, text) {
  const line = `${{ save: '+', forget: '−' }[kind] || '→'} ${text}`, mark = turn.pills.find(entry => entry.role === 'memory');
  if (mark) mark.text = `${mark.text}\n${line}`;
  else turn.pills.push({ role: 'memory', text: line });
 }

 // What of the reply just finished goes into this chat's record and the memory every chat shares, whatever the agent
 // kept of it itself (fact-keeper.js): the chat's own model is asked apart, once the reply stands, and the app writes
 // what it names with the agent's own tools, so the same rules hold. The exchange looked at runs from the last look,
 // so a reply stopped, failed or followed at once by the next leaves its facts to the look after it.
 async keepFacts(conv, turn, error, finish) {
  if (error || turn.quiet || FINISH_NOTES.includes(finish) || !turn.config?.ready || !conv.record || !this.library.chat?.(conv.id)) return;
  const first = conv.messages.findIndex(entry => entry.turn === turn.id);
  if (first < 0) return;
  let start = first;
  while (start > 0 && conv.messages[start - 1].role === 'user') start--;
  const from = conv.keptTo && conv.messages.includes(conv.keptTo) ? conv.messages.indexOf(conv.keptTo) + 1 : start;
  const entries = conv.messages.slice(from), last = conv.messages.at(-1);
  if (!entries.length || !FactKeeper.worth(entries)) return;
  const recordOn = !(this.library.isProtected(conv.id) && !this.library.keys?.has(conv.id));
  const memoryOn = Memory.on && !conv.record?.memoryOff && !conv.record?.temporary && !FactKeeper.touched(entries, 'memory') && !(this.library.guarded ? this.library.guarded() : this.library.isProtected(conv.id));
  if (!recordOn && !memoryOn) return;
  // While it looks, the chat says so (`keeping`), for whatever waits on its record.
  conv.keeping = true;
  try {
   if (conv.brief == null) conv.brief = (await this.library.record(conv.id).catch(() => '')) || '';
   // The record as large as this chat keeps it (a Ghost Max chat holds more), so that nothing in it is written twice.
   const owner = (window.SideChat && this instanceof window.SideChat) ? this.origin : conv, most = this.recordLimit(owner);
   const reply = conv.messages.findLast(entry => entry.role === 'assistant' && entry.turn === turn.id);
   let cost = null, saved = false;
   // The exchange whole, the user's words and the reply in full; one too long for one look is looked at in parts.
   for (const part of FactKeeper.pieces(FactKeeper.exchange(entries))) {
    const record = (window.SideChat && this instanceof window.SideChat) && typeof this.origin?.brief === 'string' ? this.origin.brief : conv.brief;
    cost = null;
    const answer = await Providers.complete(turn.config, {
     messages: FactKeeper.messages({ exchange: part, record, memory: memoryOn ? Memory.lines() : '', memoryOn, most }),
     maxTokens: FactKeeper.KEEP.answer,
     onUsage: usage => { cost = usage; },
    });
    // A new reply under way writes the record itself: this look is left for the next one, which starts from the same place.
    if (conv.turn) return;
    const found = FactKeeper.verdict(answer);
    if (recordOn) {
     for (const fact of found.record) await this.useRecord(conv, turn, fact.add ? { action: 'add', text: fact.add } : { action: 'edit', old_text: fact.old, new_text: fact.new });
    }
    if (memoryOn) {
     for (const fact of found.memory) this.useMemory(conv, turn, fact.save ? { action: 'save', text: fact.save } : { action: 'update', id: fact.id, text: fact.text });
    }
    // What the look cost is the reply's, where the chat's stats count it.
    if (reply && cost) spend(reply, cost);
    if (cost || found.memory.length) saved = true;
   }
   conv.keptTo = last;
   if (turn.pills.length && turn.part?.view?.el) {
    let after = turn.part.view.el;
    while (after.nextElementSibling?.classList.contains('thread-note')) after = after.nextElementSibling;
    this.postPills(conv, turn, after);
   }
   if (saved && conv.record && this.library.chat(conv.id)) this.save(conv);
  } finally {
   conv.keeping = false;
  }
 }

 // A memory grown crowded is written anew as one whole by the chat's own model, once the agent has finished its reply.
 tidyMemory(conv, config) {
  if (!Memory.crowded || !config?.ready) return;
  Memory.tidy((messages, maxTokens) => Providers.complete(config, { messages, maxTokens }));
 }

 // A note the agent brought up, or one it wrote down, stands in the chat as a small pill (NotePill in notepad.js),
 // after what the agent had said by then. It is the user's to see: it is kept with the chat, but the model only ever
 // gets its own call and the answer to it.
 postPills(conv, turn, after) {
  for (const entry of turn.pills.splice(0)) {
   if (entry.role === 'memory') {
    const mark = turn.remembered, el = mark && this.nodes.get(mark);
    if (el?.isConnected) {
     mark.text = `${mark.text}\n${entry.text}`;
     MemoryPill.update(el, mark);
     continue;
    }
    turn.remembered = entry;
   }
   conv.messages.push(entry);
   const el = this.entryView(entry);
   this.nodes.set(entry, el);
   if (after.isConnected) after.after(el);
   else conv.list.append(el);
   after = el;
   (entry.role === 'memory' ? MemoryPill : entry.role === 'asked' ? AskRecord : entry.role === 'routine' ? RoutinePill : entry.role === 'calendar' ? CalendarPill : entry.role === 'skill' ? SkillPill : NotePill).enter(el);
   this.viewOf(conv)?.followBottom();
  }
 }

 // A reminder shows whether its note has been ticked off since.
 syncPills(conv) {
  const done = new Set((conv.pad?.items || []).filter(note => note.done).map(note => note.id));
  for (const el of conv.list.querySelectorAll('.thread-note.is-remind')) NotePill.mark(el, done.has(el.dataset.note));
 }

 // What a chat has spent, per model and per reply, with its mini chat and how full its context is. Only what was counted is
 // here: replies written before the app kept count are only numbered.
 async stats(conv = this.active) {
  const models = new Map(), turns = new Map(), uncounted = new Set();
  for (const entry of conv.messages) {
   // What a fork took over from its chat was spent there: the fork's count starts with its own.
   if (entry.forked) continue;
   if (entry.role === 'multi') {
    for (const resp of entry.responses || []) {
     const key = `${entry.turn || ''}:${resp.slot}`;
     if (!resp.usage) {
      if (resp.steps?.length) uncounted.add(key);
      continue;
     }
     const model = resp.model || this.modelOf(conv);
     if (!models.has(model)) models.set(model, tokens());
     addUp(models.get(model), resp.usage);
     if (!turns.has(key)) turns.set(key, { model, spent: tokens() });
     addUp(turns.get(key).spent, resp.usage);
    }
    continue;
   }
   if (entry.role !== 'assistant' && entry.role !== 'compact') continue;
   const turn = entry.role === 'assistant' ? entry.turn || entry : null;
   if (!entry.usage) {
    if (turn && entry.steps?.length) uncounted.add(turn);
    continue;
   }
   const model = entry.model || this.modelOf(conv);
   if (!models.has(model)) models.set(model, tokens());
   addUp(models.get(model), entry.usage);
   if (Array.isArray(entry.extraUsage)) {
    for (const extra of entry.extraUsage) {
     if (!extra?.usage) continue;
     const em = extra.model || model;
     if (!models.has(em)) models.set(em, tokens());
     addUp(models.get(em), extra.usage);
    }
   }
   if (!turn) continue;
   if (!turns.has(turn)) turns.set(turn, { model, spent: tokens() });
   addUp(turns.get(turn).spent, entry.usage);
  }
  const side = await this.library.side?.(conv.id);
  let mini = null;
  for (const entry of side?.messages || []) if (entry.usage && !entry.forked && (entry.role === 'assistant' || entry.role === 'compact')) addUp(mini ||= tokens(), entry.usage);
  const order = [...models.keys()];
  // What went at the full price: new tokens and the model's own words; what the provider read from its cache costs a
  // fraction.
  const slots = this.slotsOf(conv);
  let ctxUsed = conv.tokens || 0, ctxWindow = this.settings.windowOf(this.modelOf(conv));
  if (slots.length >= 2) {
   const top = slots.map(s => this.slotContextInfo(conv, s)).sort((a, b) => b.fill - a.fill)[0];
   if (top) { ctxUsed = top.used; ctxWindow = top.window; }
  }
  return {
   version: 1,
   models: order.map(id => {
    const u = models.get(id);
    return { id, name: this.settings.find(id)?.name || String(id).split(':').pop(), ...u, fresh: Math.max(0, u.input - u.cached) + u.output };
   }),
   turns: [...turns.values()].map(({ model, spent }) => ({ m: order.indexOf(model), t: spent.input + spent.output, c: spent.cached })),
   mini,
   context: { used: ctxUsed, window: ctxWindow },
   uncounted: uncounted.size,
  };
 }

 // Puts the chat's numbers into it as a card. The card is the user's only: it is kept with the chat, but no model ever sees it.
 async postStats(from = null) {
  const conv = this.active;
  if (!this.canStats) return false;
  const stats = await this.stats(conv);
  if (conv !== this.active || conv.turn) return false;
  const entry = { role: 'stats', stats };
  conv.messages.push(entry);
  const el = this.entryView(entry);
  this.nodes.set(entry, el);
  this.main.classList.remove('is-empty');
  this.follow = true;
  this.pinUntil = performance.now() + PIN_TIME;
  this.anchor = el;
  setTimeout(() => { if (this.anchor === el) this.anchor = null; }, PIN_TIME);
  conv.list.append(el);
  StatsCard.enter(el, { from, pin: () => this.pin() });
  // Saved without moving the chat up the list: nothing was said in it.
  this.library.saveMessages(conv.id, conv.messages, conv.tokens);
  return true;
 }

 onStatsRemove(event) {
  const el = event.target.closest('.stats-item'), entry = el?.__entry, conv = el?.closest('.thread-list')?.__conversation;
  if (!entry || !conv) return;
  drop(conv.messages, entry);
  // A card taken away right after it came in no longer holds the chat's view.
  if (this.anchor === el) this.anchor = null;
  StatsCard.leave(el);
  if (conv.record && this.library.chat(conv.id)) this.library.saveMessages(conv.id, conv.messages, conv.tokens);
 }

 async name(conv, config) {
  // A fork is named by where it went from its mark on, not by what it shares with its chat.
  const after = conv.messages.slice(conv.messages.findLastIndex(entry => entry.role === 'fork') + 1);
  const id = conv.id, user = after.find(entry => entry.role === 'user');
  const replyEntry = after.find(entry => (entry.role === 'assistant' && entry.content?.trim()) || (entry.role === 'multi' && (entry.responses || []).some(r => r.content?.trim())));
  const reply = replyEntry?.role === 'multi' ? (window.MultiChat?.pickedResponse?.(replyEntry) || replyEntry.responses.find(r => r.content?.trim())) : replyEntry;
  if (!user || !reply?.content?.trim()) return;
  this.library.update(id, { named: true });
  const asked = user.text || (user.attachments || []).map(item => item.name).join(', ');
  try {
   const title = await Providers.complete(config, {
    messages: [
     { role: 'system', content: AgentPrompt.titlePrompt?.() || TITLE_PROMPT },
     { role: 'user', content: `${asked.slice(0, TITLE_INPUT.user)}\n\n${reply.content.slice(0, TITLE_INPUT.reply)}` },
    ],
   });
   const said = title.replace(/^[\s"'«“„]+|[\s"'»”.!]+$/g, '').replace(/\*\*/g, '').replace(/`/g, '').replace(/^#+\s*/, '').replace(/\s+/g, ' ');
   // Asked for two to five words, some models think aloud instead: the chat then keeps the name it had.
   const clean = said.length > TITLE_INPUT.long || said.split(' ').length > TITLE_INPUT.words ? '' : said.slice(0, TITLE_INPUT.max);
   // A chat renamed by hand while the name was on its way keeps the user's name.
   if (clean && this.library.chat(id) && !this.library.chat(id).renamed) this.library.update(id, { title: clean });
  } catch {}
 }

 // A routine's own chat is named from its task at once, as a chat is from its first exchange, so the sidebar shows a
 // name and not the start of a sentence.
 async nameRoutine(id, text) {
  const record = this.library.chat(id), config = record && this.config({ record });
  if (!config?.ready) return;
  this.library.update(id, { named: true });
  try {
   const said = (await Providers.complete(config, { messages: [{ role: 'system', content: AgentPrompt.titlePrompt?.() || TITLE_PROMPT }, { role: 'user', content: text.slice(0, TITLE_INPUT.user) }] }))
    .replace(/^[\s"'«“„]+|[\s"'»”.!]+$/g, '').replace(/\*\*/g, '').replace(/`/g, '').replace(/^#+\s*/, '').replace(/\s+/g, ' ');
   const clean = said.length > TITLE_INPUT.long || said.split(' ').length > TITLE_INPUT.words ? '' : said.slice(0, TITLE_INPUT.max);
   if (clean && this.library.chat(id) && !this.library.chat(id).renamed) this.library.update(id, { title: clean });
  } catch {}
 }

 restore(conv) {
  this.attach(conv);
  const ends = new Map();
  for (const entry of conv.messages) if (entry.role === 'assistant' && entry.content?.trim()) ends.set(entry.turn || entry, entry);
  // From the end back, replies are drawn until they fill the last screens; the ones before them wait.
  const later = new Set();
  if (window.ThreadWindow?.has(this.thread)) {
   let room = this.thread.clientHeight * LATER.screens;
   for (let k = conv.messages.length - 1; k >= 0; k--) {
    const entry = conv.messages[k];
    if (entry.role !== 'assistant' || typeof entry.content !== 'string' || !entry.content.trim()) continue;
    if (room <= 0) later.add(entry);
    else room -= this.guess(entry.content);
   }
  }
  for (const entry of conv.messages) {
   const el = this.entryView(entry, ends.get(entry.turn || entry) === entry, later.has(entry), conv);
   if (!el) continue;
   conv.list.append(el);
   this.nodes.set(entry, el);
  }
  this.syncPills(conv);
  window.MessageDates?.sync(conv.list);
  MessageFold.settle(conv.list);
  settle(conv.list);
 }

 // How tall a reply will about stand, told from its words alone.
 guess(text) {
  let lines = 0, breaks = 0;
  for (const line of text.split('\n')) { if (line.trim()) lines += Math.ceil(line.length / LATER.letters); else breaks++; }
  return Math.max(LATER.least, lines * LATER.line + breaks * LATER.gap);
 }

 // What a saved entry shows as when its chat opens; `last` marks the reply that ends its turn, `later` one that waits
 // to be drawn.
 entryView(entry, last, later = false, conv = this.active) {
  // A routine's run is the app's message, not the user's: it stands as the routine's pill.
  if (entry.role === 'user' && entry.routine) {
   const el = RoutinePill.build({ kind: 'ran', routine: entry.routine.id, at: entry.routine.at, text: entry.text });
   window.MessageDates?.mark(el, entry.at ?? entry.routine.at);
   return el;
  }
  if (entry.role === 'user') return this.userMessage(this.promptOf(entry), entry);
  if (entry.role === 'compact') return entry.slot ? null : this.compactNotice(false, null, entry.count);
  if (entry.role === 'multi' && window.MultiChat) return new MultiChat.MultiTurnView({ entry, conv, chat: this, live: false }).el;
  if (entry.role === 'fork') return this.forkNotice(entry);
  if (entry.role === 'reminder' || entry.role === 'noted') return NotePill.build(entry);
  if (entry.role === 'routine') return RoutinePill.build(entry);
  if (entry.role === 'calendar' && window.CalendarPill) return CalendarPill.build(entry);
  if (entry.role === 'skill') return SkillPill.build(entry);
  if (entry.role === 'memory') return MemoryPill.build(entry);
  if (entry.role === 'asked') return AskRecord.build(entry);
  if (entry.role === 'stats') {
   const el = StatsCard.build(entry.stats);
   el.__entry = entry;
   return el;
  }
  if (entry.content?.trim()) return this.restoredMessage(entry, last, later, conv);
  return null;
 }

 promptOf(entry) {
  const urls = Array.isArray(entry.content) ? entry.content.filter(part => part.type === 'image_url').map(part => part.image_url.url) : [];
  let k = 0;
  const attachments = (entry.attachments || []).map(item => ({
   ...item, info: FileKinds.describe(item.name), url: item.image ? urls[k++] || '' : item.video?.poster || '', duration: item.video?.duration || 0,
  }));
  return { text: entry.text || '', attachments, at: entry.at };
 }

 restoredMessage(entry, last = true, later = false, conv = null) {
  const el = document.createElement('div');
  el.className = `message is-assistant${entry.chosen ? ' is-chosen-reply' : ''}`;
  const badge = entry.chosen && window.MultiChat?.MultiTurnView?.modelBadge?.(entry, this.settings);
  if (badge) el.append(badge);
  const content = document.createElement('div');
  content.className = 'message-content markdown';
  el.append(content);
  if (later) {
   // Its words stand in for it, unseen, so that the whole chat can still be selected and copied.
   content.textContent = entry.content;
   el.classList.add('is-undrawn', 'is-far');
   el.style.containIntrinsicBlockSize = `auto ${this.guess(entry.content)}px`;
   el.__fill = () => {
    el.__fill = null;
    content.textContent = '';
    StreamView.render(content, entry.content, entry.__tones);
    el.classList.remove('is-undrawn');
    settle(el);
   };
  } else StreamView.render(content, entry.content, entry.__tones);
  el.__entry = entry;
  window.MessageDates?.mark(el, entry.at);
  window.Transparency?.attach(el, entry);
   el.append(this.toolbar(true, entry.at, true, entry, conv));
  return el;
 }

 // Under a message: Copy, and in a chat of the app's window, Fork from here. `copy`: whether there are words to copy.
 // Under a reply (`reply`) in Chat mode, also Compare with… another model (styles show it under the last reply only).
 toolbar(copy = true, at = null, reply = false, entry = null, conv = null) {
  const tools = document.createElement('div');
  tools.className = 'message-tools';
  const buttons = (copy ? `<button class="md-copy message-copy" type="button" aria-label="${I18n.t('message.copy')}">${Markdown.COPY_ICON}</button>` : '')
   + (entry?.role === 'user' && this.resendable(entry) ? `<button class="message-edit" type="button" aria-label="${I18n.t('message.edit')}" title="${I18n.t('message.edit')}">${Glyphs.pencil}</button>` : '')
   + (reply && entry?.role === 'assistant' && conv ? this.regenerable(conv, entry) || '' : '')
   + (entry ? `<button class="message-export" type="button" aria-label="${I18n.t('message.export')}" title="${I18n.t('message.export')}">${Glyphs.download}</button>` : '')
   + (this.forkable ? `<button class="md-copy message-fork" type="button" aria-label="${I18n.t('message.fork')}" title="${I18n.t('message.fork')}">${Glyphs.fork}</button>` : '')
   + (reply && copy && this.secondable ? `<button class="md-copy message-second" type="button" aria-label="${I18n.t('multi.second')}" title="${I18n.t('multi.second.hint')}">${MultiChat.compareSign()}</button>` : '');
  tools.innerHTML = buttons ? `<span class="message-tool-actions">${buttons}</span>` : '';
  const time = window.MessageDates?.time(at);
  if (time) tools.prepend(time);
  return tools;
 }

 // Forks are made in the app's window: a mini chat goes along with the fork of its chat, and the quick window has no
 // list to show them in.
 get forkable() {
  return !window.openghost?.quick;
 }

 // A second opinion is asked in the app's window, where the model list it is picked from lives (script.js sets
 // onSecondOpinion there).
 get secondable() {
  return !window.openghost?.quick && !!this.onSecondOpinion && !!window.MultiChat?.compareSign;
 }

 // The key a chat asks the models with, which their caches go by: a fork keeps its chat's, as it shares its start.
 session(conv) {
  return conv.record?.session || conv.id;
 }

 // Where a fork begins: a quiet line naming the chat it came from, whose name opens that chat. A chat that is gone is
 // named as it was called then.
 forkNotice(entry) {
  const el = document.createElement('div'), parent = this.library.chat(entry.from);
  el.className = 'thread-fork';
  const text = document.createElement('span');
  text.className = 'thread-fork-text';
  const [before, after = ''] = I18n.t('fork.from', { name: '\u0000' }).split('\u0000');
  const name = document.createElement(parent ? 'button' : 'span');
  name.className = 'thread-fork-name';
  name.textContent = (parent && this.library.titleOf(parent)) || entry.title || I18n.t('chat.new');
  if (parent) { name.type = 'button'; name.dataset.chat = parent.id; }
  text.append(before, name, after);
  el.innerHTML = Glyphs.fork;
  el.append(text);
  el.__entry = entry;
  return el;
 }

 // The marks where forks begin say how their chats stand now: renamed, or gone. Asked when a chat comes on screen and
 // whenever the list of chats changes.
 syncForks(conv = this.active) {
  for (const el of conv?.list.querySelectorAll('.thread-fork') || []) {
   const now = el.querySelector('.thread-fork-name'), fresh = this.forkNotice(el.__entry).querySelector('.thread-fork-name');
   if (now && now.outerHTML !== fresh.outerHTML) now.replaceWith(fresh);
  }
 }

 // Fork from a message: from a reply, all of its turn and what came before; from a message of the user's, all before it,
 // and that message waits in the fork's field, to be sent as it was or put another way.
 // Whether the question before this reply can be re-asked as it stands (see resendable).
 regenerable(conv, entry) {
  let at = conv.messages.indexOf(entry);
  if (at < 0) return '';
  while (at > 0 && conv.messages[at - 1].role !== 'user') at--;
  const user = conv.messages[at];
  if (!user || user.role !== 'user' || !this.resendable(user)) return '';
  return `<button class="message-regenerate" type="button" aria-label="${I18n.t('message.regenerate')}" title="${I18n.t('message.regenerate')}">${Glyphs.refresh}</button>`;
 }

 // Editing and regenerating resend a prompt built from what the chat kept: words and pictures survive that
 // (their bytes are in the message), a file attachment does not, so those messages offer neither button.
 resendable(entry) {
  return !!entry && (entry.attachments || []).every(item => item.image);
 }

 resendPrompt(entry, text = entry.text || '') {
  const urls = Array.isArray(entry.content) ? entry.content.filter(part => part.type === 'image_url').map(part => part.image_url.url) : [];
  let next = 0;
  const attachments = (entry.attachments || []).filter(item => item.image).map(item => ({
   name: item.name, image: true,
   ready: Promise.resolve({ type: 'image', url: item.url || urls[next++] || '' }),
  }));
  return { text: String(text || ''), attachments, at: entry.at };
 }

 // The history is cut back to just before this reply's question and the turn runs again from there, the
 // question's own entry reused (its bubble stays where it was).
 async resendFrom(conv, entry, prompt) {
  if (!conv || conv.turn || conv.locked) return false;
  const config = this.config(conv);
  if (!config.ready) return false;
  const at = conv.messages.indexOf(entry);
  if (at < 0) return false;
  const cut = conv.messages.splice(at + 1);
  for (const gone of cut) { this.nodes.get(gone)?.remove(); this.nodes.delete(gone); }
  // Live parts are not in the nodes map (only reloaded entries are): take their elements by the entry they carry.
  const cutSet = new Set(cut);
  for (const el of [...conv.list.children]) if (cutSet.has(el.__entry)) el.remove();
  const turn = this.begin(conv, config);
  this.openPart(conv, turn);
  this.onChange();
  return this.drive(conv, turn, async () => {
   const ruled = await this.rulePrompt(conv, turn, entry);
   await this.compose(conv, entry, prompt);
   if (ruled) entry.content = withNote(entry.content, ruled);
   conv.tokens = estimate(this.history(conv));
  });
 }

 async regenerate(el) {
  const conv = el?.closest('.thread-list')?.__conversation || this.active, entry = el?.__entry;
  if (!conv || !entry || entry.role !== 'assistant' || conv.turn) return;
  let at = conv.messages.indexOf(entry);
  while (at > 0 && conv.messages[at - 1].role !== 'user') at--;
  const user = conv.messages[at];
  if (!user || !this.resendable(user)) return;
  await this.resendFrom(conv, user, this.resendPrompt(user));
 }

 editMessage(el) {
  const conv = el?.closest('.thread-list')?.__conversation || this.active, entry = el?.__entry;
  const bubble = el?.querySelector('.message-bubble');
  if (!conv || !entry || entry.role !== 'user' || conv.turn || !bubble || !this.resendable(entry)) return;
  const fresh = () => { const made = this.userMessage(this.promptOf(entry), entry); this.nodes.set(entry, made); el.replaceWith(made); };
  const area = document.createElement('textarea');
  area.className = 'message-edit-input';
  area.value = entry.text || '';
  area.rows = 3;
  const row = document.createElement('div');
  row.className = 'message-edit-row';
  const save = document.createElement('button');
  save.type = 'button'; save.className = 'message-action'; save.textContent = I18n.t('message.editSave');
  const cancel = document.createElement('button');
  cancel.type = 'button'; cancel.className = 'message-action'; cancel.textContent = I18n.t('message.editCancel');
  row.append(save, cancel);
  bubble.replaceChildren(area, row);
  area.focus(); area.select();
  cancel.addEventListener('click', fresh);
  save.addEventListener('click', () => {
   const text = area.value;
   if (!text.trim() || text === (entry.text || '')) { fresh(); return; }
   entry.text = text;
   fresh();
   this.resendFrom(conv, entry, this.resendPrompt(entry, text));
  });
 }

 // A chat as a document the user keeps: their words, the replies, and what each step did, in order.
 transcriptOf(messages, title = '') {
  const lines = title ? [`# ${title}`, ''] : [];
  for (const message of messages || []) {
   if (message.role === 'user') {
    lines.push(`## ${I18n.t('export.you')}`, '', message.text || (typeof message.content === 'string' ? message.content : ''), '');
   } else if (message.role === 'assistant') {
    const parts = [];
    if (message.steps?.length) {
     for (const step of message.steps) {
      if (step.role === 'assistant' && step.content) parts.push(step.content);
      for (const call of step.tool_calls || []) parts.push(`_→ ${call.function.name}_`);
     }
    }
    if (message.content && !message.steps?.length) parts.push(message.content);
    lines.push(`## ${I18n.t('export.scoria')}`, '', ...parts.filter(Boolean), '');
   } else if (message.role === 'compact') {
    lines.push(`_${I18n.t('export.compacted')}_`, '');
   }
  }
  return lines.join('\n');
 }

 transcriptHtml(md) {
  const esc = text => String(text).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  const body = String(md || '').split('\n').map(line =>
   line.startsWith('## ') ? `<h2>${esc(line.slice(3))}</h2>` : line.startsWith('# ') ? `<h1>${esc(line.slice(2))}</h1>` : line.trim() ? `<p>${esc(line)}</p>` : '').join('\n');
  return `<!doctype html><html><head><meta charset="utf-8"><style>body{font:16px/1.6 system-ui,sans-serif;max-width:760px;margin:40px auto;padding:0 20px;color:#111}h2{margin-top:1.6em}</style></head><body>\n${body}\n</body></html>`;
 }

 async saveExport(name, format, md) {
  const file = window.openghost?.file;
  if (!file) return null;
  const stem = (name || 'chat').replace(/[^\w.-]+/g, '-').slice(0, 60) || 'chat';
  if (format === 'pdf') return file.savePdf({ defaultName: `${stem}.pdf`, html: this.transcriptHtml(md) });
  if (format === 'html') return file.saveText({ defaultName: `${stem}.html`, content: this.transcriptHtml(md), filters: [{ name: 'HTML', extensions: ['html'] }] });
  return file.saveText({ defaultName: `${stem}.md`, content: md, filters: [{ name: 'Markdown', extensions: ['md'] }] });
 }

 async exportChat(id, format = 'md') {
  const chat = this.library.chat(id);
  if (!chat) return;
  const conv = this.conversations.get(id);
  const messages = conv?.messages || (await this.library.conversation(id).catch(() => null))?.messages || [];
  await this.saveExport(this.library.titleOf(chat) || 'chat', format, this.transcriptOf(messages, this.library.titleOf(chat) || ''));
 }

 exportMessage(el) {
  const entry = el?.__entry;
  if (!entry) return;
  this.saveExport('message', 'md', this.transcriptOf([entry]));
 }

 // This chat's own instructions, preset, label and memory switch, in one small dialog.
 openChatStyle(id) {
  const chat = this.library.chat(id);
  if (!chat) return;
  const styled = { ...chat, ...(this.library.styleOf?.(chat) || {}) };
  const esc = text => String(text ?? '').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  const t = key => esc(I18n.t(key));
  const dlg = document.createElement('dialog');
  dlg.className = 'chat-style-dialog';
  dlg.innerHTML = `
   <form method="dialog">
    <h3>${t('chat.style')}</h3>
    <label>${t('style.label')}<input class="style-label" type="text" maxlength="40" value="${esc(styled.label || '')}"></label>
    <label>${t('style.preset')}<select class="style-preset">${['', 'research', 'study', 'concise', 'friendly', 'formal'].map(p => `<option value="${p}"${p === (chat.preset || '') ? ' selected' : ''}>${t(p ? `style.preset.${p}` : 'style.preset.none')}</option>`).join('')}</select></label>
    <label>${t('style.instructions')}<textarea class="style-text" rows="4" maxlength="2000" placeholder="${t('style.instructions.hint')}">${esc(styled.instructions || '')}</textarea></label>
    <label class="style-memory"><input type="checkbox" class="style-memory-off" ${chat.memoryOff ? 'checked' : ''}> ${t('style.memory')}</label>
    <div class="style-actions"><button type="submit" class="settings-button" value="cancel" formnovalidate>${t('settings.danger.no')}</button><button type="submit" class="settings-button is-primary" value="save">${t('style.save')}</button></div>
   </form>`;
  dlg.addEventListener('close', () => {
   const keep = dlg.returnValue === 'save';
   if (keep) this.library.update(id, {
    label: dlg.querySelector('.style-label').value.trim().slice(0, 40),
    preset: dlg.querySelector('.style-preset').value,
    instructions: dlg.querySelector('.style-text').value.trim().slice(0, 2000),
    memoryOff: dlg.querySelector('.style-memory-off').checked,
   });
   dlg.remove();
  });
  document.body.append(dlg);
  dlg.showModal();
 }

 forkAt(el) {
  const conv = el?.closest('.thread-list')?.__conversation;
  if (!conv?.record || el.classList.contains('is-queued')) return;
  const messages = conv.messages, user = el.classList.contains('is-user');
  const entry = user ? messages.find(item => this.nodes.get(item) === el) : el.__entry, at = messages.indexOf(entry);
  if (at < 0) return;
  if (user) { this.fork(conv, at, this.promptOf(entry)); return; }
  const next = messages.findIndex((item, k) => k > at && item.role === 'user');
  this.fork(conv, next < 0 ? messages.length : next);
 }

 // Fork a whole chat (the dots' menu of its row): all of it, but a turn still going on stays out, it is not done.
 async forkChat(id) {
  const record = this.library.chat(id);
  if (!record || this.library.isLocked(id)) return;
  let conv = this.conversations.get(id);
  if (conv?.locked) return;
  if (!conv) {
   const body = await this.library.conversation(id).catch(() => null);
   if (!body) return;
   conv = { id, record, messages: body.messages, tokens: body.tokens, turn: null };
  } else await conv.ready;
  let cut = conv.messages.length;
  if (conv.turn) {
   const going = conv.messages.findIndex(item => item.turn === conv.turn.id);
   cut = conv.messages.findLastIndex((item, k) => (going < 0 || k < going) && item.role === 'user');
   if (cut < 0) return;
  }
  this.fork(conv, cut);
 }

 // The fork itself: the chat's messages up to `cut`, as a chat of its own, marked where it begins; it opens at once.
 async fork(conv, cut, prompt = null) {
  if (this.forking) return;
  this.forking = true;
  try {
   const record = conv.record, taken = JSON.parse(JSON.stringify(conv.messages.slice(0, cut)));
   // A fork forked again before anything was said in it: the new mark stands for both, not two marks in a row.
   if (taken.at(-1)?.role === 'fork') taken.pop();
   if (!taken.some(item => item.role === 'user') && !prompt) return;
   const messages = taken.map(item => ({ ...item, forked: true }));
   messages.push({ role: 'fork', from: record.id, title: this.library.titleOf(record) || '', at: Date.now() });
   const tokens = cut >= conv.messages.length && conv.tokens ? conv.tokens : estimate(this.history({ messages }));
   const made = await this.library.fork(record.id, { messages, tokens });
   if (!made) return;
   if (prompt?.text) await this.library.saveDraft(made.id, prompt.text);
   await this.open(made.id);
   this.onForked?.(made, prompt);
  } finally {
   this.forking = false;
  }
 }

 // A polite live region for what eyes may miss while looking away: a step asks for approval, a turn ends.
 announce(text) {
  if (!text || typeof document === 'undefined') return;
  let region = document.getElementById?.('scoria-live');
  if (!region) {
   region = document.createElement('div');
   region.id = 'scoria-live';
   region.className = 'sr-only';
   region.setAttribute('aria-live', 'polite');
   document.body.append(region);
  }
  region.textContent = '';
  requestAnimationFrame(() => { region.textContent = text; });
 }

 // What the agent does now, in the line beside its ghost: under the reply, or under the user's message that waits for
 // it. Kept with the turn, so the line goes along when the ghost moves under a message the user sends meanwhile.
 say(turn, view, words) {
  const place = turn.next || view;
  this.showGhost(place);
  if (!words) return;
  turn.deed = words;
  AgentLine.show(place.status, words);
 }

 // What the model thinks about, from its thinking so far (agent-line.js), in the line beside the ghost where a step's
 // words stand: a new thought rolls in at a calm pace, at most one every THINK ms, so a model that thinks aloud does not
 // make the line flicker; the latest one waits its turn. Until there is a thought to tell, the line stays as it is.
 think(turn, view, text) {
  if (turn.writing || turn.controller.signal.aborted) return;
  const about = AgentLine.thought(text);
  if (!about) return;
  const shown = turn.deed?.thought ? turn.deed.verb : null;
  if (shown === about) return;
  const words = { verb: about, what: '', thought: true };
  const wait = shown === null ? 0 : (turn.thoughtAt || 0) + THINK - Date.now();
  turn.thinkingNext = words;
  if (wait > 0) {
   turn.thoughtTimer ||= setTimeout(() => {
    turn.thoughtTimer = 0;
    const next = turn.thinkingNext;
    if (!next || turn.writing || !turn.deed?.thought) return;
    turn.thinkingNext = null;
    turn.thoughtAt = Date.now();
    this.say(turn, view, next);
   }, wait);
   return;
  }
  turn.thoughtAt = Date.now();
  this.say(turn, view, turn.thinkingNext);
  turn.thinkingNext = null;
 }

 showGhost(view) {
  const current = view.status;
  // The ghost stands under the reply's words and over a change to a file still shown at its end (agent-line.js).
  const glance = view.el.querySelector(':scope > .edit-glance');
  if (current?.isConnected && !current.classList.contains('is-leaving')) {
   if (current.nextElementSibling !== glance && view.content.hasChildNodes()) view.el.insertBefore(current, glance);
   return;
  }
  const status = document.createElement('div');
  status.className = 'message-status is-working';
  status.innerHTML = '<ghost-thinking></ghost-thinking>';
  view.el.insertBefore(status, glance);
  view.status = status;
  view.el.closest('.thread-list')?.__conversation?.browserCard?.trackLayout?.();
  if (view.el.closest('.thread-list') === this.active?.list) this.followBottom();
 }

 // A dropped connection is being asked again. The line sits with the ghost and leaves with it, when words arrive or the
 // turn ends.
 showRetry(view) {
  if (!view.status?.querySelector('.message-retry')) this.showLine(view, I18n.t('chat.reconnecting'));
 }

 // A quiet line beside the ghost of a reply: what the agent is waiting for. It comes in the way the mode's name does when
 // the mode changes, out of a blur, and goes the same way, or with the ghost.
 showLine(view, text) {
  this.showGhost(view);
  const status = view.status, ghost = status?.querySelector('ghost-thinking');
  if (!status?.isConnected) return null;
  const line = document.createElement('div');
  line.className = 'message-retry';
  line.textContent = text;
  status.append(line);
  line.style.top = `${(ghost ? ghost.offsetTop + ghost.offsetHeight / 2 : status.offsetHeight / 2)}px`;
  if (!reducedMotion()) line.animate([{ opacity: 0, filter: 'blur(4px)', transform: 'translate(-6px, -50%)' }, { opacity: 1, filter: 'blur(0)', transform: 'translate(0, -50%)' }], LINE);
  if (view.el.closest('.thread-list') === this.active?.list) this.followBottom();
  return line;
 }

 // A change the agent made to a file, at the end of the reply under its ghost. It goes away by itself (agent-line.js).
 glanceEdit(view, args) {
  const shown = AgentLine.glance(view.el, { path: args.path, was: String(args.old_string ?? ''), now: String(args.new_string ?? '') });
  if (shown && view.el.closest('.thread-list') === this.active?.list) this.followBottom();
 }

 hideLine(line) {
  if (!line?.isConnected) return;
  if (reducedMotion()) { line.remove(); return; }
  line.animate([{ opacity: 1, filter: 'blur(0)' }, { opacity: 0, filter: 'blur(4px)' }], { ...LINE, fill: 'forwards' }).finished.then(() => line.remove(), () => line.remove());
 }

 dismissGhost(view) {
  const status = view.status;
  if (!status?.isConnected || status.classList.contains('is-leaving')) return;
  status.classList.add('is-leaving');
  const card = view.el.closest('.thread-list')?.__conversation?.browserCard;
  if (reducedMotion()) { status.remove(); card?.trackLayout?.(); return; }
  const style = getComputedStyle(status);
  status.animate([
   { height: `${status.offsetHeight}px`, paddingTop: style.paddingTop, opacity: 1, transform: 'none' },
   { height: '0px', paddingTop: '0px', opacity: 0, transform: 'scale(0.7)' },
  ], LEAVE).finished.then(() => { status.remove(); card?.trackLayout?.(); });
 }

 fail(conv, view, error) {
  const box = document.createElement('div');
  box.className = 'message-error';
  // A card, not a bare line: the warning mark and a live region read it out, and the card's tint sets it apart.
  box.setAttribute('role', 'alert');
  box.innerHTML = Glyphs.shieldAlert || '';
  const text = document.createElement('div');
  text.className = 'message-error-text';
  // A provider can answer with pages of its own words: the card keeps the start of them. A fault inside the app has
  // no words for the person reading it, so it reads as one plain line.
  const said = String(error?.message || '').trim();
  const inside = !said || /^(Cannot|Could not|Uncaught|TypeError|ReferenceError|SyntaxError)\b| is not a function$| is not defined$/.test(said);
  const words = inside ? I18n.t('chat.failed') : said;
  text.textContent = words.length > 600 ? `${words.slice(0, 600).trimEnd()}…` : words;
  box.append(text);
  const actions = document.createElement('div');
  actions.className = 'message-actions';
  if (error.status === 401) actions.append(this.action(I18n.t('chat.open-settings'), () => this.settings.open()));
  actions.append(this.action(I18n.t('chat.retry'), () => this.retry(conv, view)));
  view.el.append(box, actions);
 }

 retry(conv, view) {
  if (conv.turn) return;
  const config = this.config(conv);
  if (!config.ready) {
   this.settings.open(I18n.t('settings.key.needed'), config.provider);
   return;
  }
  for (const node of view.el.querySelectorAll('.message-error, .message-actions')) node.remove();
  if (!conv.messages.includes(view.el.__entry)) view.el.remove();
  if (conv === this.active) this.follow = true;
  this.resume(conv, config);
  this.viewOf(conv)?.followBottom();
 }

 note(view, text) {
  const note = document.createElement('div');
  note.className = 'message-note';
  note.textContent = text;
  view.el.append(note);
 }

 action(label, onClick) {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'message-action';
  button.textContent = label;
  button.addEventListener('click', onClick);
  return button;
 }

 userMessage({ text, attachments, at }, entry = null) {
  const el = document.createElement('div');
  el.className = 'message is-user';
  // A video sent the moment it was added may still be having its frame taken: the attachments come in once it is there.
  if (attachments.some(item => item.info?.glyph === 'video' && item.ready && !item.payload)) {
   Promise.all(attachments.map(item => item.ready)).then(() => el.prepend(...this.attachmentViews(attachments)));
  } else {
   el.append(...this.attachmentViews(attachments));
  }
  const { quotes, rest } = splitQuotes(text);
  for (const quote of quotes) {
   const box = document.createElement('div');
   box.className = 'message-quote';
   box.innerHTML = Glyphs.quote;
   const body = document.createElement('span');
   body.className = 'message-quote-text';
   body.textContent = quote;
   box.title = quote;
   box.append(body);
   el.append(box);
  }
  if (rest) {
   const bubble = document.createElement('div');
   bubble.className = 'message-bubble';
   Skills.fill(bubble, rest);
   MessageFold.watch(bubble);
   el.append(bubble);
  }
  el.append(this.toolbar(!!text, at, false, entry));
  el.__entry = entry || { content: text, at };
  window.MessageDates?.mark(el, at);
  return el;
 }

 // Photos and videos with a frame go into the stack of pictures; everything else is a file's card.
 attachmentViews(attachments) {
  const views = [], media = attachments.filter(item => (item.image || item.video) && item.url), files = attachments.filter(item => !item.image && !media.includes(item));
  if (media.length) {
   const slider = new MediaSlider(media.map(({ url, width, height, name, note, video, duration }) => ({ url, width, height, name, note, video: !!video, duration })));
   const items = media.map(({ url, width, height, name }) => ({ url, width, height, name }));
   slider.openable(k => window.PhotoViewer?.open({ items, index: k, slider }));
   views.push(slider.el);
  }
  if (files.length) {
   const box = document.createElement('div');
   box.className = 'message-files';
   for (const item of files) box.append(this.fileCard(item));
   views.push(box);
  }
  return views;
 }

 fileCard(item) {
  const card = document.createElement('div');
  card.className = 'file-card';
  card.title = item.pasted?.preview || item.name;
  card.innerHTML = FileKinds.icon(item.info);
  const text = document.createElement('div');
  text.className = 'file-card-text';
  const name = document.createElement('div');
  name.className = 'file-card-name';
  name.textContent = item.pasted?.preview || item.name;
  const meta = document.createElement('div');
  meta.className = 'file-card-meta';
  meta.textContent = item.pasted ? Attachments.pastedLabel(item.pasted, item.size)
   : [item.info.name, Attachments.pagesLabel(item.payload?.pages || item.pdf?.pages || 0), item.duration ? FileKinds.formatDuration(item.duration) : '', FileKinds.formatSize(item.size)].filter(Boolean).join(' · ');
  text.append(name, meta);
  if (item.note) {
   const note = document.createElement('div');
   note.className = 'file-card-note';
   note.textContent = item.note;
   text.append(note);
  }
  card.append(text);
  return card;
 }

 assistantMessage(conv) {
  const el = document.createElement('div');
  el.className = 'message is-assistant is-streaming';
  el.innerHTML = '<div class="message-status"><ghost-thinking></ghost-thinking></div><div class="message-content markdown"></div>';
  const content = el.querySelector('.message-content');
  return { el, status: el.querySelector('.message-status'), content, stream: new StreamView(content, { onChange: () => { conv.browserCard?.trackLayout?.(); this.viewOf(conv)?.followBottom(); } }),
   showTools: (at, entry) => { if (!el.querySelector('.message-tools')) el.append(this.toolbar(true, at, true, entry, conv)); },
  };
 }
}


Chat.splitQuotes = splitQuotes;
Chat.internals = { Desk, TOOL_NOTES, UNDONE, assistantStep, imageStep, estimate, spend, sharedKinds, CONTEXT, COMPACT, compactRoom, parts };
window.Chat = Chat;
})();
