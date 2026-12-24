import { clock, compact, dollars, duration, esc, share, sum } from './format';
import { amountLeft, hourly, planLabel, readingAge, windowNote } from './limits';
import { DisplayRow, Parts, PillState, Point, Timeline } from './types';

export type Part = keyof Parts;
/** The panel is one page about a chat, plus the list of chats. */
export interface View {
  page: 'main' | 'threads';
  by: 'cost' | 'model';
  /** Limits everything to one hour of the chart. */
  hour: number | null;
  /** The part or model whose breakdown is open. */
  open: string | null;
  /** Whether the Antigravity limits approval prompt is open. */
  askAntigravity?: boolean;
}

export const labels = { codex: 'Codex', claude: 'Claude Code', antigravity: 'Antigravity', t3code: 'T3 Code' };
export const atLeast = (amount: string, partial: boolean) => (partial && amount !== '—' ? '≥ ' : '') + esc(amount);
export const selectedRow = (s: PillState) => s.rows.find((r) => r.id === s.activeDetailRowId) ?? s.rows[0];

const icon = (path: string) => `<svg viewBox="0 0 16 16" aria-hidden="true"><path d="${path}"/></svg>`;

export function header(s: PillState, row: DisplayRow, view: View) {
  const list = view.page === 'threads';
  const back = list || row.id !== s.rows[0].id;
  return `<header>${back ? `<button data-go="back" aria-label="Back">${icon('M10 3 5 8l5 5')}</button>` : ''}
    <b class="chat-name">${list ? labels[s.provider] + ' chats' : row.id === '__idle__' ? 'New chat' : esc(row.title)}</b>
    <button data-cmd="menu" aria-label="Options">${icon('M3.5 8h.01M8 8h.01M12.5 8h.01')}</button>
    <button data-cmd="close_list" aria-label="Close">${icon('m4 4 8 8m0-8-8 8')}</button></header>`;
}

const hero = (value: string, note: string, aside = '') =>
  `<div class="hero"><strong>${value}<small>${note}</small></strong><span>${aside}</span></div>`;
const fact = (name: string, value: string, cls = '') => `<div class="fact ${cls}"><span>${name}</span><b>${value}</b></div>`;

// ---- Where the money went

// Bottom to top in the chart. Colors belong to a part, never to its rank.
const parts: Part[] = ['miss', 'read', 'new', 'output', 'agents'];
const names: Record<Part, string> = {
  miss: 'Cache misses', read: 'Rereading context', new: 'New input', output: 'Output', agents: 'Agents',
};
const total = (p: Parts) => sum(parts.map((k) => p[k]));
const hourOf = (t: Timeline, ts: number) => Math.max(0, Math.min(23, Math.floor((ts - t.since) / 3600)));
/** Labels follow the reader's clock, although the window is rolling. */
const hourRange = (t: Timeline, i: number) => clock(t.since + i * 3600) + ' to ' + clock(t.since + (i + 1) * 3600);
const plural = (n: number, word: string) => `${n.toLocaleString('en-US')} ${word}${n === 1 ? '' : 's'}`;

interface Series { id: string; color: string; name: string; hours: number[] }

function series(t: Timeline, by: View['by']): Series[] {
  if (by === 'cost') return parts.map((id) => ({ id, color: id, name: names[id], hours: t.hours.map((h) => h[id]) }));
  // Fold the tail instead of repeating a color.
  const shown = t.models.length <= 4 ? t.models : t.models.slice(0, 3);
  const rows = shown.map((m, i) => ({ id: m.name, color: 'm' + (i + 1), name: m.name.split('/').pop()!, hours: m.hours }));
  if (shown.length < t.models.length) {
    const rest = t.models.slice(3);
    rows.push({ id: 'other', color: 'm4', name: `${rest.length} others`, hours: t.hours.map((_, i) => sum(rest.map((m) => m.hours[i]))) });
  }
  return rows;
}

