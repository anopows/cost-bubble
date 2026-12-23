import { applyAppearance } from './appearance';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { compact, dollars, esc } from './format';
import { alerting, hourly, planLabel, usedPercent, windowNote } from './limits';
import { atLeast, header, hitRate, labels, pageBody, selectedRow, View } from './pages';
import { DisplayRow, PillState, RowPart } from './types';

const appEl = document.getElementById('app')!;

let state: PillState | null = null;
let wheelAccum = 0;
// Drag / resize tracking
let pointerDown = false;
let dragging = false;
let resizing = false;
let downX = 0;
let downY = 0;
let pressedStrip = false;
let pressedRow: { id: string; part: RowPart } | null = null;

const start: View = { page: 'main', by: 'cost', hour: null, open: null, askAntigravity: false };
const view: View = { ...start };
// Every target on the strip leads to a place on the same page.
const places: Record<RowPart, Partial<View>> = {
  title: {}, price: {}, today: { page: 'threads' }, tokens: { open: 'read' }, cache: { open: 'miss' },
};
const metric = (n: number | null) => (n === null ? '—' : compact(n));

// ---- Chip and bubble

const svg = (path: string) => `<svg viewBox="0 0 16 16" aria-hidden="true"><path d="${path}"/></svg>`;
const icons = {
  alert: svg('M8 1.6 15 14H1Z M8 6v3m0 2.3v.2'),
  idle: svg('M14 10A6.5 6.5 0 0 1 6 2a6.5 6.5 0 1 0 8 8Z'),
  low: svg('M8 2.5v11m-4-4 4 4 4-4'),
  gauge: svg('M2.6 12a6.3 6.3 0 1 1 10.8 0M8 9.6l2.7-3.2'),
  rise: svg('m1.8 11.4 4-4.3 2.7 2.6 5.4-5.6m-4 0h4v4'),
};
interface Signal { icon: string; label: string; value: string; tone: 'caution' | 'critical'; text: string }

// One subscription or spend signal. Running out matters more than a fast hour.
function pressure(s: PillState): Signal | null {
  const plans = s.limits ?? [];
  const found = alerting(plans, s.activePlan ?? (s.provider === 't3code' ? null : s.provider), s.rows[0]?.latest?.model);
  if (found) {
    const { plan, window: w } = found;
    const name = planLabel(plan);
    const label = w.label === 'Monthly budget' ? 'Budget' : plans.length > 1 ? name : w.label;
    return {
      icon: icons.gauge, label, value: usedPercent(w), tone: w.level === 'critical' ? 'critical' : 'caution',
      text: `${name} ${w.label}, ${usedPercent(w)} used. ${windowNote(w, plan.credits)}`,
    };
  }
  return s.burn?.hot ? {
    icon: icons.rise, label: '', value: hourly(s.burn), tone: 'caution', text: `High burn rate, ${hourly(s.burn)}`,
  } : null;
}

function cacheSignal(row: DisplayRow): Signal | null {
  if (row.cacheIdle) {
    const extra = row.latest?.rewriteExtra;
    const value = extra ? '+' + dollars(extra) : hitRate(row);
    return { icon: icons.idle, label: 'Idle', value, tone: 'caution',
      text: `Cache probably expired. The next request could cost ${value} extra` };
  }
  if (row.cacheWarnPercent === null) return null;
  const value = row.latest ? hitRate(row) : row.cacheWarnPercent + '%';
  return { icon: icons.low, label: 'Cache', value, tone: 'caution', text: `Low cache reuse, ${value}` };
}

const pill = (s: Signal, cls: string) =>
  `<span class="${cls} pill ${s.tone}">${s.icon}${s.label ? `<small>${esc(s.label)}</small>` : ''}<span>${s.value}</span></span>`;

