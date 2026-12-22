import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { Burn, hourly, planNames, PlanLimits, readingAge, usedPercent, windowNote } from './limits';
import './tray.css';

type Row = { title: string; amount: string; cost: number | null };
type Group = { name: string; amount: string; rows: Row[] };
type Snapshot = { amount: string; groups: Group[]; hours: number[]; limits?: PlanLimits[]; burn?: Burn; hidden: boolean; zoom: number };

const $ = (selector: string) => document.querySelector<HTMLElement>(selector)!;
const button = (selector: string) => document.querySelector<HTMLButtonElement>(selector)!;
const action = (action: string) => invoke('tray_action', { action });
const hud = (cmd: string, value?: number) => invoke('hud_command', { cmd, value });
let data: Snapshot | undefined;
let selected: number | null = null;
let settingsRevision = 0;

function settings(hidden: boolean, zoom: number) {
  $('#show').setAttribute('aria-checked', String(!hidden));
  $('#scale').textContent = Math.round(100 * zoom) + '%';
  button('#minus').disabled = zoom <= 1.12 ** -2 + 1e-6;
  button('#plus').disabled = zoom >= 1.12 ** 4 - 1e-6;
}

const ago = (hours: number) => (hours < 1 ? 'in the last hour' : hours === 1 ? '1 hour ago' : hours + ' hours ago');

function plans(limits: PlanLimits[], burn?: Burn) {
  const box = $('#limits');
  box.replaceChildren();
  $('#limits-divider').hidden = box.hidden = !limits.length && !burn?.hot;
  const add = (parent: HTMLElement, tag: string, cls: string, text = '') => {
    const el = document.createElement(tag);
    el.className = cls;
    el.textContent = text;
    parent.append(el);
    return el;
  };
  if (burn?.hot) {
    const row = add(box, 'div', 'plan warning');
    add(row, 'span', 'plan-name', 'High burn rate');
    add(row, 'b', '', hourly(burn));
  }
  for (const plan of limits) {
    const head = add(box, 'div', 'plan');
    add(head, 'span', 'plan-name', planNames[plan.provider] + ' limits');
    add(head, 'small', '', readingAge(plan));
    for (const w of plan.windows) {
      const row = add(box, 'div', 'window ' + w.level);
      add(row, 'span', '', w.label);
      add(add(row, 'span', 'track'), 'i', '').style.width = w.used + '%';
      add(row, 'b', '', usedPercent(w));
      row.title = windowNote(w, plan.credits);
      if (w.level !== 'ok') add(row, 'small', '', row.title);
    }
  }
}

function plot(hours: number[]) {
  const max = Math.max(...hours);
  const graph = $('.graph');
  graph.style.display = max > 0 && $('.amount').scrollWidth < 174 ? '' : 'none';
  if (!max) return;
  const y = (v: number) => 43 - (37 * v) / max;
  const points = hours.map((v, i) => [2 + (101 * i) / Math.max(hours.length - 1, 1), y(v)]);
  if (points.length === 1) points.push([103, points[0][1]]);
  let path = 'M' + points[0].join(' ');
  for (let i = 1; i < points.length; i++) {
    const [x0, y0] = points[i - 1],
      [x, y1] = points[i],
      mid = (x + x0) / 2;
    path += ' C' + mid + ' ' + y0 + ' ' + mid + ' ' + y1 + ' ' + x + ' ' + y1;
  }
  $('#curve').setAttribute('d', path);
  $('#area').setAttribute('d', path + 'V48H2Z');
  document
    .querySelectorAll('.graph circle')
    .forEach((el) => el.setAttribute('cy', String(points.at(-1)![1])));
  $('#chart-title').textContent =
    'Hourly spend, last 24 hours · Peak $' + max.toFixed(2) + ' ' + ago(hours.length - 1 - hours.indexOf(max));
}

function details(index: number) {
  if (!data) return;
  selected = index;
  const group = data.groups[index];
  $('#overview').hidden = true;
  $('#details').hidden = false;
  $('.panel-title').textContent =
    (group?.name ?? 'All sessions') + ' · ' + (group?.amount ?? data.amount);
  const list = $('#sessions');
  list.replaceChildren();
  const rows = data.groups.flatMap((g, i) =>
    index < 0 || index === i ? g.rows.map((row) => ({ ...row, provider: i })) : [],
  );
  rows.sort((a, b) => (b.cost ?? -1) - (a.cost ?? -1) || a.title.localeCompare(b.title));
  for (const row of rows) {
    const el = document.createElement('div');
    el.className = 'session';
    const icon = $('.app[data-id="' + row.provider + '"] .icon').cloneNode(true) as HTMLElement;
    icon.title = data.groups[row.provider].name;
    icon.setAttribute('aria-label', icon.title);
    const title = document.createElement('span');
    title.textContent = title.title = row.title;
    const price = document.createElement('span');
    price.textContent = row.amount;
    el.append(icon, title, price);
    list.append(el);
  }
  const info = document.createElement('div');
  info.className = 'note';
  info.textContent =
    rows.length === 0
      ? 'No usage in the last 24 hours.'
      : rows.some((r) => r.amount === '—' || r.amount.startsWith('≥'))
        ? 'Some usage has no price. Totals include known costs only.'
        : 'Last 24 hours · ' + count(rows.length);
  list.append(info);
  list.scrollTop = 0;
}
const count = (n: number) => n + (n === 1 ? ' session' : ' sessions');
function overview() {
  selected = null;
  $('#details').hidden = true;
  $('#overview').hidden = !$('#setup').hidden;
}
function render(snapshot: Snapshot) {
  data = snapshot;
  $('.amount').textContent = data.amount;
  $('#count').textContent = count(data.groups.reduce((n, g) => n + g.rows.length, 0));
  data.groups.forEach((g, i) => {
    const row = $('.app[data-id="' + i + '"]');
    row.querySelector('.price')!.textContent = g.amount;
    row.hidden = g.amount === '$0.00';
  });
  $('#app-divider').hidden = data.groups.every((g) => g.amount === '$0.00');
  plot(data.hours);
  plans(data.limits ?? [], data.burn);
  if (selected !== null) details(selected);
}

