import { applyAppearance } from './appearance';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { alerting, hourly, planNames, readingAge, usedPercent, windowNote } from './limits';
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
let pressedStrip = false;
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
const pages: Record<RowPart, string> = {
  title: 'main', price: 'mix', today: 'threads', tokens: 'tokens', cache: 'cache',
};
const exact = (n: number | null) => n == null ? '—' : n.toLocaleString();
const labels = { codex: 'Codex', claude: 'Claude Code', antigravity: 'Antigravity', t3code: 'T3 Code' };
const money = (n: number | null) => (n === null ? '—' : esc(fmtCost(n)));
const cost = (s: string, partial: boolean) => (partial ? '≥ ' : '') + esc(s);
const pair = (label: string, value: string) =>
  `<span class="kv"><span>${esc(label)}</span><b>${value}</b></span>`;
const metric = (n: number | null) => (n === null ? '—' : fmtCompactTokens(n));
const button = (target: string, body: string, cls = 'kv') =>
  `<button class="${cls}" data-page="${target}">${body}</button>`;
const back = () => state?.composer ? '' : button('main', '‹ Overview', 'back');
function hit(row: DisplayRow) {
  const last = row.latest;
  if (!last || last.input <= 0) return '—';
  const rate = Number(((100 * last.cached) / last.input).toFixed(1));
  return rate === 60 && last.cached * 100 < last.input * 60 ? '&lt;60%' : rate + '%';
}
const gauge = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2.6 12a6.3 6.3 0 1 1 10.8 0M8 9.6l2.7-3.2"/></svg>';
const rise = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="m1.8 11.4 4-4.3 2.7 2.6 5.4-5.6m-4 0h4v4"/></svg>';

// One subscription or spend signal. Running out matters more than a fast hour.
function pressure(s: PillState) {
  const w = alerting(s.limits);
  if (w) return {
    icon: gauge, label: w.label, value: usedPercent(w), tone: w.level === 'critical' ? 'critical' : 'caution',
    text: `${w.label} limit ${usedPercent(w)} used. ${windowNote(w, s.limits!.credits)}`,
  };
  if (s.burn?.hot) return {
    icon: rise, label: '', value: hourly(s.burn), tone: 'caution', text: `High burn rate, ${hourly(s.burn)}`,
  };
  return null;
}

function limitRows(s: PillState) {
  const plan = s.limits;
  const hot = s.burn?.hot ? `<div class="kv burn-note"><span>High burn rate</span><b>${hourly(s.burn)}</b></div>` : '';
  if (!plan) return hot && `<div class="limits">${hot}</div>`;
  const alert = alerting(plan);
  const age = readingAge(plan);
  return `<div class="limits">
    <span class="section-name">${planNames[plan.provider]} limits<small>${age}</small></span>
    ${plan.windows.map((w) => `<div class="limit ${w.level}">
      <span>${esc(w.label)}</span><span class="rank-bar"><i style="width:${w.used}%"></i></span><b>${usedPercent(w)}</b>
      <small>${esc(windowNote(w, plan.credits))}</small></div>`).join('')}
    ${hot}</div>`;
}