function usageChip(row: DisplayRow, s: PillState, fraction: number | null) {
  const used = metric(row.contextTokens);
  const pct = fraction === null ? '' : ` of ${metric(row.contextWindow)} (${Math.round(fraction * 100)}%)`;
  const fill = fraction === null ? '' : ` style="--fill:${Math.max(0, Math.min(100, fraction * 100))}%"`;
  const tone = fraction === null ? '' : fraction >= 1 ? 'critical' : fraction >= 0.9 ? 'caution' : '';
  const cache = cacheSignal(row);
  const extra = pressure(s);
  const amount = atLeast(row.amount, row.partial);
  const alerts = Number(!!tone) + Number(!!cache) + Number(!!extra);
  // Only shorten positive prices. Rounding down preserves a lower bound.
  const short = row.partial && row.amount.match(/^\$([\d,]{3,})\.\d{2}$/);
  const brief = short && fraction !== null && tone && cache
    ? `<span class="strip-short">${atLeast('$' + short[1], row.partial)}</span>` : '';
  const label = [`This chat in the last 24 hours, API estimate ${amount}`, `${used} tokens${pct}`,
    cache?.text ?? `Cache ${hitRate(row)}`, extra?.text].filter(Boolean).join('. ');
  return `<button class="twin usage-chip" data-provider="${s.provider}" data-row-id="${esc(row.id)}" data-part="title"
      aria-label="${esc(label)}. Toggle usage breakdown" aria-expanded="${s.expanded}">
    <span class="strip-price">${amount}</span>${brief}
    <span class="strip-fallback">${alerts ? icons.alert + alerts : 'Usage'}</span>
    <span class="strip-tokens ${tone}"${fill}>${tone ? icons.alert : ''}<span class="used">${used}</span>${brief ? `<span class="short-percent">${Math.floor(fraction! * 100)}%</span>` : ''}<small>tokens</small></span>
    ${cache ? pill(cache, 'strip-cache') : extra ? '' : `<span class="strip-cache"><small>Cache</small><span>${hitRate(row)}</span></span>`}
    ${extra ? pill(extra, 'strip-limit') : ''}
  </button>`;
}

// Fit the actual glyphs, including partial prices, without changing panel zoom.
// Keep both context and cache alerts when their labels no longer fit.
function fitChip(chip: HTMLElement) {
  chip.style.fontSize = '';
  chip.removeAttribute('data-size');
  // Align left while measuring so overflow on both sides is counted.
  chip.style.justifyContent = 'flex-start';
  for (const size of ['narrow', 'compact', 'alerts', 'mini', 'tiny']) {
    if (size === 'alerts' && !chip.querySelector('.strip-short')) continue;
    if (chip.scrollWidth <= chip.clientWidth) break;
    chip.dataset.size = size;
  }
  if (chip.scrollWidth > chip.clientWidth ||
      (chip.clientWidth <= 62 && chip.querySelectorAll('.caution, .critical').length > 1)) {
    chip.dataset.size = 'fallback';
  }
  chip.style.justifyContent = '';
}

function signal(row: DisplayRow, s: PillState) {
  const draft = row.id === '__idle__';
  const loading = s.headerTotal === '…';
  const amount = atLeast(s.headerTotal, s.partial);
  const label = loading ? 'Reading usage' : draft ? `${labels[s.provider]} · ${amount} in the last 24 hours · View chats` : 'Waiting for usage';
  const body = loading ? '<span class="signal-ring"></span>' : !draft ? '<span class="signal-line"></span>' : `<b>${amount}</b><small>24h</small>`;
  return `<button class="twin signal" data-row-id="${esc(row.id)}" data-part="${draft ? 'today' : 'title'}"
    aria-label="${label}" aria-expanded="${s.expanded}">${body}</button>`;
}

