import { applyAppearance } from './appearance';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { CostBreakdown, DisplayRow, PillState, RowPart, TokenTone } from './types';

const appEl = document.getElementById('app')!;

type HoverTarget =
  | { kind: 'ctrl'; cmd: string }
  | { kind: 'row'; id: string; part: RowPart };

let state: PillState | null = null;
let wheelAccum = 0;
let lastCursorPos: { x: number; y: number } | null = null;
let currentHover: HoverTarget | null = null;
let hoveredRowId: string | null = null;
let lastSentHoverRowId: string | null = null;
let lastHoveredEl: HTMLElement | null = null;
let lastHoveredRowEl: HTMLElement | null = null;
let lastMetricRowEl: HTMLElement | null = null;

// Drag / resize tracking
let pointerDown = false;
let dragging = false;
let resizing = false;
let downX = 0;
let downY = 0;
let pressedRow: { id: string; part: RowPart } | null = null;

function esc(text: string): string {
  return text
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function fmtCompactTokens(n: number): string {
  const v = Math.max(0, Math.round(n));
  if (v >= 1_000_000) return `${(v / 1_000_000).toFixed(1)}M`;
  if (v >= 10_000) return `${Math.round(v / 1000)}k`;
  if (v >= 1_000) return `${(v / 1000).toFixed(1)}k`;
  return String(v);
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

function stripToneColor(tone: TokenTone): string {
  switch (tone) {
    case 'red':
      return 'var(--red)';
    case 'orange':
      return 'var(--soft-amber)';
    case 'yellow':
      return 'var(--metric-blue)';
    case 'cyan':
      return 'var(--metric-blue)';
    default:
      return 'var(--metric-blue)';
  }
}

function microBarSvg(row: DisplayRow): string {
  const parts: string[] = [
    '<rect x="1" y="4.5" width="20" height="3.5" rx="1.75" fill="rgba(var(--fg-rgb),0.16)" />',
  ];
  const hasTokens = (row.contextTokens ?? 0) > 0 || row.tokenFill > 0;
  if (hasTokens) {
    const fillFraction = Math.max(0.08, Math.min(1, row.tokenFill));
    const fillW = 20 * fillFraction;
    const toneClass =
      row.tokenTone === 'red'
        ? 'tone-red'
        : row.tokenTone === 'orange'
          ? 'tone-orange'
          : 'tone-neutral';
    parts.push(
      `<rect class="micro-bar-fill ${toneClass}" x="1" y="4.5" width="${fillW.toFixed(2)}" height="3.5" rx="1.75" />`,
    );
  }

  const dots = Math.min(4, Math.max(0, row.agentCount));
  if (dots > 0) {
    const step = 4.2;
    const startX = 11.0 - ((dots - 1) * step) / 2;
    for (let i = 0; i < dots; i++) {
      const cx = startX + i * step;
      parts.push(`<circle cx="${cx.toFixed(2)}" cy="12.4" r="1.35" fill="var(--sub-dot)" />`);
    }
  }

  return `<svg viewBox="0 0 22 16" aria-hidden="true">${parts.join('')}</svg>`;
}

function bottomStripContent(row: DisplayRow): string {
  const parts: string[] = [];
  if (row.contextTokens !== null) {
    const tokStr = fmtCompactTokens(row.contextTokens);
    let label = tokStr;
    if (row.contextWindow !== null && row.contextWindow > 0) {
      const pct = Math.round((row.contextTokens / row.contextWindow) * 100);
      label = `${tokStr} / ${fmtCompactTokens(row.contextWindow)} (${pct}%)`;
    }
    parts.push(
      `<span class="strip-tokens digits" style="color:${stripToneColor(row.tokenTone)}">${esc(label)}</span>`,
    );
  }
  if (row.agentCount > 0) {
    const unit = row.agentCount === 1 ? 'subagent' : 'subagents';
    parts.push(`<span class="strip-sub digits">${row.agentCount} ${unit}</span>`);
  }
  if (row.cacheHitPercent !== null) {
    const warnClass = row.cacheWarnPercent !== null ? ' warn' : '';
    parts.push(`<span class="strip-cache digits${warnClass}">${row.cacheHitPercent}% cache</span>`);
  }
  if (row.calls !== null && row.calls > 0) {
    const unit = row.calls === 1 ? 'call' : 'calls';
    parts.push(`<span class="strip-calls digits">${row.calls} ${unit}</span>`);
  }
  if (parts.length === 0) {
    return `<span class="strip-text"><span class="strip-muted">${esc(row.tooltip)}</span></span>`;
  }
  return `<span class="strip-text">${parts.join('<span class="strip-sep"> · </span>')}</span>`;
}

function breakdownSheetHtml(b: CostBreakdown): string {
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

  return `<div class="breakdown-sheet-wrap" id="breakdown-sheet-wrap">
    <div class="breakdown-sheet">
      <div class="bs-header">
        <span class="bs-title digits">${esc(headingText)}</span>
        <div class="bs-header-right">
          ${cachePill}
          <button class="ctrl-btn bs-close${isHoveredCtrl('dismiss_detail') ? ' is-hovered' : ''}" data-cmd="dismiss_detail" aria-label="Close breakdown">×</button>
        </div>
      </div>
      ${mixHtml}
      ${driversHtml}
    </div>
  </div>`;
}

function reportBreakdownHeight(): void {
  const wrap = document.getElementById('breakdown-sheet-wrap');
  if (!wrap) return;
  const style = window.getComputedStyle(wrap);
  const mt = parseFloat(style.marginTop) || 0;
  const mb = parseFloat(style.marginBottom) || 0;
  const h = Math.ceil(wrap.getBoundingClientRect().height + mt + mb);
  if (h >= 40) {
    void invoke('hud_command', { cmd: 'detail_height', value: h });
  }
}

function hoverEquals(a: HoverTarget | null, b: HoverTarget | null): boolean {
  if (a === b) return true;
  if (!a || !b || a.kind !== b.kind) return false;
  if (a.kind === 'ctrl' && b.kind === 'ctrl') return a.cmd === b.cmd;
  if (a.kind === 'row' && b.kind === 'row') return a.id === b.id && a.part === b.part;
  return false;
}

function findValidRow(id: string | null | undefined): DisplayRow | null {
  if (!state || !id || id === '__idle__') return null;
  return state.rows.find((r) => r.id === id && r.id !== '__idle__') ?? null;
}

function resolveStripRow(): DisplayRow | null {
  return (
    findValidRow(hoveredRowId) ??
    findValidRow(state?.hoveredRowId) ??
    findValidRow(state?.activeDetailRowId)
  );
}

function updateBottomStripDom(): void {
  const stripEl = document.getElementById('bottom-strip');
  if (!stripEl || !state) return;
  const targetRow = resolveStripRow();
  stripEl.innerHTML = targetRow ? bottomStripContent(targetRow) : '';
}

function applyHoverAt(pos: { x: number; y: number } | null, notifyBackend: boolean): void {
  lastCursorPos = pos;
  let nextEl: HTMLElement | null = null;
  let nextRowEl: HTMLElement | null = null;
  let nextMetricRowEl: HTMLElement | null = null;
  let nextHover: HoverTarget | null = null;
  let nextRowId: string | null = null;

  if (pos && !dragging && !resizing) {
    const raw = document.elementFromPoint(pos.x, pos.y) as HTMLElement | null;
    if (raw) {
      const ctrl = raw.closest<HTMLElement>('.ctrl-btn');
      if (ctrl && ctrl.dataset.cmd) {
        nextEl = ctrl;
        nextHover = { kind: 'ctrl', cmd: ctrl.dataset.cmd };
      } else {
        const rowEl = raw.closest<HTMLElement>('[data-row-id]');
        if (rowEl && rowEl.dataset.rowId && rowEl.dataset.rowId !== '__idle__') {
          nextRowEl = rowEl;
          nextRowId = rowEl.dataset.rowId;
          const metricEl = raw.closest<HTMLElement>(
            '.row-price, .row-tokens, .row-inline-tokens, .row-cache-badge',
          );
          if (metricEl && metricEl.dataset.part) {
            nextEl = metricEl;
            nextMetricRowEl = rowEl;
            nextHover = {
              kind: 'row',
              id: nextRowId,
              part: 'price',
            };
          } else {
            const titleEl = raw.closest<HTMLElement>('.row-title.switchable');
            if (titleEl) {
              nextEl = titleEl;
              nextHover = { kind: 'row', id: nextRowId, part: 'title' };
            }
          }
        } else if (raw.closest<HTMLElement>('.bottom-strip')) {
          nextRowId =
            findValidRow(hoveredRowId)?.id ?? findValidRow(state?.hoveredRowId)?.id ?? null;
        }
      }
    }
  }

  if (nextEl !== lastHoveredEl) {
    lastHoveredEl?.classList.remove('is-hovered');
    nextEl?.classList.add('is-hovered');
    lastHoveredEl = nextEl;
  }
  if (nextRowEl !== lastHoveredRowEl) {
    lastHoveredRowEl?.classList.remove('is-row-hovered');
    nextRowEl?.classList.add('is-row-hovered');
    lastHoveredRowEl = nextRowEl;
  }
  if (nextMetricRowEl !== lastMetricRowEl) {
    lastMetricRowEl?.classList.remove('is-metric-hovered');
    nextMetricRowEl?.classList.add('is-metric-hovered');
    lastMetricRowEl = nextMetricRowEl;
  }

  const rowChanged = nextRowId !== hoveredRowId;
  hoveredRowId = nextRowId;
  if (!hoverEquals(currentHover, nextHover)) {
    currentHover = nextHover;
  }
  if (rowChanged) {
    updateBottomStripDom();
  }
  if (notifyBackend && hoveredRowId !== lastSentHoverRowId) {
    lastSentHoverRowId = hoveredRowId;
    void invoke('hover_row', { rowId: hoveredRowId });
  }
}

function isHoveredCtrl(cmd: string): boolean {
  return currentHover?.kind === 'ctrl' && currentHover.cmd === cmd;
}

function isHoveredRow(id: string, part: RowPart): boolean {
  return currentHover?.kind === 'row' && currentHover.id === id && currentHover.part === part;
}

function isMetricHoveredRow(id: string): boolean {
  return (
    currentHover?.kind === 'row' &&
    currentHover.id === id &&
    (currentHover.part === 'price' || currentHover.part === 'tokens')
  );
}

function render(): void {
  if (!state) return;
  applyAppearance(state.appearance);
  const z = state.zoom;
  const rootStyle = document.documentElement.style;
  rootStyle.setProperty('--z', String(z));
  rootStyle.setProperty('--pad-y', `${Math.round(6 * z)}px`);
  rootStyle.setProperty('--row-h', `${Math.round(27 * z)}px`);
  rootStyle.setProperty('--row-gap', `${Math.round(2 * z)}px`);
  rootStyle.setProperty('--header-h', `${Math.round(29 * z)}px`);
  rootStyle.setProperty('--header-gap', `${Math.round(5 * z)}px`);
  rootStyle.setProperty('--strip-h', `${Math.round(25 * z)}px`);
  rootStyle.setProperty('--strip-gap', `${Math.round(4 * z)}px`);

  if (hoveredRowId && !findValidRow(hoveredRowId)) {
    hoveredRowId = null;
    if (lastSentHoverRowId && !findValidRow(lastSentHoverRowId)) {
      lastSentHoverRowId = null;
    }
  }
  if (currentHover?.kind === 'row' && !findValidRow(currentHover.id)) {
    currentHover = null;
  }

  const validStateHoverId = findValidRow(state.hoveredRowId)?.id ?? null;
  const effectiveHoveredRowId = hoveredRowId ?? validStateHoverId;

  const headerHtml = state.expanded
    ? `<div class="pill-header">
        <div class="header-text" aria-description="Today’s total spend across all sessions in this app.">
          ${
            state.notice
              ? `<span class="header-notice">${esc(state.notice)}</span>`
              : `<span class="header-label">Today</span><span class="header-amount digits">${esc(state.headerTotal)}</span>${state.headerSuffix ? `<span class="header-suffix digits">${esc(state.headerSuffix)}</span>` : ''}`
          }
        </div>
        <div class="header-controls">
          <button class="ctrl-btn order-btn${isHoveredCtrl('toggle_order') ? ' is-hovered' : ''}" data-cmd="toggle_order" aria-label="Change session order (currently ${esc(state.order)})">⇅ ${esc(state.order)}</button>
          <button class="ctrl-btn icon-btn${isHoveredCtrl('zoom_out') ? ' is-hovered' : ''}" data-cmd="zoom_out" aria-label="Zoom out">−</button>
          <button class="ctrl-btn icon-btn${isHoveredCtrl('zoom_in') ? ' is-hovered' : ''}" data-cmd="zoom_in" aria-label="Zoom in">+</button>
          <button class="ctrl-btn menu-btn${isHoveredCtrl('menu') ? ' is-hovered' : ''}" data-cmd="menu" aria-label="List options">≡</button>
          <button class="ctrl-btn icon-btn${isHoveredCtrl('close_list') ? ' is-hovered' : ''}" data-cmd="close_list" aria-label="Collapse list">×</button>
        </div>
      </div>`
    : '';

  const rowsHtml = state.rows
    .map((row) => {
      const isIdle = row.id === '__idle__';
      const isLocked = state!.activeDetailRowId === row.id;
      const isRowHovered = !isIdle && effectiveHoveredRowId === row.id;
      const isMetricHovered = !isIdle && isMetricHoveredRow(row.id);
      const switchable = !isIdle && !row.current;
      const dotColor = row.current
        ? 'var(--emerald)'
        : row.burnHot
          ? 'var(--soft-amber)'
          : 'rgba(var(--fg-rgb), 0.16)';
      const rowClass = `chat-row${row.current ? ' is-current' : ''}${isLocked ? ' is-locked' : ''}${isRowHovered ? ' is-row-hovered' : ''}${isMetricHovered ? ' is-metric-hovered' : ''}${isIdle ? ' is-idle' : ''}`;
      const titleClass = `row-title${row.current ? ' current' : ''}${switchable ? ' switchable' : ''}${switchable && isHoveredRow(row.id, 'title') ? ' is-hovered' : ''}`;
      const tokensClass = 'row-tokens';
      const priceClass = `row-price digits ${row.current ? 'current' : 'other'}${row.burnHot ? ' hot' : ''}${isHoveredRow(row.id, 'price') ? ' is-hovered' : ''}`;
      const compactTok = row.contextTokens !== null ? fmtCompactTokens(row.contextTokens) : null;
      return `<div class="${rowClass}" data-row-id="${esc(row.id)}">
        <span class="row-status-dot" style="background:${dotColor}" aria-hidden="true"></span>
        <span class="${titleClass}" data-part="title"><span class="row-title-label">${esc(row.title)}</span>${switchable ? `<span class="row-title-arrow" aria-hidden="true">↗</span>` : ''}</span>
        ${
          row.cacheWarnPercent !== null
            ? `<span class="row-cache-badge digits" data-part="price" aria-description="Low cache hit rate (${row.cacheWarnPercent}%)">cache ${row.cacheWarnPercent}%</span>`
            : ''
        }
        ${
          compactTok !== null
            ? `<span class="row-inline-tokens digits" data-part="price">${esc(compactTok)}</span>`
            : ''
        }
        <span class="${tokensClass}" data-part="price">
          <span class="row-bars">${microBarSvg(row)}</span>
        </span>
        <span class="${priceClass}" data-part="price" aria-description="${esc(row.tooltip)}">${esc(row.amount)}</span>
      </div>`;
    })
    .join('');

  const breakdownHtml = state.expanded && state.breakdown ? breakdownSheetHtml(state.breakdown) : '';
  const showStrip = state.hoveredRowId !== null || (state.expanded && state.breakdown !== null);
  const stripRow = showStrip ? resolveStripRow() : null;
  const stripHtml = showStrip
    ? `<div class="bottom-strip" id="bottom-strip">${stripRow ? bottomStripContent(stripRow) : ''}</div>`
    : '';

  const prevScrollTop = appEl.querySelector<HTMLElement>('.rows-wrap')?.scrollTop ?? 0;
  appEl.innerHTML = `<div class="pill-shell${state.expanded ? ' expanded' : ''}" id="pill-shell">
    <div class="resize-edge" id="resize-edge"></div>
    ${headerHtml}
    <div class="rows-wrap">${rowsHtml}</div>
    ${breakdownHtml}
    ${stripHtml}
  </div>`;
  if (prevScrollTop > 0) {
    const nextRowsWrap = appEl.querySelector<HTMLElement>('.rows-wrap');
    if (nextRowsWrap) nextRowsWrap.scrollTop = prevScrollTop;
  }

  // Sync live element pointer without dropping or re-animating the hovered state.
  lastHoveredEl = appEl.querySelector<HTMLElement>('.is-hovered');
  lastHoveredRowEl = appEl.querySelector<HTMLElement>('.chat-row.is-row-hovered');
  lastMetricRowEl = appEl.querySelector<HTMLElement>('.chat-row.is-metric-hovered');
  if (lastCursorPos) {
    applyHoverAt(lastCursorPos, false);
  }
  if (state.expanded && state.breakdown) {
    requestAnimationFrame(reportBreakdownHeight);
  }
}

function findRowTarget(target: EventTarget | null): { id: string; part: RowPart } | null {
  if (!(target instanceof Element)) return null;
  const rowEl = target.closest<HTMLElement>('[data-row-id]');
  if (!rowEl) return null;
  const id = rowEl.dataset.rowId;
  if (!id) return null;
  const partEl = target.closest<HTMLElement>('[data-part]');
  const part = (partEl?.dataset.part as RowPart | undefined) ?? 'title';
  return { id, part };
}

window.addEventListener('pointermove', (e) => {
  if (resizing) {
    void invoke('hud_command', { cmd: 'move_resize' });
    return;
  }
  if (pointerDown) {
    const dist = Math.hypot(e.screenX - downX, e.screenY - downY);
    if (!dragging && dist >= 4) {
      dragging = true;
      pressedRow = null;
      void invoke('hud_command', { cmd: 'start_drag' });
    }
    if (dragging) {
      void invoke('hud_command', { cmd: 'move_drag' });
      return;
    }
  }
  applyHoverAt({ x: e.clientX, y: e.clientY }, true);
});

document.documentElement.addEventListener('mouseleave', () => {
  if (!dragging && !resizing) applyHoverAt(null, true);
});

appEl.addEventListener('pointerdown', (e) => {
  if (e.button !== 0) return;
  const el = e.target as HTMLElement | null;

  // Handle header control buttons
  const ctrlBtn = el?.closest<HTMLElement>('[data-cmd]');
  if (ctrlBtn) {
    const cmd = ctrlBtn.dataset.cmd!;
    if (cmd === 'menu') {
      void invoke('hud_command', { cmd: 'open_options' });
      return;
    }
    if (cmd === 'dismiss_detail') {
      void invoke('dismiss_detail');
      return;
    }
    if (cmd === 'zoom_in') {
      void invoke('hud_command', { cmd: 'zoom_step', value: 1 });
    } else if (cmd === 'zoom_out') {
      void invoke('hud_command', { cmd: 'zoom_step', value: -1 });
    } else {
      void invoke('hud_command', { cmd });
    }
    return;
  }

  if (e.clientX <= 7) {
    resizing = true;
    appEl.setPointerCapture(e.pointerId);
    void invoke('hud_command', { cmd: 'start_resize' });
    return;
  }

  pointerDown = true;
  dragging = false;
  downX = e.screenX;
  downY = e.screenY;
  pressedRow = findRowTarget(e.target);
  appEl.setPointerCapture(e.pointerId);
});

window.addEventListener('pointerup', (e) => {
  if (resizing) {
    resizing = false;
    if (appEl.hasPointerCapture(e.pointerId)) appEl.releasePointerCapture(e.pointerId);
    void invoke('hud_command', { cmd: 'end_resize' });
    return;
  }
  if (!pointerDown) return;
  pointerDown = false;
  if (appEl.hasPointerCapture(e.pointerId)) appEl.releasePointerCapture(e.pointerId);
  if (dragging) {
    dragging = false;
    void invoke('hud_command', { cmd: 'end_drag' });
    return;
  }
  const hitEl = document.elementFromPoint(e.clientX, e.clientY);
  const released = findRowTarget(hitEl ?? e.target);
  if (pressedRow && released && pressedRow.id === released.id && pressedRow.part === released.part) {
    void invoke('click_row', { rowId: pressedRow.id, part: pressedRow.part });
  }
  pressedRow = null;
});

appEl.addEventListener(
  'wheel',
  (e) => {
    if (!e.ctrlKey && !e.metaKey) return;
    e.preventDefault();
    wheelAccum += -e.deltaY;
    if (Math.abs(wheelAccum) >= 30) {
      void invoke('hud_command', { cmd: 'zoom_step', value: wheelAccum > 0 ? 1 : -1 });
      wheelAccum = 0;
    }
  },
  { passive: false },
);

window.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    void invoke('hud_command', { cmd: 'escape' });
  } else if (e.metaKey || e.ctrlKey) {
    if (e.key === '+' || e.key === '=') {
      e.preventDefault();
      void invoke('hud_command', { cmd: 'zoom_step', value: 1 });
    } else if (e.key === '-' || e.key === '_') {
      e.preventDefault();
      void invoke('hud_command', { cmd: 'zoom_step', value: -1 });
    } else if (e.key === '0') {
      e.preventDefault();
      void invoke('hud_command', { cmd: 'zoom_reset' });
    }
  }
});

async function init() {
  document.fonts.addEventListener('loadingdone', reportBreakdownHeight);
  await listen<PillState>('pill-state', (event) => {
    state = event.payload;
    render();
  });
  await listen<{ x: number; y: number } | null>('pill-cursor', (event) => {
    applyHoverAt(event.payload, false);
  });
  await invoke('frontend_ready', { label: 'pill' });
}

void init();