function chart(t: Timeline, rows: Series[], view: View) {
  const height = 84;
  const totals = t.hours.map((_, i) => sum(rows.map((r) => r.hours[i])));
  const max = Math.max(...totals, 1e-9);
  const bars = totals.map((value, i) => {
    if (value <= 0) return '<div></div>';
    const text = `${hourRange(t, i)}, ${dollars(value)}`;
    const fill = rows.filter((r) => r.hours[i] > 0).map((r) =>
      `<i data-k="${esc(r.id)}" style="height:${Math.max(1, (height * r.hours[i]) / max).toFixed(1)}px;background:var(--${r.color})"></i>`).join('');
    return `<button data-hour="${i}" aria-label="${text}" aria-pressed="${view.hour === i}">${fill}<span>${text}</span></button>`;
  }).join('');
  return `<div class="chart${view.hour === null ? '' : ' filtered'}" style="--h:${height}px">${bars}</div>
    <div class="axis"><span>24 h ago</span><span>12 h</span><span>Now</span></div>`;
}

const average = (points: Point[]) => compact(sum(points.map((p) => p.tokens)) / Math.max(1, points.length));

function summary(id: Part, t: Timeline, points: Point[], agents: number) {
  if (id === 'miss') {
    const lost = points.filter((p) => p.miss > 0);
    return lost.length ? `${compact(sum(lost.map((p) => p.lost)))} tokens sent again, ${lost.length === 1 ? 'once' : lost.length + ' times'}` : 'In agents';
  }
  if (id === 'read') return `${plural(points.length, 'request')} averaging ${average(points)} tokens`;
  if (id === 'new') return `${compact(sum(points.map((p) => p.added)))} tokens added`;
  if (id === 'output') return `${compact(sum(points.map((p) => p.written)))} tokens written`;
  return plural(agents, 'run');
}

// ---- Breakdowns, opened below their row

const event = (time: string, text: string, cost: number) =>
  `<div class="event"><small>${time}</small><span>${text}</span><b>${dollars(cost)}</b></div>`;

function largest(points: Point[], cost: (p: Point) => number, text: (p: Point) => string, note: string) {
  const top = points.filter((p) => cost(p) > 0).sort((a, b) => cost(b) - cost(a)).slice(0, 4);
  const rest = sum(points.map(cost)) - sum(top.map(cost));
  return top.map((p) => event(clock(p.ts), text(p), cost(p))).join('') +
    (points.length > top.length && rest >= 0.005 ? event('', `${plural(points.length - top.length, note)}`, rest) : '');
}

function plot(points: Point[], value: (p: Point) => number, max: number, extra: string, label: string, fill: boolean) {
  const at = (i: number) => (points.length < 2 ? i * 300 : (300 * i) / (points.length - 1)).toFixed(1);
  const y = (v: number) => (96 - (92 * Math.min(v, max)) / max).toFixed(1);
  const line = (points.length < 2 ? [points[0], points[0]] : points).map((p, i) => `${at(i)} ${y(value(p))}`).join(' ');
  const marks = points.map((p, i) => p.compacted ? `<path class="mark" d="M${at(i)} 4V96"/>`
    : !fill && p.miss > 0 ? `<path class="missed" d="M${at(i)} 4V96"/>` : '').join('');
  return `<svg class="plot" viewBox="0 0 300 100" preserveAspectRatio="none" role="img" aria-label="${label}">
    ${fill ? `<path class="area" d="M0 100 L${line} L300 100Z"/>` : ''}<path class="curve" d="M${line}"/>${extra}${marks}</svg>`;
}

/** Keep every notable request when a long chat has more points than pixels. */
function thin(points: Point[], limit = 180) {
  if (points.length <= limit) return points;
  const step = points.length / limit;
  return points.filter((p, i) => p.compacted || p.miss > 0 || i === points.length - 1 || Math.floor(i / step) !== Math.floor((i - 1) / step));
}

const causes = {
  idle: (p: Point) => `Expired after ${duration(p.pause)} idle`,
  model: () => 'Switched model',
  prefix: () => 'Lost mid-chat',
};

