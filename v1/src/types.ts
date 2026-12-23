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
    idleAfter?: number | null;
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
  order: string;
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
  breakdown: ChatDetail | null;
  limits?: PlanLimits[];
  activePlan?: string | null;
  antigravityLimits?: boolean;
  burn?: Burn | null;
}

/** Dollars by what they paid for. `miss` is the extra cost of a lost cache. */
export interface Parts {
  miss: number;
  new: number;
  read: number;
  output: number;
  agents: number;
}

export interface ModelShare { name: string; hours: number[] }

export interface AgentRun {
  id: string;
  role: string;
  model: string;
  calls: number;
  misses: number;
  hours: number[];
  first: number;
  last: number;
}

/** One main request, with what it added, wrote and had to send again. */
export interface Point {
  ts: number;
  tokens: number;
  hit: number;
  added: number;
  addedCost: number;
  written: number;
  writtenCost: number;
  miss: number;
  lost: number;
  cause: 'idle' | 'model' | 'prefix' | null;
  pause: number;
  compacted: boolean;
}

export interface Timeline {
  since: number;
  hours: Parts[];
  models: ModelShare[];
  agents: AgentRun[];
  points: Point[];
  providers: string[];
  gateways?: string[];
  calls: number;
}

export interface ChatDetail {
  lifetime: string;
  model: string | null;
  clickableAgents: boolean;
  timeline: Timeline | null;
}