function twin(row: DisplayRow, s: PillState) {
  const active = row.id !== '__idle__';
  const amount = atLeast(row.amount, row.partial);
  const recent = atLeast(s.headerTotal, s.partial);
  if (s.inline && (!active || (!row.latest && row.contextTokens == null &&
      (row.amount === '…' || (row.amount === '$0.00' && !row.calls))))) return signal(row, s);
  if (s.composer && !active) {
    return `<button class="twin" data-row-id="__idle__" data-part="today" aria-label="${labels[s.provider]} · ${recent} in the last 24 hours · View chats">
      <span class="strip-price"><b>${recent}</b><small>24h</small></span></button>`;
  }
  const used = row.contextTokens;
  const limit = row.contextWindow;
  const fraction = used !== null && limit !== null && limit > 0 ? used / limit : null;
  const percent = fraction === null ? '' : Math.round(fraction * 100) + '%';
  if (s.inline) return usageChip(row, s, fraction);
  const attrs = `data-row-id="${esc(row.id)}"`;
  const cache = cacheSignal(row);
  const extra = pressure(s);
  if (s.composer) {
    const fill = Math.max(0, Math.min(100, 100 * (fraction ?? 0)));
    const mini = s.minimized;
    const gauge = fraction === null && !mini ? '' : `<i style="--fill:${fill}%"></i>`;
    const layers = svg('m2 5 6-3 6 3-6 3zM2 8l6 3 6-3M2 11l6 3 6-3');
    const show = (x: Signal) => x.icon + `<span>${mini ? '' : esc(x.label) + ' '}${esc(x.value)}</span>`;
    // The last slot always opens the cache page, so a plan alert is not a button.
    const last = extra && !cache
      ? `<span class="strip-cache ${extra.tone}" role="img" aria-label="${esc(extra.text)}">${show(extra)}</span>`
      : `<button data-part="cache" aria-label="${cache ? esc(cache.text) : 'Cache ' + hitRate(row)}" class="strip-cache${cache ? ' caution' : ''}">${
        cache ? show(cache) : mini ? layers + `<span>${hitRate(row)}</span>` : 'Cache ' + hitRate(row)}</button>`;
    return `<div class="twin" ${attrs}>
      <span class="strip-price">
        <button data-part="price" aria-label="Chat cost ${amount}"><b>${amount}</b></button>
        <button data-part="today" aria-label="All chats in the last 24 hours ${recent}"><small>${recent} 24h</small></button></span>
      <button data-part="tokens" class="strip-tokens${fill >= 90 ? ' high' : ''}" aria-label="Context ${metric(used)} of ${metric(limit)} tokens ${percent}">
        ${gauge}${mini ? '' : `<span><b>${metric(used)}</b>${limit ? ` / ${metric(limit)}` : ''}</span>`}
        ${percent || mini ? `<strong>${percent || metric(used)}</strong>` : ''}</button>
      ${last}</div>`;
  }
  const alert = cache ?? extra;
  return `<div class="twin bubble${alert ? ' warned' : ''}" ${attrs}><span class="stack">
      <span><button data-part="${active ? 'price' : 'today'}"><b>${active ? amount : 'New chat'}</b></button>
        ${active ? `<button data-part="tokens" class="token-target" aria-label="Context ${metric(used)} of ${metric(limit)} tokens"><small>${percent ? percent + ' context' : metric(used) + ' tokens'}</small></button>` : ''}</span>
      <button data-part="today"><small>${recent} in 24h</small></button></span>
    ${alert ? `<button class="alert ${alert.tone}" data-part="${cache ? 'cache' : 'today'}" aria-label="${esc(alert.text)}">${alert.icon}${esc(alert.value)}</button>` : ''}</div>`;
}

// ---- Panel

function show(next: Partial<View>) {
  const moved = next.page !== undefined && next.page !== view.page;
  Object.assign(view, next);
  if (moved) shell.scrollTop = 0;
  render();
}

function goBack() {
  const s = state;
  if (!s) return;
  const current = s.rows[0];
  // Another chat was opened from the list, so return there.
  if (view.page === 'main' && selectedRow(s).id !== current.id) {
    void invoke('click_row', { rowId: current.id, part: 'today' });
    return;
  }
  // The native selection also owns the chat's data. Wait for its replacement
  // before showing the active chat.
  if (s.inline && s.activeDetailPart && s.activeDetailPart !== 'title') {
    if (current.id === '__idle__') void invoke('hud_command', { cmd: 'close_list' });
    else void invoke('click_row', { rowId: current.id, part: 'title' });
    return;
  }
  if (s.composer && !s.inline && s.activeDetailPart) {
    void invoke('dismiss_detail');
    return;
  }
  show({ ...start });
}

function escapePanel() {
  if (view.page === 'main' && view.askAntigravity) show({ askAntigravity: false });
  else if (view.page === 'main' && view.open) show({ open: null });
  else if (view.page === 'main' && view.hour !== null) show({ hour: null });
  else if (view.page === 'threads' || (state && selectedRow(state).id !== state.rows[0].id)) goBack();
  else void invoke('hud_command', { cmd: 'close_list' });
}

/** Handles clicks that only change what the panel shows. */
function activate(el: HTMLElement): boolean {
  const { go, helper, hour, open, by, ask } = el.dataset;
  if (ask === 'antigravity') show({ askAntigravity: !view.askAntigravity });
  else if (ask === 'decline') show({ askAntigravity: false });
  else if (ask === 'allow') {
    show({ askAntigravity: false });
    void invoke('hud_command', { cmd: 'toggle_antigravity_limits' });
  } else if (hour !== undefined) show({ hour: view.hour === Number(hour) ? null : Number(hour) });
  else if (open) show({ open: view.open === open ? null : open });
  else if (by) show({ by: by as View['by'], open: null });
  else if (helper) void invoke('click_subagent', { subId: helper });
  else if (go === 'back') goBack();
  else return false;
  return true;
}

