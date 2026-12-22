import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { clock, dollars } from './format';
import { Burn, hourly, planNames, PlanLimits, readingAge, usedPercent, windowNote } from './limits';
import './tray.css';

type Provider = keyof typeof planNames;
type Row = { title: string; amount: string; cost: number | null; id: string; route: string | null; opens: boolean };
type Group = { name: string; provider: Provider; amount: string; rows: Row[] };
type Snapshot = {
  amount: string; groups: Group[]; hours: number[]; limits?: PlanLimits[]; burn?: Burn; antigravityLimits?: boolean; hidden: boolean; zoom: number;
};
type Preferences = {
  theme: string; fitTitles: boolean; rememberPosition: boolean; antigravityLimits: boolean; budgets: Partial<Record<Provider, number>>; version: string;
};

const $ = (selector: string) => document.querySelector<HTMLElement>(selector)!;
const button = (selector: string) => document.querySelector<HTMLButtonElement>(selector)!;
const action = (action: string) => invoke('tray_action', { action });
const hud = (cmd: string, value?: number) => invoke('hud_command', { cmd, value });
let data: Snapshot | undefined;
let selected = -1;
let page: 'setup' | 'overview' | 'details' | 'settings' = 'overview';
let open = false;
let settingsRevision = 0;

function element(parent: HTMLElement, tag: string, cls: string, text = '') {
  const el = document.createElement(tag);
  el.className = cls;
  el.textContent = text;
  parent.append(el);
  return el;
}

function go(next: typeof page) {
  page = next;
  for (const id of ['setup', 'overview', 'details', 'settings']) $('#' + id).hidden = id !== next;
}

function settings(hidden: boolean, zoom: number) {
  $('#show').setAttribute('aria-checked', String(!hidden));
  $('#scale').textContent = Math.round(100 * zoom) + '%';
  button('#minus').disabled = zoom <= 1.12 ** -2 + 1e-6;
  button('#plus').disabled = zoom >= 1.12 ** 4 - 1e-6;
}

function chart(hours: number[]) {
  const max = Math.max(...hours);
  const box = $('#chart');
  $('#axis').hidden = box.hidden = !(max > 0);
  if (box.hidden) return;
  box.replaceChildren();
  const start = Date.now() / 1000 - hours.length * 3600;
  hours.forEach((v, i) => {
    const bar = element(box, 'span', '');
    bar.title = `${clock(start + i * 3600)} to ${clock(start + (i + 1) * 3600)}, ${dollars(v)}`;
    element(bar, 'i', '').style.height = (v > 0 ? Math.max(1, (42 * v) / max) : 0) + 'px';
  });
  const peak = hours.indexOf(max);
  box.setAttribute('aria-label', `Hourly spend, highest ${dollars(max)} from ${clock(start + peak * 3600)}`);
}

function plans(limits: PlanLimits[], antigravity: string | null, burn?: Burn) {
  const box = $('#limits');
  box.replaceChildren();
  box.hidden = !limits.length && !antigravity && !burn?.hot;
  if (burn?.hot) {
    const row = element(box, 'div', 'burn');
    element(row, 'span', '', 'High burn rate');
    element(row, 'b', '', hourly(burn));
  }
  if (limits.length || antigravity) element(box, 'div', 'caption', 'Limits');
  for (const plan of limits) {
    const row = element(box, 'div', 'plan');
    element(row, 'span', '', plan.provider === 'claude' ? 'Claude' : planNames[plan.provider]);
    const windows = element(row, 'div', 'windows');
    for (const w of plan.windows) {
      const cell = element(windows, 'div', 'window ' + w.level);
      element(element(cell, 'span', 'track'), 'i', '').style.width = Math.min(100, w.used) + '%';
      const label = w.label === 'Monthly budget' ? 'Budget' : w.label;
      element(cell, 'small', '', `${label} ${usedPercent(w)}`);
      cell.title = windowNote(w, plan.credits);
      if (w.level !== 'ok' || w.budget) element(cell, 'small', 'why', cell.title);
    }
    const age = readingAge(plan);
    if (age) element(windows, 'small', 'age', age);
  }
  // Antigravity needs permission first, and has to be running.
  if (antigravity) {
    const ask = antigravity === 'ask';
    const row = element(box, ask ? 'button' : 'div', 'plan off');
    const name = element(row, 'span', '', 'Antigravity');
    if (ask) {
      element(name, 'small', 'turn-on', 'Turn on');
      row.setAttribute('aria-label', 'Turn on Antigravity limits');
      row.onclick = () => { $('#ask').hidden = !$('#ask').hidden; };
    }
    const windows = element(row, 'div', 'windows');
    for (const label of ['5-hour', 'Weekly']) {
      const cell = element(windows, 'div', 'window');
      element(cell, 'span', 'track');
      element(cell, 'small', '', label);
    }
    if (!ask) element(windows, 'small', 'age', antigravity);
  }
}

