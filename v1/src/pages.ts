import { clock, compact, dollars, duration, esc, share, sum } from './format';
import { hourly, planNames, readingAge, usedPercent, windowNote } from './limits';
import { AgentRun, DisplayRow, ModelShare, Parts, PillState, Reason, Timeline } from './types';

export type Page = 'main' | 'threads' | 'mix' | 'models' | 'tokens' | 'cache';
export interface View { page: Page; hour: number | null; agents: boolean; reason: string | null }

export const labels = { codex: 'Codex', claude: 'Claude Code', antigravity: 'Antigravity', t3code: 'T3 Code' };
const names: Record<Page, string> = {
  main: 'This chat', threads: 'Chats', mix: 'Chat cost', models: 'Models', tokens: 'Context', cache: 'Cache',
};
export const atLeast = (amount: string, partial: boolean) => (partial ? '≥ ' : '') + esc(amount);

const icon = (path: string) => `<svg viewBox="0 0 16 16" aria-hidden="true"><path d="${path}"/></svg>`;

export function header(s: PillState, row: DisplayRow, view: View) {
  const scope = view.page === 'threads' ? labels[s.provider] : row.id === '__idle__' ? '' : row.title;
  const name = view.page === 'main' ? '' : names[view.page];
  return `<header>${view.page === 'main' ? '' : `<button data-page="back" aria-label="Back">${icon('M10 3 5 8l5 5')}</button>`}
    ${name ? `<b>${name}</b><span>${esc(scope)}</span>` : `<b class="chat-name">${esc(scope || 'New chat')}</b>`}
    <button data-cmd="menu" aria-label="Options">${icon('M3.5 8h.01M8 8h.01M12.5 8h.01')}</button>
    <button data-cmd="close_list" aria-label="Close">${icon('m4 4 8 8m0-8-8 8')}</button></header>`;
}

const hero = (value: string, note: string, aside = '') =>
  `<div class="hero"><strong>${value}<small>${note}</small></strong><span>${aside}</span></div>`;

const line = (name: string, note: string, value: string, attrs = '', cls = '') => {
  const body = `<span>${name}</span><small>${note}</small><b>${value}</b>`;
  return attrs ? `<button class="line go ${cls}" ${attrs}>${body}</button>` : `<div class="line ${cls}">${body}</div>`;
};

// ---- Hour chart

const parts = ['miss', 'new', 'read', 'output', 'agents'] as const;
export const partNames: Record<keyof Parts, string> = {
  miss: 'Cache misses', new: 'New input', read: 'Cache reads', output: 'Output', agents: 'Agents',
};
const total = (p: Parts) => sum(parts.map((k) => p[k]));
const chip = (color: string) => `<i class="key" style="background:var(--${color})"></i>`;

/** Hour labels follow the clock the reader sees, although the window is rolling. */
const hourRange = (t: Timeline, i: number) => clock(t.since + i * 3600) + ' to ' + clock(t.since + (i + 1) * 3600);

function chart(t: Timeline, stacks: [color: string, value: number][][], hour: number | null) {
  const height = 78;
  const max = Math.max(...stacks.map((s) => sum(s.map((x) => x[1]))), 1e-9);
  const bars = stacks.map((stack, i) => {
    const value = sum(stack.map((x) => x[1]));
    const text = `${hourRange(t, i)}, ${dollars(value)}`;
    const fill = stack.filter((x) => x[1] > 0)
      .map(([color, v]) => `<i data-k="${color}" style="height:${Math.max(1, (height * v) / max).toFixed(1)}px;background:var(--${color})"></i>`).join('');
    return value > 0
      ? `<button data-hour="${i}" aria-label="${text}" aria-pressed="${hour === i}">${fill}<span>${text}</span></button>`
      : '<div></div>';
  }).join('');
  return `<div class="chart${hour === null ? '' : ' filtered'}" style="--h:${height}px">${bars}</div>
    <div class="axis"><span>24 h ago</span><span>12 h</span><span>Now</span></div>`;
}

const costChart = (t: Timeline, hour: number | null) => chart(t, t.hours.map((h) => parts.map((k) => [k, h[k]])), hour);

const loading = '<p class="empty">Reading this chat…</p>';
const none = '<p class="empty">No priced requests in the last 24 hours.</p>';

// ---- Limits

