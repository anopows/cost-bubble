import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { clock, dollars } from './format';
import { appNames, amountLeft, Burn, estimateNote, hourly, isBudget, LimitWindow, planLabel, planNames, PlanLimits, readingAge, refillNote, tightest, windowNote, windowSize } from './limits';
import { ChatgptSession } from './chatgpt';
import './tray.css';

type Provider = keyof typeof planNames;
type BillingMode = 'estimatedUsd' | 'quota' | 'free';
type ProviderInfo = {
  id: string;
  displayName: string;
  discoveredName?: string | null;
  baseUrl?: string | null;
  source: string;
  billingMode: BillingMode;
  sameAs?: string | null;
  parentProvider?: string | null;
};
type ProviderOverride = {
  displayName?: string | null;
  billingMode?: BillingMode | null;
  sameAs?: string | null;
};
type Row = { title: string; amount: string; cost: number | null; id: string; route: string | null; opens: boolean };
type Group = { name: string; provider: Provider; amount: string; rows: Row[] };
type Snapshot = {
  chatgptAvailable?: boolean;
  period?: string;
  caption?: string;
  axis?: [string, string, string];
  barLabels?: string[];
  amount: string; groups: Group[]; hours: number[]; limits?: PlanLimits[]; inactiveLimits?: string[]; burn?: Burn; antigravityLimits?: boolean; installedApps?: string[]; hidden: boolean; zoom: number;
};
type Preferences = {
  theme: string;
  fitTitles: boolean;
  rememberPosition: boolean;
  antigravityLimits: boolean;
  copilotLimits: boolean;
  budgets: Record<string, number>;
  providers?: ProviderInfo[];
  providerOverrides?: Record<string, ProviderOverride>;
  installedApps?: string[];
  version: string;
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
let currentPeriod = 'today';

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

let currentAxis: [string, string, string] = ['03:00', '', 'Now'];

function restoreAxis() {
  const axis = $('#axis');
  axis.classList.remove('hovering');
  const spans = axis.querySelectorAll('span');
  spans.forEach((span, i) => {
    span.textContent = currentAxis[i] ?? '';
    span.hidden = false;
  });
}

function chart(hours: number[], labels?: string[]) {
  const max = Math.max(...hours);
  const box = $('#chart');
  $('#axis').hidden = box.hidden = !(max > 0);
  if (box.hidden) return;
  box.replaceChildren();
  const start = Date.now() / 1000 - hours.length * 3600;
  hours.forEach((v, i) => {
    const bar = element(box, 'span', '');
    const periodLabel = labels?.[i]
      ? labels[i]
      : `${clock(start + i * 3600)} to ${clock(start + (i + 1) * 3600)}`;
    const costLabel = dollars(v);
    bar.title = `${periodLabel}, ${costLabel}`;
    bar.onmouseenter = () => {
      const axis = $('#axis');
      axis.classList.add('hovering');
      const spans = axis.querySelectorAll('span');
      if (spans[0]) { spans[0].textContent = periodLabel; spans[0].hidden = false; }
      if (spans[1]) { spans[1].textContent = ''; spans[1].hidden = true; }
      if (spans[2]) { spans[2].textContent = costLabel; spans[2].hidden = false; }
    };
    element(bar, 'i', '').style.height = (v > 0 ? Math.max(1, (42 * v) / max) : 0) + 'px';
  });
  box.onmouseleave = restoreAxis;
  const peak = hours.indexOf(max);
  box.setAttribute(
    'aria-label',
    labels?.[peak]
      ? `Spend, highest ${dollars(max)} on ${labels[peak]}`
      : `Hourly spend, highest ${dollars(max)} from ${clock(start + peak * 3600)}`,
  );
}

const openPlans = new Set<string>();
const learns = ['codex', 'claude', 'antigravity'];

function planIcon(parent: HTMLElement, provider: string, budget: boolean) {
  const app = ['codex', 'claude', 'antigravity', 't3code'].indexOf(provider);
  if (app >= 0) return parent.append($(`.app[data-id="${app}"] .icon`).cloneNode(true));
  element(parent, 'span', 'icon').innerHTML = budget
    ? '<svg class="plain" viewBox="0 0 20 20"><path d="M4.5 5h11A2.5 2.5 0 0 1 18 7.5v6a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 2 13.5v-6A2.5 2.5 0 0 1 4.5 5zM7 5V4a1.5 1.5 0 0 1 1.5-1.5h3A1.5 1.5 0 0 1 13 4v1M2 10h16"/></svg>'
    : '<svg class="plain" viewBox="0 0 20 20"><path d="M3.5 14.5a7.5 7.5 0 1 1 13 0M10 11.5l3-3.5"/></svg>';
}

function bar(parent: HTMLElement, w: LimitWindow) {
  element(element(parent, 'span', 'track'), 'i', '').style.width = (w.used >= 100 ? 0 : Math.max(2, 100 - w.used)) + '%';
}
const tone = (w: LimitWindow) => (w.used >= 100 ? 'spent' : w.level === 'ok' ? '' : 'low');

const longest = (windows: LimitWindow[]) => windows.reduce((a, b) => ((b.seconds ?? 0) >= (a.seconds ?? 0) ? b : a));

/** The window to show for a plan: one that needs attention, or the longest. */
function headline(windows: LimitWindow[], plan: PlanLimits) {
  const urgent = tightest({ ...plan, windows });
  if (urgent && urgent.level !== 'ok') return urgent;
  return longest(windows);
}

function planRow(box: HTMLElement, plan: PlanLimits, all: LimitWindow[], inactive: boolean, name: string) {
  // Antigravity has a second pool for Claude and GPT that few people use, and
  // paid extra usage only matters after the plan itself.
  const pooled = plan.provider === 'antigravity' && all.some((w) => w.group && w.group !== '3p');
  const second = all.filter((w) => (pooled && w.group === '3p') || w.label === 'Extra usage');
  const windows = second.length < all.length ? all.filter((w) => !second.includes(w)) : all;
  const main = headline(windows, plan);
  const key = name;
  const open = openPlans.has(key);
  const item = element(box, 'div', `plan${inactive ? ' inactive' : ''}${open ? ' open' : ''}`);
  const row = element(item, 'button', 'left ' + tone(main));
  row.setAttribute('aria-expanded', String(open));
  planIcon(row, plan.provider, isBudget(main));
  element(row, 'span', 'name', name);
  bar(row, main);
  element(row, 'b', '', amountLeft(main));
  const learning = !main.budget && !main.estimate && main.level === 'ok' && learns.includes(plan.provider);
  element(row, 'small', '', learning ? 'Dollar value after more use' : refillNote(main, longest(windows)) || windowNote(main, plan.credits));
  row.onclick = () => {
    if (open) openPlans.delete(key); else openPlans.add(key);
    if (data) limitsOf(data);
    [...document.querySelectorAll<HTMLElement>('.left')].find((el) => el.querySelector('.name')?.textContent === name)?.focus();
  };
  if (!open) return;
  const more = element(item, 'div', 'more');
  const show = (w: LimitWindow) => {
    const line = element(more, 'div', 'window ' + tone(w));
    element(line, 'span', '', isBudget(w) ? 'This month' : w.label.replace(/ \(.*\)$/, ''));
    bar(line, w);
    element(line, 'b', '', amountLeft(w));
    element(line, 'small', '', windowSize(w));
  };
  windows.forEach(show);
  const others = second.filter((w) => !windows.includes(w));
  if (others.some((w) => w.group === '3p')) element(more, 'p', 'pool', 'Claude and GPT models');
  others.forEach(show);
  const notes = [isBudget(main) ? 'Counts this computer only.' : estimateNote(main), readingAge(plan) && readingAge(plan) + '.'];
  if (notes.some(Boolean)) element(more, 'p', '', notes.filter(Boolean).join(' '));
}

function plans(limits: PlanLimits[], antigravity: string | null, burn?: Burn, inactiveLimits?: string[]) {
  const box = $('#limits');
  box.replaceChildren();
  box.hidden = !limits.length && !antigravity && !burn?.hot;
  if (burn?.hot) {
    const row = element(box, 'div', 'burn');
    element(row, 'span', '', 'High burn rate');
    element(row, 'b', '', hourly(burn));
  }
  if (limits.length || antigravity) element(box, 'div', 'caption', 'Left to spend');
  const inactive = new Set(inactiveLimits ?? []);
  // Budgets are exact and usually the reason to look, so they come first.
  for (const plan of limits) {
    const windows = plan.windows.filter(isBudget);
    const both = windows.length < plan.windows.length;
    if (windows.length) planRow(box, plan, windows, inactive.has(plan.provider), planLabel(plan, windows[0]) + (both ? ' budget' : ''));
  }
  for (const plan of limits) {
    const windows = plan.windows.filter((w) => !isBudget(w));
    if (windows.length) planRow(box, plan, windows, inactive.has(plan.provider), planLabel(plan));
  }
  // Antigravity needs permission first, and has to be running.
  if (antigravity) {
    const ask = antigravity === 'ask';
    const row = element(element(box, 'div', 'plan'), ask ? 'button' : 'div', 'left off');
    planIcon(row, 'antigravity', false);
    element(row, 'span', 'name', planNames.antigravity);
    element(row, 'span', 'track');
    element(row, 'b', '', ask ? 'Turn on' : '');
    if (ask) {
      row.setAttribute('aria-label', 'Turn on Gemini limits');
      row.onclick = () => { $('#ask').hidden = !$('#ask').hidden; };
    } else element(row, 'small', '', antigravity);
  }
}

const chatgpt = new ChatgptSession($('#chatgpt'), () => {
  if (data) limitsOf(data);
  else chatgpt.render(true);
});

function limitsOf(data: Snapshot) {
  chatgpt.render(!!data.chatgptAvailable);
  // During measurement show the live allowance once. Keep local budgets and costs.
  const limits = (data.limits ?? []).map((plan) =>
    chatgpt.hasSample && plan.provider === 'codex'
      ? { ...plan, windows: plan.windows.filter(isBudget) }
      : plan).filter((plan) => plan.windows.length);
  const agInstalled = (data.installedApps ?? []).includes('antigravity');
  const used = agInstalled && (data.groups.some((g) => g.provider === 'antigravity' && g.rows.length) || data.antigravityLimits);
  const known = limits.some((l) => l.provider === 'antigravity' && l.windows.some((w) => !w.budget));
  plans(limits, !used || known ? null : data.antigravityLimits ? 'Open the app to update' : 'ask', data.burn, data.inactiveLimits);
  if (!agInstalled || known || data.antigravityLimits) $('#ask').hidden = true;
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
    const caption = (data.caption ?? 'Last 24 hours').toLowerCase();
    const emptyMsg = data.period === 'all'
      ? 'No recorded usage.'
      : caption === 'last 24 hours'
        ? 'No usage in the last 24 hours.'
        : `No usage (${caption}).`;
    element(list, 'p', '', rows.length ? 'Some usage has no price. Totals include known costs only.' : emptyMsg);
  }
  list.scrollTop = scroll;
}

