// Optional offline test of the compiled menu bar popover. Uses synthetic data only.
const assert = require('node:assert/strict');
const { limit, plan, traySnapshot, launch, open, now } = require('./ui-fixtures.cjs');

(async () => {
  const browser = await launch();
  try {
    const { page: p, errors } = await open(browser, 'tray.html', { viewport: { width: 324, height: 433 } }, `
      window.snap = ${JSON.stringify(traySnapshot())};
      window.handlers = {}; window.commands = []; window.reads = 0;
      window.__TAURI_INTERNALS__ = { transformCallback: (cb) => cb, invoke: async (cmd, o) => {
        if (cmd === 'plugin:event|listen') window.handlers[o.event] = o.handler;
        if (cmd === 'update_status') return { checked: true };
        if (cmd === 'tray_height') window.trayHeight = o.height;
        if (cmd === 'access_status') return [!window.denied, false, !!window.focusChip];
        if (cmd === 'tray_preferences') return { theme: 'light', fitTitles: true, rememberPosition: false, antigravityLimits: false, budgets: { claude: 2000 }, providers: window.foundProviders, providerOverrides: {}, version: '9.9.9' };
        if (cmd === 'tray_snapshot') { window.reads++; if (window.fail) throw new Error('reader'); return structuredClone(window.snap); }
        window.commands.push([cmd, o]);
      } };`);
    const text = (selector) => p.innerText(selector);
    const emit = (event, payload = {}) => p.evaluate(([e, payload]) => window.handlers[e]({ payload }), [event, payload]);
    const change = (fn) => p.evaluate(fn).then(() => emit('tray-open'));
    const last = () => p.evaluate(() => window.commands.at(-1));
    const settle = async () => {
      await p.waitForTimeout(60);
      const height = await p.evaluate(() => window.trayHeight);
      await p.setViewportSize({ width: 324, height: Math.min(780, height) });
      assert(await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
      return height;
    };

    await p.waitForSelector('#count:text("8 chats")');
    const height = await settle();
    assert(height < 520, 'height ' + height);
    assert.equal(await text('.amount'), '$53.55');
    assert.equal(await p.locator('#chart span').count(), 24);
    assert.match(await p.locator('#chart span').nth(20).getAttribute('title'), /\d\d:\d\d to \d\d:\d\d, \$7\.30/);
    assert.match((await text('#limits')).replace(/\s+/g, ' '), /Codex 5-hour 31% Weekly 8% Claude 5-hour 78% Resets \d\d:\d\d Weekly 41% Antigravity Turn on 5-hour Weekly/);
    const bottom = () => p.locator('#quit').evaluate((el) => el.getBoundingClientRect().bottom <= innerHeight);
    assert(await bottom());

    // Antigravity is only read after an explicit yes.
    const commands = () => p.evaluate(() => window.commands.filter(([, o]) => o?.cmd === 'toggle_antigravity_limits').length);
    await emit('tray-open');
    await p.waitForSelector('button.plan');
    assert(await p.isHidden('#ask'));
    await p.click('button.plan');
    assert.match(await text('#ask'), /session token[^]*stays on this Mac/);
    await settle();
    assert(await bottom());
    await p.click('#decline');
    assert(await p.isHidden('#ask'));
    assert.equal(await commands(), 0);
    await p.click('button.plan');
    await p.click('#allow');
    assert.equal(await commands(), 1);
    await p.evaluate(() => { window.snap.antigravityLimits = true; });
    await emit('tray-data');
    await p.waitForSelector('#limits:has-text("Open the app to update")');
    await p.evaluate((l) => { window.snap.limits.push(l); }, plan('antigravity', [limit('5-hour', 13), limit('Weekly', 20)]));
    await emit('tray-data');
    await p.waitForSelector('#limits:has-text("Weekly 20%")');
    assert.equal(await p.locator('button.plan').count(), 0);
    // The keyboard shortcut to the chip appears for keyboard users only.
    await p.evaluate(() => { window.focusChip = true; });
    await emit('tray-open');
    await p.waitForFunction(() => !document.querySelector('#focus-chip').hidden);
    assert(await p.isHidden('#focus-chip'));
    await p.keyboard.press('Tab');
    assert(await p.isVisible('#focus-chip'));
    await p.evaluate(() => { window.focusChip = false; });

    // Unused apps disappear. Unknown and partial totals stay.
    for (const [price, visible] of [['$0.00', false], ['—', true], ['≥$0.00', true], ['<$0.01', true]]) {
      await p.evaluate((price) => { window.snap.groups[2].amount = price; }, price);
      await emit('tray-open');
      await p.waitForFunction((v) => document.querySelector('.app[data-id="2"] .price').textContent === v, price);
      assert.equal(await p.locator('.app[data-id="2"]').isVisible(), visible);
    }

    // An open popover follows the menu bar number. A closed one stays idle.
    await p.evaluate(() => { window.snap.amount = '$60.00'; });
    await emit('tray-data');
    await p.waitForFunction(() => document.querySelector('.amount').textContent === '$60.00');
    await p.click('.hero');
    await p.evaluate(() => { window.snap.groups[0].rows.push({ title: 'New one', amount: '$0.10', cost: 0.1, id: 'n', route: null, opens: true }); });
    await emit('tray-data');
    await p.waitForSelector('.session:has-text("New one")');
    assert(await p.isVisible('#details'));
    await emit('tray-closed');
    const reads = await p.evaluate(() => window.reads);
    await emit('tray-data');
    assert.equal(await p.evaluate(() => window.reads), reads);

    // Chats: ranked, safe titles, and links only where the app has them.
    await emit('tray-open');
    await p.evaluate(() => { window.snap.groups[0].rows[0].title = '<img> Long chat name '.repeat(6); });
    await emit('tray-data');
    await p.click('.hero');
    await p.waitForSelector('.session:has-text("<img>")');
    assert.equal(await p.locator('.session').count(), 9);
    assert.equal(await p.locator('img').count(), 0);
    assert.match(await text('.session >> nth=0'), /Review limits module/);
    assert.equal(await p.locator('.session:has-text("Icon ideas")').evaluate((e) => e.tagName), 'DIV');
    await settle();
    await p.click('.session:has-text("Review limits")');
    assert.deepEqual(await last(), ['open_chat', { provider: 'claude', id: 'Review limits module0', route: null }]);
    await p.keyboard.press('Escape');
    await p.click('.app[data-id="3"]');
    assert.match(await text('.top:visible'), /T3 Code\s*\$8\.35/);
    await p.click('#details .back');
    await change(() => { window.snap.groups.forEach((g) => { g.amount = '$0.00'; g.rows = []; }); window.snap.hours.fill(0); window.snap.limits = []; window.snap.antigravityLimits = false; });
    await p.waitForFunction(() => document.querySelector('#apps').hidden && document.querySelector('#chart').hidden && document.querySelector('#limits').hidden);
    await p.click('.hero');
    assert.match(await text('#sessions'), /No usage in the last 24 hours/);
    await p.keyboard.press('Escape');

    // The tallest case still fits: every app, both plans, a budget, burn rate, update and focus.
    const full = traySnapshot();
    full.burn = { recent: 4.5, typical: 1, hot: true };
    full.limits = [
      plan('codex', [limit('5-hour', 0), limit('Weekly', 100, 'critical')], { observedAt: now() - 90000, credits: true }),
      plan('claude', [limit('5-hour', 78, 'warning'), limit('Weekly', 41), limit('Monthly budget', 62, 'warning', { budget: [1240, 2000] })]),
      plan('t3code', [limit('Monthly budget', 12, 'ok', { budget: [24, 200] })]),
    ];
    await p.evaluate((full) => { window.snap = full; window.focusChip = true; }, full);
    await emit('update-status', { available: '9.9.10' });
    await emit('tray-open');
    await p.waitForSelector('.burn');
    const tallest = await settle();
    assert(tallest <= 780, 'height ' + tallest);
    assert(await bottom());
    assert.match(await text('#limits'), /\$18\/h[^]*On paid credits[^]*25 h ago[^]*Budget 62%[^]*\$1,240 of \$2,000/);
    await p.click('#install');
    assert.deepEqual(await last(), ['install_update', { version: '9.9.10' }]);
    await emit('update-status', { available: '9.9.10', installing: true });
    assert(await p.isDisabled('#install'));
    await emit('update-status', { available: '9.9.10', error: 'Download failed' });
    assert.match(await text('#install'), /Retry/);

    // Settings, including from the chip's own menu
    await emit('tray-show-settings');
    await p.waitForSelector('#budgets input');
    assert((await settle()) <= 780);
    assert.equal(await p.locator('#budgets input').count(), 4);
    assert.equal(await p.inputValue('[aria-label^="Claude Code"]'), '2000');
    assert.equal(await p.getAttribute('[data-theme=light]', 'aria-pressed'), 'true');
    assert.equal(await p.getAttribute('#fit', 'aria-checked'), 'true');
    await p.fill('[aria-label^="Codex"]', '$1,500');
    await p.keyboard.press('Enter');
    assert.deepEqual(await last(), ['set_budget', { provider: 'codex', amount: 1500 }]);
    await p.fill('[aria-label^="Codex"]', 'abc');
    await p.keyboard.press('Enter');
    assert.equal(await p.getAttribute('[aria-label^="Codex"]', 'aria-invalid'), 'true');
    assert.deepEqual(await last(), ['set_budget', { provider: 'codex', amount: 1500 }]);
    for (const [selector, cmd] of [['[data-theme=dark]', 'theme_dark'], ['#remember', 'toggle_remember_position'], ['#fit', 'toggle_fit'], ['#antigravity', 'toggle_antigravity_limits'],
      ['#show', 'toggle_hud_visible'], ['#plus', 'zoom_step'], ['#scale', 'zoom_reset'], ['#reset', 'reset_position']]) {
      await p.click(selector);
      assert.equal((await last())[1].cmd, cmd);
    }
    await emit('tray-settings', [true, 1.12 ** 4]);
    assert.equal(await text('#scale'), '157%');
    assert.equal(await p.getAttribute('#show', 'aria-checked'), 'false');
    assert(await p.isDisabled('#plus'));
    await p.click('#access');
    assert.deepEqual((await last())[1], { action: 'open_accessibility' });
    await p.keyboard.press('Escape');
    assert(await p.isVisible('#overview'));

    // Providers found in local configs
    assert(await p.isHidden('#providers-section'));
    await p.evaluate(() => { window.foundProviders = [
      { id: 'claude', displayName: 'Claude Code', discoveredName: 'Claude Code', source: 'claude_settings', billingMode: 'estimatedUsd' },
      { id: 'gateway', displayName: 'Acme', discoveredName: 'Acme', source: 'codex_config', billingMode: 'estimatedUsd' },
      { id: 'team/', displayName: 'team/', source: 'model_prefix', billingMode: 'estimatedUsd' },
      { id: 'local', displayName: 'Local', discoveredName: 'Local', source: 'codex_config', billingMode: 'free' },
    ]; });
    await emit('tray-show-settings');
    await p.waitForSelector('#providers select');
    const saved = () => p.evaluate(() => window.commands.findLast(([cmd]) => cmd === 'set_provider_override')[1]);
    const budgets = () => p.locator('#budgets label').evaluateAll((all) => all.slice(4).map((e) => e.firstChild.textContent));
    assert.deepEqual(await budgets(), ['Acme']);
    await p.selectOption('[aria-label="local billing"]', 'estimatedUsd');
    assert.deepEqual(await budgets(), ['Acme', 'Local']);
    await p.selectOption('[aria-label="claude billing"]', 'same:gateway');
    assert.deepEqual(await saved(), { provider: 'claude', overrideCfg: { sameAs: 'gateway' } });
    assert.equal(await p.inputValue('[aria-label="claude billing"]'), 'same:gateway');
    // No chains: a link target cannot be linked, and a linked provider is not a target.
    assert.equal(await p.locator('[aria-label="gateway billing"] optgroup').count(), 0);
    assert.deepEqual(await p.locator('[aria-label="local billing"] optgroup option').allTextContents(), ['Acme']);
    // A model prefix changes nothing until it is billed apart.
    assert.equal(await p.inputValue('[aria-label="team/ billing"]'), '');
    await p.selectOption('[aria-label="team/ billing"]', 'estimatedUsd');
    assert.deepEqual(await budgets(), ['Acme', 'team/', 'Local']);
    await p.selectOption('[aria-label="team/ billing"]', 'quota');
    assert.deepEqual(await saved(), { provider: 'team/', overrideCfg: { sameAs: null, billingMode: 'quota' } });
    await p.selectOption('[aria-label="team/ billing"]', '');
    assert.deepEqual(await saved(), { provider: 'team/', overrideCfg: { sameAs: null, billingMode: null } });
    assert.deepEqual(await budgets(), ['Acme', 'Local']);
    await p.fill('[aria-label="gateway display name"]', '<b>Work</b>');
    await p.keyboard.press('Enter');
    assert.deepEqual(await budgets(), ['<b>Work</b>', 'Local']);
    assert.equal(await p.locator('[aria-label="claude billing"] option:checked').textContent(), '<b>Work</b>');
    await p.selectOption('[aria-label="claude billing"]', 'estimatedUsd');
    assert.deepEqual((await saved()).overrideCfg, { sameAs: null, billingMode: 'estimatedUsd' });
    assert((await settle()) > 780);
    if (process.env.TRAY_SHOT) await p.locator('#providers-section').screenshot({ path: process.env.TRAY_SHOT });
    await p.keyboard.press('Escape');
    assert(await p.isVisible('#overview'));
    await p.keyboard.press('Escape');
    assert.deepEqual((await last())[1], { action: 'dismiss' });
    await p.click('#quit');
    assert.deepEqual((await last())[1], { action: 'quit' });

    // Failure and first run
    await change(() => { window.fail = true; });
    await p.waitForSelector('#count:text("Retry")');
    await change(() => { window.fail = false; window.denied = true; });
    await p.waitForSelector('#setup:visible');
    await p.click('#enable');
    assert.deepEqual((await last())[1], { action: 'setup' });
    await p.click('#enable');
    assert.deepEqual((await last())[1], { action: 'retry_setup' });
    await p.click('#skip');
    assert.deepEqual((await last())[1], { action: 'menu_only' });
    assert(await p.isVisible('#overview'));
    assert.deepEqual(errors, []);
    console.log('PASS popover, settings and setup', { height, tallest });
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