export function limitRows(s: PillState) {
  const plans = s.limits ?? [];
  const hot = s.burn?.hot
    ? `<div class="line warning"><span>High burn rate</span><small>last 15 min</small><b>${hourly(s.burn)}</b></div>` : '';
  if (!plans.length) return hot && `<section class="limits">${hot}</section>`;
  // Every window, but only for providers this chat has used.
  const rows = plans.flatMap((plan) => plan.windows.map((w) => ({
    plan, w, name: plans.length === 1 ? w.label
      : `${plan.provider === 'claude' ? 'Claude' : planNames[plan.provider]} ${w.label[0].toLowerCase() + w.label.slice(1)}`,
  })));
  const title = plans.length === 1 ? planNames[plans[0].provider] + ' limits' : 'Limits used by this chat';
  return `<section class="limits"><h3>${title}<small>${plans.length === 1 ? readingAge(plans[0]) : ''}</small></h3>
    <div class="windows">${rows.map(({ plan, w, name }) => `<div class="limit ${w.level}">
      <div><span>${esc(name)}</span><b>${usedPercent(w)}</b></div>
      <span class="track"><i style="width:${Math.min(100, w.used)}%"></i></span>
      <small>${esc(windowNote(w, plan.credits))}${plans.length > 1 && readingAge(plan) ? ' · ' + readingAge(plan).toLowerCase() : ''}</small></div>`).join('')}</div>${hot}</section>`;
}

// ---- Overview

/** The part of each hour's bar that a reason paid for, and where to read more. */
export const reasonPart: Record<Reason['kind'], keyof Parts> = {
  miss: 'miss', context: 'read', agents: 'agents', output: 'output', new: 'new',
};
const more: Record<Reason['kind'], [page: string, label: string]> = {
  miss: ['cache', 'Open cache'], context: ['tokens', 'Open context'], agents: ['agents', 'Open agent runs'],
  output: ['mix', 'Open chat cost'], new: ['mix', 'Open chat cost'],
};

function reasonRow(t: Timeline, r: Reason, selected: boolean) {
  const peak = r.hours.indexOf(Math.max(...r.hours));
  const count = r.hours.filter((v) => v > 0).length;
  const when = count === 1 ? hourRange(t, peak) : `Most in ${hourRange(t, peak)}, ${dollars(r.hours[peak])}`;
  return `<button class="reason ${r.kind}" data-reason="${r.id}" aria-pressed="${selected}">
      <span>${esc(r.title)}<small>${esc(r.detail)}</small></span><b>${dollars(r.cost)}</b></button>` +
    (selected ? `<div class="when"><small>${when}</small><button data-page="${more[r.kind][0]}" data-keep="1">${more[r.kind][1]} ›</button></div>` : '');
}

function overview(s: PillState, row: DisplayRow, view: View) {
  const all = atLeast(s.headerTotal, s.partial);
  const everything = line(`All ${labels[s.provider]} chats`, 'last 24h', all, `data-row-id="${esc(s.rows[0].id)}" data-part="today"`);
  if (row.id === '__idle__') return everything + limitRows(s);
  const t = s.breakdown?.timeline;
  const top = hero(atLeast(row.amount, row.partial), 'last 24h', `${esc(s.breakdown?.lifetime || '—')} all time`);
  if (!t) return top + loading + everything;
  const spent = sum(t.hours.map(total));
  if (spent <= 0) return top + none + limitRows(s) + everything;
  const miss = sum(t.hours.map((h) => h.miss));
  const ratio = share(miss, spent);
  // Less than a cent is not worth a warning color.
  const missed = miss >= 0.01;
  return `${top}
    <button class="ratio${missed ? '' : ' none'}" data-page="cache">
      <span>${chip('miss')}${missed ? `<b>${dollars(miss)}</b> from cache misses` : 'No cache misses'}</span><b>${missed ? ratio : ''}</b></button>
    ${costChart(t, null)}
    ${nearLimit(s, row)}
    ${t.reasons.length ? `<section><h3>What made it cost this much</h3>
      ${t.reasons.slice(0, 5).map((r) => reasonRow(t, r, view.reason === r.id)).join('')}</section>` : ''}
    ${limitRows(s)}<section>${everything}</section>`;
}

function nearLimit(s: PillState, row: DisplayRow) {
  if (!row.contextWindow || row.contextTokens == null || row.contextTokens < row.contextWindow * 0.9) return '';
  return `<p class="note warning">Context is nearly full.${s.provider === 'codex' ? ' Codex may compact earlier messages.' : ''}</p>`;
}

// ---- Chats

