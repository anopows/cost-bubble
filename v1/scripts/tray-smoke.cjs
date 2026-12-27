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
        if (cmd === 'tray_height') return void (window.trayHeight = o.height);
        if (cmd === 'access_status') return [!window.denied, false, !!window.focusChip];
        if (cmd === 'tray_preferences') return { theme: 'light', fitTitles: true, rememberPosition: false, antigravityLimits: false, copilotLimits: false, installedApps: window.installed ?? ['codex', 'claude', 'antigravity', 't3code'], budgets: { claude: 2000 }, providers: window.foundProviders, providerOverrides: {}, version: '9.9.9' };
        if (cmd === 'chatgpt_quota') {
          window.quotaReads = (window.quotaReads ?? 0) + 1;
          if (window.quotaReads === 1) window.startedAt = window.quota.observedAt;
          if (o.since !== (window.quotaReads === 1 ? null : window.startedAt)) throw new Error('wrong session start');
          if (!window.quota) throw new Error('offline');
          return structuredClone(window.quota);
        }
        if (cmd === 'tray_snapshot') { window.reads++; window.period = o.period; if (window.fail) throw new Error('reader'); return structuredClone(window.snap); }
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
    assert(height < 550, 'height ' + height);
    assert.equal(await text('.amount'), '$53.55');
    assert.match(await text('#apps'), /Codex[^]*Claude Code[^]*Antigravity/);
    assert.equal(await p.locator('#chart span').count(), 24);
    assert.match(await p.locator('#chart span').nth(20).getAttribute('title'), /\d\d:\d\d to \d\d:\d\d, \$7\.30/);
    assert.match((await text('#limits')).replace(/\s+/g, ' '), /Left to spend ChatGPT 92% Dollar value after more use Claude 22% Resets \d\d:\d\d Gemini Turn on/);
    const bottom = () => p.locator('#quit').evaluate((el) => el.getBoundingClientRect().bottom <= innerHeight);
    assert(await bottom());

    // A ChatGPT session only measures changes in the shared allowance.
    assert(await p.isHidden('#chatgpt'));
    await change(() => {
      window.snap.chatgptAvailable = true;
      const t = Date.now() / 1000;
      window.quota = { observedAt: t, plan: 'plus', localSpend: 0, windows: [
        { minutes: 300, baseline: 50, used: 31, resetsAt: t + 7200 },
        { minutes: 10080, baseline: null, used: 8, resetsAt: t + 240000 },
      ] };
    });
    const meter = p.locator('#chatgpt');
    const press = (name) => meter.getByRole('button', { name, exact: true }).click();
    await press('Track ChatGPT session');
    assert.match(await meter.innerText(), /subtracting local Codex work/);
    assert.equal(await p.evaluate(() => window.quotaReads), undefined);
    await press('Start');
    await p.waitForSelector('#chatgpt:has-text("69% left")');
    assert.doesNotMatch(await text('#limits'), /ChatGPT/);
    assert.match(await meter.innerText(), /No visible change/);
    await emit('tray-closed');
    await p.evaluate(() => {
      window.quota.observedAt += 600;
      window.quota.localSpend = 1;
      window.quota.windows[0].used += 4;
      window.quota.windows[1].used += 1;
    });
    await emit('tray-open');
    await p.waitForSelector('#chatgpt:has-text("4 points used")');
    assert.match(await meter.innerText(), /1 point used/);
    assert.match(await meter.innerText(), /Est. ChatGPT 2 · local Codex 2/);
    assert.match(await meter.innerText(), /need more Codex history/);
    assert.equal(await text('.amount'), '$53.55');
    await settle();
    if (process.env.QUOTA_SHOT) await p.screenshot({ path: process.env.QUOTA_SHOT });
    await p.evaluate(() => { window.savedQuota = window.quota; window.quota = null; });
    await press('Finish');
    await p.waitForSelector('#chatgpt:has-text("Couldn’t refresh")');
    assert.match(await meter.innerText(), /4 points used/);
    await p.evaluate(() => {
      window.quota = window.savedQuota;
      window.quota.windows[0].resetsAt += 18000;
    });
    await press('Refresh');
    await p.waitForSelector('#chatgpt:has-text("Window changed")');
    assert.doesNotMatch(await meter.innerText(), /4 points used|Est. ChatGPT/);
    await p.evaluate(() => { window.quota.plan = 'pro'; window.quota.windows.shift(); });
    await press('Finish');
    await p.waitForSelector('#chatgpt:has-text("Session summary")');
    assert.match(await meter.innerText(), /Plan changed/);
    assert.doesNotMatch(await meter.innerText(), /1 point used/);
    await emit('tray-open');
    assert.equal(await p.evaluate(() => window.quotaReads), 5);
    assert.doesNotMatch(await text('#limits'), /ChatGPT/);
    await press('Clear');
    await change(() => { window.snap.chatgptAvailable = false; });
    await p.waitForSelector('#chatgpt', { state: 'hidden' });
    assert.match(await text('#limits'), /ChatGPT/);
    await settle();

    // Pointing at a bar shows its cost at once, and leaving restores the axis.
    await p.locator('#chart span').nth(20).hover();
    assert.match(await text('#axis'), /\d\d:\d\d to \d\d:\d\d\s*\$7\.30/);
    await p.hover('.hero');
    assert.match(await text('#axis'), /^03:00\s*Now$/);

    // Periods are read on demand and label their own bars.
    assert.equal(await p.evaluate(() => window.period), 'today');
    await p.evaluate(() => { window.day = structuredClone(window.snap); Object.assign(window.snap, { period: 'week', caption: 'This week', amount: '$210.00', hours: [40, 90, 80, 0, 0, 0, 0],
      axis: ['Mon', 'Thu', 'Sun'], barLabels: ['Mon, Dec 21', 'Tue, Dec 22', 'Wed, Dec 23', 'Thu, Dec 24', 'Fri, Dec 25', 'Sat, Dec 26', 'Sun, Dec 27'] }); });
    await p.click('#period [data-period=week]');
    await p.waitForSelector('.amount:text("$210.00")');
    assert.equal(await p.evaluate(() => window.period), 'week');
    assert.equal(await p.getAttribute('#period [data-period=week]', 'aria-pressed'), 'true');
    assert.match(await text('.hero'), /This week/);
    await p.locator('#chart span').nth(1).hover();
    assert.match(await text('#axis'), /Tue, Dec 22\s*\$90\.00/);
    if (process.env.TRAY_SHOT) await p.screenshot({ path: process.env.TRAY_SHOT.replace('.png', '-week.png') });
    await p.evaluate(() => { window.snap = window.day; });
    await p.click('#period [data-period=today]');
    await p.waitForSelector('.amount:text("$53.55")');

    // An exhausted plan nobody is using stays quiet.
    await change(() => { window.snap.inactiveLimits = ['claude']; });
    await p.waitForSelector('.plan.inactive:has-text("Claude")');
    assert.equal(await p.locator('.plan.inactive').count(), 1);
    await change(() => { delete window.snap.inactiveLimits; });
    await p.waitForFunction(() => !document.querySelector('.plan.inactive'));

    // Gemini is only read after an explicit yes, and only offered when installed.
    await change(() => { window.snap.installedApps = ['codex', 'claude']; });
    await p.waitForFunction(() => !document.querySelector('button.off'));
    await change(() => { window.snap.installedApps.push('antigravity'); });
    await p.waitForSelector('button.off');
    const commands = () => p.evaluate(() => window.commands.filter(([, o]) => o?.cmd === 'toggle_antigravity_limits').length);
    await emit('tray-open');
    await p.waitForSelector('button.off');
    assert(await p.isHidden('#ask'));
    await p.click('button.off');
    assert.match(await text('#ask'), /session token[^]*stays on this Mac/);
    await settle();
    assert(await bottom());
    await p.click('#decline');
    assert(await p.isHidden('#ask'));
    assert.equal(await commands(), 0);
    await p.click('button.off');
    await p.click('#allow');
    assert.equal(await commands(), 1);
    await p.evaluate(() => { window.snap.antigravityLimits = true; });
    await emit('tray-data');
    await p.waitForSelector('#limits:has-text("Open the app to update")');
    await p.evaluate((l) => { window.snap.limits.push(l); }, plan('antigravity', [limit('5-hour', 13), limit('Weekly', 20)]));
    await emit('tray-data');
    await p.waitForSelector('.plan:has-text("Gemini") b:text-is("80%")');
    assert.equal(await p.locator('button.off').count(), 0);
    // A row opens in place, also across refreshes, and lists the second pool last.
    await p.evaluate((l) => { window.snap.limits[window.snap.limits.length - 1] = l; }, plan('antigravity', [
      limit('5-hour (Gemini)', 6, 'ok', { group: 'gemini' }), limit('Weekly (Gemini)', 47, 'ok', { group: 'gemini' }),
      limit('5-hour (Claude and GPT)', 0, 'ok', { group: '3p' }), limit('Weekly (Claude and GPT)', 50, 'warning', { group: '3p', runsOutAt: now() + 3600 })]));
    await emit('tray-data');
    const row = (name) => p.locator('.plan', { hasText: name });
    const read = async (name) => (await row(name).innerText()).replace(/\s+/g, ' ');
    await row('Gemini').locator('b:text-is("53%")').waitFor();
    await row('Gemini').locator('.left').click();
    assert.match(await read('Gemini'), /5-hour 94% resets [\d:]+ Weekly 53% resets [\d:]+ Claude and GPT models 5-hour 100% resets [\d:]+ Weekly 50%/);
    await emit('tray-data');
    await p.waitForTimeout(50);
    assert.equal(await row('Gemini').locator('.left').getAttribute('aria-expanded'), 'true');
    await row('Gemini').locator('.left').click();
    assert.equal(await p.locator('.more').count(), 0);

    // Dollars: exact for a budget, rounded for an estimate. The limit that needs attention leads.
    const before = await p.evaluate(() => structuredClone(window.snap.limits));
    const worth = (total, spent, points, seconds) => ({ seconds, estimate: { total, spent, points, periods: 1 } });
    const weekly = (used, more = {}) => limit('Weekly', used, 'ok', { resetsAt: now() + 2.9 * 86400, ...worth(568, 159, 28, 604800), ...more });
    const money = [
      plan('claude', [limit('5-hour', 19.1, 'ok', worth(80, 15.3, 19, 18000)), weekly(28)]),
      plan('codex', [limit('Weekly', 38, 'ok', { resetsAt: now() + 2.3 * 86400, ...worth(1090, 1100, 101, 604800) })]),
      plan('antigravity', [limit('5-hour', 13), limit('Weekly', 20)]),
      plan('work', [limit('Monthly budget', 62.4, 'ok', { budget: [312, 500], resetsAt: now() + 7.6 * 86400 })], { displayName: 'Work gateway' }),
    ];
    const setLimits = async (l) => { await p.evaluate((l) => { window.snap.limits = l; }, l); await emit('tray-data'); await p.waitForTimeout(50); };
    await setLimits(money);
    const all = (await text('#limits')).replace(/\s+/g, ' ');
    assert.match(all, /^Left to spend Work gateway \$188 \$25 a day until \w{3} \d+ Claude \$410 About \$140 a day until \w+ ChatGPT \$680 About \$290 a day until \w+ Gemini 80%/);
    assert.doesNotMatch(all, /≈/);
    if (process.env.TRAY_SHOT) await p.screenshot({ path: process.env.TRAY_SHOT.replace('.png', '-left.png') });
    await row('Claude').locator('.left').click();
    assert.match(await read('Claude'), /5-hour \$65 of about \$80 · resets [\d:]+ Weekly \$410 of about \$570 [^]*Estimate: \$159 at API prices on this computer used 28% of this limit/);
    await settle();
    if (process.env.TRAY_SHOT) await p.locator('#limits').screenshot({ path: process.env.TRAY_SHOT.replace('.png', '-open.png') });
    await row('Claude').locator('.left').click();
    money[0].windows[0] = limit('5-hour', 78, 'warning', worth(80, 62, 78, 18000));
    money[1] = plan('codex', [weekly(100, { level: 'critical' })], { credits: true });
    money[2] = plan('antigravity', [
      limit('5-hour (Gemini)', 0, 'ok', { group: 'gemini', resetsAt: now() + 18000 }),
      limit('Weekly (Gemini)', 0, 'ok', { group: 'gemini', resetsAt: now() + 3 * 86400 }),
      limit('Weekly (Claude and GPT)', 99, 'critical', { group: '3p', resetsAt: now() + 4 * 86400, ...worth(4.44, 2.22, 50, 604800) }),
    ]);
    money[3].windows[0] = limit('Monthly budget', 82, 'warning', { budget: [410, 500], resetsAt: now() + 7.6 * 86400 });
    await setLimits(money);
    assert.match((await text('#limits')).replace(/\s+/g, ' '), /Work gateway \$90 [^]*Claude \$18 Until [\d:]+, then about \$80 more ChatGPT \$0 On paid credits until [^]*Gemini 100%/);
    await row('Gemini').locator('.left').click();
    assert.match(await read('Gemini'), /Claude and GPT models Weekly <\$1 of about \$4/);
    await row('Gemini').locator('.left').click();
    // No limit is ever red, not even a used-up one.
    const colors = await p.locator('#limits *').evaluateAll((els) => els.flatMap((e) => [getComputedStyle(e).color, getComputedStyle(e).backgroundColor]));
    assert(!colors.some((c) => { const [r, g, b, a = 1] = c.match(/[\d.]+/g).map(Number); return a > 0 && r > 150 && g < 145 && b < 145; }), 'red limit');
    if (process.env.TRAY_SHOT) await p.screenshot({ path: process.env.TRAY_SHOT.replace('.png', '-low.png') });
    await setLimits(before);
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
    assert.match(await text('#sessions'), /No usage \(today/);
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
    assert.match(await text('#limits'), /\$18\/h[^]*Claude Code budget\s*\$760[^]*T3 Code\s*\$176[^]*On paid credits/);
    await p.click('#install');
    assert.deepEqual(await last(), ['install_update', { version: '9.9.10' }]);
    await emit('update-status', { available: '9.9.10', installing: true });
    assert(await p.isDisabled('#install'));
    await emit('update-status', { available: '9.9.10', error: 'Download failed' });
    assert.match(await text('#install'), /Retry/);

    // Settings, including from the chip's own menu
    await emit('tray-show-settings');
    await p.waitForSelector('#billing input');
    assert((await settle()) <= 780);
    // Apps with a budget come first. The others wait behind one row.
    assert(await p.isHidden('[aria-label^="Codex"]'));
    await p.click('.apps-disclosure summary');
    assert.equal(await p.locator('#billing input').count(), 4);
    assert(await p.isHidden('#copilot-setting'));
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
    assert.equal(await p.locator('.provider-card').count(), 0);
    await p.evaluate(() => { window.installed = ['codex', 'claude', 'copilot']; window.foundProviders = [
      { id: 'claude', displayName: 'Claude', discoveredName: 'Claude', source: 'claude_settings', billingMode: 'estimatedUsd' },
      { id: 'gateway', displayName: 'Acme', discoveredName: 'Acme', source: 'codex_config', billingMode: 'estimatedUsd' },
      { id: 'team/', displayName: 'team/', source: 'model_prefix', billingMode: 'estimatedUsd', parentProvider: 'gateway' },
      { id: 'local', displayName: 'Local', discoveredName: 'Local', source: 'codex_config', billingMode: 'free' },
    ]; });
    await emit('tray-show-settings');
    await p.waitForSelector('#billing select');
    assert(await p.isHidden('#antigravity-setting'));
    assert(await p.isVisible('#copilot-setting'));
    assert.equal(await p.locator('[aria-label^="T3 Code"]').count(), 0);
    const saved = () => p.evaluate(() => window.commands.findLast(([cmd]) => cmd === 'set_provider_override')[1]);
    const budgets = () => p.locator('.budget-subrow input').evaluateAll((all) => all.map((e) => e.getAttribute('aria-label').replace(' monthly budget in dollars', '')));
    assert.deepEqual(await budgets(), ['Claude', 'Acme']);
    await p.selectOption('[aria-label="local billing"]', 'estimatedUsd');
    assert.deepEqual(await budgets(), ['Claude', 'Acme', 'Local']);
    await p.selectOption('[aria-label="claude billing"]', 'same:gateway');
    assert.deepEqual(await saved(), { provider: 'claude', overrideCfg: { sameAs: 'gateway' } });
    assert.equal(await p.inputValue('[aria-label="claude billing"]'), 'same:gateway');
    // No chains: a link target cannot be linked, and a linked provider is not a target.
    assert.equal(await p.locator('[aria-label="gateway billing"] optgroup').count(), 0);
    assert.deepEqual(await p.locator('[aria-label="local billing"] optgroup option').allTextContents(), ['Acme']);
    assert.deepEqual(await budgets(), ['Acme', 'Local']);
    // A model prefix sits under its gateway and changes nothing until it is billed apart.
    assert(await p.isHidden('[aria-label="team/ billing"]'));
    await p.click('.prefix-group summary');
    assert.equal(await p.locator('[aria-label="team/ billing"] option:checked').textContent(), 'Included in Acme');
    assert.equal(await p.inputValue('[aria-label="team/ billing"]'), '');
    await p.selectOption('[aria-label="team/ billing"]', 'estimatedUsd');
    assert.deepEqual(await budgets(), ['Acme', 'team/', 'Local']);
    assert.match(await text('.prefix-group summary'), /1 model prefix · 1 split out/);
    await p.selectOption('[aria-label="team/ billing"]', 'quota');
    assert.deepEqual(await saved(), { provider: 'team/', overrideCfg: { sameAs: null, billingMode: 'quota' } });
    await p.selectOption('[aria-label="team/ billing"]', '');
    assert.deepEqual(await saved(), { provider: 'team/', overrideCfg: { sameAs: null, billingMode: null } });
    assert.deepEqual(await budgets(), ['Acme', 'Local']);
    await p.fill('[aria-label="gateway display name"]', '<b>Work</b>');
    await p.keyboard.press('Enter');
    assert.deepEqual(await budgets(), ['<b>Work</b>', 'Local']);
    assert.equal(await p.locator('[aria-label="claude billing"] option:checked').textContent(), '<b>Work</b>');
    assert.equal(await p.locator('[aria-label="team/ billing"] option:checked').textContent(), 'Included in <b>Work</b>');
    // Copilot gets a budget row once its limits are on.
    assert.equal(await p.locator('[aria-label^="GitHub Copilot"]').count(), 0);
    await p.click('#copilot-limits');
    assert.equal((await last())[1].cmd, 'toggle_copilot_limits');
    assert.equal(await p.locator('[aria-label^="GitHub Copilot"]').count(), 1);
    await p.selectOption('[aria-label="claude billing"]', 'estimatedUsd');
    assert.deepEqual((await saved()).overrideCfg, { sameAs: null, billingMode: 'estimatedUsd' });
    await settle();
    if (process.env.TRAY_SHOT) await p.locator('#settings').screenshot({ path: process.env.TRAY_SHOT });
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
