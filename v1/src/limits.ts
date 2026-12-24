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

export const planNames = {
  codex: 'Codex',
  claude: 'Claude Code',
  antigravity: 'Antigravity',
  t3code: 'T3 Code',
  copilot: 'GitHub Copilot',
};
const rank: Record<Level, number> = { ok: 0, warning: 1, critical: 2 };

export function planLabel(plan: PlanLimits): string {
  return plan.displayName || planNames[plan.provider as keyof typeof planNames] || plan.provider;
}

// Never round up to 100% before the limit is reached.
export const usedPercent = (w: LimitWindow) => (w.used > 99 && w.used < 100 ? 99 : Math.round(w.used)) + '%';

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

export function windowNote(w: LimitWindow, credits = false, now = Date.now() / 1000) {
  const spent = w.budget ? `$${Math.round(w.budget[0]).toLocaleString('en-US')} of $${Math.round(w.budget[1]).toLocaleString('en-US')}` : '';
  const reset = w.resetsAt ? 'resets ' + when(w.resetsAt, now) : '';
  if (w.used >= 100) return [spent || (credits ? 'On paid credits' : 'Limit reached'), reset].filter(Boolean).join(' · ');
  if (w.runsOutAt && w.level !== 'ok') return [spent, 'Runs out about ' + when(w.runsOutAt, now), spent ? '' : reset].filter(Boolean).join(' · ');
  if (spent) return [spent, reset].filter(Boolean).join(' · ');
  return reset ? reset[0].toUpperCase() + reset.slice(1) : 'No active window';
}

/** Readings only update while the provider runs, so say when one is old. */
export function readingAge(plan: PlanLimits, now = Date.now() / 1000) {
  const minutes = Math.floor((now - plan.observedAt) / 60);
  if (minutes < 30) return '';
  const age = minutes < 90 ? minutes + ' min' : minutes < 2880 ? Math.round(minutes / 60) + ' h' : Math.round(minutes / 1440) + ' days';
  return 'Last reported ' + age + ' ago';
}