function threads(s: PillState) {
  const chats = s.rows.filter((r) => r.id !== '__idle__');
  const recent = chats.filter((r) => r.daily);
  // The selected chat always comes first in the data. Rank it like the others here.
  const value = (r: DisplayRow) => Number(r.amount.replace(/[$,<]/g, '')) || 0;
  if (s.order === 'Cost') recent.sort((a, b) => value(b) - value(a));
  const older = s.showAll ? chats.filter((r) => !r.daily) : [];
  const entry = (r: DisplayRow) => {
    const low = r.cacheHitPercent != null && r.cacheHitPercent < 60;
    return `<div class="thread-entry" data-row-id="${esc(r.id)}">
      <button class="thread-title" data-part="title" title="${esc(r.title)}">${r.current ? '<i class="now" aria-label="This chat"></i>' : ''}<span>${esc(r.title)}</span></button>
      <button class="go" data-part="price" aria-label="Cost of ${esc(r.title)}, ${atLeast(r.amount, r.partial)}">
        <small class="${low ? 'warning' : ''}">${r.cacheHitPercent == null ? '—' : r.cacheHitPercent + '%'}</small><b>${atLeast(r.amount, r.partial)}</b></button></div>`;
  };
  return `<div class="hero"><strong>${atLeast(s.headerTotal, s.partial)}<small>last 24h</small></strong>
      <button class="sort" data-cmd="toggle_order" aria-label="Sorted by ${esc(s.order)}. Change order">${esc(s.order)} ▾</button></div>
    <div class="thread-list">${recent.map(entry).join('') ||
      `<p class="empty">${s.headerTotal === '…' ? 'Loading chats…' : 'No usage in the last 24 hours.'}</p>`}
      ${older.length ? '<h3>Older</h3>' + older.map(entry).join('') : ''}</div>
    ${recent.length ? `<p class="note">Percent is cache hits.${recent.some((r) => r.current) ? ' <i class="now"></i> is this chat.' : ''}</p>` : ''}
    ${s.rows[0].id === '__idle__' ? limitRows(s) : ''}`;
}

// ---- Cost and models

function filterBar(t: Timeline, hour: number | null) {
  return hour === null ? '' : `<button class="filter" data-hour="${hour}" aria-label="Show all 24 hours">${hourRange(t, hour)}<span>Show all 24 h</span></button>`;
}

function agentRuns(s: PillState, agents: AgentRun[], hour: number | null) {
  const cost = (a: AgentRun) => (hour === null ? sum(a.hours) : a.hours[hour]);
  return agents.filter((a) => cost(a) > 0).map((a) => {
    const time = clock(a.first) === clock(a.last) ? clock(a.first) : clock(a.first) + ' to ' + clock(a.last);
    const misses = a.misses >= 0.01 ? `, ${dollars(a.misses)} misses` : '';
    const body = `<span>${esc(a.role)}<small>${esc(a.model)} · ${a.calls} request${a.calls === 1 ? '' : 's'} · ${time}${misses}</small></span><b>${dollars(cost(a))}</b>`;
    return s.breakdown?.clickableAgents
      ? `<button class="run go" data-helper="${esc(a.id)}">${body}</button>` : `<div class="run">${body}</div>`;
  }).join('');
}

function costPage(s: PillState, row: DisplayRow, view: View) {
  const t = s.breakdown?.timeline;
  if (!t) return hero(atLeast(row.amount, row.partial), 'last 24h') + loading;
  const hours = view.hour === null ? t.hours : [t.hours[view.hour]];
  const shown = Object.fromEntries(parts.map((k) => [k, sum(hours.map((h) => h[k]))])) as unknown as Parts;
  const spent = total(shown);
  const amount = view.hour === null ? atLeast(row.amount, row.partial) : dollars(spent);
  if (sum(t.hours.map(total)) <= 0) return hero(amount, 'last 24h') + none;
  return hero(amount, view.hour === null ? 'last 24h' : 'in this hour', `${esc(s.breakdown?.lifetime || '—')} all time`) +
    costChart(t, view.hour) + filterBar(t, view.hour) +
    '<section>' + parts.map((k) => {
      if (k === 'agents') {
        if (!t.agents.length) return '';
        const runs = agentRuns(s, t.agents, view.hour);
        const count = runs ? runs.split('class="run').length - 1 : 0;
        const name = `${chip(k)}Agents${count ? ` <small>${count}</small>` : ''}`;
        // Misses inside agents already belong to the red row above.
        return `<button class="line go${view.agents ? ' open' : ''}" data-page="agents" aria-expanded="${view.agents}">
          <span>${name}</span><small>${share(shown[k], spent)}</small><b>${dollars(shown[k])}</b></button>` +
          (view.agents ? `<div class="runs">${runs || '<p class="empty">No agents in this hour.</p>'}</div>` : '');
      }
      return line(chip(k) + partNames[k], share(shown[k], spent), dollars(shown[k]),
        k === 'miss' && shown.miss > 0 ? 'data-page="cache"' : '');
    }).join('') + '</section>' +
    `<section>${line('By model', String(t.models.length), esc(shortModel(t.models[0]?.name ?? '—')), 'data-page="models"')}</section>`;
}

