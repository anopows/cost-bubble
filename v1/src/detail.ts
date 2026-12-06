import { applyAppearance } from './appearance';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { CostBreakdown, DetailState, TONE_COLORS } from './types';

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

function fmtCompact(n: number): string {
  const v = Math.max(0, Math.round(n));
  if (v >= 1_000_000) return `${(v / 1_000_000).toFixed(1)}M`;
  if (v >= 10_000) return `${Math.round(v / 1000)}k`;
  if (v >= 1_000) return `${(v / 1000).toFixed(1)}k`;
  return String(v);
}

function fmtInt(n: number): string {
  return Math.round(n).toLocaleString('en-US');
}

function fmtClock(ts: number | null): string | null {
  if (ts === null || ts <= 0) return null;
  const d = new Date(ts * 1000);
  const hh = String(d.getHours()).padStart(2, '0');
  const mm = String(d.getMinutes()).padStart(2, '0');
  return `${hh}:${mm}`;
}

function renderPinBar(b: CostBreakdown): string {
  if (!b.pinned) return '';
  return `<div class="pin-bar">
    <span class="pin-label">Pinned · Click outside to close</span>
    <button class="pin-close" id="dismiss-pin" aria-label="Unpin breakdown">×</button>
  </div>`;
}

function renderTokenPopup(b: CostBreakdown): string {
  const tok = b.tokenSummary!;
  const headerLeft = tok.model ? `Context · ${tok.model}` : 'Context window';
  const toneColor = tok.tone ? TONE_COLORS[tok.tone] : 'var(--cyan)';

  const badgeHtml =
    tok.tone && tok.badge
      ? `<span class="badge-pill digits" style="color:${toneColor};background:color-mix(in srgb, ${toneColor} 16%, transparent)">
          <span class="dot" style="background:${toneColor}"></span>${esc(tok.badge)}
        </span>`
      : '';

  const totalStr = tok.tokens !== null ? fmtInt(tok.tokens) : '—';
  let rightMeta = `<span class="dim-sm">Limit unavailable</span>`;
  if (tok.contextWindow && tok.contextWindow > 0) {
    const pct =
      tok.tokens !== null
        ? `${Math.round(Math.min(1, tok.tokens / tok.contextWindow) * 100)}%`
        : '—';
    rightMeta = `<span class="dim-sm digits" style="flex:1;margin-left:4px">/ ${fmtInt(tok.contextWindow)}</span>
      <span class="digits" style="font-size:calc(12.5px * var(--z));font-weight:600;color:var(--ink)">${pct}</span>`;
  }

  // Segmented bar
  let barFills = '';
  let tierTick = '';
  if (tok.tokens && tok.tokens > 0) {
    const denom = tok.contextWindow && tok.contextWindow > 0 ? tok.contextWindow : Math.max(tok.tokens, 1);
    const fillFrac = Math.min(1, tok.tokens / denom);
    if (
      tok.cachedInput !== null &&
      tok.freshInput !== null &&
      tok.cachedInput + tok.freshInput > 0
    ) {
      const cachedFrac = Math.min(fillFrac, tok.cachedInput / denom);
      const freshFrac = Math.min(Math.max(0, fillFrac - cachedFrac), tok.freshInput / denom);
      barFills = `<div class="seg-fill" style="width:${(cachedFrac * 100).toFixed(2)}%;background:var(--emerald)"></div>
        <div class="seg-fill" style="width:${(freshFrac * 100).toFixed(2)}%;background:var(--cyan)"></div>`;
    } else {
      barFills = `<div class="seg-fill" style="width:${(fillFrac * 100).toFixed(2)}%;background:${toneColor}"></div>`;
    }
    if (
      tok.contextWindow &&
      tok.contextWindow > 0 &&
      tok.tierThreshold &&
      tok.tierThreshold > 0 &&
      tok.tierThreshold < tok.contextWindow
    ) {
      const pct = Math.min(99, Math.max(1, (tok.tierThreshold / tok.contextWindow) * 100));
      tierTick = `<div class="tier-tick" style="left:${pct.toFixed(2)}%"></div>`;
    }
  }

  let cachedVal = '—';
  if (tok.cachedInput !== null && tok.tokens && tok.tokens > 0) {
    const pct = Math.round((tok.cachedInput * 100) / tok.tokens);
    cachedVal = `${fmtCompact(tok.cachedInput)} · ${pct}%`;
  } else if (tok.cachedInput !== null) {
    cachedVal = fmtCompact(tok.cachedInput);
  }
  const freshVal = tok.freshInput !== null ? fmtCompact(tok.freshInput) : '—';
  const headroomLabel =
    tok.contextWindow && tok.contextWindow > 0 && tok.tokens !== null ? 'Headroom' : 'Window';
  const headroomVal =
    tok.contextWindow && tok.contextWindow > 0 && tok.tokens !== null
      ? fmtCompact(Math.max(0, tok.contextWindow - tok.tokens))
      : '—';

  let tierHtml = '';
  if (tok.tierThreshold && tok.tierThreshold > 0) {
    const threshLabel = `${Math.round(tok.tierThreshold / 1000)}k`;
    let multSuffix = '';
    if (tok.tierMultiplier && tok.tierMultiplier > 1.01) {
      const m = tok.tierMultiplier;
      const fmtM = Math.abs(m - Math.round(m)) < 0.05 ? `${Math.round(m)}×` : `${m.toFixed(1)}×`;
      multSuffix = ` (${fmtM} input)`;
    }
    const over = tok.tokens !== null && tok.tokens > tok.tierThreshold;
    const tierValue =
      tok.tokens !== null
        ? over
          ? `Above ${threshLabel} tier${multSuffix}`
          : `Standard · ${threshLabel} tier`
        : `${threshLabel} tier${multSuffix}`;
    tierHtml = `<div class="tier-row">
      <span class="muted-sm">Pricing tier</span>
      <span class="digits" style="font-weight:${over ? 600 : 500};color:${over ? 'var(--amber)' : 'var(--quiet)'}">${esc(tierValue)}</span>
    </div>`;
  }

  return `<div class="detail-shell">
    ${renderPinBar(b)}
    <div class="row-between center">
      <span class="muted-sm">${esc(headerLeft)}</span>
      ${badgeHtml}
    </div>
    <div class="row-between" style="margin-top:calc(4px * var(--z))">
      <span class="hero-total tokens digits">${esc(totalStr)}</span>
      ${rightMeta}
    </div>
    <div class="seg-bar tall">${barFills}${tierTick}</div>
    <div class="stat-strip">
      <div class="stat-col" style="flex:1">
        <span class="stat-col-label"><span class="dot" style="background:var(--emerald)"></span>Cached</span>
        <span class="stat-col-val digits">${esc(cachedVal)}</span>
      </div>
      <div class="stat-col" style="flex:1">
        <span class="stat-col-label"><span class="dot" style="background:var(--cyan)"></span>Fresh</span>
        <span class="stat-col-val digits">${esc(freshVal)}</span>
      </div>
      <div class="stat-col" style="flex:1">
        <span class="stat-col-label">${headroomLabel}</span>
        <span class="stat-col-val digits">${esc(headroomVal)}</span>
      </div>
    </div>
    ${tierHtml}
  </div>`;
}

