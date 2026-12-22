// Synthetic data for the offline UI checks. It has no real chats or accounts.
const path = require('node:path');
const { webkit, chromium } = require('playwright-core');
const now = () => Date.now() / 1000;
const sum = (xs) => xs.reduce((a, b) => a + b, 0);

const limit = (label, used, level = 'ok', extra = {}) =>
  ({ label, used, level, resetsAt: now() + 7200, runsOutAt: null, budget: null, ...extra });
const plan = (provider, windows, extra = {}) => ({ provider, observedAt: now(), credits: false, windows, ...extra });

function timeline() {
  const since = now() - 86400;
  const zero = () => Array(24).fill(0);
  const at = (values) => Object.entries(values).reduce((a, [i, v]) => ((a[i] = v), a), zero());
  const miss = at({ 15: 0.31, 19: 0.62, 22: 1.2 }), fresh = at({ 14: .12, 15: .1, 16: .08, 19: .2, 20: .15, 22: .12, 23: .08 });
  const read = at({ 14: .2, 15: .3, 16: .2, 19: .34, 20: .4, 22: .3, 23: .22 }), output = at({ 14: .08, 15: .12, 16: .06, 19: .15, 20: .2, 22: .1, 23: .4 });
  const agents = at({ 20: .35 });
  const hours = zero().map((_, i) => ({ miss: miss[i], new: fresh[i], read: read[i], output: output[i], agents: agents[i] }));
  const total = hours.map((h) => sum(Object.values(h)));
  const points = Array.from({ length: 64 }, (_, i) => ({
    ts: since + 50400 + i * 550, tokens: i < 30 ? 40000 + i * 6100 : 62000 + (i - 30) * 2400,
    hit: [12, 28, 50].includes(i) ? 4 : 97, miss: { 12: .31, 28: .62, 50: 1.2 }[i] ?? 0, compacted: i === 30, cause: { 12: 'prefix', 28: 'idle', 50: 'idle' }[i] ?? null,
  }));
  const reason = (kind, title, detail, h, id = kind) => ({ id, kind, title, detail, hours: h, cost: sum(h) });
  return {
    since, hours, points, calls: 70, providers: ['codex'],
    models: [
      { name: 'gpt-6.3-astra', hours: total.map((v, i) => v - agents[i]) },
      { name: 'gpt-6.2-sol', hours: agents },
    ],
    agents: [
      { id: 'one', role: 'reviewer', model: 'gpt-6.2-sol', calls: 4, misses: 0, hours: at({ 20: .22 }), first: since + 72300, last: since + 73100 },
      { id: 'two', role: 'docs lookup', model: 'gpt-6.2-sol', calls: 2, misses: 0, hours: at({ 20: .13 }), first: since + 74000, last: since + 74000 },
    ],
    reasons: [
      reason('miss', 'Cache expired while idle', 'Twice, 361k tokens sent again after up to 2 h', at({ 19: .62, 22: 1.2 }), 'idle'),
      reason('context', 'Long context', '31 of 64 requests averaged 186k tokens', read.map((v) => v * .8)),
      reason('output', 'Output', '38k written, 1 answer over 8k', output),
      reason('agents', '2 agents', '6 requests, most by reviewer', agents),
      reason('miss', 'Cache lost mid-chat', 'Once, 96k tokens sent again', at({ 15: .31 }), 'prefix'),
    ],
  };
}

function pillState() {
  const row = {
    id: 'a', title: 'Rolling 24 hour totals', current: true, daily: true, amount: '$6.40', partial: false,
    contextTokens: 142000, contextWindow: 258400, tokenTone: 'mint', tokenFill: .5, cacheIdle: false, cacheWarnPercent: null,
    cacheHitPercent: 94, agentCount: 2, calls: 42,
    latest: { input: 142000, cached: 136320, rewriteExtra: 1.36, idleAfter: 3600, model: 'gpt-6.3-astra' },
  };
  const others = [['Fix toolbar spacing', '$9.12', 91], ['Release notes draft', '$7.60', 88],
    ['Investigate flaky installer test on Windows', '$4.38', 52], ['Pricing snapshot', '$1.40', 97]]
    .map(([title, amount, cacheHitPercent], i) => ({ ...row, id: 'o' + i, title, amount, cacheHitPercent, current: false }));
  return {
    expanded: false, composer: true, inline: true, minimized: false, stripOffset: 0, opensUp: true, provider: 'codex',
    order: 'Cost', rows: [row, ...others], activeDetailRowId: null, activeDetailPart: null, headerTotal: '$28.90', partial: false,
    appearance: { theme: 'dark', opaque: true }, zoom: 1, width: 420, compactWidth: 310, showAll: false, update: null, notice: null,
    breakdown: { lifetime: '$18.90', model: 'gpt-6.3-astra', clickableAgents: true, timeline: timeline() },
    limits: [plan('codex', [limit('5-hour', 31), limit('Weekly', 8)])], burn: null,
  };
}

function traySnapshot() {
  const rows = (items, opens = true) => items.map(([title, cost], i) =>
    ({ title, amount: '$' + cost.toFixed(2), cost, id: title + i, route: null, opens }));
  return {
    hidden: false, zoom: 1, amount: '$53.55', burn: null,
    hours: [0, 0, .4, 1.8, 3.1, 2.2, 4.6, 3.9, 1.2, 0, 0, 0, 0, 0, 0, .9, 2.4, 5.2, 6.1, 4.4, 7.3, 3.6, 2.9, 3.55],
    limits: [plan('codex', [limit('5-hour', 31), limit('Weekly', 8)]), plan('claude', [limit('5-hour', 78, 'warning'), limit('Weekly', 41)])],
    groups: [
      { name: 'Codex', provider: 'codex', amount: '$28.90', rows: rows([['Fix toolbar spacing', 9.12], ['Release notes draft', 7.6],
        ['Rolling 24 hour totals', 6.4], ['Investigate flaky installer test on Windows', 4.38], ['Pricing snapshot', 1.4]]) },
      { name: 'Claude Code', provider: 'claude', amount: '$14.20', rows: rows([['Review limits module', 14.2]]) },
      { name: 'Antigravity', provider: 'antigravity', amount: '$2.10', rows: rows([['Icon ideas', 2.1]], false) },
      { name: 'T3 Code', provider: 't3code', amount: '$8.35', rows: rows([['Mockups for every page', 8.35]]) },
    ],
  };
}

async function launch() {
  return process.env.WEBKIT_PATH
    ? webkit.launch({ executablePath: process.env.WEBKIT_PATH })
    : chromium.launch({ executablePath: process.env.CHROMIUM_PATH, args: ['--disable-background-networking'] });
}

/** Serve the compiled files on a fake host and block everything else. */
async function open(browser, file, options, mock) {
  const page = await browser.newPage({ deviceScaleFactor: 2, colorScheme: 'dark', ...options });
  page.setDefaultTimeout(3000);
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await page.route('**/*', (r) => {
    const u = new URL(r.request().url());
    return u.host === 'bubble.test' ? r.fulfill({ path: path.resolve(__dirname, '../dist') + u.pathname }) : r.abort();
  });
  await page.addInitScript(mock);
  await page.goto('https://bubble.test/' + file);
  return { page, errors };
}

module.exports = { limit, plan, pillState, traySnapshot, launch, open, now, sum };
