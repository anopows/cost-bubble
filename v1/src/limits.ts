// Shared wording for subscription limits and burn rate.
export type Level = 'ok' | 'warning' | 'critical';

export interface LimitWindow {
  label: string;
  used: number;
  resetsAt: number | null;
  runsOutAt: number | null;
  level: Level;
  budget?: [number, number] | null;
  group?: string | null;
  /** Length of the window. */
  seconds?: number | null;
  /** What the whole window is worth at API prices, learned from recorded usage. */
  estimate?: { total: number; spent: number; points: number; periods: number } | null;
}

export interface PlanLimits {
  provider: string;
  displayName?: string | null;
  observedAt: number;
  windows: LimitWindow[];
  credits: boolean;
}

export interface Burn {
  recent: number;
  typical: number | null;
  hot: boolean;
}

// Apps own local usage and app budgets. Providers own subscription windows.
export const appNames = { codex: 'Codex', claude: 'Claude Code', antigravity: 'Antigravity', t3code: 'T3 Code' };

export const planNames = {
  codex: 'ChatGPT',
  claude: 'Claude',
  antigravity: 'Gemini',
  t3code: 'T3 Code',
  copilot: 'GitHub Copilot',
};
const rank: Record<Level, number> = { ok: 0, warning: 1, critical: 2 };

export function planLabel(plan: PlanLimits, window?: LimitWindow): string {
  const app = window && isBudget(window) ? appNames[plan.provider as keyof typeof appNames] : undefined;
  return plan.displayName || app || planNames[plan.provider as keyof typeof planNames] || plan.provider;
}

/** Percent left. Never says nothing is left before the limit is reached. */
export const percentLeft = (w: LimitWindow) => (w.used >= 100 ? 0 : Math.max(1, Math.round(100 - w.used)));

const whole = (v: number) => '$' + Math.round(v).toLocaleString('en-US');
/** Two leading digits. More would suggest a precision the estimate lacks. */
function rounded(v: number) {
  const unit = Math.max(1, 10 ** (Math.floor(Math.log10(Math.max(v, 1))) - 1));
  return whole(Math.round(v / unit) * unit);
}
export const isBudget = (w: LimitWindow) => w.label === 'Monthly budget';
/** Only an estimate for a subscription, so its texts say "about". */
const total = (w: LimitWindow) => w.budget?.[1] ?? w.estimate?.total ?? null;
const left = (w: LimitWindow) => (w.budget ? Math.max(0, w.budget[0] < w.budget[1] ? w.budget[1] - w.budget[0] : 0)
  : w.estimate ? w.estimate.total * (1 - Math.min(100, w.used) / 100) : null);

/** $188, or 62% while the dollar value is unknown. */
export function amountLeft(w: LimitWindow) {
  const v = left(w);
  if (v === null) return percentLeft(w) + '%';
  if (w.used < 100 && v < 0.5) return '<$1';
  return w.budget ? whole(v) : rounded(v);
}

const moreUrgent = (a: LimitWindow, b: LimitWindow) =>
  rank[a.level] !== rank[b.level] ? rank[a.level] - rank[b.level] : a.used - b.used;

export function modelGroup(provider: PlanLimits['provider'], model?: string | null): string | null {
  const m = (model ?? '').trim().toLowerCase();
  if (!m) return null;
  if (provider === 'antigravity') {
    if (m.includes('claude') || m.includes('gpt') || /^o[134]/.test(m)) return '3p';
    if (m.includes('gemini') || m.includes('orchestrator')) return 'gemini';
  }
  if (provider === 'claude') {
    if (m.includes('opus')) return 'opus';
    if (m.includes('sonnet')) return 'sonnet';
    if (m.includes('haiku')) return 'haiku';
  }
  return null;
}

/** The window most worth showing when there is room for one. */
export function tightest(plan: PlanLimits | null | undefined, model?: string | null): LimitWindow | null {
  if (!plan?.windows.length) return null;
  const maxOf = (ws: LimitWindow[]) =>
    ws.reduce<LimitWindow | null>((best, w) => (!best || moreUrgent(w, best) > 0 ? w : best), null);
  const target = modelGroup(plan.provider, model);
  if (target) {
    const matching = maxOf(plan.windows.filter((w) => !w.group || w.group === target));
    if (matching) return matching;
  }
  const ungrouped = maxOf(plan.windows.filter((w) => !w.group));
  const groups = new Map<string, LimitWindow>();
  for (const w of plan.windows) {
    if (!w.group) continue;
    const cur = groups.get(w.group);
    if (!cur || moreUrgent(w, cur) > 0) groups.set(w.group, w);
  }
  const vals = [...groups.values()];
  const pooled = vals.length <= 1 ? (vals[0] ?? null)
    : vals.reduce((least, w) => (moreUrgent(w, least) < 0 ? w : least));
  if (ungrouped && pooled) return moreUrgent(ungrouped, pooled) >= 0 ? ungrouped : pooled;
  return ungrouped ?? pooled;
}

