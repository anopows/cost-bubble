import { applyAppearance } from './appearance';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { DisplayRow, PillState, RowPart, TONE_COLORS } from './types';

const appEl = document.getElementById('app')!;

let state: PillState | null = null;
let wheelAccum = 0;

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

function signalBarsSvg(row: DisplayRow): string {
  const fillColor = TONE_COLORS[row.tokenTone] ?? TONE_COLORS.mint;
  const fillFraction = Math.max(0, Math.min(1, row.tokenFill));
  const hasAgents = row.agentCount > 0;
  const bars: string[] = [];

  for (let i = 0; i < 4; i++) {
    const rawH = 4 + i * 3;
    const h = hasAgents ? rawH * 0.78 : rawH;
    const x = i * 4.5;
    // Flip Y from bottom-left (Swift) to top-left (SVG viewBox 0 0 17 15)
    const bottomY = hasAgents ? 15 - 4 : 15 - 1;
    const y = bottomY - h;
    const portion = Math.min(1, Math.max(0, fillFraction * 4 - i));
    bars.push(
      `<rect x="${x.toFixed(2)}" y="${y.toFixed(2)}" width="2.8" height="${h.toFixed(2)}" rx="1" fill="rgba(var(--fg-rgb),0.20)" />`,
    );
    if (portion > 0) {
      const fh = h * portion;
      const fy = bottomY - fh;
      bars.push(
        `<rect x="${x.toFixed(2)}" y="${fy.toFixed(2)}" width="2.8" height="${fh.toFixed(2)}" rx="1" fill="${fillColor}" />`,
      );
    }
  }

  const dots = Math.min(4, row.agentCount);
  for (let i = 0; i < dots; i++) {
    const cx = i * 4.5 + 1.4;
    const cy = 15 - 1.4;
    bars.push(`<circle cx="${cx.toFixed(2)}" cy="${cy.toFixed(2)}" r="1.4" fill="var(--sub-dot)" />`);
  }

  return `<svg viewBox="0 0 17 15" aria-hidden="true">${bars.join('')}</svg>`;
}

function render(): void {
  if (!state) return;
  applyAppearance(state.appearance);
  document.documentElement.style.setProperty('--z', String(state.zoom));

  const headerHtml = state.expanded
    ? `<div class="pill-header">
        <div class="header-text" aria-description="Today’s total spend across all sessions in this app.">
          ${
            state.notice
              ? `<span class="header-notice">${esc(state.notice)}</span>`
              : `<span class="header-amount digits">${esc(state.headerTotal)}</span><span class="header-suffix">${esc(state.headerSuffix)}</span>`
          }
        </div>
        <div class="header-controls">
          <button class="ctrl-btn order-btn" data-cmd="toggle_order" aria-label="Change session order (currently ${esc(state.order)})">⇅ ${esc(state.order)}</button>
          <button class="ctrl-btn icon-btn" data-cmd="zoom_out" aria-label="Zoom out">−</button>
          <button class="ctrl-btn icon-btn" data-cmd="zoom_in" aria-label="Zoom in">+</button>
          <button class="ctrl-btn menu-btn" data-cmd="menu" aria-label="List options">≡</button>
          <button class="ctrl-btn icon-btn" data-cmd="close_list" aria-label="Collapse list">×</button>
        </div>
      </div>`
    : '';

  const rowsHtml = state.rows
    .map((row) => {
      const priceActive = state!.activeDetailRowId === row.id && state!.activeDetailPart === 'price';
      const tokensActive = state!.activeDetailRowId === row.id && state!.activeDetailPart === 'tokens';
      const priceClass = `row-price digits ${row.current ? 'current' : 'other'}${row.burnHot ? ' hot' : ''}${priceActive ? ' active' : ''}`;
      const barsClass = `row-bars${tokensActive ? ' active' : ''}`;
      const toneColor = TONE_COLORS[row.tokenTone] ?? TONE_COLORS.mint;
      return `<div class="chat-row" data-row-id="${esc(row.id)}" style="opacity:${row.opacity.toFixed(3)}">
        ${row.burnHot ? `<span class="burn-dot"></span>` : ''}
        <span class="${priceClass}" data-part="price" aria-description="${esc(row.tooltip)}">${esc(row.amount)}</span>
        <span class="${barsClass}" data-part="tokens">${signalBarsSvg(row)}</span>
        ${
          row.inlineTokens
            ? `<span class="row-inline-tokens digits" data-part="tokens" style="color:${toneColor}">${esc(row.inlineTokens)}</span>`
            : ''
        }
        ${row.current && row.showArrow ? `<span class="row-arrow">▸</span>` : ''}
        <span class="row-title${row.current ? ' current' : ''}" data-part="title">${esc(row.title)}</span>
        ${
          row.cacheWarnPercent !== null
            ? `<span class="row-cache-badge digits" aria-description="Low cache hit rate (${row.cacheWarnPercent}%)">cache ${row.cacheWarnPercent}%</span>`
            : ''
        }
      </div>`;
    })
    .join('');

  appEl.innerHTML = `<div class="pill-shell${state.expanded ? ' expanded' : ''}" id="pill-shell">
    <div class="resize-edge" id="resize-edge"></div>
    ${headerHtml}
    <div class="rows-wrap">${rowsHtml}</div>
  </div>`;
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
  await listen<PillState>('pill-state', (event) => {
    state = event.payload;
    render();
  });
  await invoke('frontend_ready', { label: 'pill' });
}

void init();
