// Optional offline test of the compiled chip and panel. Uses synthetic data only.
const assert = require('node:assert/strict');
const { limit, plan, pillState, launch, open, now } = require('./ui-fixtures.cjs');

(async () => {
  const browser = await launch();
  try {
    const { page: p, errors } = await open(browser, 'index.html', { viewport: { width: 420, height: 300 } }, () => {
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
    await p.waitForFunction(() => window.ready);
    await p.evaluate(() => document.fonts.ready);
    let s = pillState();
    let row = s.rows[0];
    const reset = () => { s = pillState(); row = s.rows[0]; };
    const text = (selector) => p.innerText(selector);

    const emit = async () => {
      if (!s.expanded) await p.setViewportSize({ width: s.compactWidth, height: s.rows[0].id === '__idle__' ? 26 : s.inline ? 28 : s.composer ? 36 : 39 });
      // The native window is still compact while the panel measures itself.
      const compactFrame = s.expanded && p.viewportSize().height <= 68 ? await p.screenshot() : null;
      const height = await p.evaluate(async (payload) => {
        window.reported = 0;
        window.handlers['pill-state']({ payload });
        await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
        return window.reported;
      }, s);
      if (!s.expanded) return assert.equal(height, 0);
      if (compactFrame) assert(compactFrame.equals(await p.screenshot()), 'compact frame changed while measuring');
      await fit(height);
    };
    const fit = async (height) => {
      height ??= await p.evaluate(async () => {
        await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
        return window.reported;
      });
      assert(height > 60);
      await p.setViewportSize({ width: s.width, height });
      assert.equal(await p.locator('#natural').evaluate((e) => Math.ceil(e.getBoundingClientRect().height) + 2), height);
    };
    const check = async (label) => {
      const overflow = await p.evaluate(() => [...document.querySelectorAll(
        '.twin,.twin-line,.pill-shell,.pocket,.hero,.line,.run,.reason,.limit,header,.axis')]
        .filter((el) => el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 1)
        .map((el) => [el.className || el.tagName, el.scrollWidth, el.clientWidth]));
      assert.deepEqual(overflow, [], String(label));
    };
    const sent = (cmd) => p.evaluate((cmd) => window.commands.filter(([c, o]) => c === cmd || o?.cmd === cmd), cmd);
    const clear = () => p.evaluate(() => { window.commands.length = 0; });
    // Mirror what the native side does with a click on a chat or strip target.
    const select = async (selector, id, part) => {
      await clear();
      await p.locator(selector).first().click();
      assert.deepEqual((await sent('click_row'))[0], ['click_row', { rowId: id, part }]);
      Object.assign(s, { expanded: true, activeDetailRowId: id, activeDetailPart: part });
      await emit();
    };
    const collapse = async () => {
      Object.assign(s, { expanded: false, activeDetailRowId: null, activeDetailPart: null });
      await emit();
    };

    // ---- Chip: normal, then every warning at every width
    const chip = p.locator('.usage-chip');
    for (const [provider, width] of [['codex', 310], ['claude', 233], ['antigravity', 310], ['t3code', 310]]) {
      for (const theme of ['dark', 'light']) {
        Object.assign(s, { provider, compactWidth: width, appearance: { theme, opaque: true } });
        await emit();
        await check([provider, theme]);
        assert.match(await chip.innerText(), /\$6\.40[^]*142k[^]*Cache\s*96%/);
        assert.equal(await p.locator('.pill').count(), 0);
        const box = await p.locator('.strip-tokens').boundingBox();
        assert(Math.abs(box.y + box.height / 2 - 14) < 0.6, 'readout is centered');
      }
    }
    reset();
    const critical = [plan('codex', [limit('5-hour', 92, 'critical')])];
    const states = {
      limit: () => { s.limits = critical; },
      burn: () => { s.limits = []; s.burn = { recent: 4.5, typical: 1, hot: true }; },
      idle: () => { row.cacheIdle = true; },
      low: () => { row.cacheWarnPercent = 19; row.latest.cached = 27000; },
      context: () => { row.contextTokens = 240000; },
      everything: () => { s.limits = critical; row.cacheIdle = true; row.contextTokens = 258400; row.amount = '$1,001.24'; row.partial = true; },
    };
    const shown = { limit: /92%/, burn: /\$18\/h/, idle: /\+\$1\.36/, low: /19%/, context: /240k/, everything: /92%/ };
    for (const [name, apply] of Object.entries(states)) {
      for (const width of [310, 233, 139, 60]) {
        reset();
        apply();
        s.compactWidth = width;
        await emit();
        await check([name, width]);
        const readout = await chip.innerText();
        if (width >= 139 && name !== 'everything') assert.match(readout, shown[name], `${name} at ${width}`);
        assert.equal(await chip.locator('.caution:visible, .critical:visible').count() > 0 || /\d/.test(await text('.strip-fallback')), true);
        // A healthy cache rate gives way to a plan or spend warning.
        assert.equal(await chip.locator('.strip-cache').count(), ['limit', 'burn'].includes(name) ? 0 : 1);
      }
    }
    assert.match(await chip.getAttribute('aria-label'), /≥ \$1,001\.24.*\(100%\).*Cache probably expired.*5-hour, 92% used/);

    // ---- New chat and startup
    reset();
    Object.assign(row, { id: '__idle__', latest: null, contextTokens: null });
    Object.assign(s, { compactWidth: 134, headerTotal: '…', breakdown: null });
    await emit();
    assert.equal(await p.locator('.signal-ring').count(), 1);
    s.headerTotal = '$28.90';
    await emit();
    assert.equal((await text('.signal')).replace(/\s+/g, ' '), '$28.90 24h');
    s.compactWidth = 60;
    await emit();
    await check('narrow new chat');
    s.compactWidth = 134;
    await emit();
    await select('.signal', '__idle__', 'today');
    assert.equal(await p.locator('.thread-entry').count(), 4);
    assert.equal(await p.locator('.limit').count(), 2);
    reset();
    Object.assign(row, { latest: null, contextTokens: null, amount: '…', calls: null });
    await emit();
    assert.equal(await p.locator('.signal-line').count(), 1);

    // ---- Overview
    reset();
    await emit();
    await select('.usage-chip', 'a', 'title');
    await check('overview');
    assert.match(await text('.ratio'), /\$2\.13[^]*33%/);
    assert.equal(await p.locator('.chart button').count(), 7);
    assert.equal(await p.locator('.reason').count(), 5);
    assert.match(await text('.reason >> nth=0'), /Cache expired while idle[^]*361k[^]*\$1\.82/);
    // Pointing previews a reason. Clicking keeps exactly its part of the chart lit.
    const lit = () => p.evaluate(() => [...document.querySelectorAll('.chart i.lit')].map((e) => e.dataset.k));
    await p.locator('.reason').nth(1).hover();
    assert((await lit()).length > 3 && (await lit()).every((k) => k === 'read'));
    await p.click('[data-reason=prefix]');
    await fit();
    await p.mouse.move(5, 5);
    assert.deepEqual(await lit(), ['miss']);
    assert.equal(await p.getAttribute('[data-reason=prefix]', 'aria-pressed'), 'true');
    assert.match(await text('.when'), /\d\d:\d\d to \d\d:\d\d[^]*Open cache/);
    await emit();
    assert.deepEqual(await lit(), ['miss'], 'a refresh keeps the selection');
    await p.click('[data-reason=idle]');
    await fit();
    await p.mouse.move(5, 5);
    assert.deepEqual(await lit(), ['miss', 'miss']);
    await check('selected reason');
    await p.click('.when button');
    await fit();
    assert.equal(await p.locator('.missed').count(), 3);
    assert.equal(await p.locator('.missed.dim').count(), 1);
    await p.click('[data-reason=prefix]');
    assert.equal(await p.locator('.missed.dim').count(), 2);
    assert.match(await text('.missed-text'), /\$0\.31/);
    await p.keyboard.press('Escape');
    assert.equal(await p.locator('.missed.dim').count(), 0);
    await p.keyboard.press('Escape');
    assert.deepEqual(await lit(), []);
    const red = await p.evaluate(() => getComputedStyle(document.querySelector('.reason.miss b')).color);
    assert.notEqual(red, await p.evaluate(() => getComputedStyle(document.querySelector('.reason.context b')).color));
    const openReason = async (kind) => { await p.click('.reason.' + kind); await p.click('.when button'); };
    await openReason('context');
    assert.match(await text('.pocket'), /tokens left/);
    await clear();
    await p.keyboard.press('Escape');
    // The chat was selected through its title, so its overview is already loaded.
    assert.equal(await p.locator('.ratio').count(), 1);
    await openReason('agents');
    assert.equal(await p.locator('.runs .run').count(), 2);
    await p.click('[data-page=back]');

    // ---- Cost: select an hour, open agents, compare models
    await p.locator('.chart button').nth(4).click();
    await fit();
    assert.match(await text('.hero'), /\$1\.10\s*in this hour/);
    assert.match(await text('.filter'), /\d\d:\d\d to \d\d:\d\d/);
    assert.equal(await p.locator('.runs').count(), 0);
    await p.click('[data-page=agents]');
    await fit();
    assert.match(await text('.runs'), /reviewer[^]*4 requests[^]*\$0\.22[^]*docs lookup[^]*\$0\.13/);
    await check('hour with agents');
    await clear();
    await p.locator('.runs .run').first().click();
    assert.deepEqual((await sent('click_subagent'))[0][1], { subId: 'one' });
    await p.locator('.chart button').nth(6).click();
    assert.match(await text('.runs'), /No agents in this hour/);
    await p.click('[data-page=models]');
    assert.match(await text('.pocket'), /in this hour[^]*gpt-6\.3-astra[^]*100%/);
    await p.keyboard.press('Escape'); // Clears the hour first.
    assert.match(await text('.hero'), /last 24h/);
    assert.match(await text('.pocket'), /gpt-6\.3-astra\s*95%[^]*gpt-6\.2-sol\s*5%/);
    await p.keyboard.press('Escape');
    assert.match(await text('header'), /Chat cost/);
    assert.match(await text('.pocket'), /Cache misses\s*33%[^]*New input\s*13%[^]*Cache reads\s*31%[^]*Output[^]*Agents 2/);
    await p.keyboard.press('Escape');
    assert.equal(await p.locator('.ratio').count(), 1);

    // ---- Cache and context
    await p.click('.ratio');
    await fit();
    await check('cache');
    assert.equal(await p.locator('.missed').count(), 3);
    assert.match(await text('.pocket'), /96%[^]*\$1\.20 miss at[^]*Cache lost mid-chat[^]*Cache lasts about[^]*1 h[^]*If it expires[^]*\+\$1\.36/);
    row.cacheIdle = true;
    await emit();
    assert.match(await text('.pocket'), /Probably expired/);
    row.cacheIdle = false;
    await p.keyboard.press('Escape');
    await openReason('context');
    await fit();
    await check('context');
    assert.match(await text('.pocket'), /116k\s*tokens left[^]*55% used[^]*Compacted[^]*Rereading long context/);
    row.contextWindow = null;
    await emit();
    assert.match(await text('.hero'), /142k\s*tokens used[^]*Limit unknown/);
    row.contextWindow = 258400;

    // ---- Chats: ranked, other chats return to the list
    await p.keyboard.press('Escape');
    row.title = '<img src=x onerror=window.bad=1>';
    await emit();
    await select('[data-part="today"]', 'a', 'today');
    await check('chats');
    assert.match(await text('.thread-list'), /Fix toolbar[^]*Release notes[^]*<img src=x[^]*Investigate[^]*52%[^]*Pricing/);
    assert.equal(await p.locator('img').count(), 0);
    assert.equal(await p.evaluate(() => window.bad), undefined);
    await select('[data-row-id="o0"] [data-part="price"]', 'o0', 'price');
    assert.match(await text('header'), /Fix toolbar spacing/);
    await select('[data-page=back]', 'a', 'today');
    await clear();
    await p.click('[data-row-id="o1"] .thread-title');
    assert.deepEqual((await sent('click_row'))[0][1], { rowId: 'o1', part: 'title' });
    await p.click('.sort');
    assert.equal((await sent('toggle_order')).length, 1);
    await select('[data-page=back]', 'a', 'title');
    s.rows.push(...Array.from({ length: 35 }, (_, i) => ({ ...s.rows[1], id: 'x' + i })));
    await select('[data-part="today"]', 'a', 'today');
    assert(await p.locator('.thread-list').evaluate((e) => e.scrollHeight > e.clientHeight));

    // ---- States without data
    reset();
    s.breakdown.timeline = null;
    await emit();
    await select('.usage-chip', 'a', 'title');
    assert.match(await text('.pocket'), /Reading this chat/);
    const empty = pillState().breakdown.timeline;
    for (const h of empty.hours) for (const k of Object.keys(h)) h[k] = 0;
    s.breakdown.timeline = { ...empty, points: [], models: [], agents: [], reasons: [] };
    await emit();
    assert.match(await text('.pocket'), /No priced requests/);
    const clean = pillState().breakdown.timeline;
    clean.hours.forEach((h) => { h.miss = 0.0001; });
    clean.points.forEach((x) => { Object.assign(x, { miss: 0, cause: null }); });
    clean.reasons = [];
    s.breakdown.timeline = clean;
    await emit();
    assert.match(await text('.ratio'), /No cache misses/);
    assert(!/%/.test(await text('.ratio')));
    assert(!/What made it/.test(await text('.pocket')));
    await p.click('.ratio');
    assert.match(await text('.axis'), /Compacted once/);
    assert.equal(await p.locator('.plot .mark').count(), 1);
    await p.keyboard.press('Escape');

    // ---- Limits: every window of every provider the chat used
    s.limits = [plan('codex', [limit('5-hour', 100, 'critical', { resetsAt: now() + 3 * 86400 }), limit('Weekly', 41)],
      { credits: true, observedAt: now() - 90000 })];
    await emit();
    assert.match(await text('.limits'), /25 h ago[^]*100%[^]*On paid credits · resets \w{3} /);
    s.provider = 't3code';
    s.limits = [plan('claude', [limit('5-hour', 78, 'warning'), limit('Weekly', 41)]), plan('codex', [limit('5-hour', 3), limit('Weekly', 12)]),
      plan('t3code', [limit('Monthly budget', 62, 'warning', { budget: [1240, 2000] })])];
    await emit();
    await check('several plans');
    assert.equal(await p.locator('.limit').count(), 5);
    assert.match(await text('.limits'), /Claude 5-hour\s*78%[^]*Claude weekly\s*41%[^]*Codex 5-hour\s*3%[^]*Codex weekly\s*12%[^]*\$1,240 of \$2,000/);
    assert.match(await text('.usage-chip'), /Claude Code\s*78%/);
    s.update = '9.9.9';
    s.notice = 'Couldn’t open this chat';
    await emit();
    await p.click('.release');
    assert.equal((await sent('update_action')).length, 1);
    assert.match(await text('.pocket'), /Couldn’t open/);
    await clear();
    await p.click('[data-cmd=menu]');
    assert.equal((await sent('open_options')).length, 1);
    await p.click('.usage-chip');
    assert.equal((await sent('close_list')).length, 1);
    await clear();
    await p.keyboard.press('Escape');
    assert.equal((await sent('close_list')).length, 1);

    // ---- Zoom, narrow panels and keyboard use
    for (const zoom of [0.8, 1.4]) {
      reset();
      s.zoom = zoom;
      s.width = Math.round(420 * zoom);
      await collapse();
      for (const part of ['title', 'today', 'price', 'tokens', 'cache']) {
        Object.assign(s, { expanded: true, activeDetailRowId: 'a', activeDetailPart: part });
        await emit();
        await check([zoom, part]);
      }
    }
    reset();
    await emit();
    await clear();
    await p.locator('.usage-chip').focus();
    await p.keyboard.press('Enter');
    assert.equal((await sent('click_row')).length, 1);
    // WebKit drops the focus ring when the chip is replaced. Compare frames without it.
    await p.evaluate(() => document.activeElement.blur());
    Object.assign(s, { expanded: true, activeDetailRowId: 'a', activeDetailPart: 'price' });
    await emit();
    await p.locator('.chart button').first().focus();
    await p.keyboard.press('Enter');
    assert.equal(await p.locator('.filter').count(), 1);

    // ---- Floating strip beside an editor, in both directions
    for (const opensUp of [true, false]) {
      reset();
      Object.assign(s, { inline: false, compactWidth: 420, opensUp });
      await emit();
      await check('strip');
      assert.match(await text('.twin'), /\$6\.40[^]*\$28\.90 24h[^]*142k \/ 258k[^]*55%[^]*Cache 96%/);
      for (const [part, title] of [['tokens', 'Context'], ['cache', 'Cache'], ['price', 'Chat cost'], ['today', 'Chats']]) {
        await select(`.twin [data-part="${part}"]`, 'a', part);
        assert.match(await text('header'), new RegExp(title));
        assert.equal(await p.locator(`.twin [data-part="${part}"]`).getAttribute('aria-pressed'), 'true');
        const strip = await p.locator('.twin-line').boundingBox();
        const edge = opensUp ? p.viewportSize().height - strip.y - strip.height : strip.y;
        assert(Math.abs(edge - 1) < 1, 'the strip stays against the editor');
      }
      await clear();
      await p.click('[data-page=back]');
      assert.equal((await sent('dismiss_detail')).length, 1);
    }
    await collapse();
    for (const [width, zoom] of [[260, 1], [204, 1], [188, 1.4]]) {
      Object.assign(s, { minimized: true, compactWidth: width, zoom, limits: critical });
      await emit();
      await check(['small strip', width]);
      assert.match(await text('.twin'), /92%/);
    }

    // ---- Bubble on Windows and Linux
    reset();
    Object.assign(s, { composer: false, inline: false, compactWidth: 180, width: 336 });
    await emit();
    await check('bubble');
    assert.match(await text('.twin'), /\$6\.40\s*55% context\s*\$28\.90 in 24h/);
    row.cacheIdle = true;
    s.compactWidth = 252;
    await emit();
    await check('bubble warning');
    s.expanded = true;
    await emit();
    assert.equal(await p.locator('.ratio').count(), 1);
    await select('.alert', 'a', 'cache');
    assert.match(await text('.pocket'), /Probably expired/);

    assert.deepEqual(errors, []);
    console.log('PASS chip, panel, navigation, limits and fallback layouts');
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