// Fit the popover to the visible rows. Session lists scroll at that same height.
const resize = new ResizeObserver((entries) => {
  const entry = entries.find(e => e.contentRect.height > 0);
  if (!entry) return;
  const style = getComputedStyle($('main'));
  const height = Math.ceil(entry.contentRect.height + parseFloat(style.paddingTop) + parseFloat(style.paddingBottom));
  void invoke('tray_height', { height });
});
resize.observe($('#overview'));
resize.observe($('#setup'));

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
document
  .querySelectorAll<HTMLButtonElement>('.app')
  .forEach((el) => (el.onclick = () => details(Number(el.dataset.id))));
button('#back').onclick = overview;
let trusted = true;
let requested = false;
function setup(visible: boolean) {
  $('#setup').hidden = !visible;
  overview();
}
async function refreshAccess() {
  const status = await invoke<[boolean, boolean, boolean]>('access_status');
  if (!status) return;
  const [allowed, hidden, visible] = status;
  trusted = allowed;
  $('#focus-chip').hidden = !allowed || hidden || !visible;
  if (allowed || hidden) {
    setup(false);
    if (allowed) $('#access').setAttribute('aria-label', 'Accessibility allowed · Open settings');
  } else if (!allowed && !hidden) setup(true);
}
button('#focus-chip').onclick = () => action('focus_chip');
button('#show').onclick = () => {
  if (!trusted && $('#show').getAttribute('aria-checked') === 'false') setup(true);
  else void hud('toggle_hud_visible');
};
button('#enable').onclick = () => {
  void action(requested ? 'retry_setup' : 'setup');
  requested = true;
  button('#enable').textContent = 'Open Accessibility Settings…';
};
button('#skip').onclick = () => {
  void action('menu_only');
  setup(false);
  $('#show').setAttribute('aria-checked', 'false');
};

button('#minus').onclick = () => hud('zoom_step', -1);
button('#plus').onclick = () => hud('zoom_step', 1);
button('#scale').onclick = () => hud('zoom_reset');
type Update = { available: string | null; checking: boolean; checked: boolean; failed: boolean; installing?: boolean; error?: string };
function showUpdate(s: Update) {
  const el = button('#update');
  el.disabled = s.checking || !!s.installing;
  el.dataset.version = s.available || '';
  el.classList.toggle('available', !!s.available);
  $('#update-label').textContent = s.installing ? 'Verifying update…'
    : s.error ? s.error + ' · Retry'
    : s.available ? 'Update & restart · ' + s.available
    : s.checking ? 'Checking for updates…' : s.failed ? 'Check failed · Retry'
    : s.checked ? 'Up to date · Check again' : 'Check for updates';
  $('#update .tail').textContent = '';
}
button('#update').onclick = () => {
  const version = button('#update').dataset.version;
  if (version) void invoke('install_update', { version });
  else void invoke('update_action');
};
listen<Update>('update-status', ({ payload }) => showUpdate(payload))
  .then(() => invoke<Update>('update_status')).then(showUpdate);
button('#access').onclick = () => action('open_accessibility');
button('#quit').onclick = () => action('quit');
document.addEventListener('keydown', (e) => {
  if (e.key === 'Tab') document.body.classList.add('keyboard');
  if (e.key === 'Escape') {
    e.preventDefault();
    if (selected !== null) overview();
    else action('dismiss');
  } else if (e.metaKey && e.key.toLowerCase() === 'q') {
    e.preventDefault();
    action('quit');
  }
});
listen<[boolean, number]>('tray-settings', ({ payload }) => {
  settingsRevision++;
  settings(...payload);
});
document.addEventListener('pointerdown', () => document.body.classList.remove('keyboard'));
listen('tray-open', () => {
  document.body.classList.remove('keyboard');
  overview();
  void refreshAccess();
  void refresh();
}).then(async () => {
  await refreshAccess();
  await action('welcome');
  await refresh();
});
