import { applyAppearance } from './appearance';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { CostBreakdown, DetailState } from './types';

const appEl = document.getElementById('detail-app')!;

function esc(text: string): string {
  return text
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function fmtCost(v: number): string {
  if (v === 0) return '$0.00';
  if (v < 0.01) return '<$0.01';
  return `$${v.toFixed(2)}`;
}

function fmtClock(ts: number | null): string | null {
  if (ts === null || ts <= 0) return null;
  const d = new Date(ts * 1000);
  const hh = String(d.getHours()).padStart(2, '0');
  const mm = String(d.getMinutes()).padStart(2, '0');
  return `${hh}:${mm}`;
}

function renderCostPopup(b: CostBreakdown): string {
  const split = b.costSplit;
  const splitTotal = split ? split.uncached + split.cached + split.output + split.subagents : 0;
  const hasSplit = split !== null && splitTotal > 0.0001;
  const uncachedDom = hasSplit && split!.uncached / splitTotal >= 0.35;

  let cachePill = '';
  if (b.cacheHitPercent !== null) {
    const warn = b.cacheWarning;
    const pillText = warn
      ? uncachedDom
        ? `• ${b.cacheHitPercent}% cache · cold`
        : `• ${b.cacheHitPercent}% cache`
      : `• ${b.cacheHitPercent}% cache`;
    cachePill = `<span class="bs-cache-pill digits${warn ? ' warn' : ' ok'}">${esc(pillText)}</span>`;
  }

  const headingText = hasSplit ? `Spend mix · ${b.total}` : `Session spend · ${b.total}`;

  let mixHtml = '';
  if (hasSplit && split) {
    const segs = [
      {
        label: 'Uncached',
        val: split.uncached,
        color: 'var(--metric-blue)',
        warn: b.cacheWarning && uncachedDom,
      },
      { label: 'Cached', val: split.cached, color: 'var(--emerald)', warn: false },
      { label: 'Output', val: split.output, color: 'var(--purple)', warn: false },
      { label: 'Subagents', val: split.subagents, color: 'var(--soft-amber)', warn: false },
    ];
    const barFills = segs
      .filter((s) => s.val > 0.0001)
      .map(
        (s) =>
          `<div class="bs-bar-seg" style="width:${((s.val / splitTotal) * 100).toFixed(2)}%;background:${s.color}"></div>`,
      )
      .join('');
    const legendItems = segs
      .map((s) => {
        const pct = Math.round((s.val * 100) / splitTotal);
        const hasVal = s.val > 0.004;
        const valStr = hasVal ? `${fmtCost(s.val)} (${pct}%)` : '$0.00';
        return `<div class="bs-legend-item">
          <span class="bs-legend-left"><span class="bs-dot" style="background:${s.color}"></span>${s.label}</span>
          <span class="bs-legend-val digits${s.warn ? ' warn' : ''}${hasVal ? '' : ' zero'}">${esc(valStr)}</span>
        </div>`;
      })
      .join('');

    const showOverhead =
      b.cacheMissOverhead !== null &&
      b.cacheMissOverhead >= 0.01 &&
      (b.cacheWarning || b.cacheMissOverhead >= 0.50);
    const overheadHtml = showOverhead
      ? `<div class="bs-overhead">
          <span class="bs-overhead-label">Est. cache-miss overhead</span>
          <span class="bs-overhead-val digits">+${esc(fmtCost(b.cacheMissOverhead!))} today</span>
        </div>`
      : '';

    mixHtml = `<div class="bs-bar">${barFills}</div>
      <div class="bs-legend">${legendItems}</div>
      ${overheadHtml}`;
  } else {
    const fallbackMeta =
      b.total === '…'
        ? 'Loading session usage…'
        : b.total === '—'
          ? 'Pricing unavailable for this model'
          : b.lifetime && b.lifetime !== b.total && b.lifetime !== '$0.00'
            ? `No spend recorded today · ${b.lifetime} lifetime`
            : 'No spend recorded today';
    mixHtml = `<div class="bs-empty digits">${esc(fallbackMeta)}</div>`;
  }

  let driversHtml = '';
  const drivers = b.drivers.filter((d) => d.cost > 0.5).slice(0, 3);
  if (drivers.length > 0) {
    const dotFor = (kind: string) => {
      if (kind === 'cached') return 'var(--emerald)';
      if (kind === 'output') return 'var(--purple)';
      if (kind === 'subagent') return 'var(--soft-amber)';
      return 'var(--metric-blue)';
    };
    const rows = drivers
      .map((d) => {
        const clk = fmtClock(d.ts);
        return `<div class="bs-driver-row">
          <span class="bs-dot" style="background:${dotFor(d.kind)}"></span>
          ${clk ? `<span class="bs-driver-clock digits">${clk}</span>` : ''}
          <span class="bs-driver-label">${esc(d.label)}</span>
          <span class="bs-driver-cost digits">${esc(fmtCost(d.cost))}</span>
        </div>`;
      })
      .join('');
    driversHtml = `<div class="bs-divider"></div>
      <div class="bs-drivers-heading">Top cost drivers (&gt;$0.50)</div>
      <div class="bs-drivers-list">${rows}</div>`;
  }

  return `<div class="detail-shell">
    <div class="bs-header">
      <span class="bs-title digits">${esc(headingText)}</span>
      <div class="bs-header-right">
        ${cachePill}
        <button class="ctrl-btn bs-close" id="dismiss-pin" aria-label="Close breakdown">×</button>
      </div>
    </div>
    ${mixHtml}
    ${driversHtml}
  </div>`;
}

function reportHeight(): void {
  const shell = appEl.firstElementChild as HTMLElement | null;
  if (!shell) return;
  const h = Math.ceil(shell.getBoundingClientRect().height);
  if (h >= 40) {
    void invoke('hud_command', { cmd: 'detail_height', value: h });
  }
}

function render(state: DetailState): void {
  applyAppearance(state.appearance);
  document.documentElement.style.setProperty('--z', String(state.zoom));
  if (!state.breakdown) {
    appEl.innerHTML = '';
    return;
  }
  appEl.innerHTML = renderCostPopup(state.breakdown);
  requestAnimationFrame(reportHeight);
}

appEl.addEventListener('click', (e) => {
  const el = e.target as HTMLElement | null;
  if (el?.closest('#dismiss-pin')) {
    void invoke('dismiss_detail');
  }
});

window.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    void invoke('hud_command', { cmd: 'escape' });
  }
});

async function init() {
  document.fonts.addEventListener('loadingdone', reportHeight);
  await listen<DetailState>('detail-state', (event) => {
    render(event.payload);
  });
  await invoke('frontend_ready', { label: 'detail' });
}

void init();
