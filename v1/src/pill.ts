import { applyAppearance } from './appearance';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { CostBreakdown, DisplayRow, PillState, RowPart } from './types';

const appEl = document.getElementById('app')!;

let state: PillState | null = null;
let wheelAccum = 0;
// Drag / resize tracking
let pointerDown = false;
let dragging = false;
let resizing = false;
let downX = 0;
let downY = 0;
let pressedRow: { id: string; part: RowPart } | null = null;

function esc(text: string): string {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

function fmtCompactTokens(n: number): string {
  const v = Math.max(0, Math.round(n));
  if (v >= 1_000_000) return `${(v / 1_000_000).toFixed(1)}M`;
  if (v >= 10_000) return `${Math.round(v / 1000)}k`;
  if (v >= 1_000) return `${(v / 1000).toFixed(1)}k`;
  return String(v);
}

function fmtCost(v: number): string {
  if (v === 0) return '$0.00';
  if (v < 0.01) return '<$0.01';
  return `$${v.toFixed(2)}`;
}

function fmtClock(ts: number | null): string | null {
  if (ts === null || ts <= 0) return null;
  const d = new Date(ts * 1000);
  const hh = String(d.getHours()).padStart(2, '0');
  const mm = String(d.getMinutes()).padStart(2, '0');
  return `${hh}:${mm}`;
}

let page = 'main';
const labels = { codex: 'Codex', claude: 'Claude Code', antigravity: 'Antigravity' };
const money = (n: number | null) => (n === null ? '—' : esc(fmtCost(n)));
const cost = (s: string, partial: boolean) => (partial ? '≥ ' : '') + esc(s);
const pair = (label: string, value: string) =>
  `<span class="kv"><span>${esc(label)}</span><b>${value}</b></span>`;
const metric = (n: number | null) => (n === null ? '—' : fmtCompactTokens(n));
const button = (target: string, body: string, cls = 'kv') =>
  `<button class="${cls}" data-page="${target}">${body}</button>`;
const back = () => button('main', '‹ Overview', 'back');
function hit(row: DisplayRow) {
  const last = row.latest;
  return last && last.input > 0 ? Number(((100 * last.cached) / last.input).toFixed(1)) + '%' : '—';
}
function twin(row: DisplayRow, s: PillState) {
  const ratio =
    row.contextWindow && row.contextTokens !== null
      ? row.contextTokens / row.contextWindow
      : row.tokenFill;
  const warning = row.cacheIdle
    ? 'Cache idle'
    : row.cacheWarnPercent !== null
      ? 'Cache ' + (row.latest ? hit(row) : row.cacheWarnPercent + '%')
      : '';
  const active = row.id !== '__idle__';
  const attrs = active ? `data-row-id="${esc(row.id)}" data-part="price"` : 'data-page="threads"';
  const today = cost(s.headerTotal, s.partial);
  if (s.composer && !active) {
    return `<button class="twin" data-row-id="__idle__" data-part="price" aria-label="Codex · ${today} today · View chats">
      <span class="strip-price"><b>${today}</b><small>today</small></span>
    </button>`;
  }
  if (s.composer) {
    const used = row.contextTokens;
    const limit = row.contextWindow;
    const fraction = used !== null && limit !== null && limit > 0 ? used / limit : null;
    const percent = fraction === null ? '' : Math.round(fraction * 100) + '%';
    const fill = Math.max(0, Math.min(100, 100 * (fraction ?? 0)));
    const cache = warning || 'Cache ' + hit(row);
    const moon = row.cacheIdle
      ? '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M20.6 14A9 9 0 0 1 10 3.4 9 9 0 1 0 20.6 14Z"/></svg>'
      : '';
    const amount = cost(row.amount, row.partial);
    return `<button class="twin" ${attrs} aria-label="${amount} of ${today} today · ${metric(used)} of ${metric(limit)} tokens ${percent} · ${cache}">
      <span class="strip-price"><b>${amount}</b><small>${today} today</small></span>
      <span class="strip-tokens${fill >= 90 ? ' high' : ''}">
        ${fraction === null ? '' : `<i style="--fill:${fill}%"></i>`}
        <span><b>${metric(used)}</b> / ${metric(limit)}</span>
        ${percent ? `<strong>${percent}</strong>` : ''}
      </span>
      <span class="strip-cache${warning ? ' warning' : ''}">${moon}${cache}</span>
    </button>`;
  }
  return `<button class="twin${warning ? ' warned' : ''}" ${attrs} aria-label="${labels[s.provider]} · ${active ? cost(row.amount, row.partial) : 'New chat'} of ${today} today · ${metric(row.contextTokens)} of ${metric(row.contextWindow)} tokens · ${warning}">
 <span class="price-stack"><b>${active ? cost(row.amount, row.partial) : 'New chat'}</b><small>of ${today} today</small></span>
 <span class="meter" aria-label="${row.contextWindow ? 'Context used' : 'Token band · context limit unknown'}"><i style="height:${100 * Math.max(0, Math.min(1, ratio))}%;background:var(--${row.tokenTone === 'mint' ? 'emerald' : row.tokenTone})"></i></span>
 <span class="token-stack"><b>${metric(row.contextTokens)}</b><small>${metric(row.contextWindow)}</small></span>
 ${warning ? `<span class="alert">${warning}</span>` : ''}</button>`;
}
function threads(s: PillState) {
  const rows = s.rows.filter((r) => !r.current && r.id !== '__idle__');
  return (
    `<div class="thread-nav">${back()}<button data-cmd="toggle_order">Sort · ${esc(s.order)}</button></div>` +
    (rows
      .map(
        (r) => `<div class="thread-entry" data-row-id="${esc(r.id)}">
 <button data-part="title" aria-label="Open ${esc(r.title)}">${esc(r.title)}</button>
 <small>${r.cacheHitPercent === null ? '—' : r.cacheHitPercent + '%'}</small>
 <button data-part="price">${cost(r.amount, r.partial)}</button></div>`,
      )
      .join('') || '<p>No other recent threads</p>') +
    `<p>${labels[s.provider]} · Cache hits and spend today</p>`
  );
}
function panel(s: PillState, row: DisplayRow, b: CostBreakdown | null): string {
  if (page === 'threads') return threads(s);
  if (s.composer && row.id === '__idle__') {
    return button('threads', '<span>Today’s chats</span><b>' + cost(s.headerTotal, s.partial) + ' ›</b>', 'kv summary');
  }
  const header = button(
    'threads',
    `<span>${row.current ? 'This thread' : esc(row.title)}</span><b>${cost(row.amount, row.partial)} <small>of ${cost(s.headerTotal, s.partial)} ›</small></b>`,
    'kv summary',
  );
  if (!b) return header + '<p>Open a thread to see spend and context.</p>';
  const latest = row.latest;
  const hitToday = b.cacheHitPercent === null ? '—' : b.cacheHitPercent + '%';
  const details = button(
    'history',
    `<span>${esc(b.model || latest?.model || labels[s.provider])} · ${esc(b.calls || '—')}</span><span>Thread details ›</span>`,
    'kv foot',
  );
  const overhead = pair('Cache-miss cost', money(b.cacheMissOverhead));
  const miss = latest?.rewriteExtra ?? null;
  const drivers = b.drivers;
  const split = b.costSplit;
  const segments = split
    ? ([
        ['Uncached', split.uncached, '#86b7ff'],
        ['Cached', split.cached, '#57cbbb'],
        ['Output', split.output, '#bc9afa'],
        ['Agents', split.subagents, '#f392b9'],
      ] as const)
    : [];
  if (page === 'cache')
    return (
      back() +
      pair('Cache hits today', hitToday) +
      pair('Latest main call', hit(row)) +
      pair('Cached input', metric(latest?.cached ?? null)) +
      overhead +
      '<p>Already in today’s total. This estimates the extra cost of new input and cache writes over cache reads.</p>' +
      (miss !== null
        ? pair('Full miss estimate', money(miss)) +
          '<p>Extra cost to reprocess cached input. Excludes new text and output. Idle time doesn’t confirm expiry.</p>'
        : '')
    );
  if (page === 'history')
    return (
      back() +
      pair('Today', cost(b.total, row.partial)) +
      pair('All time', esc(b.lifetime || '—')) +
      pair(
        'Context',
        metric(row.contextTokens) +
          ' / ' +
          (row.contextWindow ? metric(row.contextWindow) : 'limit unknown'),
      ) +
      b.tokens.map((x) => pair(x.label, esc(x.value))).join('') +
      (b.turns.length
        ? `<p>${esc(b.unit || 'Recent costs')} · latest first</p>` +
          b.turns
            .slice(-6)
            .reverse()
            .map((n, i) => pair(i ? 'Earlier' : 'Latest', money(n)))
            .join('')
        : '') +
      (b.subagents.length || b.reviewSummary ? button('agents', 'Subagents ›') : '')
    );
  if (page === 'drivers')
    return (
      back() +
      (drivers.map((d) => pair((fmtClock(d.ts) || '') + ' · ' + d.label, money(d.cost))).join('') ||
        '<p>No priced calls today</p>')
    );
  if (page === 'agents')
    return (
      back() +
      pair('Agents today', money(split?.subagents ?? null)) +
      b.subagents
        .map(
          (a) =>
            `<button class="kv" ${a.clickable ? 'data-helper="' + esc(a.id) + '"' : 'disabled'}><span>${esc(a.role)} ${esc(a.model || '')}</span><span>${esc(a.detail)}</span></button>`,
        )
        .join('') +
      (b.extraSubagents ? pair(b.extraSubagents.label, esc(b.extraSubagents.value)) : '') +
      (b.reviewSummary ? pair(b.reviewSummary.label, esc(b.reviewSummary.value)) : '')
    );
  if (page === 'mix')
    return (
      back() +
      segments.map(([label, v]) => pair(label, money(v))).join('') +
      '<p>Uncached covers new input and cache writes. Cached covers reads. Agents are counted separately.</p>'
    );
  const mix = split
    ? `<div class="spendbar">${segments
        .filter(([, v]) => v > 0)
        .map(([, v, color]) => `<i style="flex:${v};background:${color}"></i>`)
        .join('')}</div>
 <div class="mixlabels">${segments
   .filter(([label, v]) => label !== 'Agents' || v > 0 || row.agentCount > 0)
   .map(([label, v, color]) =>
     button(
       label === 'Agents' ? 'agents' : 'mix',
       `<small><i style="background:${color}"></i>${label}</small><b>${money(v)}</b>`,
       'category',
     ),
   )
   .join('')}</div>`
    : `<p>${b.total === '…' ? 'Loading usage…' : b.total === '—' ? 'Pricing unavailable' : 'No priced calls today'}</p>`;
  const warning = row.cacheIdle || row.cacheWarnPercent !== null;
  const cache = button(
    'cache',
    `<span class="kv"><span>${row.cacheIdle ? 'Cache idle' : warning ? 'Low cache reuse' : 'Cache hits'}</span><b>${hitToday} today <small> · ${hit(row)} latest</small></b></span>
 ${row.cacheIdle && miss !== null ? pair('Full miss estimate', money(miss)) : ''}${overhead}`,
    warning ? 'cache-info warning' : 'cache-info',
  );
  const top = drivers[0];
  return (
    header +
    mix +
    cache +
    (top
      ? button(
          'drivers',
          `<span>Top driver</span><small>${esc(top.label)}</small><b>${money(top.cost)}</b>`,
          'kv driver',
        )
      : '') +
    details
  );
}
function navigate(target: string) {
  appEl.querySelector('.pill-shell')?.scrollTo(0, 0);
  page = target;
  render();
}
function controls() {
  return `<div class="tools">${[
    ['zoom_out', '−', 'Zoom out'],
    ['zoom_in', '+', 'Zoom in'],
    ['menu', '≡', 'Options'],
    ['close_list', '×', 'Collapse'],
  ]
    .map(([cmd, text, name]) => `<button data-cmd="${cmd}" aria-label="${name}">${text}</button>`)
    .join('')}</div>`;
}
// Keep the header mounted while the panel opens and while usage updates.
appEl.innerHTML = `<div class="pill-shell digits"><div id="natural">
  <div class="twin-line">${controls()}</div><div class="pocket"></div>
</div></div>`;
const shell = appEl.querySelector<HTMLElement>('.pill-shell')!;
const content = document.getElementById('natural')!;
const line = content.querySelector<HTMLElement>('.twin-line')!;
const pocket = content.querySelector<HTMLElement>('.pocket')!;
let lastHeader = '';
let lastBody = '';
let pendingFrame = 0;

function reportBreakdownHeight() {
  if (!state?.expanded || pendingFrame) return;
  pendingFrame = requestAnimationFrame(() => {
    pendingFrame = 0;
    if (!state?.expanded) return;
    // Measure the final layout while the native window is still compact.
    const h = Math.ceil(content.getBoundingClientRect().height) + 2;
    void invoke('hud_command', { cmd: 'detail_height', value: h });
  });
}
function render() {
  if (!state || !state.rows.length) return;
  const s = state;
  applyAppearance(s.appearance);
  const current = s.rows[0];
  const row = s.rows.find((r) => r.id === s.activeDetailRowId) ?? current;
  document.documentElement.style.setProperty('--z', String(s.zoom));
  shell.style.setProperty('--panel-width', s.width + 'px');
  line.style.setProperty('--compact', s.compactWidth + 'px');
  shell.classList.toggle('expanded', s.expanded);
  shell.classList.toggle('composer', s.composer);
  shell.classList.toggle('opens-up', s.opensUp);
  const draft = s.composer && current.id === '__idle__';
  shell.classList.toggle('draft', draft);
  line.style.height = s.composer ? Math.round((draft ? 26 : 36) * s.zoom) - 2 + 'px' : '';
  const header = twin(current, s);
  if (header !== lastHeader) {
    line.querySelector('.twin')?.remove();
    line.insertAdjacentHTML('afterbegin', header);
    lastHeader = header;
  }
  if (s.composer && !draft) {
    // Wide totals or a narrow window can need a tighter fit. Keep the
    // breakdown at its preferred zoom and shrink only the compact strip.
    const strip = line.querySelector<HTMLElement>('.twin')!;
    strip.style.fontSize = '';
    const available = s.compactWidth - 2;
    if (strip.scrollWidth > available) {
      strip.style.fontSize = (available - 5) / strip.scrollWidth + 'em';
    }
  }
  const toolbar = s.composer ? `<div class="strip-tools"><b>Cost Bubble</b>${controls()}</div>` : '';
  const body = s.expanded
    ? toolbar + (s.notice ? '<p>' + esc(s.notice) + '</p>' : '') + panel(s, row, s.breakdown)
    : '';
  if (body !== lastBody) {
    pocket.innerHTML = body;
    lastBody = body;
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
  const part = (partEl?.dataset.part as RowPart | undefined) ?? 'title';
  return { id, part };
}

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

appEl.addEventListener('pointerdown', (e) => {
  if (e.button !== 0) return;
  const el = e.target as HTMLElement | null;

  const action = el?.closest<HTMLElement>('[data-page],[data-helper]');
  if (action) {
    if (action.dataset.helper) void invoke('click_subagent', { subId: action.dataset.helper });
    else if (action.dataset.page) navigate(action.dataset.page);
    return;
  }
  // Handle header control buttons
  const ctrlBtn = el?.closest<HTMLElement>('[data-cmd]');
  if (ctrlBtn) {
    const cmd = ctrlBtn.dataset.cmd!;
    if (cmd === 'menu') {
      void invoke('hud_command', { cmd: 'open_options' });
      return;
    }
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
  pressedRow = findRowTarget(e.target);
  appEl.setPointerCapture(e.pointerId);
});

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
    if (pressedRow.id === '__idle__') navigate('threads');
    else void invoke('click_row', { rowId: pressedRow.id, part: pressedRow.part });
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
    if (page !== 'main') navigate('main');
    else void invoke('hud_command', { cmd: 'close_list' });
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
  await listen<PillState>('pill-state', (event) => {
    const next = event.payload;
    if (
      !next.expanded ||
      next.provider !== state?.provider ||
      next.rows[0]?.id !== state?.rows[0]?.id ||
      next.activeDetailRowId !== state?.activeDetailRowId
    )
      page = 'main';
    state = next;
    render();
  });
  await listen<{ x: number; y: number } | null>('pill-cursor', (event) => {
    appEl.querySelector('.pointed')?.classList.remove('pointed');
    const pos = event.payload;
    if (pos) document.elementFromPoint(pos.x, pos.y)?.closest('button')?.classList.add('pointed');
  });
  await invoke('frontend_ready', { label: 'pill' });
}

void init();
