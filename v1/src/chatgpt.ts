import { invoke } from '@tauri-apps/api/core';
import { when } from './limits';

type Window = { baseline: number | null; minutes: number; used: number; resetsAt: number | null };
type Sample = { localSpend: number | null; plan: string; observedAt: number; windows: Window[] };

function label(minutes: number) {
  if (minutes === 10080) return 'Weekly';
  return minutes % 60 === 0 ? minutes / 60 + '-hour' : minutes + '-minute';
}

function change(first: Sample, last: Sample, w: Window) {
  const start = first.windows.find((s) => s.minutes === w.minutes);
  if (!start || first.plan !== last.plan) return 'Plan changed';
  if (start.resetsAt !== w.resetsAt || start.used > w.used) return 'Window changed';
  if (!w.resetsAt) return 'Reset unknown';
  const points = Number((w.used - start.used).toFixed(2));
  return points ? points + (points === 1 ? ' point used' : ' points used') : 'No visible change';
}

// Price the observed local overlap at the rate frozen before Start. Preserve
// the reported total and never assign an unpriced call or reset to ChatGPT.
function split(first: Sample, last: Sample, w: Window) {
  const start = first.windows.find((s) => s.minutes === w.minutes);
  if (!start || first.plan !== last.plan || !w.resetsAt || start.resetsAt !== w.resetsAt ||
      start.used > w.used || last.localSpend === 0) return '';
  if (last.localSpend === null) return 'Split unavailable · unpriced Codex calls';
  if (!start.baseline) return 'Split unavailable · need more Codex history';
  const total = w.used - start.used;
  const local = 100 * last.localSpend / start.baseline;
  if (w.used === 100 || local > total + 1) return 'Split unavailable · usage does not reconcile';
  if (total === 0) return '';
  const codex = Math.min(total, local);
  const fmt = (v: number) => v < 0.5 ? '<1' : String(Math.round(v));
  return 'Est. ChatGPT ' + fmt(total - codex) + ' · local Codex ' + fmt(codex);
}

// The menu webview survives dismissal. Keep only two snapshots, in memory.
export class ChatgptSession {
  private first?: Sample;
  private last?: Sample;
  private expanded = false;
  private finished = false;
  private busy = false;
  private error = false;
  private timer?: number;
  private open = false;

  constructor(private box: HTMLElement, private redraw: () => void) {}

  get hasSample() { return !!this.first; }

  visible(open: boolean) {
    this.open = open;
    window.clearTimeout(this.timer);
    if (open && this.first && !this.finished) void this.read(false);
  }

  private async read(finish: boolean) {
    if (this.busy) return;
    window.clearTimeout(this.timer);
    this.busy = true;
    this.error = false;
    this.redraw();
    try {
      const sample = await invoke<Sample>('chatgpt_quota', { since: this.first?.observedAt ?? null });
      this.first ??= sample;
      this.last = sample;
      this.finished = finish;
    } catch {
      this.error = true;
    } finally {
      this.busy = false;
      if (this.open && this.first && !this.finished) {
        this.timer = window.setTimeout(() => void this.read(false), 60_000);
      }
      this.redraw();
    }
  }

  render(available: boolean) {
    const box = this.box;
    box.replaceChildren();
    box.hidden = !available && !this.expanded;
    if (box.hidden) return;
    const add = (parent: HTMLElement, tag: string, text: string, cls = '') => {
      const el = document.createElement(tag);
      el.className = cls;
      el.textContent = text;
      parent.append(el);
      return el;
    };
    const button = (parent: HTMLElement, text: string, click: () => void, cls = '') => {
      const btn = add(parent, 'button', text, cls) as HTMLButtonElement;
      btn.disabled = this.busy;
      btn.onclick = click;
      return btn;
    };
    if (!this.expanded) {
      button(box, 'Track ChatGPT session', () => {
        this.expanded = true;
        this.redraw();
      }, 'line link');
      return;
    }
    const panel = add(box, 'div', '', 'quota-panel');
    const head = add(panel, 'div', '', 'quota-line');
    add(head, 'b', this.finished ? 'Session summary' : 'ChatGPT + Codex');
    const { first, last } = this;
    if (first && last) {
      add(head, 'small', when(first.observedAt) + ' – ' + when(last.observedAt));
      for (const w of last.windows) {
        const line = add(panel, 'div', '', 'quota-line');
        add(line, 'span', label(w.minutes));
        add(line, 'b', Number((100 - w.used).toFixed(2)) + '% left');
        const detail = add(panel, 'div', '', 'quota-line detail');
        add(detail, 'span', change(first, last, w));
        if (w.resetsAt) add(detail, 'span', 'Resets ' + when(w.resetsAt, last.observedAt));
        const attribution = split(first, last, w);
        if (attribution) add(panel, 'div', attribution, 'quota-split');
      }
      add(panel, 'p', last.localSpend === 0
        ? 'Percentage points across all devices. No local Codex spend detected.'
        : 'Estimates in percentage points. Other devices and cloud work count toward ChatGPT.');
    } else {
      add(panel, 'p', 'Estimates ChatGPT usage by subtracting local Codex work from the shared allowance. Your signed-in Codex CLI checks with OpenAI when you start, reopen this menu, refresh or finish, and once a minute while the menu is open.');
    }
    if (this.error || this.busy) {
      const status = add(panel, 'p', this.busy ? 'Checking allowance…'
        : 'Couldn’t refresh. Check your Codex sign-in and connection.', 'quota-status');
      status.setAttribute('role', 'status');
    }
    const actions = add(panel, 'div', '', 'quota-actions');
    button(actions, this.first ? 'Clear' : 'Cancel', () => {
      window.clearTimeout(this.timer);
      this.first = this.last = undefined;
      this.finished = this.expanded = this.error = false;
      this.redraw();
    });
    if (!this.finished) {
      if (this.first) button(actions, 'Refresh', () => void this.read(false));
      button(actions, this.first ? 'Finish' : 'Start', () => void this.read(!!this.first), 'link');
    }
  }
}