function usageChip(row: DisplayRow, s: PillState, fraction: number | null) {
  const used = metric(row.contextTokens);
  const pct = fraction === null ? '' : ' of ' + metric(row.contextWindow) + ' (' + Math.round(fraction * 100) + '%)';
  const fill = fraction === null ? '' : ` style="--fill:${Math.max(0, Math.min(100, fraction * 100))}%"`;
  const tone = fraction === null ? '' : fraction >= 1 ? 'critical' : fraction >= 0.9 ? 'caution' : '';
  const alert = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 1.6 15 14H1Z M8 6v3m0 2.3v.2"/></svg>';
  const idle = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M14 10A6.5 6.5 0 0 1 6 2a6.5 6.5 0 1 0 8 8Z"/></svg>';
  const low = '<svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="6.3"/><path d="M8 4.7v6.5m-2.6-2.6L8 11.2l2.6-2.6"/></svg>';
  const warning = row.cacheIdle ? idle : row.cacheWarnPercent !== null ? low : '';
  const rate = !row.latest && row.cacheWarnPercent !== null ? row.cacheWarnPercent + '%' : hit(row);
  const cache = row.cacheIdle ? 'Cache idle, last hit rate' : warning ? 'Low cache reuse' : 'Cache';
  const amount = cost(row.amount, row.partial);
  const extra = pressure(s);
  const alerts = Number(!!tone) + Number(!!warning) + Number(!!extra);
  // Only shorten positive prices. Rounding down preserves a lower bound.
  const short = row.partial && row.amount.match(/^\$(\d{3,})\.\d{2}$/);
  const compact = short && fraction !== null && tone && warning
    ? '<span class="strip-short">' + cost('$' + short[1], row.partial) + '</span>'
    : '';
  return `<button class="twin usage-chip" data-provider="${s.provider}" data-row-id="${esc(row.id)}" data-part="title"
      aria-label="This chat in the last 24 hours, API estimate ${amount}, ${used} tokens${pct}, ${cache} ${rate}.${extra ? ' ' + esc(extra.text) + '.' : ''} Toggle usage breakdown" aria-expanded="${s.expanded}">
    <span class="strip-price">${amount}</span>${compact}
    <span class="strip-fallback">${alerts ? alert + alerts : 'Usage'}</span>
    <i aria-hidden="true"></i>
    <span class="strip-tokens ${tone}"${fill}>${tone ? alert : ''}<span class="used">${used}</span>${compact ? '<span class="short-percent">' + Math.floor(fraction! * 100) + '%</span>' : ''}<small>tokens</small></span>
    ${extra && !warning ? '' : `<i aria-hidden="true"></i>
    <span class="strip-cache${warning ? ' caution' : ''}">${warning}<small>${row.cacheIdle ? 'Idle' : 'Cache'}</small><span>${rate}</span></span>`}
    ${extra ? `<i aria-hidden="true"></i>
    <span class="strip-limit ${extra.tone}">${extra.icon}<small>${esc(extra.label)}</small><span>${extra.value}</span></span>` : ''}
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
  const amount = cost(s.headerTotal, s.partial);
  const label = loading ? 'Reading usage' : draft ? labels[s.provider] + ' · ' + amount + ' in the last 24 hours · View chats' : 'Waiting for usage';
  const chart = '<span class="signal-chart" aria-hidden="true"><i></i><i></i><i></i></span>';
  const body = loading ? '<span class="signal-ring"></span>' :
    !draft ? '<span class="signal-line"></span>' :
    chart + '<span>24h</span>' + (s.headerTotal === '$0.00' || s.headerTotal === '—' ? '' : '<b>' + amount + '</b>');
  return `<button class="twin signal" data-row-id="${esc(row.id)}" data-part="${draft ? 'today' : 'title'}"
    aria-label="${label}" aria-expanded="${s.expanded}">${body}</button>`;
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
  const attrs = `data-row-id="${esc(row.id)}"`;
  const spend = active ? 'price' : 'today';
  const today = cost(s.headerTotal, s.partial);
  if (s.inline && (!active || (!row.latest && row.contextTokens == null &&
      (row.amount === '…' || (row.amount === '$0.00' && !row.calls))))) return signal(row, s);
  if (s.composer && !active) {
    return `<button class="twin" data-row-id="__idle__" data-part="today" aria-label="${labels[s.provider]} · ${today} in the last 24 hours · View chats">
      <span class="strip-price"><b>${today}</b><small>24h</small></span>
    </button>`;
  }
  if (s.composer) {
    const used = row.contextTokens;
    const limit = row.contextWindow;
    const fraction = used !== null && limit !== null && limit > 0 ? used / limit : null;
    const percent = fraction === null ? '' : Math.round(fraction * 100) + '%';
    const fill = Math.max(0, Math.min(100, 100 * (fraction ?? 0)));
    const cache = warning || 'Cache ' + hit(row);
    if (s.inline) return usageChip(row, s, fraction);
    const moon = row.cacheIdle
      ? '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M20.6 14A9 9 0 0 1 10 3.4 9 9 0 1 0 20.6 14Z"/></svg>'
      : '';
    const amount = cost(row.amount, row.partial);
    const mini = s.minimized;
    const gauge = fraction === null ? '' : `<i style="--fill:${fill}%"></i>`;
    const layers = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="m2 5 6-3 6 3-6 3zM2 8l6 3 6-3M2 11l6 3 6-3"/></svg>';
    const extra = pressure(s);
    const reuse = row.cacheIdle ? moon + '<span>Idle</span>' : layers + `<span>${hit(row)}</span>`;
    return `<div class="twin" ${attrs}>
      <span class="strip-price">
        <button data-part="price" aria-label="Session cost ${amount}"><b>${amount}</b></button>
        <button data-part="today" aria-label="All sessions in the last 24 hours ${today}"><small>${today} 24h</small></button>
      </span>
      <button data-part="tokens" class="strip-tokens${fill >= 90 ? ' high' : ''}" aria-label="Context ${metric(used)} of ${metric(limit)} tokens ${percent}">
        ${gauge || (mini ? '<i style="--fill:0%"></i>' : '')}
        ${mini ? '' : `<span><b>${metric(used)}</b>${limit ? ` / ${metric(limit)}` : ''}</span>`}
        ${percent || mini ? `<strong>${percent || metric(used)}</strong>` : ''}
      </button>
      ${extra && !warning
        ? `<span class="strip-cache ${extra.tone}" role="img" aria-label="${esc(extra.text)}">${extra.icon}<span>${mini ? '' : esc(extra.label) + ' '}${extra.value}</span></span>`
        : `<button data-part="cache" aria-label="${cache}" class="strip-cache${warning ? ' warning' : ''}">${mini ? reuse : moon + cache}</button>`}
    </div>`;
  }
  const extra = active && !warning ? pressure(s) : null;
  return `<div class="twin${warning || extra ? ' warned' : ''}" ${attrs}>
    <span class="price-stack">
      <button data-part="${spend}"><b>${active ? cost(row.amount, row.partial) : 'New chat'}</b></button>
      <button data-part="today"><small>of ${today} 24h</small></button>
    </span>
    <button class="token-target" data-part="${active ? 'tokens' : 'today'}" aria-label="Context ${metric(row.contextTokens)} of ${metric(row.contextWindow)} tokens">
      <span class="meter"><i style="height:${100 * Math.max(0, Math.min(1, ratio))}%;background:var(--${row.tokenTone === 'mint' ? 'emerald' : row.tokenTone})"></i></span>
      <span class="token-stack"><b>${metric(row.contextTokens)}</b><small>${metric(row.contextWindow)}</small></span>
    </button>
    ${warning ? `<button data-part="cache" class="alert">${warning}</button>` : ''}
    ${extra ? `<span class="alert" role="img" aria-label="${esc(extra.text)}">${esc(extra.label)} ${extra.value}</span>` : ''}</div>`;
}
const panelNames: Record<string, string> = {
  mix: 'Chat cost', threads: 'Last 24 hours', tokens: 'Context', cache: 'Cache',
  models: 'Cost by model', drivers: 'Top requests', history: 'Thread details', agents: 'Agents', lifetimeAgents: 'Agents',
};
function panelTitle(s: PillState, row: DisplayRow) {
  if (page === 'main' && s.inline && row.id !== '__idle__') {
    return `<button class="day-link" data-row-id="${esc(s.rows[0].id)}" data-part="today">
      <span>${labels[s.provider]} · 24h</span><b>${cost(s.headerTotal, s.partial)} ›</b></button>`;
  }
  if (page === 'main') return '<b>Cost Bubble</b>';
  const paths: Record<string, string> = {
    tokens: 'M12 3v9h9a9 9 0 1 1-9-9Zm4 1a9 9 0 0 1 4 4h-4Z',
    cache: 'm3 7 9-4.5L21 7l-9 4.5zM3 12l9 4.5 9-4.5M3 17l9 4.5 9-4.5',
    mix: 'M12 2v20m5-16H9.5a3.5 3.5 0 0 0 0 7h5a3 3 0 0 1 0 6H6',
    threads: 'M4 5h16v16H4zM4 10h16M8 3v4m8-4v4',
  };
  const icon = paths[page] ? `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${paths[page]}"/></svg>` : '';
  const scope = page === 'threads' ? labels[s.provider] : row.current ? 'This chat' : row.title;
  return `<div class="panel-title">${icon}<b>${panelNames[page]}</b><span>· ${esc(scope)}</span></div>`;
}
function contextLink(row: DisplayRow) {
  const used = row.contextTokens;
  if (used == null) return '';
  const limit = row.contextWindow;
  const label = limit && limit > 0
    ? `<small>${Math.round(100 * used / limit)}% used</small> <b>${exact(Math.max(0, limit - used))} left ›</b>`
    : `<b>${exact(used)} used ›</b>`;
  return button('tokens', `<span>Context</span><span>${label}</span>`, 'kv context-link');
}
function contextPanel(row: DisplayRow, b: CostBreakdown | null) {
  const { contextTokens: used, contextWindow: limit, latest } = row;
  let meter = '';
  if (used != null && limit != null && limit > 0) {
    const percent = Math.max(0, 100 * used / limit);
    const ticks = Array.from({ length: 50 }, (_, i) => i < Math.round(percent / 2)
      ? '<i class="filled"></i>' : '<i></i>').join('');
    meter = `<div class="capacity${percent >= 90 ? ' high' : ''}">
      <div class="kv"><span class="hero-amount">${exact(Math.max(0, limit - used))} <small>tokens left</small></span>
        <b>${Math.round(percent)}% used</b></div>
      <div class="ticks" aria-hidden="true">${ticks}</div>
      <div class="kv limits"><span>${exact(used)} used</span><span>${exact(limit)} limit</span></div></div>`;
  } else {
    meter = pair('Tokens used', exact(used)) + pair('Context limit', limit && limit > 0 ? exact(limit) : 'Unknown');
  }
  const input = latest ? '<div><b>Latest input</b>' + pair('Cached', exact(latest.cached)) +
    pair('New', exact(Math.max(0, latest.input - latest.cached))) + '</div>' : '';
  const today = b?.tokens.length ? '<div><b>Chat, last 24h</b>' +
    b.tokens.map((x) => pair(x.label, esc(x.value))).join('') + '</div>' : '';
  return meter + (input || today ? `<div class="stat-columns usage">${input}${today}</div>` : '');
}
function rate(value: string, scope: string) {
  const percent = parseFloat(value);
  const meter = Number.isFinite(percent)
    ? `<div class="rate"><i style="width:${Math.max(0, Math.min(100, percent))}%"></i></div>` : '';
  return `<div><span class="hero-amount">${value} <small>${scope}</small></span>${meter}</div>`;
}

