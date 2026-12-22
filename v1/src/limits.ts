// Shared wording for subscription limits and burn rate.
export type Level = 'ok' | 'warning' | 'critical';

export interface LimitWindow {
  label: string;
  used: number;
  resetsAt: number | null;
  runsOutAt: number | null;
  level: Level;
}

export interface PlanLimits {
  provider: 'codex' | 'claude';
  observedAt: number;
  windows: LimitWindow[];
  credits: boolean;
}

export interface Burn {
  recent: number;
  typical: number | null;
  hot: boolean;
}

export const planNames = { codex: 'Codex', claude: 'Claude Code' };
const rank: Record<Level, number> = { ok: 0, warning: 1, critical: 2 };

// Never round up to 100% before the limit is reached.
export const usedPercent = (w: LimitWindow) => (w.used > 99 && w.used < 100 ? 99 : Math.round(w.used)) + '%';

/** The window most worth showing when there is room for one. */
export const tightest = (plan: PlanLimits | null | undefined) =>
  plan?.windows.reduce<LimitWindow | null>((best, w) =>
    !best || rank[w.level] > rank[best.level] || (w.level === best.level && w.used > best.used) ? w : best, null) ?? null;

export const alerting = (plan: PlanLimits | null | undefined) => {
  const w = tightest(plan);
  return w && w.level !== 'ok' ? w : null;
};

export const hourly = (burn: Burn) => {
  const rate = burn.recent * 4;
  return '$' + (rate < 10 ? rate.toFixed(1) : Math.round(rate)) + '/h';
};

/** 14:20, or Sat 14:20 when it is not within the next day. */
export function when(ts: number, now = Date.now() / 1000) {
  const d = new Date(ts * 1000);
  const time = String(d.getHours()).padStart(2, '0') + ':' + String(d.getMinutes()).padStart(2, '0');
  return Math.abs(ts - now) < 86400 ? time : d.toLocaleDateString('en-US', { weekday: 'short' }) + ' ' + time;
}

export function windowNote(w: LimitWindow, credits = false, now = Date.now() / 1000) {
  const reset = w.resetsAt ? 'resets ' + when(w.resetsAt, now) : '';
  if (w.used >= 100) return [credits ? 'On paid credits' : 'Limit reached', reset].filter(Boolean).join(' · ');
  if (w.runsOutAt && w.level !== 'ok') return ['Runs out about ' + when(w.runsOutAt, now), reset].filter(Boolean).join(' · ');
  return reset ? reset[0].toUpperCase() + reset.slice(1) : 'No active window';
}

/** Readings only update while the provider runs, so say when one is old. */
export function readingAge(plan: PlanLimits, now = Date.now() / 1000) {
  const minutes = Math.floor((now - plan.observedAt) / 60);
  if (minutes < 30) return '';
  const age = minutes < 90 ? minutes + ' min' : minutes < 2880 ? Math.round(minutes / 60) + ' h' : Math.round(minutes / 1440) + ' days';
  return 'Last reported ' + age + ' ago';
}