function breakdown(id: Part, s: PillState, row: DisplayRow, t: Timeline, points: Point[], hour: number | null) {
  const all = thin(t.points);
  const compactions = t.points.filter((p) => p.compacted);
  const compacted = compactions.length ? `Compacted ${compactions.length === 1 ? 'at ' + clock(compactions[0].ts) : compactions.length + ' times'}` : '';
  const axis = (middle: string, end: string) => `<div class="axis"><span>${clock(all[0].ts)}</span><span>${middle}</span><span>${end}</span></div>`;
  if (id === 'miss') {
    const agents = sum(t.agents.map((a) => a.misses));
    const extra = row.latest?.rewriteExtra;
    const lasts = row.latest?.idleAfter;
    return largest(points, (p) => p.miss, (p) => `${causes[p.cause ?? 'prefix'](p)}, ${compact(p.lost)} tokens`, 'smaller miss') +
      (hour === null && agents >= 0.01 ? event('', 'In agents', agents) : '') +
      (all.length ? `<h4>Cache hits by request</h4>${plot(all, (p) => p.hit, 100, '', 'Cache hit rate by request', false)}${axis(compacted, Math.round(all.at(-1)!.hit) + '%')}` : '') +
      (lasts ? fact('Cache lasts about', duration(lasts) + ' without use') : '') +
      (extra != null && extra >= 0.01 ? fact(row.cacheIdle ? 'Probably expired, next request' : 'If it expires, next request', '+' + dollars(extra), row.cacheIdle ? 'warning' : '') : '');
  }
  if (id === 'read') {
    if (!all.length) return '';
    const limit = row.contextWindow;
    const max = Math.max(limit ?? 0, ...all.map((p) => p.tokens), 1);
    const used = row.contextTokens ?? all.at(-1)!.tokens;
    return plot(all, (p) => p.tokens, max, limit ? `<path class="ceiling" d="M0 ${(96 - (92 * limit) / max).toFixed(1)}H300"/>` : '',
        `Context by request, now ${compact(used)} tokens`, true) + axis(compacted, compact(all.at(-1)!.tokens)) +
      fact('Context now', limit ? `${compact(used)} of ${compact(limit)}, ${share(used, limit)}` : compact(used), limit && used >= limit * 0.9 ? 'warning' : '');
  }
  if (id === 'new') return largest(points, (p) => p.addedCost, (p) => `${compact(p.added)} tokens${p.compacted ? ' after compaction' : ''}`, 'other request');
  if (id === 'output') return largest(points, (p) => p.writtenCost, (p) => `${compact(p.written)} tokens`, 'other request');
  const cost = (hours: number[]) => (hour === null ? sum(hours) : hours[hour]);
  return t.agents.filter((a) => cost(a.hours) > 0).map((a) => {
    const body = `<small>${clock(a.first)}</small><span>${esc(a.role)}<small>${esc(a.model)}, ${plural(a.calls, 'request')}${a.misses >= 0.01 ? `, ${dollars(a.misses)} misses` : ''}</small></span><b>${dollars(cost(a.hours))}</b>`;
    return s.breakdown?.clickableAgents
      ? `<button class="event link" data-helper="${esc(a.id)}">${body}</button>` : `<div class="event">${body}</div>`;
  }).join('') || '<p class="note">No agents in this hour.</p>';
}

// ---- Chat page

