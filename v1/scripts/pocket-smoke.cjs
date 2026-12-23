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
        '.twin,.twin-line,.pill-shell,.pocket,.hero,.part,.part > button,.event,.fact,.thread-title,.limit,header,.axis')]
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

    // ---- One page: the list is the legend and opens in place with one click
    reset();
    await emit();
    await select('.usage-chip', 'a', 'title');
    await check('chat');
    const lit = () => p.evaluate(() => [...new Set([...document.querySelectorAll('.chart i.lit')].map((e) => e.dataset.k))]);
    const away = () => p.mouse.move(210, 5);
    assert.equal(await p.locator('.chart button').count(), 7);
    assert.match((await text('.parts')).replace(/\s+/g, ' ').trim(),
      /^Cache misses 457k tokens sent again, 3 times 33% \$2\.13 Rereading context 56 requests averaging \S+ tokens 31% \$1\.96 Output .* 17% \$1\.11 New input .* 13% \$0\.85 Agents 2 runs 5% \$0\.35$/);
    // The underline keeps clear of the edge, and the chip text stays at its toolbar height.
    const gap = await p.evaluate(() => {
      const tokens = document.querySelector('.strip-tokens').getBoundingClientRect();
      return innerHeight - (tokens.bottom + 5);
    });
    assert(gap >= 7 && gap <= 10, 'underline gap ' + gap);
    const text0 = await p.locator('.strip-tokens').boundingBox();
    assert(Math.abs(p.viewportSize().height - 6 - (text0.y + text0.height / 2) - 14) < 0.6, 'the chip moved');
    // New data between press and release must not swallow a click on Options.
    await clear();
    await p.hover('[data-cmd=menu]');
    await p.mouse.down();
    row.amount = '$6.41';
    await emit();
    await p.mouse.up();
    assert.equal((await sent('open_options')).length, 1);
    row.amount = '$6.40';
    await emit();
    await away();
    // Every row's key matches its color in the chart, and no two are alike.
    const keys = await p.evaluate(() => [...document.querySelectorAll('.part')].map((e) => {
      const id = e.querySelector('[data-open]').dataset.open;
      return [getComputedStyle(e.querySelector('.key')).backgroundColor, getComputedStyle(document.querySelector(`.chart i[data-k="${id}"]`)).backgroundColor];
    }));
    assert(keys.every(([a, b]) => a === b) && new Set(keys.map((k) => k[0])).size === 5);
    await p.hover('[data-open=output]');
    assert.deepEqual(await lit(), ['output']);
    await away();
    assert.deepEqual(await lit(), []);

    await p.click('[data-open=miss]');
    await fit();
    await away();
    assert.deepEqual(await lit(), ['miss']);
    await check('misses open');
    assert.match((await text('.inside')).replace(/\s+/g, ' ').trim(),
      /\d\d:\d\d Expired after 2 h idle, 240k tokens \$1\.20 .*1\.2 h idle, 121k tokens \$0\.62 .*Lost mid-chat, 96k tokens \$0\.31 .*Compacted at .*Cache lasts about 1 h without use If it expires, next request \+\$1\.36/);
    assert.equal(await p.locator('.plot .missed').count(), 3);
    await emit();
    assert.deepEqual(await lit(), ['miss'], 'a refresh keeps the open row');
    // Opening another row closes the first. Clicking again closes it.
    await p.click('[data-open=read]');
    await fit();
    assert.equal(await p.locator('.inside').count(), 1);
    assert.match(await text('.inside'), /Context now\s*142k of 258k, 55%/);
    await check('context open');
    await p.click('[data-open=read]');
    assert.equal(await p.locator('.inside').count(), 0);
    for (const part of ['new', 'output']) {
      await p.click(`[data-open=${part}]`);
      await fit();
      await check([part, 'open']);
      assert.equal(await p.locator('.inside .event').count(), 5);
      assert.match(await text('.inside .event >> nth=4'), /52 other requests/);
    }
    await p.click('[data-open=agents]');
    await fit();
    assert.match(await text('.inside'), /reviewer[^]*4 requests[^]*\$0\.22[^]*docs lookup[^]*\$0\.13/);
    await clear();
    await p.click('.inside .link');
    assert.deepEqual((await sent('click_subagent'))[0][1], { subId: 'one' });

    // An hour filters the same page, including the open breakdown.
    await p.locator('.chart button').nth(5).click();
    await fit();
    assert.match(await text('.hero'), /\$1\.72\s*\d\d:\d\d to \d\d:\d\d/);
    assert.equal(await p.locator('[data-open=agents]').count(), 0);
    await p.click('[data-open=miss]');
    await fit();
    assert.equal(await p.locator('.inside .event').count(), 1);
    await check('hour open');
    await p.keyboard.press('Escape');
    assert.equal(await p.locator('.inside').count(), 0);
    await p.keyboard.press('Escape');
    assert.match(await text('.hero'), /last 24h/);
    await p.locator('.chart button').first().click();
    await p.click('.hero button');
    assert.match(await text('.hero'), /last 24h/);

    // The same page by model
    await p.click('[data-by=model]');
    await fit();
    assert.match((await text('.parts')).replace(/\s+/g, ' ').trim(), /gpt-6\.3-astra 95% \$6\.05 gpt-6\.2-sol 5% \$0\.35/);
    await p.click('[data-open="gpt-6.2-sol"]');
    await away();
    assert.deepEqual(await lit(), ['gpt-6.2-sol']);
    await p.click('[data-by=cost]');

    // ---- Chats: ranked, one click to a chat's costs, back to the list
    row.title = '<img src=x onerror=window.bad=1>';
    await emit();
    await select('[data-part="today"]', 'a', 'today');
    await check('chats');
    assert.match(await text('.thread-list'), /Fix toolbar[^]*Release notes[^]*<img src=x[^]*Investigate[^]*52%[^]*Pricing/);
    assert.equal(await p.locator('img').count(), 0);
    assert.equal(await p.evaluate(() => window.bad), undefined);
    await select('[data-row-id="o0"] .thread-title', 'o0', 'price');
    assert.match(await text('header'), /Fix toolbar spacing/);
    assert.equal(await p.locator('.parts').count(), 1);
    await select('[data-go=back]', 'a', 'today');
    await clear();
    await p.click('[data-row-id="o1"] .visit');
    assert.deepEqual((await sent('click_row'))[0][1], { rowId: 'o1', part: 'title' });
    await p.click('[data-cmd=toggle_order]');
    assert.equal((await sent('toggle_order')).length, 1);
    await select('[data-go=back]', 'a', 'title');
    assert.equal(await p.locator('[data-go=back]').count(), 0);
    s.rows.push(...Array.from({ length: 35 }, (_, i) => ({ ...s.rows[1], id: 'x' + i })));
    await select('[data-part="today"]', 'a', 'today');
    assert(await p.locator('.thread-list').evaluate((e) => e.scrollHeight > e.clientHeight));

    // ---- States without data or misses
    reset();
    s.breakdown.timeline = null;
    await emit();
    await select('.usage-chip', 'a', 'title');
    assert.match(await text('.pocket'), /Reading this chat/);
    const empty = pillState().breakdown.timeline;
    for (const h of empty.hours) for (const k of Object.keys(h)) h[k] = 0;
    s.breakdown.timeline = { ...empty, points: [], models: [], agents: [] };
    await emit();
    assert.match(await text('.pocket'), /No priced requests/);
    const clean = pillState().breakdown.timeline;
    clean.hours.forEach((h) => { h.miss = 0.0001; });
    clean.points.forEach((x) => { Object.assign(x, { miss: 0, cause: null }); });
    s.breakdown.timeline = clean;
    await emit();
    assert.equal(await p.locator('.part.bad').count(), 0);
    assert.match(await text('.part.none'), /^\s*No cache misses\s*$/);
    assert.match(await text('.part >> nth=0'), /Rereading context/);
    await p.click('[data-open=miss]');
    await fit();
    assert.match(await text('.inside'), /Compacted at/);
    row.cacheIdle = true;
    await emit();
    assert.match(await text('.inside'), /Probably expired, next request/);

    row.cacheIdle = false;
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
    // Exhausted 3p pool inside Antigravity must not warn while on a Gemini model,
    // and must warn when on an Antigravity Claude/GPT model.
    s.limits = [plan('antigravity', [
      limit('5-hour (Gemini)', 13, 'ok', { group: 'gemini' }),
      limit('Weekly (Gemini)', 31, 'ok', { group: 'gemini' }),
      limit('5-hour (Claude and GPT)', 100, 'critical', { group: '3p' }),
    ])];
    s.activePlan = 'antigravity';
    row.latest.model = 'gemini-4-neon';
    await emit();
    assert.doesNotMatch(await text('.usage-chip'), /Antigravity\s*100%/);
    row.latest.model = 'claude-opus-5-5-high';
    await emit();
    assert.match(await text('.usage-chip'), /Antigravity\s*100%/);
    s.activePlan = null;
    row.latest.model = 'gpt-6.3-astra';
    s.limits = [plan('claude', [limit('5-hour', 78, 'warning'), limit('Weekly', 41)]), plan('codex', [limit('5-hour', 3), limit('Weekly', 12)]),
      plan('t3code', [limit('Monthly budget', 62, 'warning', { budget: [1240, 2000] })])];
    await emit();
    s.breakdown.timeline.providers = ['claude', 'codex', 'antigravity'];
    await emit();
    assert.match(await text('.limits'), /Antigravity limits are off/);
    await p.click('.limit-off');
    assert.match(await text('.ask-box'), /Show Antigravity limits\?/);
    await p.click('[data-ask=decline]');
    assert.equal(await p.locator('.ask-box').count(), 0);
    await clear();
    await p.click('.limit-off');
    await p.click('[data-ask=allow]');
    assert.equal((await sent('toggle_antigravity_limits')).length, 1);
    s.antigravityLimits = true;
    await emit();
    assert.match(await text('.limits'), /Open Antigravity to update/);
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
    assert.match(await text('.hero'), /Show all 24 h/);

    // ---- Floating strip beside an editor, in both directions
    for (const opensUp of [true, false]) {
      reset();
      Object.assign(s, { inline: false, compactWidth: 420, opensUp });
      await emit();
      await check('strip');
      assert.match(await text('.twin'), /\$6\.40[^]*\$28\.90 24h[^]*142k \/ 258k[^]*55%[^]*Cache 96%/);
      for (const [part, expected] of [['tokens', /Context now/], ['cache', /Cache lasts about/], ['price', /\$18\.90 all time/], ['today', /Codex chats/]]) {
        await select(`.twin [data-part="${part}"]`, 'a', part);
        assert.match(await text('.pocket'), expected);
        assert.equal(await p.locator(`.twin [data-part="${part}"]`).getAttribute('aria-pressed'), 'true');
        const strip = await p.locator('.twin-line').boundingBox();
        const edge = opensUp ? p.viewportSize().height - strip.y - strip.height : strip.y;
        assert(Math.abs(edge - 1) < 1, 'the strip stays against the editor');
      }
      await clear();
      await p.click('[data-go=back]');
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
    assert.equal(await p.locator('.parts').count(), 1);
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
