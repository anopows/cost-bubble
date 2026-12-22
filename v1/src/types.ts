import type { HudAppearance } from './appearance';
import type { Burn, PlanLimits } from './limits';

export type TokenTone = 'mint' | 'cyan' | 'yellow' | 'orange' | 'red';
export type RowPart = 'title' | 'tokens' | 'price' | 'today' | 'cache';

export interface DisplayRow {
  latest: {
    first?: boolean;
    ts: number | null;
    input: number;
    cached: number;
    rewriteExtra: number | null;
    model: string;
    window: number | null;
  } | null;
  partial: boolean;
  cacheIdle: boolean;
  id: string;
  amount: string;
  title: string;
  tooltip: string;
  current: boolean;
  daily: boolean;
  showArrow: boolean;
  contextFraction: number | null;
  contextTokens: number | null;
  tokenTone: TokenTone;
  tokenFill: number;
  agentCount: number;
  opacity: number;
  burnHot: boolean;
  cacheWarnPercent: number | null;
  inlineTokens: string | null;
  contextWindow: number | null;
  cacheHitPercent: number | null;
  calls: number | null;
}

export interface PillState {
  provider: 'codex' | 'claude' | 'antigravity' | 't3code';
  partial: boolean;
  appearance: HudAppearance;
  visible: boolean;
  expanded: boolean;
  zoom: number;
  width: number;
  compactWidth: number;
  composer: boolean;
  inline: boolean;
  minimized: boolean;
  stripOffset: number;
  opensUp: boolean;
  order: 'Decay' | 'Cost' | 'Recent';
  pinned: boolean;
  fitTitles: boolean;
  showAll: boolean;
  headerTotal: string;
  headerSuffix: string;
  notice: string | null;
  update: string | null;
  rows: DisplayRow[];
  activeDetailRowId: string | null;
  activeDetailPart: RowPart | null;
  hoveredRowId: string | null;
  breakdown: CostBreakdown | null;
  limits?: PlanLimits | null;
  burn?: Burn | null;
}

export interface BreakdownMetric {
  label: string;
  value: string;
}

export interface CostSplit {
  uncached: number;
  cached: number;
  output: number;
  subagents: number;
}

export interface HourlyBucket {
  start: number;
  uncached: number;
  cached: number;
  output: number;
  subagents: number;
}

export interface CostDriver {
  ts: number | null;
  cost: number;
  kind: string;
  label: string;
}

export interface TokenBreakdown {
  tokens: number | null;
  contextWindow: number | null;
  cachedInput: number | null;
  freshInput: number | null;
  model: string | null;
  tone: TokenTone | null;
  badge: string | null;
  tierThreshold: number | null;
  tierMultiplier: number | null;
}

export interface SubagentRow {
  id: string;
  role: string;
  model: string | null;
  detail: string;
  clickable: boolean;
}

export interface CostBreakdown {
  models: Record<string, Pick<CostSplit, 'uncached' | 'cached' | 'output'>>;
  title: string;
  total: string;
  model: string | null;
  lifetime: string | null;
  pinned: boolean;
  windowDescription: string | null;
  tokenTone: TokenTone | null;
  tokenBadge: string | null;
  tokenSummary: TokenBreakdown | null;
  calls: string | null;
  burnHot: boolean;
  windows: BreakdownMetric[];
  costSplit: CostSplit | null;
  cacheHitPercent: number | null;
  cacheWarning: boolean;
  cacheMissOverhead: number | null;
  tokens: BreakdownMetric[];
  inputShare: number | null;
  cache: BreakdownMetric[];
  unit: string | null;
  turns: number[];
  buckets: HourlyBucket[];
  drivers: CostDriver[];
  rates: BreakdownMetric[];
  subagents: SubagentRow[];
  lifetimeAgents: SubagentRow[];
  lifetimeExtra: BreakdownMetric | null;
  mainCost: number | null;
  lifetimeMain: number | null;
  extraSubagents: BreakdownMetric | null;
  reviewSummary: BreakdownMetric | null;
  helpers: BreakdownMetric[];
}

export interface DetailState {
  appearance: HudAppearance;
  visible: boolean;
  zoom: number;
  width: number;
  breakdown: CostBreakdown | null;
}

export const TONE_COLORS: Record<TokenTone, string> = {
  mint: 'var(--emerald)',
  cyan: 'var(--cyan)',
  yellow: 'var(--yellow)',
  orange: 'var(--orange)',
  red: 'var(--red)',
};