// Light up one part of the chart. The open row stays lit and pointing at
// another one previews it.
function highlight(el?: Element | null) {
  const chart = pocket.querySelector('.chart');
  const id = el?.closest('.part')?.querySelector<HTMLElement>('[data-open]')?.dataset.open ?? view.open;
  const found = Array.from(chart?.querySelectorAll<HTMLElement>('i') ?? []).filter((part) => {
    const lit = part.dataset.k === id;
    part.classList.toggle('lit', lit);
    return lit;
  });
  chart?.classList.toggle('focused', found.length > 0);
}

// Keep the strip mounted while the panel opens and while usage updates.
appEl.innerHTML = `<div class="pill-shell digits"><div id="natural">
  <div class="twin-line"></div>
  <div class="pocket"><div class="head"></div><div class="body"></div></div>
</div></div>`;
const shell = appEl.querySelector<HTMLElement>('.pill-shell')!;
const content = document.getElementById('natural')!;
const line = content.querySelector<HTMLElement>('.twin-line')!;
const pocket = content.querySelector<HTMLElement>('.pocket')!;
const head = pocket.querySelector<HTMLElement>('.head')!;
const bodyEl = pocket.querySelector<HTMLElement>('.body')!;
const CHIP_GAP = 6;
let lastHeader = '';
let lastHead = '';
let lastBody = '';
let pendingFrame = 0;

function reportBreakdownHeight() {
  if (!state?.expanded || pendingFrame) return;
  pendingFrame = requestAnimationFrame(() => {
    pendingFrame = 0;
    if (!state?.expanded) return;
    // Measure the final layout while the native window is still compact.
    // The gap below the chip only appears once the window has grown.
    const gap = state.inline && state.opensUp ? CHIP_GAP - parseFloat(getComputedStyle(line).paddingBottom) : 0;
    const h = Math.ceil(content.getBoundingClientRect().height + gap) + 2;
    void invoke('hud_command', { cmd: 'detail_height', value: h });
  });
}
function render() {
  if (!state || !state.rows.length) return;
  const s = state;
  applyAppearance(s.appearance);
  const focused = document.activeElement;
  const restore = focused instanceof HTMLButtonElement && focused.matches(':focus-visible') && shell.contains(focused);
  const current = s.rows[0];
  const row = selectedRow(s);
  document.documentElement.style.setProperty('--z', String(s.zoom));
  shell.style.setProperty('--panel-width', s.width + 'px');
  line.style.setProperty('--compact', s.compactWidth + 'px');
  shell.classList.toggle('expanded', s.expanded);
  shell.classList.toggle('composer', s.composer);
  shell.classList.toggle('inline', s.inline);
  shell.classList.toggle('opens-up', s.opensUp);
  const draft = s.composer && current.id === '__idle__';
  shell.classList.toggle('draft', draft);
  shell.classList.toggle('minimized', s.minimized);
  line.style.setProperty('--offset', s.stripOffset == null ? 'auto' : s.stripOffset + 'px');
  line.style.height = s.inline ? (draft ? '24px' : '26px') : s.composer ? Math.round((draft ? 26 : s.minimized ? 30 : 36) * s.zoom) - 2 + 'px' : '';
  const strip = twin(current, s);
  if (strip !== lastHeader) {
    line.querySelector('.twin')?.remove();
    line.insertAdjacentHTML('afterbegin', strip);
    lastHeader = strip;
  }
  if (s.composer) {
    // The strip always describes the current chat, even inside another chat’s details.
    const at = s.expanded && row.id === current.id ? (view.page === 'threads' ? 'today' : view.open === 'read' ? 'tokens' : view.open === 'miss' ? 'cache' : 'price') : '';
    for (const el of line.querySelectorAll<HTMLElement>('[data-part]')) {
      el.setAttribute('aria-pressed', String(el.dataset.part === at));
    }
  }
  if (s.inline) {
    const chip = line.querySelector<HTMLElement>('.twin')!;
    if (chip.classList.contains('signal')) {
      chip.classList.remove('tight');
      if (chip.scrollWidth > chip.clientWidth) chip.classList.add('tight');
    } else fitChip(chip);
  } else if (s.composer && !draft) {
    // Wide totals or a narrow window can need a tighter fit. Keep the
    // breakdown at its preferred zoom and shrink only the compact strip.
    const bar = line.querySelector<HTMLElement>('.twin')!;
    bar.style.fontSize = '';
    bar.classList.remove('stacked', 'icons-only');
    const available = s.compactWidth - 2;
    if (s.minimized && bar.scrollWidth > available) bar.classList.add('stacked');
    if (s.minimized && bar.scrollWidth > available) bar.classList.add('icons-only');
    if (bar.scrollWidth > available) {
      bar.style.fontSize = (available - 5) / bar.scrollWidth + 'em';
    }
  }
  const update = s.update && view.page === 'main'
    ? `<button class="release" data-cmd="update"><span>Cost Bubble ${esc(s.update)} available</span><b>View ↗</b></button>`
    : '';
  const body = s.expanded
    ? update + (s.notice ? `<p class="note">${esc(s.notice)}</p>` : '') + pageBody(s, row, view)
    : '';
  // Data can arrive between pressing and releasing a button. Replace the header
  // only when it changes, or that click on Options would be lost.
  const top = s.expanded ? header(s, row, view) : '';
  if (top !== lastHead) {
    head.innerHTML = top;
    lastHead = top;
  }
  if (body !== lastBody) {
    const scroll = pocket.querySelector('.thread-list')?.scrollTop;
    bodyEl.innerHTML = body;
    if (scroll) pocket.querySelector('.thread-list')?.scrollTo(0, scroll);
    lastBody = body;
    highlight();
  }
  if (restore && !focused.isConnected) {
    const match = Array.from(shell.querySelectorAll('button')).find(el =>
      el.outerHTML === focused.outerHTML || (focused.classList.contains('usage-chip') && el.classList.contains('usage-chip')));
    (match ?? pocket.querySelector<HTMLButtonElement>('button:not([disabled])') ?? line.querySelector('button'))?.focus({ preventScroll: true });
  }
  if (!s.expanded) shell.scrollTop = 0;
  reportBreakdownHeight();
}
function findRowTarget(target: EventTarget | null): { id: string; part: RowPart } | null {
  if (!(target instanceof Element)) return null;
  const rowEl = target.closest<HTMLElement>('[data-row-id]');
  if (!rowEl) return null;
  const id = rowEl.dataset.rowId;
  if (!id) return null;
  const partEl = target.closest<HTMLElement>('[data-part]');
  const part = partEl?.dataset.part as RowPart | undefined;
  if (!part) return null;
  return { id, part };
}