const count = (n: number) => n + (n === 1 ? ' chat' : ' chats');

function details(index: number) {
  if (!data) return;
  selected = index;
  go('details');
  const group = data.groups[index];
  $('.panel-title').textContent = group?.name ?? 'All chats';
  $('#panel-total').textContent = group?.amount ?? data.amount;
  const list = $('#sessions');
  const scroll = list.scrollTop;
  list.replaceChildren();
  const rows = data.groups.flatMap((g, i) => (index < 0 || index === i ? g.rows.map((row) => ({ ...row, group: g, app: i })) : []));
  rows.sort((a, b) => (b.cost ?? -1) - (a.cost ?? -1) || a.title.localeCompare(b.title));
  for (const row of rows) {
    const el = element(list, row.opens ? 'button' : 'div', 'line session' + (row.opens ? ' opens' : ''));
    const icon = $(`.app[data-id="${row.app}"] .icon`).cloneNode(true) as HTMLElement;
    icon.setAttribute('role', 'img');
    icon.setAttribute('aria-label', row.group.name);
    el.append(icon);
    element(el, 'span', 'title', row.title).title = row.title;
    element(el, 'span', 'tail', row.amount);
    if (row.opens) el.onclick = () => void invoke('open_chat', { provider: row.group.provider, id: row.id, route: row.route });
  }
  const unknown = rows.some((r) => r.amount === '—' || r.amount.startsWith('≥'));
  if (!rows.length || unknown) {
    element(list, 'p', '', rows.length ? 'Some usage has no price. Totals include known costs only.' : 'No usage in the last 24 hours.');
  }
  list.scrollTop = scroll;
}

function render(snapshot: Snapshot) {
  data = snapshot;
  $('.amount').textContent = data.amount;
  $('#count').textContent = count(data.groups.reduce((n, g) => n + g.rows.length, 0)) + ' ›';
  data.groups.forEach((g, i) => {
    const row = $(`.app[data-id="${i}"]`);
    row.querySelector('.price')!.textContent = g.amount;
    row.hidden = g.amount === '$0.00';
  });
  $('#apps').hidden = data.groups.every((g) => g.amount === '$0.00');
  chart(data.hours);
  const limits = data.limits ?? [];
  const used = data.groups.some((g) => g.provider === 'antigravity' && g.rows.length) || data.antigravityLimits;
  const known = limits.some((l) => l.provider === 'antigravity' && l.windows.some((w) => !w.budget));
  plans(limits, !used || known ? null : data.antigravityLimits ? 'Open the app to update' : 'ask', data.burn);
  if (known || data.antigravityLimits) $('#ask').hidden = true;
  if (page === 'details') details(selected);
}

// Fit the popover to its page. Long chat lists scroll.
const fit = () => {
  const visible = $('#' + page);
  const style = getComputedStyle($('main'));
  const padding = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
  const height = page === 'details'
    ? $('.top').offsetHeight + $('#sessions').scrollHeight + 8
    : visible.getBoundingClientRect().height;
  if (height > 0) void invoke('tray_height', { height: Math.ceil(height + padding) });
};
const resize = new ResizeObserver(fit);
for (const id of ['overview', 'setup', 'settings']) resize.observe($('#' + id));
new MutationObserver(fit).observe($('#sessions'), { childList: true });

let pending = false;
async function refresh() {
  if (pending) return;
  pending = true;
  const revision = settingsRevision;
  try {
    const snapshot = await invoke<Snapshot>('tray_snapshot');
    if (settingsRevision === revision) settings(snapshot.hidden, snapshot.zoom);
    render(snapshot);
  } catch {
    $('#count').textContent = 'Refresh failed · Retry';
    data = undefined;
  } finally {
    pending = false;
  }
}

button('.hero').onclick = () => (data ? details(-1) : refresh());
document.querySelectorAll<HTMLButtonElement>('.app').forEach((el) => (el.onclick = () => details(Number(el.dataset.id))));
document.querySelectorAll<HTMLButtonElement>('.back').forEach((el) => (el.onclick = () => go('overview')));

// ---- Setup and settings

let trusted = true;
let requested = false;
async function refreshAccess() {
  const status = await invoke<[boolean, boolean, boolean]>('access_status');
  if (!status) return;
  const [allowed, hidden, visible] = status;
  trusted = allowed;
  $('#focus-chip').hidden = !allowed || hidden || !visible;
  if (!allowed && !hidden) go('setup');
  else if (page === 'setup') go('overview');
}
button('#focus-chip').onclick = () => action('focus_chip');
button('#show').onclick = () => {
  if (!trusted && $('#show').getAttribute('aria-checked') === 'false') go('setup');
  else void hud('toggle_hud_visible');
};
button('#enable').onclick = () => {
  void action(requested ? 'retry_setup' : 'setup');
  requested = true;
  button('#enable').textContent = 'Open Accessibility settings…';
};
button('#skip').onclick = () => {
  void action('menu_only');
  go('overview');
  $('#show').setAttribute('aria-checked', 'false');
};