function rowsFor(s: PillState, row: DisplayRow, t: Timeline, all: Series[], view: View) {
  const cost = (r: Series) => (view.hour === null ? sum(r.hours) : r.hours[view.hour]);
  const spent = sum(all.map(cost));
  const points = view.hour === null ? t.points : t.points.filter((p) => hourOf(t, p.ts) === view.hour);
  const agents = t.agents.filter((a) => (view.hour === null ? sum(a.hours) : a.hours[view.hour]) > 0).length;
  // Largest first, but a real miss always leads. Less than a cent is noise.
  const missed = (r: Series) => r.id === 'miss' && cost(r) >= 0.01;
  const visible = all.filter((r) => cost(r) >= 0.005 || r.id === 'miss')
    .sort((a, b) => Number(missed(b)) - Number(missed(a)) || cost(b) - cost(a));
  return visible.map((r) => {
    const open = view.open === r.id;
    const none = r.id === 'miss' && !missed(r);
    const detail = view.by === 'cost' ? (none ? '' : summary(r.id as Part, t, points, agents)) : '';
    const body = view.by === 'cost' && open ? breakdown(r.id as Part, s, row, t, points, view.hour) : '';
    return `<div class="part${open ? ' open' : ''}${missed(r) ? ' bad' : ''}${none ? ' none' : ''}">
      <button data-open="${esc(r.id)}" aria-expanded="${open}"><i class="key" style="background:var(--${r.color})"></i>
        <span>${none ? 'No cache misses' : esc(r.name)}${detail ? `<small>${detail}</small>` : ''}</span>
        ${none ? '' : `<em>${share(cost(r), spent)}</em><b>${dollars(cost(r))}</b>`}${view.by === 'cost' ? icon('m5 6.5 3 3 3-3') : ''}</button>
      ${body ? `<div class="inside">${body}</div>` : ''}</div>`;
  }).join('');
}

function chatPage(s: PillState, row: DisplayRow, view: View) {
  const other = row.id !== s.rows[0].id;
  const all = other ? '' : `<button class="everything" data-row-id="${esc(s.rows[0].id)}" data-part="today">
    <span>All ${labels[s.provider]} chats</span><b>${atLeast(s.headerTotal, s.partial)}</b>${icon('m6.5 5 3 3-3 3')}</button>`;
  if (row.id === '__idle__') return limitRows(s, view.askAntigravity) + all;
  const t = s.breakdown?.timeline;
  const life = `${esc(s.breakdown?.lifetime || '—')} all time`;
  const amount = atLeast(row.amount, row.partial);
  if (!t) return hero(amount, 'last 24h', life) + '<p class="note">Reading this chat…</p>' + all;
  const spent = sum(t.hours.map(total));
  if (spent <= 0) return hero(amount, 'last 24h', life) + '<p class="note">No priced requests in the last 24 hours.</p>' + limitRows(s, view.askAntigravity) + all;
  const rows = series(t, view.by);
  const near = row.contextWindow && row.contextTokens != null && row.contextTokens >= row.contextWindow * 0.9;
  const tab = (by: View['by'], text: string) => `<button data-by="${by}" aria-pressed="${view.by === by}">${text}</button>`;
  return (view.hour === null ? hero(amount, 'last 24h', life)
      : hero(dollars(total(t.hours[view.hour])), hourRange(t, view.hour), `<button data-hour="${view.hour}">Show all 24 h</button>`)) +
    chart(t, rows, view) +
    (near ? `<p class="note warning">Context is nearly full.${s.provider === 'codex' ? ' Codex may compact earlier messages.' : ''}</p>` : '') +
    `<div class="switch" role="group" aria-label="Group by">${tab('cost', 'Cost')}${tab('model', 'Model')}</div>
    <div class="parts">${rowsFor(s, row, t, rows, view)}</div>` + limitRows(s, view.askAntigravity) + all;
}

// ---- Limits