appEl.addEventListener('pointerover', (e) => highlight(e.target as Element));

window.addEventListener('pointermove', (e) => {
  if (resizing) {
    void invoke('hud_command', { cmd: 'move_resize' });
    return;
  }
  if (pointerDown) {
    const dist = Math.hypot(e.screenX - downX, e.screenY - downY);
    if (!dragging && dist >= 4) {
      dragging = true;
      pressedRow = null;
      void invoke('hud_command', { cmd: 'start_drag' });
    }
    if (dragging) {
      void invoke('hud_command', { cmd: 'move_drag' });
      return;
    }
  }
});

// Finish the webview click before native menu tracking takes over mouse events.
appEl.addEventListener('click', (e) => {
  const el = (e.target as Element | null)?.closest<HTMLButtonElement>('button');
  if (e.detail === 0 && el && !el.disabled) {
    // Keyboard and accessibility actions fire click without pointerdown/up.
    const { cmd } = el.dataset;
    if (activate(el)) return;
    if (cmd && cmd !== 'menu' && cmd !== 'update') {
      if (cmd === 'zoom_in' || cmd === 'zoom_out') void invoke('hud_command', { cmd: 'zoom_step', value: cmd === 'zoom_in' ? 1 : -1 });
      else void invoke('hud_command', { cmd });
      return;
    }
    const row = findRowTarget(el);
    if (row) { activateRow(row, line.contains(el), el); return; }
  }
  if ((e.target as Element | null)?.closest('[data-cmd="update"]')) {
    void invoke('update_action');
  } else if ((e.target as Element | null)?.closest('[data-cmd="menu"]')) {
    void invoke('hud_command', { cmd: 'open_options' });
  }
});