function threads(s: PillState) {
  const rows = s.rows.filter((r) => r.daily && r.id !== '__idle__');
  const recent = s.rows.filter((r) => s.showAll && !r.daily && r.id !== '__idle__');
  const entry = (r: DisplayRow) => `<div class="thread-entry" data-row-id="${esc(r.id)}">
    ${r.current ? '<small class="current">Current</small>' : ''}
    <button class="thread-title" data-part="${r.current ? 'price' : 'title'}" title="${esc(r.title)}"><span>${esc(r.title)}</span></button>
    <button class="thread-hit" data-part="cache" aria-label="Cache hits for ${esc(r.title)}">${r.cacheHitPercent == null ? '—' : r.cacheHitPercent + '%'}</button>
    <button data-part="price" aria-label="Cost for ${esc(r.title)}">${cost(r.amount, r.partial)}</button>
  </div>`;
  const sort = `<button data-cmd="toggle_order">Sort · ${esc(s.order)}</button>`;
  const count = `${rows.length} session${rows.length === 1 ? '' : 's'}`;
  const total = cost(s.headerTotal, s.partial);
  const heading = s.composer
    ? `<div class="thread-nav daily"><span class="hero-amount">${total} <small>last 24h</small></span>${sort}</div>
      <div class="session-head"><span>${count}</span><span>Cache</span><span>Cost</span></div>`
    : `<div class="thread-nav">${back()}${sort}</div>` + pair(`${labels[s.provider]}, last 24h · ${count}`, total);
  return (
    heading +
    '<div class="thread-list">' +
    (rows.map(entry).join('') || `<p>${s.headerTotal === '…' ? 'Loading sessions…' : 'No usage in the last 24 hours'}</p>`) +
    (recent.length ? '<p>Other recent sessions</p>' + recent.map(entry).join('') : '') +
    '</div>' + limitRows(s) + (s.composer ? '' : '<p>Select a cache hit rate or cost for details.</p>')
  );
}
function modelCosts(b: CostBreakdown) {
  return Object.entries(b.models ?? {}).map(([name, split]) => ({
    name, ...split, amount: split.uncached + split.cached + split.output,
  })).filter(m => m.amount > 0).sort((a, b) => b.amount - a.amount);
}

