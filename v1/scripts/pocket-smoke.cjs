// Optional offline test of compiled web assets. No desktop profile or remote requests.
const { chromium } = require('playwright-core');
const path = require('node:path');
const assert = require('node:assert');
(async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROMIUM_PATH,
    args: ['--disable-background-networking'],
  });
  try {
    const errors = [],
      repo = path.resolve(__dirname, '../dist');
    const p = await browser.newPage({ viewport: { width: 336, height: 300 }, deviceScaleFactor: 2 });
    p.setDefaultTimeout(2000);
    p.on('pageerror', (e) => {
      console.log(e.message);
      errors.push(e.message);
    });
    await p.route('**/*', (r) => {
      const u = new URL(r.request().url());
      if (u.host !== 'bubble.test') return r.abort();
      return r.fulfill({ path: repo + (u.pathname === '/' ? '/index.html' : u.pathname) });
    });
    await p.addInitScript(() => {
      window.handlers = {};
      window.commands = [];
      window.__TAURI_INTERNALS__ = {
        transformCallback: (cb) => cb,
        invoke: async (cmd, o) => {
          if (cmd === 'plugin:event|listen') window.handlers[o.event] = o.handler;
          if (cmd === 'hud_command' && o.cmd === 'detail_height') window.reported = o.value;
          if (cmd === 'frontend_ready') window.ready = true;
          window.commands.push([cmd, o]);
        },
      };
    });
    await p.goto('https://bubble.test/');
    await p.waitForFunction(() => window.ready);
    await p.evaluate(() => document.fonts.ready);
    const row = {
      id: 'a',
      title: 'Thread',
      current: true,
      contextTokens: 166348,
      contextWindow: 258400,
      amount: '$10.67',
      tokenTone: 'mint',
      cacheIdle: false,
      cacheWarnPercent: null,
      cacheHitPercent: 96,
      agentCount: 1,
      latest: { input: 166348, cached: 164480, ts: 1, model: 'gpt-6.3-astra', rewriteExtra: 1.58 },
    };
    const b = {
      title: 'Spend',
      total: '$10.67',
      lifetime: '$41.87',
      model: 'gpt-6.3-astra',
      calls: '74 calls',
      cacheHitPercent: 96,
      cacheMissOverhead: 2.39,
      costSplit: { uncached: 2.52, cached: 4.53, output: 3.22, subagents: 0.4 },
      drivers: [{ cost: 0.95, label: 'Low cache reuse · 117k', ts: Date.now() / 1000 }],
      tokens: [],
      turns: [0.99, 2.15],
      subagents: [{ id: '1', role: 'Inspector', detail: '$0.40' }],
    };
    const other = { ...row, id: 'b', title: 'Second Windows chat', current: false, amount: '$62.10' };
    const state = {
      expanded: false,
      provider: 'codex',
      order: 'Cost',
      rows: [row, other],
      activeDetailRowId: null,
      headerTotal: '$72.77',
      appearance: { theme: 'dark', opaque: true },
      zoom: 1,
      breakdown: b,
    };
    const emit = async (w, h) => {
      await p.setViewportSize({ width: w, height: h });
      const height = await p.evaluate(async (payload) => {
        window.reported = 0;
        window.handlers['pill-state']({ payload });
        await document.fonts.ready;
        await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
        return window.reported;
      }, state);
      if (state.expanded) {
        assert(height > 90);
        await p.setViewportSize({ width: w, height });
      }
    };
    const check = async (label) => {
      const overflow = await p.evaluate(() =>
        [
          ...document.querySelectorAll(
            '.price-stack>*,.token-stack>*,.twin,.twin-line,.pill-shell,.pocket,.kv,.tools,.cache-info,.mixlabels,.category',
          ),
        ]
          .filter(
            (el) =>
              el.clientWidth > 0 &&
              (el.scrollWidth > el.clientWidth + 1 || el.scrollHeight > el.clientHeight + 1),
          )
          .map((el) => [el.className, el.scrollWidth, el.clientWidth, el.scrollHeight, el.clientHeight]),
      );
      if (overflow.length) errors.push([label, overflow]);
    };
    for (const [i, provider] of ['codex', 'claude', 'antigravity'].entries()) {
      state.provider = provider;
      state.appearance.theme = i === 2 ? 'light' : 'dark';
      row.cacheWarnPercent = i === 1 ? 5 : null;
      row.cacheIdle = i === 2;
      row.latest.cached = i === 1 ? 8800 : 164480;
      b.model = ['gpt-6.3-astra', 'claude-opus-5-5', 'gemini-4-neon'][i];
      for (const zoom of [1, 0.8, 1.4]) {
        state.zoom = zoom;
        state.expanded = false;
        await emit(Math.round((i ? 252 : 164) * zoom), Math.round(27 * zoom) + Math.round(6 * zoom) * 2);
        await check([provider, zoom, 'pill']);

        state.expanded = true;
        await emit(Math.round((i ? 310 : 336) * zoom), 320);
        await check([provider, zoom, 'panel']);

        if (i === 0 && zoom === 1) {
          await p.mouse.click(245, 51);
          assert(await p.locator('.thread-entry').isVisible());
          await p.mouse.click(70, 81);
          assert(
            await p.evaluate(() =>
              commands.some(([c, o]) => c === 'click_row' && o.rowId === 'b' && o.part === 'title'),
            ),
          );
          await p.locator('.back').click();
          for (const v of ['agents', 'mix', 'history', 'drivers', 'cache']) {
            await p
              .locator('[data-page="' + v + '"]')
              .first()
              .click();
            await p.locator('.back').click();
          }
          await p.mouse.click(55, 18);
          assert(
            await p.evaluate(() =>
              commands.some(([c, o]) => c === 'click_row' && o.rowId === 'a' && o.part === 'price'),
            ),
          );
        }
      }
    }
    state.partial = true;
    state.headerTotal = '$1234.56';
    row.partial = true;
    row.amount = '$1001.24';
    row.tokenFill = 0.66;
    row.contextWindow = null;
    for (const width of [196, 284]) {
      row.cacheIdle = width === 284;
      state.expanded = false;
      state.zoom = 1;
      await emit(width, 39);
      await check(['large', width]);
      assert.equal(await p.locator('.meter i').evaluate((e) => e.style.height), '66%');
      state.expanded = true;
      await emit(310, 355);
      await check(['large expanded', width]);
    }
    state.partial = false;
    row.partial = false;
    state.headerTotal = '—';
    row.amount = '—';
    row.latest = null;
    row.cacheIdle = false;
    row.contextTokens = null;
    b.costSplit = null;
    b.total = '—';
    b.cacheHitPercent = null;
    b.cacheMissOverhead = null;
    b.drivers = [];
    await emit(336, 300);
    await check('unknown');
    assert((await p.locator('body').innerText()).includes('Pricing unavailable'));
    assert.deepEqual(errors, []);
    console.log('PASS Twin stacks, Pocket, navigation, fallback and pricing states');
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