function renderCostPopup(b: CostBreakdown, width: number, zoom: number): string {
  const inner = width / zoom - 28;
  const rightMeta =
    b.calls && b.model ? `${b.calls} · ${b.model}` : b.calls ?? b.model ?? null;
  const latestVal = b.rates.find((r) => r.label === 'Latest')?.value;
  const lifeLine = b.lifetime
    ? latestVal
      ? `Last ${latestVal} · Life ${b.lifetime}`
      : `Lifetime ${b.lifetime}`
    : null;

  // 3-stat strip
  let stripHtml = '';
  if (b.windows.length > 0) {
    const w5 = b.windows.find((w) => w.label === 'Last 5 min')?.value;
    const w1h = b.windows.find((w) => w.label === 'Last hour')?.value;
    const avgVal = b.rates.find((r) => r.label === 'Average')?.value;
    const peakVal = b.rates.find((r) => r.label === 'Peak')?.value;
    const unitSuffix = b.unit === 'Cost per turn' ? '/turn' : '/req';

    let cols: Array<{ label: string; value: string; hot?: boolean; flex: number }>;
    if (w5 && w1h) {
      const thirdLabel = avgVal && peakVal ? `Avg · Peak ${unitSuffix}` : 'Lifetime';
      const thirdVal = avgVal && peakVal ? `${avgVal} · ${peakVal}` : b.lifetime ?? '—';
      cols = [
        { label: '5 min', value: w5, hot: b.burnHot, flex: 27 },
        { label: '1 hour', value: w1h, flex: 27 },
        { label: thirdLabel, value: thirdVal, flex: 46 },
      ];
    } else {
      cols = b.windows.slice(0, 3).map((w) => ({ label: w.label, value: w.value, flex: 1 }));
    }
    stripHtml = `<div class="stat-strip">
      ${cols
        .map(
          (c) => `<div class="stat-col" style="flex:${c.flex}">
          <span class="stat-col-label">${esc(c.label)}</span>
          <span class="stat-col-val digits"${c.hot ? ' style="color:var(--orange)"' : ''}>${esc(c.value)}</span>
        </div>`,
        )
        .join('')}
    </div>`;
  }

  // Spend mix OR Tokens fallback
  let splitHtml = '';
  const split = b.costSplit;
  const splitTotal = split ? split.uncached + split.cached + split.output + split.subagents : 0;
  if (split && splitTotal > 0) {
    const uncachedDominant = split.uncached / splitTotal >= 0.35;
    let cachePill = '';
    if (b.cacheHitPercent !== null) {
      if (b.cacheWarning) {
        const txt =
          uncachedDominant && inner >= 290
            ? `${b.cacheHitPercent}% cache · cold input`
            : `${b.cacheHitPercent}% cache`;
        cachePill = `<span class="badge-pill digits" style="color:var(--soft-amber);background:rgba(250,145,61,0.16)">
          <span class="dot" style="background:var(--orange)"></span>${esc(txt)}
        </span>`;
      } else {
        cachePill = `<span class="badge-pill digits" style="color:var(--emerald);background:rgba(51,212,153,0.14)">
          <span class="dot" style="background:var(--emerald)"></span>${b.cacheHitPercent}% cache
        </span>`;
      }
    }

    const segs = [
      { label: 'Uncached', val: split.uncached, color: 'var(--cyan)', warn: b.cacheWarning && uncachedDominant },
      { label: 'Cached', val: split.cached, color: 'var(--emerald)', warn: false },
      { label: 'Output', val: split.output, color: 'var(--purple)', warn: false },
      { label: 'Subagents', val: split.subagents, color: 'var(--amber)', warn: false },
    ];
    const barFills = segs
      .filter((s) => s.val > 0)
      .map(
        (s) =>
          `<div class="seg-fill" style="width:${((s.val / splitTotal) * 100).toFixed(2)}%;background:${s.color}"></div>`,
      )
      .join('');
    const legendItems = segs
      .map((s) => {
        const pct = Math.round((s.val * 100) / splitTotal);
        const valStr = s.val > 0 ? `${fmtCost(s.val)} ${pct}%` : '$0.00';
        return `<div class="legend-item">
          <span class="legend-left"><span class="dot" style="background:${s.color}"></span>${s.label}</span>
          <span class="legend-val digits${s.warn ? ' warn' : ''}">${esc(valStr)}</span>
        </div>`;
      })
      .join('');

    const overheadHtml =
      b.cacheWarning && b.cacheMissOverhead !== null && b.cacheMissOverhead >= 0.01
        ? `<div class="overhead-row">
            <span class="muted-sm">Est. cache-miss overhead</span>
            <span class="digits" style="font-weight:600;color:var(--soft-amber)">+${esc(fmtCost(b.cacheMissOverhead))} today</span>
          </div>`
        : '';

    splitHtml = `<div class="section-divider"></div>
      <div class="row-between center">
        <span class="section-heading">Spend mix</span>
        ${cachePill}
      </div>
      <div class="seg-bar">${barFills}</div>
      <div class="legend-grid">${legendItems}</div>
      ${overheadHtml}`;
  } else if (b.tokens.length > 0 || b.cache.length > 0) {
    const shareBar =
      b.inputShare !== null
        ? `<div class="seg-bar" style="height:calc(4px * var(--z));background:var(--purple)">
            <div class="seg-fill" style="width:${(b.inputShare * 100).toFixed(1)}%;background:var(--cyan)"></div>
          </div>`
        : '';
    splitHtml = `<div class="section-divider"></div>
      <div class="row-between center">
        <span class="section-heading">Tokens</span>
        ${b.inputShare !== null ? `<span class="muted-sm">${Math.round(b.inputShare * 100)}% of I/O is input</span>` : ''}
      </div>
      ${shareBar}
      <div class="metrics-grid" style="grid-template-columns:repeat(2,1fr)">
        ${b.tokens
          .map(
            (m, i) => `<div class="stat-col">
            <span class="stat-col-label">${esc(m.label)}</span>
            <span class="stat-col-val digits" style="color:${i === 0 ? 'var(--cyan)' : 'var(--purple)'}">${esc(m.value)}</span>
          </div>`,
          )
          .join('')}
        ${b.cache
          .map(
            (m) => `<div class="stat-col">
            <span class="stat-col-label">${esc(m.label)}</span>
            <span class="stat-col-val digits">${esc(m.value)}</span>
          </div>`,
          )
          .join('')}
      </div>`;
  }

  // Last hour activity + Top cost drivers
  let activityHtml = '';
  if (b.buckets.length > 0 || b.drivers.length > 0) {
    let chartHtml = '';
    if (b.buckets.length > 0) {
      const maxBucket = Math.max(
        0.01,
        ...b.buckets.map((bk) => bk.uncached + bk.cached + bk.output + bk.subagents),
      );
      const colsHtml = b.buckets
        .map((bk) => {
          const total = bk.uncached + bk.cached + bk.output + bk.subagents;
          const sLbl = fmtClock(bk.start) ?? '';
          const eLbl = fmtClock(bk.start + 300) ?? '';
          const range = sLbl && eLbl ? `${sLbl}–${eLbl}` : '5m';
          const hoverText = total > 0 ? `${range} · ${fmtCost(total)}` : `${range} · idle`;
          if (total <= 0) {
            return `<div class="bucket-col" data-hover="${esc(hoverText)}" aria-description="${esc(hoverText)}"><div class="bucket-idle"></div></div>`;
          }
          const hPct = Math.max(15, (total / maxBucket) * 100);
          // Stack order top-to-bottom: subagents (amber), output (purple), cached (emerald), uncached (cyan)
          const parts = [
            { v: bk.subagents, c: 'var(--amber)' },
            { v: bk.output, c: 'var(--purple)' },
            { v: bk.cached, c: 'var(--emerald)' },
            { v: bk.uncached, c: 'var(--cyan)' },
          ].filter((p) => p.v > 0);
          const segsHtml = parts
            .map(
              (p) =>
                `<div class="bucket-seg" style="height:${Math.max(5, (p.v / total) * hPct).toFixed(1)}%;background:${p.c}"></div>`,
            )
            .join('');
          return `<div class="bucket-col" data-hover="${esc(hoverText)}" aria-description="${esc(hoverText)}">${segsHtml}</div>`;
        })
        .join('');

      chartHtml = `<div class="row-between center">
          <span class="section-heading">Last hour activity</span>
          <span class="muted-sm digits" id="bucket-readout"></span>
        </div>
        <div class="chart-box">${colsHtml}</div>
        <div class="chart-axis"><span>-60m</span><span>-30m</span><span>now</span></div>`;
    }

    let driversHtml = '';
    if (b.drivers.length > 0) {
      const dotFor = (kind: string) => {
        if (kind === 'cached') return 'var(--emerald)';
        if (kind === 'output') return 'var(--purple)';
        if (kind === 'subagent') return 'var(--amber)';
        return 'var(--cyan)';
      };
      driversHtml = `<div class="drivers-block">
        <span class="muted-sm" style="font-weight:600">Top cost drivers</span>
        ${b.drivers
          .map((d) => {
            const clk = fmtClock(d.ts);
            return `<div class="driver-row">
              <span class="dot" style="background:${dotFor(d.kind)}"></span>
              ${clk ? `<span class="driver-clock digits">${clk}</span>` : ''}
              <span class="driver-label">${esc(d.label)}</span>
              <span class="driver-cost digits">${esc(fmtCost(d.cost))}</span>
            </div>`;
          })
          .join('')}
      </div>`;
    }

    activityHtml = `<div class="section-divider"></div>${chartHtml}${driversHtml}`;
  } else if (b.unit && b.rates.length > 0) {
    activityHtml = `<div class="section-divider"></div>
      <div class="row-between center">
        <span class="section-heading">${esc(b.unit)}</span>
        <span class="muted-sm">Lifetime</span>
      </div>
      <div class="metrics-grid" style="grid-template-columns:repeat(${b.rates.length},1fr)">
        ${b.rates
          .map(
            (r) => `<div class="stat-col">
            <span class="stat-col-label">${esc(r.label)}</span>
            <span class="stat-col-val digits">${esc(r.value)}</span>
          </div>`,
          )
          .join('')}
      </div>`;
  }

  // Subagents & auto-review
  let helpersHtml = '';
  if (b.subagents.length > 0 || b.reviewSummary) {
    const heading = b.extraSubagents ? 'Subagents (top 5)' : 'Subagents';
    const subHint = b.subagents.some((s) => s.clickable) ? 'Click to open' : 'Lifetime';
    const subRows = b.subagents
      .map((s) => {
        const title = s.model ? `${s.role} · ${s.model}` : s.role;
        return `<div class="subagent-row${s.clickable ? ' clickable' : ''}" ${s.clickable ? `data-sub-id="${esc(s.id)}"` : ''} aria-description="${esc(s.clickable ? `Open subagent thread (${s.role})` : s.role)}">
          <span class="dot" style="background:var(--purple)"></span>
          <span class="subagent-title">${esc(title)}</span>
          <span class="subagent-detail digits">${esc(s.detail)}</span>
          ${s.clickable ? `<span class="subagent-chevron">›</span>` : ''}
        </div>`;
      })
      .join('');
    const extraHtml = b.extraSubagents
      ? `<div class="summary-line">
          <span class="muted-sm">${esc(b.extraSubagents.label)}</span>
          <span class="digits" style="font-weight:600">${esc(b.extraSubagents.value)}</span>
        </div>`
      : '';
    const revHtml = b.reviewSummary
      ? `<div class="summary-line">
          <span class="muted-sm">${esc(b.reviewSummary.label)}</span>
          <span class="digits" style="font-weight:600">${esc(b.reviewSummary.value)}</span>
        </div>`
      : '';

    helpersHtml = `<div class="section-divider"></div>
      <div class="row-between center">
        <span class="section-heading">${heading}</span>
        <span class="dim-sm">${subHint}</span>
      </div>
      <div class="subagent-list">${subRows}</div>
      ${extraHtml}
      ${revHtml}`;
  }

  return `<div class="detail-shell">
    ${renderPinBar(b)}
    <div class="row-between center">
      <span class="muted">${esc(b.title)}</span>
      ${rightMeta ? `<span class="muted-sm">${esc(rightMeta)}</span>` : ''}
    </div>
    <div class="row-between" style="margin-top:calc(2px * var(--z))">
      <span class="hero-total digits${b.burnHot ? ' hot' : ''}">${esc(b.total)}</span>
      ${lifeLine ? `<span class="muted-sm digits" style="font-weight:600">${esc(lifeLine)}</span>` : ''}
    </div>
    ${stripHtml}
    ${splitHtml}
    ${activityHtml}
    ${helpersHtml}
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
  const b = state.breakdown;
  appEl.innerHTML = b.tokenSummary
    ? renderTokenPopup(b)
    : renderCostPopup(b, state.width, state.zoom);

  requestAnimationFrame(reportHeight);
}

appEl.addEventListener('pointerover', (e) => {
  const col = (e.target as HTMLElement | null)?.closest<HTMLElement>('.bucket-col');
  const readout = document.getElementById('bucket-readout');
  if (col && readout) {
    readout.textContent = col.dataset.hover ?? '';
  }
});

appEl.addEventListener('pointerout', (e) => {
  const col = (e.target as HTMLElement | null)?.closest<HTMLElement>('.bucket-col');
  const readout = document.getElementById('bucket-readout');
  if (col && readout) {
    readout.textContent = '';
  }
});

appEl.addEventListener('click', (e) => {
  const el = e.target as HTMLElement | null;
  if (el?.closest('#dismiss-pin')) {
    void invoke('dismiss_detail');
    return;
  }
  const sub = el?.closest<HTMLElement>('[data-sub-id]');
  if (sub?.dataset.subId) {
    void invoke('click_subagent', { subId: sub.dataset.subId });
  }
});

window.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    void invoke('hud_command', { cmd: 'escape' });
  }
});

let lastHoveredBucket: HTMLElement | null = null;
let lastHoveredSub: HTMLElement | null = null;

function applyCursorHover(pos: { x: number; y: number } | null): void {
  const el = pos ? (document.elementFromPoint(pos.x, pos.y) as HTMLElement | null) : null;
  const col = el?.closest<HTMLElement>('.bucket-col') ?? null;
  if (col !== lastHoveredBucket) {
    lastHoveredBucket?.classList.remove('is-hovered');
    col?.classList.add('is-hovered');
    lastHoveredBucket = col;
    const readout = document.getElementById('bucket-readout');
    if (readout) {
      readout.textContent = col?.dataset.hover ?? '';
    }
  }
  const sub = el?.closest<HTMLElement>('.subagent-row.clickable') ?? null;
  if (sub !== lastHoveredSub) {
    lastHoveredSub?.classList.remove('is-hovered');
    sub?.classList.add('is-hovered');
    lastHoveredSub = sub;
  }
}

async function init() {
  document.fonts.addEventListener('loadingdone', reportHeight);
  await listen<DetailState>('detail-state', (event) => {
    render(event.payload);
  });
  await listen<{ x: number; y: number } | null>('detail-cursor', (event) => {
    applyCursorHover(event.payload);
  });
  await invoke('frontend_ready', { label: 'detail' });
}

void init();