/** The most urgent window across the plans behind a chat. */
export function alerting(plans: PlanLimits[], activePlan?: string | null, model?: string | null) {
  let found: { plan: PlanLimits; window: LimitWindow } | null = null;
  for (const plan of plans) {
    const planModel = !activePlan || plan.provider === activePlan ? model : null;
    const w = tightest(plan, planModel);
    if (w && w.level !== 'ok' && (!found || moreUrgent(w, found.window) > 0)) found = { plan, window: w };
  }
  return found;
}

export const hourly = (burn: Burn) => {
  const rate = burn.recent * 4;
  return '$' + (rate < 10 ? rate.toFixed(1) : Math.round(rate)) + '/h';
};

/** 14:20, or Sat 14:20 when it is not within the next day. */
export function when(ts: number, now = Date.now() / 1000) {
  const d = new Date(ts * 1000);
  const time = String(d.getHours()).padStart(2, '0') + ':' + String(d.getMinutes()).padStart(2, '0');
  return Math.abs(ts - now) < 86400 ? time
    : Math.abs(ts - now) > 7 * 86400 ? d.toLocaleDateString('en-US', { month: 'short', day: 'numeric' })
    : d.toLocaleDateString('en-US', { weekday: 'short' }) + ' ' + time;
}

const day = (ts: number, now: number) => {
  const d = new Date(ts * 1000);
  return ts - now > 6.5 * 86400 ? d.toLocaleDateString('en-US', { month: 'short', day: 'numeric' })
    : d.toLocaleDateString('en-US', { weekday: 'long' });
};

/** One line about how long the rest has to last. */
export function windowNote(w: LimitWindow, credits = false, now = Date.now() / 1000) {
  const until = w.resetsAt ? when(w.resetsAt, now) : '';
  if (w.used >= 100) {
    const state = w.budget ? 'Used up' : credits ? 'On paid credits' : 'Used up';
    return until ? `${state} until ${until}` : state;
  }
  if (w.runsOutAt && w.level !== 'ok') return `Runs out about ${when(w.runsOutAt, now)}${until ? ' · resets ' + until : ''}`;
  if (!w.resetsAt) return w.budget ? '' : 'Not used since the reset';
  const days = (w.resetsAt - now) / 86400;
  const v = left(w);
  if (v === null || days < 1) return 'Resets ' + until;
  return w.budget ? `${whole(v / days)} a day until ${day(w.resetsAt, now)}` : `About ${rounded(v / days)} a day until ${day(w.resetsAt, now)}`;
}

/** A short window refills, as far as the longer one behind it allows. */
export function refillNote(w: LimitWindow, longer: LimitWindow, now = Date.now() / 1000) {
  const [here, behind] = [left(w), left(longer)];
  if (!w.estimate || w.runsOutAt || !w.resetsAt || !w.seconds || w.seconds >= 86400 || here === null || behind === null) return '';
  const more = Math.min(w.estimate.total, behind - here);
  return more >= 1 ? `Until ${when(w.resetsAt, now)}, then about ${rounded(more)} more` : '';
}

/** The size and reset of one window. */
export function windowSize(w: LimitWindow, now = Date.now() / 1000) {
  const all = total(w);
  return [all === null ? '' : w.budget ? 'of ' + whole(all) : 'of about ' + rounded(all),
    w.resetsAt ? 'resets ' + when(w.resetsAt, now) : ''].filter(Boolean).join(' · ') || 'Not used since the reset';
}

/** Where an estimate comes from. */
export function estimateNote(w: LimitWindow) {
  const e = w.estimate;
  if (!e) return '';
  const points = Math.round(e.points);
  const spent = e.spent < 10 ? '$' + e.spent.toFixed(2) : whole(e.spent);
  return `Estimate: ${spent} at API prices on this computer used ${points}% ${e.periods > 1 ? `across ${e.periods} periods` : 'of this limit'}.`;
}

/** Readings only update while the provider runs, so say when one is old. */
export function readingAge(plan: PlanLimits, now = Date.now() / 1000) {
  const minutes = Math.floor((now - plan.observedAt) / 60);
  if (minutes < 30) return '';
  const age = minutes < 90 ? minutes + ' min' : minutes < 2880 ? Math.round(minutes / 60) + ' h' : Math.round(minutes / 1440) + ' days';
  return 'Last reported ' + age + ' ago';
}