const checked = (id: string, on: boolean) => $(id).setAttribute('aria-checked', String(on));
async function showSettings() {
  go('settings');
  const prefs = await invoke<Preferences>('tray_preferences');
  if (!prefs) return;
  checked('#remember', prefs.rememberPosition);
  checked('#fit', prefs.fitTitles);
  checked('#antigravity', prefs.antigravityLimits);
  theme(prefs.theme);
  $('#version').textContent = prefs.version;
  const box = $('#budgets');
  box.replaceChildren();
  for (const [provider, name] of Object.entries(planNames)) {
    const row = element(box, 'label', 'line', name);
    const field = element(row, 'span', 'money', '$');
    const input = element(field, 'input', '') as HTMLInputElement;
    input.inputMode = 'decimal';
    input.placeholder = 'None';
    input.setAttribute('aria-label', name + ' monthly budget in dollars');
    const saved = prefs.budgets[provider as Provider];
    input.value = saved ? String(saved) : '';
    input.onchange = () => {
      const amount = Number(input.value.replace(/[$,\s]/g, ''));
      const valid = Number.isFinite(amount) && amount >= 0;
      input.setAttribute('aria-invalid', String(!valid));
      if (valid) void invoke('set_budget', { provider, amount });
    };
    input.onkeydown = (e) => { if (e.key === 'Enter') input.blur(); };
  }
}
function theme(value: string) {
  document.querySelectorAll<HTMLElement>('#theme button').forEach((el) => el.setAttribute('aria-pressed', String(el.dataset.theme === value)));
}
button('#allow').onclick = () => {
  $('#ask').hidden = true;
  void hud('toggle_antigravity_limits');
};
button('#decline').onclick = () => { $('#ask').hidden = true; };
button('#open-settings').onclick = () => void showSettings();
document.querySelectorAll<HTMLButtonElement>('#theme button').forEach((el) => (el.onclick = () => {
  theme(el.dataset.theme!);
  void hud('theme_' + el.dataset.theme);
}));
for (const [id, cmd] of [['#remember', 'toggle_remember_position'], ['#fit', 'toggle_fit'], ['#antigravity', 'toggle_antigravity_limits']]) {
  button(id).onclick = () => {
    checked(id, $(id).getAttribute('aria-checked') !== 'true');
    void hud(cmd);
  };
}
button('#reset').onclick = () => hud('reset_position');
button('#minus').onclick = () => hud('zoom_step', -1);
button('#plus').onclick = () => hud('zoom_step', 1);
button('#scale').onclick = () => hud('zoom_reset');
button('#access').onclick = () => action('open_accessibility');
button('#quit').onclick = () => action('quit');

type Update = { available: string | null; checking: boolean; checked: boolean; failed: boolean; installing?: boolean; error?: string };
function showUpdate(s: Update) {
  const label = s.installing ? 'Verifying update…'
    : s.error ? s.error + ' · Retry'
    : s.available ? 'Update & restart · ' + s.available
    : s.checking ? 'Checking for updates…' : s.failed ? 'Check failed · Retry'
    : s.checked ? 'Up to date · Check again' : 'Check for updates';
  $('#update-label').textContent = $('#install').textContent = label;
  // An available update deserves a place on the first page.
  $('#install').hidden = !s.available;
  for (const id of ['#update', '#install']) {
    button(id).disabled = s.checking || !!s.installing;
    button(id).dataset.version = s.available || '';
    button(id).onclick = () => (s.available ? invoke('install_update', { version: s.available }) : invoke('update_action'));
  }
}
listen<Update>('update-status', ({ payload }) => showUpdate(payload))
  .then(() => invoke<Update>('update_status')).then(showUpdate);

document.addEventListener('keydown', (e) => {
  if (e.key === 'Tab') document.body.classList.add('keyboard');
  if (e.key === 'Escape') {
    e.preventDefault();
    if (page === 'details' || page === 'settings') go('overview');
    else void action('dismiss');
  } else if (e.metaKey && e.key.toLowerCase() === 'q') {
    e.preventDefault();
    void action('quit');
  }
});
document.addEventListener('pointerdown', () => document.body.classList.remove('keyboard'));
listen<[boolean, number]>('tray-settings', ({ payload }) => {
  settingsRevision++;
  settings(...payload);
});
// The menu bar number changed. Keep an open popover in step with it.
listen('tray-data', () => { if (open) void refresh(); });
listen('tray-closed', () => { open = false; });
listen('tray-show-settings', () => void showSettings());
listen('tray-open', () => {
  open = true;
  document.body.classList.remove('keyboard');
  $('#ask').hidden = true;
  go('overview');
  void refreshAccess();
  void refresh();
}).then(async () => {
  await refreshAccess();
  await action('welcome');
  await refresh();
});