appEl.addEventListener('pointerdown', (e) => {
  if (e.button !== 0) return;
  const el = e.target as HTMLElement | null;

  const action = el?.closest<HTMLElement>('[data-go],[data-helper],[data-hour],[data-open],[data-by],[data-ask]');
  if (action && activate(action)) return;
  // Handle header control buttons
  const ctrlBtn = el?.closest<HTMLElement>('[data-cmd]');
  if (ctrlBtn) {
    const cmd = ctrlBtn.dataset.cmd!;
    if (cmd === 'menu' || cmd === 'update') return;
    if (cmd === 'zoom_in') {
      void invoke('hud_command', { cmd: 'zoom_step', value: 1 });
    } else if (cmd === 'zoom_out') {
      void invoke('hud_command', { cmd: 'zoom_step', value: -1 });
    } else {
      void invoke('hud_command', { cmd });
    }
    return;
  }

  if (state?.expanded && e.clientX <= 7) {
    resizing = true;
    appEl.setPointerCapture(e.pointerId);
    void invoke('hud_command', { cmd: 'start_resize' });
    return;
  }

  pointerDown = true;
  dragging = false;
  downX = e.screenX;
  downY = e.screenY;
  pressedStrip = line.contains(el);
  pressedRow = findRowTarget(e.target);
  appEl.setPointerCapture(e.pointerId);
});

function activateRow(row: {id: string; part: RowPart}, strip: boolean, target: Element | null) {
  if (state?.inline && strip && state.expanded)
    void invoke('hud_command', { cmd: 'close_list' });
  else if (state?.composer && strip && target?.closest('[aria-pressed="true"]'))
    if (view.page === 'threads') goBack();
    else show({ open: null });
  else if (row.id === state?.activeDetailRowId && row.part === state.activeDetailPart)
    show({ ...start, ...places[row.part] });
  else void invoke('click_row', { rowId: row.id, part: row.part });
}

window.addEventListener('pointerup', (e) => {
  if (resizing) {
    resizing = false;
    if (appEl.hasPointerCapture(e.pointerId)) appEl.releasePointerCapture(e.pointerId);
    void invoke('hud_command', { cmd: 'end_resize' });
    return;
  }
  if (!pointerDown) return;
  pointerDown = false;
  if (appEl.hasPointerCapture(e.pointerId)) appEl.releasePointerCapture(e.pointerId);
  if (dragging) {
    dragging = false;
    void invoke('hud_command', { cmd: 'end_drag' });
    return;
  }
  const hitEl = document.elementFromPoint(e.clientX, e.clientY);
  const released = findRowTarget(hitEl ?? e.target);
  if (pressedRow && released && pressedRow.id === released.id && pressedRow.part === released.part) {
    activateRow(pressedRow, pressedStrip && line.contains(hitEl), hitEl);
  }
  pressedRow = null;
});

appEl.addEventListener(
  'wheel',
  (e) => {
    if (!e.ctrlKey && !e.metaKey) return;
    e.preventDefault();
    wheelAccum += -e.deltaY;
    if (Math.abs(wheelAccum) >= 30) {
      void invoke('hud_command', { cmd: 'zoom_step', value: wheelAccum > 0 ? 1 : -1 });
      wheelAccum = 0;
    }
  },
  { passive: false },
);

window.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    if (!e.repeat) escapePanel();
  } else if (e.metaKey || e.ctrlKey) {
    if (e.key === '+' || e.key === '=') {
      e.preventDefault();
      void invoke('hud_command', { cmd: 'zoom_step', value: 1 });
    } else if (e.key === '-' || e.key === '_') {
      e.preventDefault();
      void invoke('hud_command', { cmd: 'zoom_step', value: -1 });
    } else if (e.key === '0') {
      e.preventDefault();
      void invoke('hud_command', { cmd: 'zoom_reset' });
    }
  }
});

async function init() {
  document.fonts.addEventListener('loadingdone', reportBreakdownHeight);
  await listen('pill-escape', escapePanel);
  await listen('pill-focus', () => line.querySelector<HTMLButtonElement>('button')?.focus());
  await listen<PillState>('pill-state', (event) => {
    const next = event.payload;
    if (
      !next.expanded ||
      next.provider !== state?.provider ||
      next.rows[0]?.id !== state?.rows[0]?.id ||
      next.activeDetailRowId !== state?.activeDetailRowId ||
      next.activeDetailPart !== state?.activeDetailPart
    ) {
      Object.assign(view, start, next.expanded && next.activeDetailPart ? places[next.activeDetailPart] : {});
      shell.scrollTop = 0;
    }
    state = next;
    render();
  });
  await listen<{ x: number; y: number } | null>('pill-cursor', (event) => {
    appEl.querySelector('.pointed')?.classList.remove('pointed');
    const pos = event.payload;
    const under = pos && document.elementFromPoint(pos.x, pos.y);
    under?.closest('button')?.classList.add('pointed');
    highlight(under);
  });
  await invoke('frontend_ready', { label: 'pill' });
}

void init();
