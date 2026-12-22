const { webkit, chromium } = require('playwright-core'),
  assert = require('node:assert/strict'),
  path = require('node:path');
(async () => {
  const b = process.env.WEBKIT_PATH
    ? await webkit.launch({ executablePath: process.env.WEBKIT_PATH })
    : await chromium.launch({ executablePath: process.env.CHROMIUM_PATH });
  try {
    const p = await b.newPage({
      viewport: { width: 324, height: 433 },
      colorScheme: 'dark',
      deviceScaleFactor: 2,
    });
    const errors = [];
    p.on('pageerror', (e) => errors.push(e.message));
    p.setDefaultTimeout(3000);
    await p.route('**/*', (r) => {
      const u = new URL(r.request().url());
      return u.host === 'bubble.test'
        ? r.fulfill({ path: path.resolve(__dirname, '../dist') + u.pathname })
        : r.abort();
    });
    await p.addInitScript(() => {
      window.handlers = {};
      window.commands = [];
      window.__TAURI_INTERNALS__ = {
        transformCallback: (cb) => cb,
        invoke: async (cmd, o) => {
          if (cmd === 'plugin:event|listen') window.handlers[o.event] = o.handler;
          if (cmd === 'update_status') return { checked: true };
          if (cmd === 'tray_height') window.trayHeight = o.height;
          if (cmd === 'update_action' || cmd === 'install_update') window.commands.push(o?.version || cmd);
          if (cmd === 'access_status') return [!window.denied, false, !!window.focusChip];
          if (cmd === 'tray_snapshot')
            return {
              hidden: false,
              zoom: 1,
              limits: window.planLimits,
              burn: window.planBurn,
              amount: window.t3 ? '$56.85' : '$36.85',
              hours: [
                0, 0.1, 1, 0.1, 0, 1.6, 2.2, 0, 3, 0.9, 2, 4, 3.5, 0.7, 2, 1.6, 5, 4.8, 2, 1, 1.35,
              ],
              groups: [
                {
                  name: 'Codex',
                  amount: window.allZero ? '$0.00' : '$35.85',
                  rows: Array.from({ length: 36 }, (_, i) => ({
                    title: i ? 'Session ' + i : '<img> Long session name '.repeat(6),
                    amount: i ? '$1.00' : '$0.85',
                    cost: i ? 1 : 0.85,
                  })),
                },
                {
                  name: 'Claude Code',
                  amount: window.allZero ? '$0.00' : '$1.00',
                  rows: [{ title: 'One chat', amount: '$1.00', cost: 1 }],
                },
                { name: 'Antigravity', amount: window.providerPrice ?? '$0.00', rows: [] },
                {
                  name: 'T3 Code', amount: window.t3 ? '$20.00' : '$0.00',
                  rows: window.t3 ? Array.from({length: 20}, (_, i) => ({
                    title: 'Thread ' + i, amount: '$1.00', cost: 1,
                  })) : [],
                },
              ],
            };
          if (cmd === 'hud_command' || cmd === 'tray_action') window.commands.push(o.cmd || o.action);
        },
      };
    });
    await p.goto('https://bubble.test/tray.html');
    await p.waitForSelector('#count:text("37 sessions")');
    assert(await p.isVisible('.graph'));
    const prices = p.locator('.app .price');
    assert.equal(await prices.first().innerText(), '$35.85');
    assert.equal(await prices.count(), 4);
    const agy = p.locator('.app[data-id="2"]');
    const t3 = p.locator('.app[data-id="3"]');
    assert(await agy.isHidden() && await t3.isHidden());
    assert.equal(await p.locator('.app:visible').count(), 2);
    await p.waitForFunction(() => window.trayHeight < 410);
    const height = await p.evaluate(() => window.trayHeight);
    await p.setViewportSize({ width: 324, height });
    for (const price of ['<$0.01', '—', '≥$0.00', '$0.00']) {
      await p.evaluate((price) => {
        window.providerPrice = price;
        window.handlers['tray-open']({});
      }, price);
      await p.waitForFunction((v) => document.querySelector('.app[data-id="2"] .price').textContent === v, price);
      assert.equal(await agy.isVisible(), price !== '$0.00');
      await p.waitForFunction((h) => window.trayHeight === h, height + (price === '$0.00' ? 0 : 36));
    }
    const quit = await p.locator('#quit').boundingBox();
    assert(quit.y + quit.height <= height);
    assert.match(await p.innerText('#update'), /Up to date/);
    const update = (payload) => p.evaluate((payload) => window.handlers['update-status']({payload}), payload);
    await update({ checking: true });
    assert(await p.isDisabled('#update'));
    await update({ failed: true });
    assert.match(await p.innerText('#update'), /Retry/);
    await p.click('#update');
    await update({ available: '3.2.0' });
    assert.match(await p.innerText('#update'), /Update & restart · 3\.2\.0/);
    await p.click('#update');
    if (process.env.PREVIEW) await p.screenshot({ path: process.env.PREVIEW });
    await p.emulateMedia({ colorScheme: 'light' });
    await p.click('.hero');
    assert.equal(await p.locator('.session').count(), 37);
    assert.equal(await p.locator('img').count(), 0);
    assert(
      await p
        .locator('#sessions')
        .evaluate((e) => e.scrollHeight > e.clientHeight && e.scrollWidth === e.clientWidth),
    );
    await p.click('#back');
    await p.locator('.app').nth(1).click();
    assert.equal(await p.locator('.session').count(), 1);
    await p.keyboard.press('Escape');
    await p.evaluate(() => {
      window.allZero = true;
      window.handlers['tray-open']({});
    });
    await p.waitForFunction(() => document.querySelector('#app-divider').hidden && window.trayHeight < 330);
    assert.equal(await p.locator('.app:visible').count(), 0);
    await p.setViewportSize({ width: 324, height: await p.evaluate(() => window.trayHeight) });
    assert(await p.locator('#quit').evaluate(el => el.getBoundingClientRect().bottom <= innerHeight));
    await p.evaluate(() => {
      window.allZero = false;
      window.providerPrice = '—';
      window.handlers['tray-open']({});
    });
    await p.waitForFunction(h => window.trayHeight === h, height + 36);
    await p.setViewportSize({ width: 324, height: height + 36 });
    await agy.click();
    assert.match(await p.innerText('#sessions'), /No usage in the last 24 hours/);
    await p.evaluate(() => {
      window.t3 = true;
      window.handlers['tray-open']({});
    });
    await p.waitForSelector('#count:text("57 sessions")');
    const fourRows = height + 72;
    await p.waitForFunction(h => window.trayHeight === h, fourRows);
    await p.setViewportSize({width: 324, height: fourRows});
    assert(await p.locator('#quit').evaluate(el => el.getBoundingClientRect().bottom <= innerHeight));
    await p.evaluate(() => {
      window.focusChip = true;
      window.handlers['tray-open']({});
    });
    await p.waitForFunction(h => window.trayHeight === h, fourRows + 33);
    const fullHeight = await p.evaluate(() => window.trayHeight);
    console.log({ height, fourRows, fullHeight });
    assert(fullHeight <= 540);
    await p.setViewportSize({width: 324, height: fullHeight});
    assert.equal(await p.locator('.app:visible').count(), 4);
    assert(await p.locator('#quit').evaluate(el => el.getBoundingClientRect().bottom <= innerHeight));
    assert.equal(await t3.locator('.price').innerText(), '$20.00');
    await t3.click();
    assert.match(await p.innerText('.panel-title'), /T3 Code · \$20.00/);
    assert.equal(await p.locator('.session').count(), 20);
    assert(await p.locator('#sessions').evaluate(el => {
      el.scrollTop = el.scrollHeight;
      return el.scrollTop > 0 && el.scrollWidth === el.clientWidth;
    }));
    await p.click('#back');
    // Both plans with alerts must still fit under the native height cap.
    assert(await p.isHidden('#limits'));
    await p.evaluate(() => {
      const now = Date.now() / 1000;
      const w = (label, used, level) => ({ label, used, level, resetsAt: now + 7200, runsOutAt: null });
      window.planBurn = { recent: 4.5, typical: 1, hot: true };
      window.planLimits = [
        { provider: 'codex', observedAt: now - 90000, credits: true, windows: [w('5-hour', 0, 'ok'), w('Weekly', 100, 'critical')] },
        { provider: 'claude', observedAt: now, credits: false, windows: [w('5-hour', 78, 'warning'), w('Weekly', 8, 'ok')] },
      ];
      window.handlers['tray-open']({});
    });
    await p.waitForSelector('#limits .window');
    assert.equal(await p.locator('.window').count(), 4);
    assert.match(await p.innerText('#limits'), /\$18\/h[^]*25 h ago[^]*On paid credits[^]*78%/);
    await p.waitForFunction((h) => window.trayHeight > h + 100, fullHeight);
    const withLimits = await p.evaluate(() => window.trayHeight);
    assert(withLimits <= 720, 'height ' + withLimits);
    await p.setViewportSize({ width: 324, height: withLimits });
    assert(await p.locator('#quit').evaluate(el => el.getBoundingClientRect().bottom <= innerHeight));
    if (process.env.PREVIEW) await p.screenshot({ path: process.env.PREVIEW.replace('.png', '-limits.png') });
    await p.click('#show');
    await p.click('#plus');
    await p.click('#minus');
    await p.click('#scale');
    await p.evaluate(() => window.handlers['tray-settings']({ payload: [true, 1.12 ** 4] }));
    assert.equal(await p.innerText('#scale'), '157%');
    assert.equal(await p.getAttribute('#show', 'aria-checked'), 'false');
    assert(await p.isDisabled('#plus'));
    await p.click('#access');
    await p.keyboard.press('Escape');
    await p.click('#quit');
    assert.deepEqual(await p.evaluate(() => window.commands), [
      'welcome',
      'update_action',
      '3.2.0',
      'toggle_hud_visible',
      'zoom_step',
      'zoom_step',
      'zoom_reset',
      'open_accessibility',
      'dismiss',
      'quit',
    ]);
    await update({ available: '3.4.0', installing: true });
    assert(await p.isDisabled('#update'));
    await update({ available: '3.4.0', error: 'Download failed' });
    assert.match(await p.innerText('#update'), /Retry/);
    await p.evaluate(() => { window.denied = true; window.handlers['tray-open']({}); });
    await p.waitForSelector('#setup:visible');
    await p.click('#enable');
    assert.equal(await p.evaluate(() => commands.at(-1)), 'setup');
    await p.click('#skip');
    assert.equal(await p.evaluate(() => commands.at(-1)), 'menu_only');
    assert(await p.isVisible('#overview'));
    assert.deepEqual(errors, []);
    console.log('Tray passed');
  } finally {
    await b.close();
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