function modelOverview(b: CostBreakdown, partial: boolean) {
  const models = modelCosts(b);
  if (!models.length) return '';
  const colors = ['var(--sky)', 'var(--lavender)', 'var(--emerald)', 'var(--soft-amber)'];
  const visible = models.length <= 4 ? models : [...models.slice(0, 3), {
    name: 'Other', amount: models.slice(3).reduce((v, m) => v + m.amount, 0),
  }];
  const bars = visible.map(({ amount }, i) =>
    `<i style="flex:${amount};background:${colors[i]}"></i>`).join('');
  const legend = visible.map(({ name, amount }, i) =>
    `<span><i style="background:${colors[i]}"></i><span>${esc(name)}</span><b>${money(amount)}</b></span>`).join('');
  return button('models', `<span class="section-name">${partial ? 'Priced models' : 'Cost by model'}<span>›</span></span>
    <span class="spendbar" aria-hidden="true">${bars}</span>
    <span class="model-legend">${legend}</span>`, 'model-summary');
}

// Match the cache comparison to the same local day, chat and included helpers.
// The provider's day total and the chat's lifetime are separate navigation targets.
function inlineOverview(s: PillState, row: DisplayRow, b: CostBreakdown, sum: number, miss: number | null) {
  const first = row.latest?.first;
  const overhead = b.cacheMissOverhead;
  const share = !first && !row.partial && sum > 0 && overhead != null && overhead >= 0 && overhead <= sum
    ? 100 * overhead / sum : null;
  const pct = share === null ? '' : share > 0 && share < 1 ? '&lt;1%' : Math.round(share) + '%';
  const warning = row.cacheWarnPercent != null;
  const hint = warning ? `Low reuse · ${hit(row)}` : pct ? pct + ' of chat cost' : 'Cache details ›';
  const cache = first ? '<small>Cache</small><b>First recorded request</b>' :
    `<small>Cache miss cost</small><strong>${row.partial && overhead != null ? '≥ ' : ''}${money(overhead)}</strong><small>${hint}</small>`;
  const chat = `<small>This chat · 24h</small><strong>${cost(row.amount, row.partial)}</strong><small>${esc(b.lifetime || '—')} all time</small>`;
  const meter = share === null ? '' : button('cache',
    `<span class="miss-track"><i style="width:${share}%"></i></span><span class="sr-share">${pct} of this chat’s last 24 hours</span>`, 'miss-share');
  const estimate = miss == null ? '' : button('cache',
    `<span>Cache idle · Full miss estimate</span><b>+${money(miss)} ›</b>`, 'kv forecast');
  const max = Math.max(0, ...b.drivers.map(d => d.cost));
  const drivers = max > 0 ? button('drivers',
    '<span class="section-name">Top drivers<span>›</span></span>' +
    b.drivers.slice(0, 3).map(d => `<span class="ranked"><span>${esc(d.label)}</span>
      <span class="rank-bar"><i style="width:${100 * d.cost / max}%"></i></span><b>${money(d.cost)}</b></span>`).join(''), 'driver-summary') : '';
  const limits = limitRows(s);
  const urgent = pressure(s);
  const nearLimit = row.contextWindow && row.contextTokens != null && row.contextTokens >= row.contextWindow * 0.9;
  const agents = b.subagents.length || b.lifetimeAgents?.length || b.reviewSummary;
  const tools = button('tokens', 'Context ›', 'context-link') +
    (agents ? button('agents', 'Agents ›', '') : '') + button('history', 'Details ›', '');
  return `<div class="split-overview">
    <div class="split-totals">${button('cache', cache, 'cache-info' + (warning ? ' low' : ''))}${button('mix', chat, 'chat-total')}</div>
    ${meter}${estimate}${urgent ? limits : ''}
    ${nearLimit ? '<p class="limit-note">Context is nearly full.' + (s.provider === 'codex' ? ' Codex may compact earlier messages.' : '') + '</p>' : ''}
    ${drivers}${modelOverview(b, row.partial)}${urgent ? '' : limits}
    <div class="split-links">${tools}</div></div>`;
}