const shortModel = (name: string) => name.split('/').pop()!;

function modelsPage(s: PillState, row: DisplayRow, view: View) {
  const t = s.breakdown?.timeline;
  if (!t) return loading;
  if (!t.models.length) return none;
  // Keep each model's color when an hour is selected. Fold the tail, never repeat a color.
  const visible: ModelShare[] = t.models.length <= 4 ? t.models : [...t.models.slice(0, 3), {
    name: 'Other', hours: t.since ? Array.from({ length: 24 }, (_, i) => sum(t.models.slice(3).map((m) => m.hours[i]))) : [],
  }];
  const cost = (m: ModelShare) => (view.hour === null ? sum(m.hours) : m.hours[view.hour]);
  const spent = sum(visible.map(cost));
  return hero(view.hour === null ? atLeast(row.amount, row.partial) : dollars(spent), view.hour === null ? 'last 24h' : 'in this hour') +
    chart(t, Array.from({ length: 24 }, (_, i) => visible.map((m, k) => ['m' + (k + 1), m.hours[i]] as [string, number])), view.hour) +
    filterBar(t, view.hour) + '<section>' +
    visible.map((m, k) => line(chip('m' + (k + 1)) + esc(shortModel(m.name)), share(cost(m), spent), dollars(cost(m)))).join('') + '</section>';
}

// ---- Context and cache, by request

function thin<T extends { compacted: boolean; miss: number }>(points: T[], limit = 180) {
  if (points.length <= limit) return points;
  const step = points.length / limit;
  return points.filter((p, i) => p.compacted || p.miss > 0 || i === points.length - 1 || Math.floor(i / step) !== Math.floor((i - 1) / step));
}

function plot(values: number[], max: number, extra: string, label: string, fill: boolean) {
  const x = (i: number) => (values.length < 2 ? 300 : (300 * i) / (values.length - 1));
  const y = (v: number) => 96 - (92 * Math.min(v, max)) / max;
  const points = (values.length < 2 ? [values[0], values[0]] : values)
    .map((v, i) => `${values.length < 2 ? i * 300 : x(i).toFixed(1)} ${y(v).toFixed(1)}`).join(' ');
  return `<svg class="plot" viewBox="0 0 300 100" preserveAspectRatio="none" role="img" aria-label="${label}">
    ${fill ? `<path class="area" d="M0 100 L${points} L300 100Z"/>` : ''}<path class="curve" d="M${points}"/>${extra}</svg>`;
}

function contextPage(s: PillState, row: DisplayRow) {
  const { contextTokens: used, contextWindow: limit } = row;
  const known = used != null && limit != null && limit > 0;
  const percent = known ? Math.round((100 * used) / limit) : null;
  const top = known
    ? hero(compact(Math.max(0, limit - used)), 'tokens left', `<span class="${percent! >= 90 ? 'warning' : ''}">${percent}% used</span>`)
    : hero(used == null ? '—' : compact(used), 'tokens used', 'Limit unknown');
  const t = s.breakdown?.timeline;
  if (!t) return top + loading;
  const points = thin(t.points);
  if (!points.length) return top + `<p class="empty">No requests in the last 24 hours.</p>`;
  const max = Math.max(limit ?? 0, ...points.map((p) => p.tokens), 1);
  const compacted = points.filter((p) => p.compacted);
  const marks = points.map((p, i) => p.compacted
    ? `<path class="mark" d="M${((300 * i) / Math.max(1, points.length - 1)).toFixed(1)} 0V100"/>` : '').join('');
  const long = t.reasons.find((r) => r.kind === 'context');
  const last = compacted.at(-1);
  return top + plot(points.map((p) => p.tokens), max, (limit ? `<path class="ceiling" d="M0 ${(96 - (92 * limit) / max).toFixed(1)}H300"/>` : '') + marks,
      `Context over ${t.points.length} requests, now ${compact(points.at(-1)!.tokens)} tokens${compacted.length ? `, compacted ${compacted.length} times` : ''}`, true) +
    `<div class="axis"><span>${clock(points[0].ts)}</span><span>${last ? 'Compacted ' + clock(last.ts) : ''}</span><span>${compact(points.at(-1)!.tokens)}</span></div>
    <section>${line('Limit', '', limit ? compact(limit) : 'Unknown')}
      ${long ? `<div class="run"><span>Rereading long context<small>${esc(long.detail)}</small></span><b>${dollars(long.cost)}</b></div>` : ''}</section>`;
}