export function limitRows(s: PillState, ask = false) {
  const plans = s.limits ?? [];
  const silent = (s.breakdown?.timeline?.providers ?? []).filter((p) => !plans.some((plan) => plan.provider === p && plan.windows.some((w) => !w.budget)));
  const hot = s.burn?.hot ? fact('High burn rate, last 15 min', hourly(s.burn), 'warning') : '';
  const quiet = silent.includes('antigravity')
    ? s.antigravityLimits
      ? '<p class="note">Open Antigravity to update its limits.</p>'
      : `<button class="limit-off" data-ask="antigravity" aria-expanded="${ask}"><div><span>Antigravity limits are off</span><b>Turn on</b></div><span class="track"></span><small>5-hour · Weekly</small></button>` +
        (ask ? `<div class="ask-box"><b>Show Antigravity limits?</b><p>Antigravity keeps them in a server it runs on this Mac. Cost Bubble would use that server’s session token to read the percentages. The token stays on this Mac and isn’t saved.</p><div><button data-ask="decline">Not now</button><button class="allow" data-ask="allow">Allow</button></div></div>` : '')
    : '';
  if (!plans.length && !hot && !quiet) return '';
  // Every window, but only for providers this chat has used.
  const rows = plans.flatMap((plan) => plan.windows.map((w) => ({
    plan, w, name: plans.length === 1 ? w.label
      : `${!plan.displayName && plan.provider === 'claude' ? 'Claude' : planLabel(plan)} ${w.label[0].toLowerCase() + w.label.slice(1)}`,
  })));
  const title = plans.length === 1 ? planLabel(plans[0]) + ' limits' : 'Limits';
  return `<section class="limits">${plans.length ? `<h3>${esc(title)}<small>${plans.length === 1 ? esc(readingAge(plans[0])) : ''}</small></h3>
    <div class="windows">${rows.map(({ plan, w, name }) => `<div class="limit ${w.used >= 100 ? 'spent' : w.level === 'ok' ? '' : 'low'}">
      <div><span>${esc(name)}</span><b>${amountLeft(w)} left</b></div>
      <span class="track"><i style="width:${w.used >= 100 ? 0 : Math.max(2, 100 - w.used)}%"></i></span>
      <small>${esc(windowNote(w, plan.credits))}${plans.length > 1 && readingAge(plan) ? ' · ' + readingAge(plan).toLowerCase() : ''}</small></div>`).join('')}</div>` : ''}${quiet}${hot}</section>`;
}

// ---- Chats

function threads(s: PillState, ask = false) {
  const chats = s.rows.filter((r) => r.id !== '__idle__');
  const recent = chats.filter((r) => r.daily);
  // The selected chat always comes first in the data. Rank it like the others here.
  const value = (r: DisplayRow) => Number(r.amount.replace(/[$,<]/g, '')) || 0;
  if (s.order === 'Cost') recent.sort((a, b) => value(b) - value(a));
  const older = s.showAll ? chats.filter((r) => !r.daily) : [];
  const entry = (r: DisplayRow) => {
    const low = r.cacheHitPercent != null && r.cacheHitPercent < 60;
    return `<div class="thread-entry" data-row-id="${esc(r.id)}">
      <button class="thread-title" data-part="price" title="${esc(r.title)}">${r.current ? '<i class="now" aria-label="This chat"></i>' : ''}<span>${esc(r.title)}</span>
        <small class="${low ? 'warning' : ''}">${r.cacheHitPercent == null ? '—' : r.cacheHitPercent + '%'}</small><b>${atLeast(r.amount, r.partial)}</b></button>
      ${r.current ? '<span></span>' : `<button class="visit" data-part="title" aria-label="Open ${esc(r.title)} in ${labels[s.provider]}">${icon('M6 4h6v6M12 4 4.5 11.5')}</button>`}</div>`;
  };
  return `<div class="hero"><strong>${atLeast(s.headerTotal, s.partial)}<small>last 24h</small></strong>
      <button data-cmd="toggle_order" aria-label="Sorted by ${esc(s.order)}. Change order">${esc(s.order)} ▾</button></div>
    <div class="thread-list">${recent.map(entry).join('') ||
      `<p class="note">${s.headerTotal === '…' ? 'Loading chats…' : 'No usage in the last 24 hours.'}</p>`}
      ${older.length ? '<h3>Older</h3>' + older.map(entry).join('') : ''}</div>
    ${recent.length ? `<p class="note">Percent is cache hits.${recent.some((r) => r.current) ? ' <i class="now"></i> is this chat.' : ''}</p>` : ''}
    ${s.rows[0].id === '__idle__' ? limitRows(s, ask) : ''}`;
}

export function hitRate(row: DisplayRow) {
  const last = row.latest;
  if (!last || last.input <= 0) return '—';
  const rate = Number(((100 * last.cached) / last.input).toFixed(1));
  // Do not round up to the warning threshold.
  return rate === 60 && last.cached * 100 < last.input * 60 ? '&lt;60%' : rate + '%';
}

export const pageBody = (s: PillState, row: DisplayRow, view: View) =>
  view.page === 'threads' ? threads(s, view.askAntigravity) : chatPage(s, row, view);
