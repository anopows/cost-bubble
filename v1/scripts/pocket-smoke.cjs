// Optional offline test of compiled web assets. No desktop profile or remote requests.
const { chromium, webkit } = require('playwright-core');
const path = require('node:path');
const assert = require('node:assert');
(async () => {
  const browser = process.env.WEBKIT_PATH
    ? await webkit.launch({ executablePath: process.env.WEBKIT_PATH })
    : await chromium.launch({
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
      daily: true,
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
      cache: [],
      tokens: [],
      turns: [0.99, 2.15],
      subagents: [{ id: '1', role: 'Inspector', detail: '$0.40' }],
    };
    const other = { ...row, id: 'b', title: 'Second Windows chat', current: false, amount: '$62.10' };
    const state = {
      expanded: false,
      composer: false,
      inline: false,
      minimized: false,
      stripOffset: 0,
      opensUp: false,
      provider: 'codex',
      order: 'Cost',
      rows: [row, other],
      activeDetailRowId: null,
      activeDetailPart: null,
      headerTotal: '$72.77',
      appearance: { theme: 'dark', opaque: true },
      zoom: 1,
      breakdown: b,
    };
    const emit = async (w, h) => {
      // On hover the webview must measure at full width before native resize.
      state.width = w;
      if (!state.expanded) {
        state.compactWidth = w;
        await p.setViewportSize({ width: w, height: h });
      }
      const before = state.expanded && p.viewportSize().height <= 68 ? await p.screenshot() : null;
      const height = await p.evaluate(async (payload) => {
        window.reported = 0;
        const existing = document.querySelector('.twin');
        window.priorHeader = existing;
        window.priorX = existing?.querySelector('.price-stack, .strip-price')?.getBoundingClientRect().x;
        window.tokenX = existing?.querySelector('.token-stack, .strip-tokens')?.getBoundingClientRect().x;
        window.handlers['pill-state']({ payload });
        await document.fonts.ready;
        await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
        return window.reported;
      }, state);
      if (state.expanded) {
        assert(height > (state.rows[0].id === "__idle__" ? 40 : 90));
        if (before) {
          const prepared = await p.screenshot();
          assert(
            before.equals(prepared),
            'compact frame changed during measurement at ' + state.provider + ' ' + state.zoom,
          );
          assert.equal(await p.locator('#natural').evaluate((e) => e.offsetWidth), w - 2);
          assert.equal(
            await p.locator('.pill-shell').evaluate((e) => e.offsetWidth),
            state.compactWidth,
          );
        }
        await p.setViewportSize({ width: w, height });
        assert.equal(
          await p.locator('#natural').evaluate((e) => Math.ceil(e.getBoundingClientRect().height) + 2),
          height,
        );
      }
    };
    // Check the command emitted on release, then mirror the native detail selection.
    const select = async (selector, id, part, panelWidth = state.width) => {
      await p.evaluate(() => { window.commands.length = 0; });
      await p.locator(selector).click();
      assert.deepEqual(await p.evaluate(() => commands.find(([c]) => c === 'click_row')),
        ['click_row', {rowId: id, part}]);
      state.activeDetailRowId = id;
      state.activeDetailPart = part;
      state.expanded = true;
      await emit(panelWidth, 300);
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
    for (const [i, provider] of ['codex', 'claude', 'antigravity', 't3code'].entries()) {
      state.provider = provider;
      state.appearance.theme = i === 2 ? 'light' : 'dark';
      row.cacheWarnPercent = i === 1 ? 5 : null;
      row.cacheIdle = i === 2;
      row.latest.cached = i === 1 ? 8800 : 164480;
      b.model = ['gpt-6.3-astra', 'claude-opus-5-5', 'gemini-4-neon', 'gpt-6.3-astra'][i];
      for (const zoom of [1, 0.8, 1.4]) {
        state.zoom = zoom;
        state.expanded = false;
        state.activeDetailRowId = state.activeDetailPart = null;
        await emit(Math.round((row.cacheIdle || row.cacheWarnPercent !== null ? 252 : 164) * zoom), Math.round(27 * zoom) + Math.round(6 * zoom) * 2);
        await check([provider, zoom, 'pill']);

        state.expanded = true;
        await emit(Math.round((i ? 310 : 336) * zoom), 320);
        await check([provider, zoom, 'panel']);
        if (i === 0 && zoom === 1) {
          assert.equal(await p.locator('.release').count(), 0);
          state.update = '3.2.0';
          await emit(state.width, 320);
          await p.click('.release');
          assert(await p.evaluate(() => commands.some(([c]) => c === 'update_action')));
          state.update = null;
          await emit(state.width, 320);
          assert.equal(await p.locator('.release').count(), 0);
        }
        assert(await p.evaluate(() => window.priorHeader === document.querySelector('.twin')));
        const delta = await p.evaluate(
          () => document.querySelector('.price-stack').getBoundingClientRect().x - window.priorX,
        );
        assert(Math.abs(delta) < 1, 'cost moved on hover: ' + delta);
        const tokenDelta = await p.evaluate(
          () => document.querySelector('.token-stack').getBoundingClientRect().x - window.tokenX,
        );
        assert(Math.abs(tokenDelta) < 1, 'token count moved on hover: ' + tokenDelta);
        assert.equal(await p.locator('.cache-info .kv:last-child b').innerText(), '$2.39');
        assert(!(await p.locator('.cache-info').innerText()).includes('included'));

        if (i === 0 && zoom === 1) {
          await p.locator('.cache-info').click();
          assert((await p.locator('.pocket').innerText()).includes('Already in the 24-hour total'));
          await p.locator('.back').click();
          await select('.summary [data-part="today"]', 'a', 'today');
          assert.equal(await p.locator('.thread-entry').count(), 2);
          assert.equal(await p.locator('.current').innerText(), 'Current');
          await p.locator('.thread-entry[data-row-id="b"] .thread-title').click();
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
          await select('.price-stack [data-part="price"]', 'a', 'price');
          assert((await p.locator('.pocket').innerText()).includes('Uncached'));
          await select('.meter', 'a', 'tokens');
          assert((await p.locator('.pocket').innerText()).includes('Remaining'));
          await select('.price-stack [data-part="today"]', 'a', 'today');
          await select('.thread-entry[data-row-id="b"] .thread-hit', 'b', 'cache');
          assert((await p.locator('.pocket').innerText()).includes('Cache · Second Windows chat'));
          await select('.thread-nav [data-part="today"]', 'a', 'today');
          await select('.thread-entry[data-row-id="b"] [data-part="price"]', 'b', 'price');
          assert((await p.locator('.pocket').innerText()).includes('$62.10'));
        } else if ((i === 1 || i === 2) && zoom === 1) {
          await select('.alert', 'a', 'cache');
          assert((await p.locator('.pocket').innerText()).includes('Cache hits, 24h'));
        }
      }
    }
    // A collapse before the scheduled frame must cancel the stale measurement.
    assert.equal(
      await p.evaluate(async (payload) => {
        window.reported = 0;
        window.handlers['pill-state']({ payload });
        window.handlers['pill-state']({ payload: { ...payload, expanded: false } });
        await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
        return window.reported;
      }, state),
      0,
    );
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
    state.composer = true;
    state.opensUp = true;
    state.provider = 'codex';
    state.headerTotal = '$15.80';
    row.amount = '$1.17';
    for (const z of [1, 0.8, 1.4]) {
      state.zoom = z;
      state.appearance.theme = z === 0.8 ? 'light' : 'dark';
      for (const limit of [258400, null]) {
        row.contextTokens = 55000;
        row.contextWindow = limit;
        row.cacheIdle = limit !== null;
        row.cacheWarnPercent = null;
        state.expanded = false;
        const width = Math.round(420 * z);
        const height = Math.round(36 * z);
        await emit(width, height);
        await check(['composer', z, limit]);
        const text = await p.locator('.strip-tokens').innerText();
        assert(text.includes('55k') && (limit ? text.includes('258k') && text.includes('21%') : !text.includes('%')));
        if (row.cacheIdle) assert((await p.locator('.strip-cache').innerText()).includes('Cache idle'));
        state.expanded = true;
        await emit(width, 300);
        await check(['composer expanded', z, limit]);
        const strip = await p.locator('.twin-line').boundingBox();
        assert(Math.abs(strip.y + strip.height - p.viewportSize().height + 1) < 1);
        assert(await p.locator('.strip-tools [data-cmd="close_list"]').isVisible());
        if (z === 1 && limit) {
          const menu = p.locator('.strip-tools [data-cmd="menu"]');
          const opens = () => p.evaluate(() =>
            commands.filter(([c, o]) => c === 'hud_command' && o.cmd === 'open_options').length);
          await menu.hover();
          await p.mouse.down();
          assert.equal(await opens(), 0);
          await p.mouse.up();
          assert.equal(await opens(), 1);
          await menu.click();
          assert.equal(await opens(), 2);
        }
      }
    }
    state.expanded = false;
    state.zoom = 1;
    row.amount = '$1001.24';
    state.headerTotal = '$1234.56';
    row.contextTokens = 258400;
    row.contextWindow = 258400;
    row.partial = state.partial = true;
    row.cacheWarnPercent = 12;
    await emit(420, 36);
    await check('wide composer');
    assert((await p.locator('.strip-tokens').innerText()).includes('100%'));
    row.latest = { input: 100, cached: 75, model: 'test', rewriteExtra: null };
    b.costSplit = { uncached: 0.08, cached: 0.04, output: 0.06, subagents: 0 };
    await emit(420, 36);
    await select('.strip-price [data-part="today"]', 'a', 'today');
    assert.equal(await p.locator('.thread-entry').count(), 2);
    state.rows.push(...Array.from({length: 35}, (_, i) => ({...other, id: 'extra-' + i})));
    await emit(420, 300);
    assert.equal(await p.locator('.thread-entry').count(), 37);
    assert(await p.locator('.thread-list').evaluate(e => e.scrollHeight > e.clientHeight));
    await select('[data-row-id="extra-34"] [data-part="price"]', 'extra-34', 'price');
    await select('.strip-tokens strong', 'a', 'tokens');
    assert((await p.locator('.pocket').innerText()).includes('100%'));
    await select('.strip-cache', 'a', 'cache');
    assert((await p.locator('.pocket').innerText()).includes('75%'));
    await select('.strip-price [data-part="price"]', 'a', 'price');
    assert((await p.locator('.pocket').innerText()).includes('Chat cost'));
    const overview = async (action) => {
      await p.evaluate(() => { window.commands.length = 0; });
      await action();
      assert(await p.evaluate(() => commands.some(([c]) => c === 'dismiss_detail')));
      state.activeDetailRowId = state.activeDetailPart = null;
      await emit(state.width, 300);
      assert.equal(await p.locator('.return-slot:visible,.twin [aria-pressed=true]').count(), 0);
    };
    await overview(() => p.locator('.back').click());
    assert(await p.locator('.spendbar').evaluate(e =>
      Math.abs(e.lastElementChild.getBoundingClientRect().right - e.getBoundingClientRect().right) < 1));
    // The back bar and strip are neighbors in either expansion direction.
    const checkBar = async () => {
      const strip = await p.locator('.twin-line').boundingBox();
      const bar = await p.locator('.return-slot').boundingBox();
      const edge = state.opensUp ? p.viewportSize().height - strip.y - strip.height : strip.y;
      assert(Math.abs(edge - 1) < 1, 'strip moved away from the editor');
      assert(Math.abs(state.opensUp ? bar.y + bar.height - strip.y : strip.y + strip.height - bar.y) < 1,
        'return bar moved away from the strip');
    };
    row.partial = state.partial = false;
    row.cacheWarnPercent = null;
    row.amount = '$8.00';
    state.headerTotal = '$32.77';
    row.contextTokens = 150000;
    row.latest = { input: 150000, cached: 144000, model: 'test', rewriteExtra: 1.58 };
    b.tokens = [{label: 'Input', value: '2,650,000'}, {label: 'Output', value: '38,400'}];
    b.costSplit = { uncached: 3.20, cached: 2.40, output: 2, subagents: 0.40 };
    b.cacheHitPercent = 94;
    b.cacheMissOverhead = 3.04;
    b.cache = [{ label: 'Cache read', value: '2,491,000' }];
    b.lifetime = '$41.87';
    b.model = 'gpt-6.3-astra';
    b.total = '$8.00';
    b.calls = '42 calls';
    await emit(420, 300);
    for (const part of ['tokens', 'cache', 'price', 'today']) {
      const target = '.twin [data-part="' + part + '"]';
      await select(target, 'a', part);
      await checkBar();
      await check(['return bar', part]);
      assert.equal(await p.locator(target).getAttribute('aria-pressed'), 'true');
      if (part === 'tokens') {
        assert((await p.locator('.capacity').innerText()).includes((108400).toLocaleString()));
        assert.equal(await p.locator('.ticks .filled').count(), 29);
        assert((await p.locator('.usage').innerText()).includes('2,650,000'));
        row.contextTokens = 238000;
        await emit(420, 300);
        assert.equal(await p.locator('.high .ticks .filled').count(), 46);
        row.contextWindow = null;
        await emit(420, 300);
        assert.equal(await p.locator('.ticks').count(), 0);
        assert((await p.locator('.pocket').innerText()).includes('Unknown'));
        row.contextWindow = 258400;
        row.contextTokens = 150000;
      }
      if (part === 'today') {
        await p.setViewportSize({width: 420, height: 214});
        await checkBar();
        await p.locator('.pill-shell').evaluate(e => e.scrollTo(0, e.scrollHeight));
        await checkBar();
      }
      await overview(() => p.locator(target).click());
    }
    await select('.strip-price [data-part="today"]', 'a', 'today');
    await select('[data-row-id="extra-34"] [data-part="price"]', 'extra-34', 'price');
    assert((await p.locator('.panel-title').innerText()).includes(other.title));
    await select('.strip-price [data-part="today"]', 'a', 'today');
    await select('[data-row-id="extra-34"] [data-part="cache"]', 'extra-34', 'cache');
    await overview(() => p.evaluate(() => window.handlers['pill-escape']({})));
    assert((await p.locator('.summary').innerText()).includes('This chat'));
    await p.locator('.context-link').click();
    assert(await p.locator('.capacity').isVisible());
    await p.keyboard.press('Escape');
    assert(await p.locator('.summary').isVisible());
    await p.evaluate(() => window.handlers['pill-escape']({}));
    assert(await p.evaluate(() => commands.some(([c, o]) => c === 'hud_command' && o.cmd === 'close_list')));
    state.opensUp = false;
    await select('.strip-tokens', 'a', 'tokens');
    await checkBar();
    await overview(() => p.locator('.back').click());
    state.opensUp = true;
    // Mirror the 288 point composer and tighter or zoomed layouts. The panel
    // can extend to either side while the compact targets stay in place.
    state.minimized = true;
    state.rows.length = 2;
    for (const [w, z, offset] of [[260, 1, 76], [204, 1, 20], [188, 1.4, 0], [364, 1.4, 106]]) {
      state.expanded = false;
      state.zoom = z;
      state.stripOffset = 0;
      state.activeDetailRowId = state.activeDetailPart = null;
      await emit(w, Math.round(30 * z));
      await check(['minimized', w, z]);
      assert.equal(await p.locator('.twin button').count(), 4);
      state.expanded = true;
      state.stripOffset = offset;
      await emit(Math.round(336 * z), 300);
      const strip = await p.locator('.twin-line').boundingBox();
      assert(Math.abs(strip.x - 1 - offset) < 1);
      assert(Math.abs(strip.y + strip.height - p.viewportSize().height + 1) < 1);
      for (const part of ['today', 'price', 'tokens', 'cache']) {
        await select('.twin [data-part="' + part + '"]', 'a', part);
      }
    }
    state.minimized = false;
    state.stripOffset = 0;
    row.id = '__idle__';
    row.daily = false;
    row.current = false;
    row.contextTokens = row.contextWindow = row.cacheWarnPercent = null;
    state.breakdown = null;
    for (const zoom of [1, 0.8, 1.4]) {
      state.zoom = zoom;
      state.expanded = false;
      state.activeDetailRowId = state.activeDetailPart = null;
      state.partial = zoom === 1.4;
      state.headerTotal = state.partial ? '$1234.56' : '$27.67';
      const width = Math.round((state.partial ? 144 : 112) * zoom);
      state.stripOffset = 0;
      for (const [provider, label] of [['claude', 'Claude Code'], ['antigravity', 'Antigravity'], ['t3code', 'T3 Code'], ['codex', 'Codex']]) {
        state.provider = provider;
        await emit(width, Math.round(26 * zoom));
        await check(['new chat', provider, zoom]);
        assert((await p.locator('.twin').getAttribute('aria-label')).startsWith(label + ' ·'));
      }
      const text = await p.locator('.twin').innerText();
      assert(text.includes(state.headerTotal) && text.includes('24h'));
      assert(!/New chat|Cache|—|%/.test(text));
      state.expanded = true;
      state.stripOffset = Math.round(336 * zoom) - width;
      await emit(Math.round(336 * zoom), 140);
      await check(['new chat expanded', zoom]);
      const strip = await p.locator('.twin-line').boundingBox();
      assert(Math.abs(strip.x + strip.width - p.viewportSize().width + 1) < 1);
      assert((await p.locator('.summary').innerText()).includes('Chats, last 24h'));
      await select('.twin', '__idle__', 'today');
      assert(await p.locator('.thread-entry').isVisible());
    }
    row.id = 'a';
    row.current = true;
    row.contextTokens = 55000;
    row.contextWindow = 258400;
    state.expanded = false;
    state.zoom = 1;
    await emit(420, 36);
    assert(await p.locator('.strip-tokens').isVisible());
    // Composer controls can change width independently of the panel.
    state.provider = 'codex';
    state.inline = true;
    state.stripOffset = 0;
    state.activeDetailRowId = state.activeDetailPart = null;
    row.id = '__idle__';
    row.current = false;
    row.latest = row.contextTokens = null;
    row.partial = state.partial = false;
    state.headerTotal = '…';
    await emit(134, 26);
    assert.equal(await p.locator('.signal-ring').evaluate(el => getComputedStyle(el).opacity), '0');
    await p.waitForTimeout(430);
    assert.equal(await p.locator('.signal-ring').evaluate(el => getComputedStyle(el).opacity), '1');
    state.headerTotal = '$0.00';
    await emit(134, 26);
    assert.equal(await p.locator('.signal').innerText(), '24h');
    state.headerTotal = '$28.90';
    await emit(60, 26);
    await check('narrow draft');
    await emit(134, 26);
    assert(await p.locator('.signal-chart').isVisible());
    assert.match(await p.locator('.signal').innerText(), /28.90/);
    assert.equal(await p.locator('.pill-shell').evaluate(e => getComputedStyle(e).backgroundColor), 'rgba(0, 0, 0, 0)');
    state.stripOffset = 143;
    await select('.signal', '__idle__', 'today', 420);
    assert(await p.locator('.thread-list').isVisible());
    state.expanded = false;
    state.stripOffset = 0;
    row.id = 'a';
    row.current = true;
    row.amount = '…';
    await emit(310, 28);
    assert(await p.locator('.signal-line').isVisible());
    assert.equal(await p.locator('.signal').innerText(), '');
    row.contextTokens = 55000;
    state.activeDetailRowId = state.activeDetailPart = null;
    state.breakdown = b;
    state.stripOffset = 0;
    row.amount = '$2.04';
    row.partial = state.partial = false;
    row.cacheIdle = false;
    row.contextWindow = 998000;
    row.latest = { input: 62000, cached: 61256, model: 'test', rewriteExtra: null };
    // The editor toolbar center is 13 pt below the window's top edge.
    for (const [provider, width] of [['codex', 310], ['claude', 233], ['antigravity', 310], ['t3code', 310]]) {
      state.provider = provider;
      for (const zoom of [1, 0.8, 1.4]) {
        state.zoom = zoom;
        await emit(width, 28);
        const layout = await p.locator('.strip-tokens').evaluate(el => {
          const box = el.getBoundingClientRect();
          const bar = getComputedStyle(el, '::after');
          return {
            size: parseFloat(getComputedStyle(el).fontSize),
            center: box.y + box.height / 2,
            bottom: box.bottom - parseFloat(bar.bottom),
            gap: -parseFloat(bar.bottom) - parseFloat(bar.height),
          };
        });
        if (zoom === 1) assert.equal(layout.size, 13.5);
        assert(Math.abs(layout.center - 14) < 0.1);
        assert.equal(layout.gap, 3);
        assert(layout.bottom <= 27, JSON.stringify(layout));
      }
    }
    state.zoom = 1;
    state.provider = 'codex';
    for (const w of [310, 210, 139, 60]) {
      for (const used of [62000, 918000, 998000]) {
        row.contextTokens = used;
        row.cacheWarnPercent = used === 998000 ? 25 : null;
        row.latest.cached = used === 998000 ? 15500 : 61256;
        await emit(w, 28);
        await check(['inline', w, used]);
        const chip = p.locator('.usage-chip');
        if (w === 60 && used === 998000) {
          assert.equal(await chip.locator('.strip-fallback').innerText(), '2');
          assert(await chip.evaluate(el => parseFloat(getComputedStyle(el).fontSize) >= 11));
          continue;
        }
        assert((await chip.innerText()).includes('$2.04'));
        const sizes = await chip.locator('.strip-price, .used, .strip-cache span, small')
          .evaluateAll(nodes => nodes.map(el => getComputedStyle(el).fontSize));
        assert.equal(new Set(sizes).size, 1, 'Underline values and labels share one size');
        assert.equal(await chip.locator('.strip-tokens svg').isVisible(), used >= 918000);
        assert.equal(await chip.locator('.critical').isVisible(), used === 998000);
        assert.equal(await chip.locator('.strip-cache svg').isVisible(), used === 998000);
        if (w >= 139) assert(await chip.locator('.used').isVisible());
        assert.equal(await chip.locator('.strip-cache span').isVisible(), w >= 139);
        assert.equal(await chip.locator('.strip-tokens small').isVisible(), w === 310);
        assert.equal(await p.locator('.pill-shell').evaluate(e => getComputedStyle(e).backgroundColor),
          'rgba(0, 0, 0, 0)');
        if (w >= 139) {
          const bar = await chip.locator('.strip-tokens').evaluate(e => ({
            height: getComputedStyle(e, '::after').height,
            fill: parseFloat(e.style.getPropertyValue('--fill')),
          }));
          assert.equal(bar.height, '2px');
          assert(Math.abs(bar.fill - 100 * used / row.contextWindow) < .01);
          assert.equal(await chip.locator('.strip-cache span').innerText(), used === 998000 ? '25%' : '98.8%');
        }
      }
    }
    row.amount = '$17.88';
    for (const [provider, width] of [['claude', 234], ['antigravity', 310], ['t3code', 310]]) {
      state.provider = provider;
      row.contextWindow = 200000;
      row.latest.input = 200000;
      const chip = p.locator('.usage-chip');
      for (const warn of [false, true]) {
        row.contextTokens = warn ? 188000 : 128000;
        row.latest.cached = warn ? 38000 : 199000;
        row.cacheWarnPercent = warn ? 19 : null;
        await emit(width, 28);
        await check([provider, width, warn]);
        assert.equal(await chip.locator('.used').innerText(), warn ? '188k' : '128k');
        assert.equal(await chip.locator('.strip-cache span').innerText(), warn ? '19%' : '99.5%');
        assert.equal(await chip.locator('.caution svg').count(), warn ? 2 : 0);
        if (!warn) {
          assert(await chip.locator('.strip-cache small').isVisible(), provider);
          assert.equal(await chip.locator('.strip-tokens small').isVisible(), provider !== 'claude');
        }
      }
      state.stripOffset = (420 - width) / 2;
      await select('.usage-chip', 'a', 'title', 420);
      await check([provider, 'expanded']);
      const detail = await p.locator('#natural').innerText();
      assert(detail.includes('Context is nearly full.'));
      assert(!detail.includes('Codex may compact'));
      state.expanded = false;
      state.stripOffset = 0;
      state.activeDetailRowId = state.activeDetailPart = null;
    }
    state.provider = 'codex';
    row.latest.input = 62000;
    row.contextWindow = 258000;
    row.contextTokens = 232200;
    row.latest.cached = 11780;
    row.cacheWarnPercent = 19;
    for (const w of [139, 310]) {
      await emit(w, 28);
      const chip = p.locator('.usage-chip');
      assert.equal(await chip.locator('.caution svg').count(), 2);
      assert.equal(await chip.locator('.strip-cache span').innerText(), '19%');
      assert.equal(await chip.locator('.used').innerText(), '232k');
      assert((await chip.getAttribute('aria-label')).includes('258k (90%)'));
      await check(['simultaneous warnings', w]);
    }
    row.partial = true;
    row.amount = '$123.45';
    await emit(139, 28);
    assert(await p.locator('.strip-cache span').isVisible());
    assert(await p.locator('.short-percent').isVisible());
    await emit(60, 28);
    assert.equal(await p.locator('.strip-fallback').innerText(), '2');
    row.contextWindow = null;
    row.cacheWarnPercent = null;
    row.cacheIdle = true;
    row.latest.cached = 61690;
    await emit(310, 28);
    assert.equal(await p.locator('.strip-tokens').evaluate(e => getComputedStyle(e, '::after').content), 'none');
    assert.equal(await p.locator('.strip-cache span').innerText(), '99.5%');
    assert.equal(await p.locator('.strip-cache small').innerText(), 'Idle');
    row.contextWindow = row.contextTokens = 998000;
    row.partial = true;
    row.amount = '$1001.24';
    state.appearance.theme = 'light';
    await emit(139, 28);
    assert(await p.locator('.usage-chip .strip-cache svg').isVisible());
    await check('inline cache idle');
    await p.evaluate(() => { window.commands.length = 0; });
    await p.locator('.usage-chip').focus();
    for (const key of ['Enter', 'Space']) {
      await p.keyboard.press(key);
      assert.equal(await p.evaluate(() => commands.filter(([c]) => c === 'click_row').length), 1);
      await p.evaluate(() => { window.commands.length = 0; });
    }
    await p.locator('.usage-chip').click();
    assert.deepEqual(await p.evaluate(() => commands.find(([c]) => c === 'click_row')),
      ['click_row', { rowId: 'a', part: 'title' }]);
    state.expanded = true;
    state.activeDetailPart = 'title';
    state.activeDetailRowId = row.id;
    state.stripOffset = 141;
    await emit(420, 300);
    await check('inline expanded');
    assert(await p.locator('.context-link').isVisible());
    assert(await p.locator('.cache-info').isVisible());
    await p.locator('.usage-chip').click();
    assert(await p.evaluate(() => commands.some(([c, o]) => c === 'hud_command' && o.cmd === 'close_list')));
    Object.assign(b, {
      total: '$0.25', lifetime: '$0.75', mainCost: .05, lifetimeMain: .05,
      subagents: [{ id:'one', role:'Agent', detail:'2 calls · $0.20' }],
      lifetimeAgents: [{ id:'one', role:'Agent', detail:'3 calls · $0.70' }],
      costSplit: { uncached:.05, cached:0, output:0, subagents:.20 },
    });
    row.amount = state.headerTotal = '$0.25';
    row.partial = state.partial = false;
    row.latest = { input:100000, cached:0, first:true, rewriteExtra:null };
    row.cacheIdle = false;
    row.contextTokens = 100000;
    await emit(420,300);
    assert.match(await p.innerText('.cache-info'), /First recorded request/);
    assert(!(await p.innerText('.cache-info')).includes('Cache-miss cost'));
    await p.locator('[data-page=agents]').first().focus();
    await p.keyboard.press('Enter');
    assert.match(await p.innerText('.pocket'), /2 calls · .0.20/);
    await p.locator('[data-page=lifetimeAgents]').click();
    assert.match(await p.innerText('.pocket'), /3 calls · .0.70/);
    assert((await p.innerText('.pocket')).includes('$0.75'));
    await p.keyboard.press('Escape');
    row.latest = {input:50000,cached:29999,rewriteExtra:null};
    row.cacheWarnPercent = 59;
    await emit(420,300);
    assert((await p.innerText('.cache-info')).includes('<60%'));
    row.cacheWarnPercent = null;
    row.contextWindow = 258400;
    row.contextTokens = 142000;
    row.latest = { input:142000, cached:136320, rewriteExtra:1.36 };
    row.amount = b.total = '$6.40';
    state.headerTotal = '$28.90';
    b.lifetime = '$18.90';
    b.cacheMissOverhead = 2.13;
    b.costSplit = {uncached:2.28,cached:1.96,output:1.81,subagents:.35};
    b.models = { 'gpt-6.3-astra': { uncached:1.8, cached:1.6, output:1.4 },
      'gpt-5': { uncached:.48, cached:.36, output:.76 } };
    b.drivers = [{label:'Long output',cost:1.04},{label:'New input',cost:.83}];
    for (const zoom of [0.8, 1, 1.4]) {
      state.zoom = zoom;
      await emit(Math.round(420 * zoom), 300);
      await check(['split overview', zoom]);
      assert.match(await p.innerText('.day-link'), /28.90/);
      assert.match(await p.innerText('.chat-total'), /18.90 all time/);
      assert.match(await p.innerText('.cache-info'), /33%/);
      assert(Math.abs(await p.locator('.miss-track i').evaluate(e => parseFloat(e.style.width)) - 33.28125) < .001);
      assert.equal(await p.locator('.ranked').count(), 2);
      assert.match(await p.innerText('.model-legend'), /4.80/);
      assert(!await p.isVisible('.forecast'));
    }
    state.zoom = 1;
    await emit(420,300);
    await p.click('.model-summary');
    assert.equal(await p.locator('.model-breakdown').count(), 2);
    await p.keyboard.press('Escape');
    await p.click('.cache-info');
    assert(!/Full miss estimate/.test(await p.innerText('.pocket')));
    await p.keyboard.press('Escape');
    row.cacheIdle = true;
    await emit(420,300);
    assert.match(await p.innerText('.forecast'), /[+]\$1.36/);
    await p.click('.forecast');
    assert.match(await p.innerText('.pocket'), /Full miss estimate/);
    await p.keyboard.press('Escape');
    row.cacheIdle = false;
    row.partial = true;
    await emit(420,300);
    assert(!await p.isVisible('.miss-track'));
    assert(!await p.isVisible('.forecast'));
    row.partial = false;
    b.models = Object.fromEntries(Array.from({length:6}, (_, i) =>
      ['a-very-long-model-identifier-' + i, {uncached:1,cached:0,output:0}]));
    await emit(336,300);
    assert.match(await p.innerText('.model-legend'), /Other/);
    await check('many models');
    // Limits stay quiet in the panel until one needs attention in the chip.
    const now = Date.now() / 1000;
    const limit = (label, used, level = 'ok', extra = {}) =>
      ({ label, used, level, resetsAt: now + 7200, runsOutAt: null, ...extra });
    const chip = p.locator('.usage-chip');
    row.cacheWarnPercent = null;
    row.cacheIdle = false;
    state.limits = { provider: 'codex', observedAt: now, credits: false,
      windows: [limit('5-hour', 31), limit('Weekly', 8)] };
    await emit(420, 300);
    await check('limits');
    assert.equal(await p.locator('.limit').count(), 2);
    assert.match(await p.innerText('.limits'), /31%[^]*Resets/);
    assert.equal(await chip.locator('.strip-limit').count(), 0);
    state.limits.windows[0] = limit('5-hour', 92, 'critical', { runsOutAt: now + 1800 });
    await emit(420, 300);
    assert.match(await p.innerText('.limit.critical'), /92%[^]*Runs out about/);
    // An urgent limit moves above the cost drivers.
    assert(await p.evaluate(() => !!(document.querySelector('.limits').compareDocumentPosition(
      document.querySelector('.driver-summary')) & Node.DOCUMENT_POSITION_FOLLOWING)));
    state.limits.windows[1] = limit('Weekly', 100, 'critical', { resetsAt: now + 3 * 86400 });
    await emit(420, 300);
    assert.match(await p.innerText('.limits'), /Limit reached · resets \w{3} /);
    state.limits.credits = true;
    state.limits.observedAt = now - 25 * 3600;
    await emit(420, 300);
    assert.match(await p.innerText('.limits'), /25 h ago[^]*On paid credits/);
    state.expanded = false;
    state.activeDetailRowId = state.activeDetailPart = null;
    state.stripOffset = 0;
    state.limits.windows = [limit('5-hour', 92, 'critical')];
    for (const w of [310, 210, 139, 60]) {
      for (const low of [null, 19]) {
        row.cacheWarnPercent = low;
        await emit(w, 28);
        await check(['limit chip', w, low]);
        if (w === 60) {
          assert.match(await chip.innerText(), low ? /^2$/ : /92%|^1$/);
          continue;
        }
        assert.match(await chip.locator('.strip-limit').innerText(), w === 310 && !low ? /5-hour\s*92%/ : /92%/);
        // A healthy cache rate gives up its place. A cache warning does not.
        assert.equal(await chip.locator('.strip-cache').count(), low ? 1 : 0);
      }
    }
    row.cacheWarnPercent = null;
    assert.match(await chip.getAttribute('aria-label'), /5-hour limit 92% used/);
    state.limits.windows = [limit('5-hour', 31)];
    state.burn = { recent: 4.5, typical: 1, hot: true };
    await emit(310, 28);
    assert.equal(await chip.locator('.strip-limit').innerText(), '$18/h');
    state.inline = false;
    await emit(420, 36);
    await check('limit strip');
    assert.match(await p.locator('.strip-cache').innerText(), /18\/h/);
    state.composer = false;
    await emit(252, 39);
    await check('limit bubble');
    assert.match(await p.locator('.alert').innerText(), /18\/h/);
    state.composer = state.inline = true;
    state.burn = state.limits = null;
    await emit(310, 28);
    state.expanded = true;
    state.activeDetailRowId = 'a';
    state.activeDetailPart = 'title';
    await emit(420, 300);
    assert.equal(await p.locator('.limits').count(), 0);
    await select('.day-link', 'a', 'today', 420);
    assert(await p.locator('.thread-list').isVisible());
    assert.deepEqual(errors, []);
    console.log('PASS Twin stacks, Pocket, navigation, fallback and pricing states');
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
