import { invoke } from '@tauri-apps/api/core';

interface AppBundleInfo {
  name: string;
  path: string;
}

const POLL_INTERVAL_MS = 500;
const STALE_TIP_DELAY_MS = 8000;
const CLOSE_AFTER_GRANT_MS = 1000;

const $ = <T extends HTMLElement>(selector: string): T => {
  const el = document.querySelector<T>(selector);
  if (!el) throw new Error(`Missing element: ${selector}`);
  return el;
};

const appNameEl = $<HTMLElement>('#app-name');
const dragCardEl = $<HTMLElement>('#drag-card');
const statusEl = $<HTMLElement>('#status');
const statusIconEl = $<HTMLElement>('#status-icon');
const statusTextEl = $<HTMLElement>('#status-text');
const staleTipEl = $<HTMLElement>('#stale-tip');

const closeHelper = () => {
  void invoke('close_access_helper').catch(() => {});
};

$<HTMLButtonElement>('#close').onclick = closeHelper;
$<HTMLButtonElement>('#open-settings').onclick = () => {
  void invoke('open_accessibility_settings').catch(() => {});
};
$<HTMLButtonElement>('#reveal-finder').onclick = () => {
  void invoke('reveal_app_in_finder').catch(() => {});
};
$<HTMLButtonElement>('#menu-only').onclick = () => {
  void invoke('tray_action', { action: 'menu_only' })
    .catch(() => {})
    .finally(closeHelper);
};

void invoke<AppBundleInfo>('app_bundle_info')
  .then((info) => {
    if (info?.name) {
      appNameEl.textContent = info.name;
    }
  })
  .catch(() => {});

// Position the transparent native AppKit drag view directly over #drag-card.
function syncDragCardRect() {
  const rect = dragCardEl.getBoundingClientRect();
  void invoke('set_drag_card_rect', {
    x: rect.x,
    y: rect.y,
    width: rect.width,
    height: rect.height,
  }).catch(() => {});
}

const resizeObserver = new ResizeObserver(() => syncDragCardRect());
resizeObserver.observe(dragCardEl);
window.addEventListener('resize', syncDragCardRect);
window.addEventListener('load', syncDragCardRect);
syncDragCardRect();

let granted = false;
const openedAt = Date.now();

async function pollAccessStatus() {
  if (granted) return;
  try {
    const [trusted] = await invoke<[boolean, boolean, boolean]>('access_status');
    if (trusted) {
      granted = true;
      window.clearInterval(pollTimer);
      statusEl.classList.add('granted');
      statusIconEl.textContent = '✓';
      statusTextEl.textContent = 'Access granted';
      staleTipEl.hidden = true;
      window.setTimeout(closeHelper, CLOSE_AFTER_GRANT_MS);
      return;
    }
  } catch {
    // Ignore transient IPC errors while polling.
  }
  if (Date.now() - openedAt >= STALE_TIP_DELAY_MS) {
    staleTipEl.hidden = false;
  }
}

const pollTimer = window.setInterval(() => {
  void pollAccessStatus();
}, POLL_INTERVAL_MS);

void pollAccessStatus();