export function hitRate(row: DisplayRow) {
  const last = row.latest;
  if (!last || last.input <= 0) return '—';
  const rate = Number(((100 * last.cached) / last.input).toFixed(1));
  // Do not round up to the warning threshold.
  return rate === 60 && last.cached * 100 < last.input * 60 ? '&lt;60%' : rate + '%';
}

function cachePage(s: PillState, row: DisplayRow, view: View) {
  const recent = row.cacheHitPercent == null ? '' : row.cacheHitPercent + '% over 24h';
  const top = hero(hitRate(row), 'of last input cached', recent);
  const t = s.breakdown?.timeline;
  if (!t) return top + loading;
  const points = thin(t.points);
  if (!points.length) return top + `<p class="empty">No requests in the last 24 hours.</p>`;
  const spent = sum(t.hours.map(total));
  const miss = sum(t.hours.map((h) => h.miss));
  const shown = points.filter((p) => !view.reason || p.cause === view.reason);
  const worst = (shown.length ? shown : points).reduce((a, b) => (b.miss > a.miss ? b : a));
  const at = (i: number) => ((300 * i) / Math.max(1, points.length - 1)).toFixed(1);
  // A compacted prompt is new, so its dip is expected and not a miss.
  const compactions = points.filter((p) => p.compacted).length;
  const marks = points.map((p, i) => (p.compacted ? `<path class="mark" d="M${at(i)} 4V96"/>` : p.miss > 0 ? `<path class="missed${view.reason && view.reason !== p.cause ? ' dim' : ''}" d="M${at(i)} 4V96"/>` : '')).join('');
  const causes = t.reasons.filter((r) => r.kind === 'miss');
  const agents = sum(t.agents.map((a) => a.misses));
  const extra = row.latest?.rewriteExtra;
  const lasts = row.latest?.idleAfter;
  return top + plot(points.map((p) => p.hit), 100, marks, `Cache hit rate over ${t.points.length} requests, ${points.filter((p) => p.miss > 0).length} misses`, false) +
    `<div class="axis"><span>${clock(points[0].ts)}</span><span class="${worst.miss > 0 ? 'missed-text' : ''}">${worst.miss > 0 ? `${dollars(worst.miss)} miss at ${clock(worst.ts)}`
      : compactions ? `Compacted ${compactions === 1 ? 'once' : compactions + ' times'}` : 'No misses'}</span><span>${Math.round(points.at(-1)!.hit)}%</span></div>
    <section>${line(chip('miss') + 'Cache misses', share(miss, spent) + ' of chat', dollars(miss))}
      ${causes.map((r) => `<button class="run" data-reason="${r.id}" aria-pressed="${view.reason === r.id}"><span>${esc(r.title)}<small>${esc(r.detail)}</small></span><b>${dollars(r.cost)}</b></button>`).join('')}
      ${agents >= 0.01 ? `<div class="run"><span>In agents</span><b>${dollars(agents)}</b></div>` : ''}</section>
    ${lasts || row.cacheIdle ? `<section>${lasts ? line('Cache lasts about', 'without use', duration(lasts)) : ''}
      ${extra != null && extra >= 0.01 ? line(row.cacheIdle ? 'Probably expired' : 'If it expires', 'next request', '+' + dollars(extra), '', row.cacheIdle ? 'warning' : '') : ''}</section>` : ''}`;
}

export function pageBody(s: PillState, row: DisplayRow, view: View) {
  if (view.page === 'threads') return threads(s);
  if (row.id === '__idle__' || view.page === 'main') return overview(s, row, view);
  if (view.page === 'mix') return costPage(s, row, view);
  if (view.page === 'models') return modelsPage(s, row, view);
  return view.page === 'tokens' ? contextPage(s, row) : cachePage(s, row, view);
}