function panel(s: PillState, row: DisplayRow, b: CostBreakdown | null): string {
  if (page === 'threads') return threads(s);
  const total = cost(s.headerTotal, s.partial);
  const current = `data-row-id="${esc(s.rows[0].id)}"`;
  if (row.id === '__idle__') {
    return `<button class="kv summary" ${current} data-part="today"><span>Chats, last 24h</span><b>${total} ›</b></button>` + limitRows(s);
  }
  const header = `<div class="kv summary">
    <button data-row-id="${esc(row.id)}" data-part="price"><span>${row.current ? (s.composer ? 'This chat' : 'This thread') : esc(row.title)}</span><b>${cost(row.amount, row.partial)}</b></button>
    <button ${current} data-part="today"><small>of ${total} 24h ›</small></button>
  </div>`;
  if (s.composer && page === 'tokens') return contextPanel(row, b);
  if (!b) return header + '<p>Open a thread to see spend and context.</p>';
  const latest = row.latest;
  const hitToday = b.cacheHitPercent === null ? '—' : b.cacheHitPercent + '%';
  const details = button(
    'history',
    `<span>${esc(b.model || latest?.model || labels[s.provider])} · ${esc(b.calls || '—')}</span><span>Thread details ›</span>`,
    'kv foot',
  );
  const overhead = pair(latest?.first ? 'Extra vs. all cache reads' : 'Cache-miss cost', money(b.cacheMissOverhead));
  const miss = row.cacheIdle && latest?.rewriteExtra != null && latest.rewriteExtra >= 0.01
    ? latest.rewriteExtra : null;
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
  const nav = `<div class="thread-nav">${back()}<button ${current} data-part="today">All sessions ›</button></div>`;
  const heading = (label: string) => s.composer ? '' : nav + `<div class="detail-heading">${esc(label)} · ${esc(row.title)}</div>`;
  if (page === 'tokens') {
    const used = row.contextTokens;
    const limit = row.contextWindow;
    const known = used != null && limit != null && limit > 0;
    return (
      heading('Context') +
      pair('Tokens used', exact(used)) +
      pair('Context limit', limit ? exact(limit) : 'Unknown') +
      (known ? pair('Remaining', exact(Math.max(0, limit - used))) +
        pair('Used', Math.round((used / limit) * 100) + '%') : '') +
      (latest ? '<p>Latest main call</p>' + pair('Cached input', exact(latest.cached)) +
        pair('New input', exact(Math.max(0, latest.input - latest.cached))) : '') +
      (b.tokens.length ? '<p>Session tokens, last 24h</p>' + b.tokens.map((x) => pair(x.label, esc(x.value))).join('') : '')
    );
  }
  if (page === 'cache')
    return (
      heading('Cache') +
      (s.composer
        ? `<div class="stat-columns rates">${rate(hit(row), 'latest')}${rate(hitToday, '24h')}</div>`
        : pair('Cache hits, 24h', hitToday) + pair('Latest main call', hit(row))) +
      pair(s.composer ? 'Cached · latest' : 'Cached input', exact(latest?.cached ?? null)) +
      (latest ? pair(s.composer ? 'New · latest' : 'New input', exact(Math.max(0, latest.input - latest.cached))) : '') +
      b.cache.map((x) => pair(x.label + ' · 24h', esc(x.value))).join('') +
      overhead +
      '<p>Already in the 24-hour total. This estimates the extra cost of new input and cache writes over cache reads.</p>' +
      (miss !== null
        ? pair('Full miss estimate', money(miss)) +
          '<p>Extra cost to reprocess cached input. Excludes new text and output. Idle time doesn’t confirm expiry.</p>'
        : '')
    );
  if (page === 'models') {
    return modelCosts(b).map(m => `<div class="model-breakdown">
      ${pair(m.name, money(m.amount))}
      ${pair('New input and writes', money(m.uncached))}
      ${pair('Cache reads', money(m.cached))}
      ${pair('Output', money(m.output))}</div>`).join('') +
      '<p>Last 24 hours · Priced calls including agents.</p>';
  }
  if (page === 'history')
    return (
      back() +
      pair('Last 24 hours', cost(b.total, row.partial)) +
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
      (b.subagents.length || b.lifetimeAgents?.length || b.reviewSummary ? button('agents', 'Subagents ›') : '')
    );
  if (page === 'drivers')
    return (
      back() +
      (drivers.map((d) => pair((fmtClock(d.ts) || '') + ' · ' + d.label, money(d.cost))).join('') ||
        '<p>No priced calls in the last 24 hours</p>')
    );
  if (page === 'agents' || page === 'lifetimeAgents') {
    const all = page === 'lifetimeAgents';
    const agents = all ? b.lifetimeAgents : b.subagents;
    const extra = all ? b.lifetimeExtra : b.extraSubagents;
    return (
      back() +
      '<div class="period">' + button('agents', '24 hours', all ? '' : 'chosen') +
      button('lifetimeAgents', 'All time', all ? 'chosen' : '') + '</div>' +
      pair('Main chat', money((all ? b.lifetimeMain : b.mainCost) ?? null)) +
      agents
        .map(
          (a) =>
            `<button class="kv" ${a.clickable ? 'data-helper="' + esc(a.id) + '"' : 'disabled'}><span>${esc(a.role)} ${esc(a.model || '')}</span><span>${esc(a.detail)}</span></button>`,
        )
        .join('') +
      (extra ? pair(extra.label, esc(extra.value)) : '') +
      pair(all ? 'All time · API estimate' : 'Last 24 hours · API estimate', all ? esc(b.lifetime || '—') : cost(b.total, row.partial)) +
      (all && b.reviewSummary ? pair(b.reviewSummary.label, esc(b.reviewSummary.value)) : '')
    );
  }
  const sum = segments.reduce((total, [, v]) => total + v, 0);
  const bar = sum > 0 ? `<div class="spendbar">${segments
    .filter(([, v]) => v > 0)
    .map(([, v, color]) => `<i style="flex:${v / sum};background:${color}"></i>`)
    .join('')}</div>` : '';
  if (s.composer && page === 'mix') {
    const rows = segments.map(([label, amount, color]) => {
      const link = label === 'Agents' && b.subagents.length;
      const share = sum > 0 ? Math.round(100 * amount / sum) + '%' : '—';
      const body = `<span><i style="background:${color}"></i>${label}${link ? ' ›' : ''}</span>
        <small>${share}</small><b>${money(amount)}</b>`;
      return link ? button('agents', body, 'kv cost-share') : `<div class="kv cost-share">${body}</div>`;
    }).join('');
    return `<div class="kv cost-total"><span class="hero-amount">${cost(row.amount, row.partial)} <small>last 24h</small></span>
      <small>${esc(b.lifetime || '—')} all time</small></div>` + bar +
      (rows || '<p>No cost split available</p>') + details;
  }
  if (page === 'mix')
    return (
      heading('Session cost') +
      pair('Last 24 hours', cost(row.amount, row.partial)) +
      (segments.map(([label, v]) => label === 'Agents' && b.subagents.length
        ? button('agents', `<span>Agents ›</span><b>${money(v)}</b>`)
        : pair(label, money(v))).join('') || '<p>No cost split available</p>') +
      pair('All time', esc(b.lifetime || '—')) +
      details +
      '<p>Uncached covers new input and cache writes. Cached covers reads. Agents are counted separately.</p>'
    );
  if (s.inline && page === 'main') return inlineOverview(s, row, b, sum, miss);
  const mix = split && sum > 0
    ? bar + `<div class="mixlabels">${segments
   .filter(([label, v]) => label !== 'Agents' || v > 0 || row.agentCount > 0)
   .map(([label, v, color]) =>
     button(
       label === 'Agents' ? 'agents' : 'mix',
       `<small><i style="background:${color}"></i>${label}</small><b>${money(v)}</b>`,
       'category',
     ),
   )
   .join('')}</div>`
    : `<p>${b.total === '…' ? 'Loading usage…' : b.total === '—' ? 'Pricing unavailable' : 'No priced calls in the last 24 hours'}</p>`;
  const warning = row.cacheIdle || row.cacheWarnPercent !== null;
  const cache = button(
    'cache',
    `<span class="kv"><span>${row.cacheIdle ? 'Cache idle' : warning ? 'Low cache reuse' : 'Cache hits'}</span><b>${hitToday} 24h <small> · ${hit(row)} latest</small></b></span>
 ${row.cacheIdle && miss !== null ? pair('Full miss estimate', money(miss)) : ''}${latest?.first ? '<span class="kv"><small>First recorded request · No previous comparison</small></span>' : overhead}`,
    warning ? 'cache-info warning' : 'cache-info',
  );
  const top = drivers[0];
  return (
    header +
    mix +
    (s.composer ? contextLink(row) : '') +
    (s.inline && row.contextWindow && row.contextTokens != null && row.contextTokens >= row.contextWindow * 0.9
      ? `<p>Context is nearly full.${s.provider === 'codex' ? ' Codex may compact earlier messages.' : ''}</p>` : '') +
    (s.inline && row.cacheWarnPercent !== null
      ? '<p>Less than 60% of the latest large input was cached.</p>' : '') +
    cache +
    limitRows(s) +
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
function escapePanel() {
  if (page !== 'main') navigate('main');
  else void invoke('hud_command', { cmd: 'close_list' });
}
function navigate(target: string) {
  // The native selection also owns the breakdown data. Wait for its
  // replacement before showing the active chat's overview.
  if (target === 'main' && state?.inline && state.activeDetailPart && state.activeDetailPart !== 'title') {
    const row = state.rows[0];
    if (row.id === '__idle__') void invoke('hud_command', { cmd: 'close_list' });
    else void invoke('click_row', { rowId: row.id, part: 'title' });
    return;
  }
  if (target === 'main' && state?.composer && !state.inline && state.activeDetailPart) {
    void invoke('dismiss_detail');
    return;
  }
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
  <div class="twin-line">${controls()}</div>
  <div class="return-slot" hidden></div>
  <div class="pocket"></div>
</div></div>`;
const shell = appEl.querySelector<HTMLElement>('.pill-shell')!;
const content = document.getElementById('natural')!;
const line = content.querySelector<HTMLElement>('.twin-line')!;
const returnSlot = content.querySelector<HTMLElement>('.return-slot')!;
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
  const focused = document.activeElement;
  const restore = focused instanceof HTMLButtonElement && focused.matches(':focus-visible') && shell.contains(focused);
  const current = s.rows[0];
  const row = s.rows.find((r) => r.id === s.activeDetailRowId) ?? current;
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
  const detail = s.composer && s.expanded && page !== 'main';
  returnSlot.hidden = !detail;
  if (detail && !returnSlot.firstChild) {
    returnSlot.innerHTML = button('main', '← &nbsp; Back to overview <kbd>Esc</kbd>', 'back');
  } else if (!s.composer) {
    returnSlot.replaceChildren();
  }
  content.style.setProperty('--edge-height', line.style.height);
  const header = twin(current, s);
  if (header !== lastHeader) {
    line.querySelector('.twin')?.remove();
    line.insertAdjacentHTML('afterbegin', header);
    lastHeader = header;
  }
  if (s.composer) {
    // The strip always describes the current chat, even inside another chat’s details.
    const selectedPage = detail && row.id === current.id ? page : '';
    for (const el of line.querySelectorAll<HTMLElement>('[data-part]')) {
      el.setAttribute('aria-pressed', String(pages[el.dataset.part as RowPart] === selectedPage));
    }
  }
  if (s.inline) {
    const chip = line.querySelector<HTMLElement>('.twin')!;
    if (chip.classList.contains('signal')) {
      chip.classList.remove('tight', 'icon-only');
      if (chip.scrollWidth > chip.clientWidth) chip.classList.add('tight');
      if (chip.scrollWidth > chip.clientWidth) chip.classList.add('icon-only');
    } else fitChip(chip);
  } else if (s.composer && !draft) {
    // Wide totals or a narrow window can need a tighter fit. Keep the
    // breakdown at its preferred zoom and shrink only the compact strip.
    const strip = line.querySelector<HTMLElement>('.twin')!;
    strip.style.fontSize = '';
    strip.classList.remove('stacked', 'icons-only');
    const available = s.compactWidth - 2;
    if (s.minimized && strip.scrollWidth > available) strip.classList.add('stacked');
    if (s.minimized && strip.scrollWidth > available) strip.classList.add('icons-only');
    if (strip.scrollWidth > available) {
      strip.style.fontSize = (available - 5) / strip.scrollWidth + 'em';
    }
  }
  const toolbar = s.composer ? `<div class="strip-tools">${panelTitle(s, row)}${controls()}</div>` : '';
  const update = s.update && page === 'main'
    ? `<button class="kv release" data-cmd="update"><span>Cost Bubble ${esc(s.update)} available</span><b>View ↗</b></button>`
    : '';
  const body = s.expanded
    ? toolbar + update + (s.notice ? '<p>' + esc(s.notice) + '</p>' : '') + panel(s, row, s.breakdown)
    : '';
  if (body !== lastBody) {
    const scroll = pocket.querySelector('.thread-list')?.scrollTop;
    pocket.innerHTML = body;
    if (scroll) pocket.querySelector('.thread-list')?.scrollTo(0, scroll);
    lastBody = body;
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
    const { page: target, helper, cmd } = el.dataset;
    if (target) { navigate(target); return; }
    if (helper) { void invoke('click_subagent', { subId: helper }); return; }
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
    navigate('main');
  else if (row.id === state?.activeDetailRowId && row.part === state.activeDetailPart)
    navigate(pages[row.part]);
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
      page = next.expanded && next.activeDetailPart ? pages[next.activeDetailPart] : 'main';
      shell.scrollTop = 0;
    }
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