function render(snapshot: Snapshot) {
  data = snapshot;
  $('#overview .caption').textContent = data.caption ?? 'Last 24 hours';
  const axisLabels = data.axis ?? ['24 h ago', '12 h', 'Now'];
  currentAxis = [axisLabels[0] ?? '', axisLabels[1] ?? '', axisLabels[2] ?? ''];
  restoreAxis();
  $('.amount').textContent = data.amount;
  $('#count').textContent = count(data.groups.reduce((n, g) => n + g.rows.length, 0)) + ' ›';
  data.groups.forEach((g, i) => {
    const row = $(`.app[data-id="${i}"]`);
    row.querySelector('.price')!.textContent = g.amount;
    row.hidden = g.amount === '$0.00';
  });
  $('#apps').hidden = data.groups.every((g) => g.amount === '$0.00');
  chart(data.hours, data.barLabels);
  limitsOf(data);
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
let refreshSeq = 0;
async function refresh(force = false) {
  if (pending && !force) return;
  pending = true;
  const seq = ++refreshSeq;
  const revision = settingsRevision;
  const period = currentPeriod;
  try {
    const snapshot = await invoke<Snapshot>('tray_snapshot', { period });
    if (seq !== refreshSeq) return;
    if (settingsRevision === revision) settings(snapshot.hidden, snapshot.zoom);
    render(snapshot);
  } catch {
    if (seq !== refreshSeq) return;
    $('#count').textContent = 'Refresh failed · Retry';
    data = undefined;
  } finally {
    if (seq === refreshSeq) pending = false;
  }
}

document.querySelectorAll<HTMLButtonElement>('#period button').forEach((el) => (el.onclick = () => {
  const next = el.dataset.period!;
  if (next === currentPeriod && data) return;
  currentPeriod = next;
  document.querySelectorAll<HTMLElement>('#period button').forEach((btn) =>
    btn.setAttribute('aria-pressed', String(btn.dataset.period === next)),
  );
  void refresh(true);
}));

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
const appBudgetNames: [string, string][] = [
  ['codex', appNames.codex],
  ['claude', appNames.claude],
  ['antigravity', appNames.antigravity],
  ['t3code', planNames.t3code],
];
let refreshBillingSection: (() => void) | null = null;

async function showSettings() {
  go('settings');
  const prefs = await invoke<Preferences>('tray_preferences');
  if (!prefs) return;
  checked('#remember', prefs.rememberPosition);
  checked('#fit', prefs.fitTitles);
  checked('#antigravity', prefs.antigravityLimits);
  checked('#copilot-limits', prefs.copilotLimits);
  theme(prefs.theme);
  $('#version').textContent = prefs.version;
  const budgets: Record<string, number> = { ...prefs.budgets };
  const providers = prefs.providers ?? [];
  const overrides: Record<string, ProviderOverride> = { ...(prefs.providerOverrides ?? {}) };
  const installed = new Set(prefs.installedApps ?? []);
  const showAgLimit = installed.has('antigravity') || prefs.antigravityLimits;
  const showCopilotLimit = installed.has('copilot') || prefs.copilotLimits;
  $('#antigravity-setting').hidden = !showAgLimit;
  $('#copilot-setting').hidden = !showCopilotLimit;
  $('#limits-section').hidden = !showAgLimit && !showCopilotLimit;
  const openGroups = new Set<string>();

  const effectiveBilling = (p: ProviderInfo): BillingMode => overrides[p.id]?.billingMode ?? p.billingMode;
  // Models with a prefix belong to their gateway until they are billed apart.
  const apart = (p: ProviderInfo) => p.source !== 'model_prefix' || !!(overrides[p.id]?.billingMode || overrides[p.id]?.sameAs);
  const linkOf = (p: ProviderInfo): string | null => {
    const target = p.id in overrides ? overrides[p.id].sameAs : p.sameAs;
    return target && target !== p.id && providers.some((o) => o.id === target && apart(o)) ? target : null;
  };
  const effectiveName = (p: ProviderInfo): string => overrides[p.id]?.displayName?.trim() || p.discoveredName || p.id;
  const isSplitOut = (p: ProviderInfo, parentId: string | null) => {
    if (!apart(p)) return false;
    const link = linkOf(p);
    return !link || link !== parentId;
  };

  const billingOptions: [BillingMode, string][] = [
    ['estimatedUsd', 'USD est.'],
    ['quota', 'Quota'],
    ['free', 'Free'],
  ];

  const addBudgetRow = (
    parent: HTMLElement,
    provider: string,
    labelText: string,
    ariaName: string,
    rowClass = 'line budget-row',
  ) => {
    const row = element(parent, 'label', rowClass, labelText);
    const field = element(row, 'span', 'money', '$');
    const input = element(field, 'input', '') as HTMLInputElement;
    input.inputMode = 'decimal';
    input.placeholder = 'None';
    input.setAttribute('aria-label', ariaName + ' monthly budget in dollars');
    const saved = budgets[provider];
    input.value = saved ? String(saved) : '';
    input.onchange = () => {
      const amount = Number(input.value.replace(/[$,\s]/g, ''));
      const valid = Number.isFinite(amount) && amount >= 0;
      input.setAttribute('aria-invalid', String(!valid));
      if (valid) {
        if (amount > 0) budgets[provider] = amount;
        else delete budgets[provider];
        void invoke('set_budget', { provider, amount });
      }
    };
    input.onkeydown = (e) => { if (e.key === 'Enter') input.blur(); };
  };

  const renderBilling = () => {
    const box = $('#billing');
    box.replaceChildren();
    const topProviders = providers.filter((p) => p.source !== 'model_prefix');
    const topIds = new Set(topProviders.map((p) => p.id));
    const prefixesByParent = new Map<string, ProviderInfo[]>();
    const orphanPrefixes: ProviderInfo[] = [];
    for (const p of providers) {
      if (p.source !== 'model_prefix') continue;
      if (p.parentProvider && topIds.has(p.parentProvider)) {
        const list = prefixesByParent.get(p.parentProvider) ?? [];
        list.push(p);
        prefixesByParent.set(p.parentProvider, list);
      } else {
        orphanPrefixes.push(p);
      }
    }

    const renderProviderControls = (
      container: HTMLElement,
      p: ProviderInfo,
      defaultLabel: string | null,
      parentId: string | null,
    ) => {
      const link = linkOf(p);
      const row = element(container, 'div', 'line provider-row');
      const nameInput = element(row, 'input', 'provider-name') as HTMLInputElement;
      nameInput.type = 'text';
      nameInput.value = overrides[p.id]?.displayName ?? '';
      nameInput.placeholder = p.discoveredName ?? p.id;
      nameInput.setAttribute('aria-label', p.id + ' display name');

      const select = element(row, 'select', 'provider-billing') as HTMLSelectElement;
      select.setAttribute('aria-label', p.id + ' billing');
      const option = (parent: HTMLElement, value: string, label: string) => {
        const opt = element(parent, 'option', '', label) as HTMLOptionElement;
        opt.value = value;
        return opt;
      };
      if (p.source === 'model_prefix') {
        const def = option(select, '', defaultLabel ?? 'Follows gateway');
        if (parentId) def.dataset.parentDefault = parentId;
      }
      for (const [value, label] of billingOptions) option(select, value, label);
      // A provider that others are linked to cannot be linked itself.
      const targets = providers.some((o) => linkOf(o) === p.id) ? [] : providers.filter((o) => o.id !== p.id && apart(o) && !linkOf(o));
      if (targets.length) {
        const group = element(select, 'optgroup', '') as HTMLOptGroupElement;
        group.label = 'Same as';
        for (const o of targets) option(group, 'same:' + o.id, effectiveName(o));
      }
      select.value = link ? 'same:' + link : apart(p) ? effectiveBilling(p) : '';

      const save = (change: ProviderOverride) => {
        const next = { ...overrides[p.id], ...change };
        overrides[p.id] = next;
        void invoke('set_provider_override', { provider: p.id, overrideCfg: next });
      };
      nameInput.onchange = () => {
        save({ displayName: nameInput.value.trim() || null });
        // Update the names in the other rows without taking the focus away.
        const updatedName = effectiveName(p);
        for (const o of box.querySelectorAll<HTMLOptionElement>('option')) {
          if (o.value === 'same:' + p.id) o.textContent = updatedName;
          if (o.dataset.parentDefault === p.id) o.textContent = 'Included in ' + updatedName;
        }
        const budgetInput = container.querySelector<HTMLInputElement>('.budget-subrow input');
        if (budgetInput) budgetInput.setAttribute('aria-label', updatedName + ' monthly budget in dollars');
      };
      nameInput.onkeydown = (e) => { if (e.key === 'Enter') nameInput.blur(); };
      select.onchange = () => {
        save(select.value.startsWith('same:')
          ? { sameAs: select.value.slice(5) }
          : { sameAs: null, billingMode: (select.value as BillingMode) || null });
        renderBilling();
        box.querySelector<HTMLSelectElement>(`select[aria-label="${CSS.escape(p.id)} billing"]`)?.focus();
      };

      if (apart(p) && !link && effectiveBilling(p) === 'estimatedUsd') {
        addBudgetRow(container, p.id, 'Monthly budget', effectiveName(p), 'line budget-subrow');
      }
    };

    const renderPrefixGroup = (
      container: HTMLElement,
      groupKey: string,
      children: ProviderInfo[],
      parent: ProviderInfo | null,
    ) => {
      const splitCount = children.filter((c) => isSplitOut(c, parent?.id ?? null)).length;
      const details = element(container, 'details', 'prefix-group') as HTMLDetailsElement;
      details.open = splitCount > 0 || openGroups.has(groupKey);
      details.ontoggle = () => {
        if (details.open) openGroups.add(groupKey);
        else openGroups.delete(groupKey);
      };
      const noun = children.length === 1 ? 'model prefix' : 'model prefixes';
      const summaryText = splitCount ? `${children.length} ${noun} · ${splitCount} split out` : `${children.length} ${noun}`;
      element(details, 'summary', '', summaryText);
      for (const child of children) {
        const item = element(details, 'div', 'prefix-item');
        const defLabel = parent ? 'Included in ' + effectiveName(parent) : 'Follows gateway';
        renderProviderControls(item, child, defLabel, parent?.id ?? null);
      }
    };

    for (const p of topProviders) {
      const card = element(box, 'div', 'provider-card');
      renderProviderControls(card, p, null, null);
      const children = prefixesByParent.get(p.id);
      if (children?.length) {
        renderPrefixGroup(card, p.id, children, p);
      }
    }

    if (orphanPrefixes.length) {
      const card = element(box, 'div', 'provider-card');
      renderPrefixGroup(card, '__orphans__', orphanPrefixes, null);
    }

    const copilotOn = $('#copilot-limits').getAttribute('aria-checked') === 'true';
    if ((copilotOn || (budgets['copilot'] ?? 0) > 0) && !topIds.has('copilot')) {
      addBudgetRow(box, 'copilot', 'GitHub Copilot', 'GitHub Copilot');
    }

    const standaloneApps = appBudgetNames.filter(([id]) => !topIds.has(id) && (installed.has(id) || (budgets[id] ?? 0) > 0));
    const activeApps = standaloneApps.filter(([id]) => (budgets[id] ?? 0) > 0);
    const unusedApps = standaloneApps.filter(([id]) => !(budgets[id] ?? 0));
    for (const [id, name] of activeApps) {
      addBudgetRow(box, id, name, name);
    }
    if (unusedApps.length) {
      const disclosure = element(box, 'details', 'apps-disclosure') as HTMLDetailsElement;
      disclosure.open = (!topProviders.length && !orphanPrefixes.length && !copilotOn && !activeApps.length)
        || openGroups.has('__apps__');
      disclosure.ontoggle = () => {
        if (disclosure.open) openGroups.add('__apps__');
        else openGroups.delete('__apps__');
      };
      element(disclosure, 'summary', '', `App budgets (${unusedApps.length})`);
      for (const [id, name] of unusedApps) {
        addBudgetRow(disclosure, id, name, name);
      }
    }
  };

  refreshBillingSection = renderBilling;
  renderBilling();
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
for (const [id, cmd] of [
  ['#remember', 'toggle_remember_position'],
  ['#fit', 'toggle_fit'],
  ['#antigravity', 'toggle_antigravity_limits'],
  ['#copilot-limits', 'toggle_copilot_limits'],
]) {
  button(id).onclick = () => {
    checked(id, $(id).getAttribute('aria-checked') !== 'true');
    void hud(cmd);
    if (id === '#copilot-limits') refreshBillingSection?.();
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
listen('tray-closed', () => { open = false; chatgpt.visible(false); });
listen('tray-show-settings', () => void showSettings());
listen('tray-open', () => {
  open = true;
  chatgpt.visible(true);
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
