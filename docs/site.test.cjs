// NODE_PATH should include Playwright. Set CHROMIUM to a Chrome for Testing binary.
// Run with node docs/site.test.cjs. Only local files and mock API responses are used.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { fileURLToPath, pathToFileURL } = require('node:url');
const { chromium } = require('playwright');

const origin = 'https://yessur3808.github.io/TokenRail/';
const sitemap = fs.readFileSync(__dirname + '/sitemap.xml', 'utf8');
const paths = Array.from(sitemap.matchAll(/<loc>(.*?)<\/loc>/g), m => m[1].slice(origin.length));
const home = pathToFileURL(__dirname + '/index.html').href;

async function checkPages(page) {
  const titles = new Set();
  for (const path of paths) {
    await page.goto(new URL(path + 'index.html', home).href);
    assert.equal(await page.locator('link[rel=canonical]').getAttribute('href'), origin + path);
    assert.equal(JSON.parse(await page.locator('[type="application/ld+json"]').textContent()).url, origin + path);
    titles.add(await page.title());
    const links = await page.evaluate(() => Array.from(document.querySelectorAll('[href], [src]'),
      el => new URL(el.getAttribute('href') || el.getAttribute('src'), document.baseURI).href));
    for (const link of links.filter(link => link.startsWith('file:'))) {
      const file = fileURLToPath(link);
      const target = file.endsWith('/') ? file + 'index.html' : file;
      assert.ok(fs.existsSync(target), path + ' → ' + target);
      const hash = new URL(link).hash;
      if (hash && target.endsWith('.html') && !hash.startsWith('#t=')) {
        assert.ok(fs.readFileSync(target, 'utf8').includes('id="' + hash.slice(1) + '"'), link);
      }
    }
    if (path === '') {
      await page.locator('details').evaluateAll(items => items.forEach(item => item.open = true));
      assert.match(await page.locator('#faq').innerText(), /brew trust --cask yessur3808\/tokenrail\/tokenrail/);
    }
    for (const width of [1440, 951, 768, 601, 390, 320]) {
      await page.setViewportSize({width, height: 900});
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth), path + ' overflows at ' + width);
    }
  }
  assert.equal(titles.size, paths.length);
}

async function checkTracking(browser) {
  // Exercise a simulated production origin without sending any traffic to GA.
  const page = await browser.newPage({ viewport: {width: 390, height: 844}, reducedMotion:'reduce' });
  let loads = 0;
  const failures = [];
  page.on('pageerror', err => failures.push(err.message));
  await page.route('**/*', route => {
    const url = new URL(route.request().url());
    if (url.hostname === 'www.googletagmanager.com') {
      loads++;
      return route.fulfill({body:'', contentType:'application/javascript'});
    }
    if (url.hostname === 'api.github.com') return route.abort();
    if (!url.href.startsWith(origin)) {
      failures.push(url.hostname);
      return route.abort();
    }
    let file = url.pathname.slice('/TokenRail/'.length);
    if (!file || file.endsWith('/')) file += 'index.html';
    if (file === 'analytics.js') return route.fulfill({contentType:'application/javascript',
      body:fs.readFileSync(__dirname + '/analytics.js','utf8').replace(/const id = '[^']*';/, "const id = 'G-TOKENRAIL1';")});
    return route.fulfill({path:__dirname + '/' + file});
  });
  await page.goto(origin+'?utm_source=producthunt&utm_medium=launch&secret=do-not-leak#live');
  await page.locator('[data-allow=no]').click();
  await page.reload();
  assert.equal(loads,0);
  assert.equal(await page.locator('.privacy-choice').isVisible(),false);
  await page.locator('footer button').click();
  await page.locator('[data-allow=yes]').click();
  await page.locator('[data-mode=offline]').click();
  await page.evaluate(() => {
    document.dispatchEvent(new Event('tokenrail:brew_copy'));
    document.querySelector('video').dispatchEvent(new Event('playing'));
    document.querySelector('video').dispatchEvent(new Event('ended'));
    document.addEventListener('click', e => e.preventDefault(), {once:true});
    document.querySelector('a[aria-label="Download for Mac"]').click();
  });
  const commands = () => page.evaluate(() => dataLayer.map(x => Array.from(x)));
  const events = await commands();
  assert.equal(loads,1);
  assert.equal(events.filter(row => row[0]==='config').length,1);
  assert.equal(events[2][2].page_location, origin+'?utm_source=producthunt&utm_medium=launch');
  assert.equal(events[2][2].allow_google_signals,false);
  assert.deepEqual(events.filter(row => row[0]==='event').map(x=>x[1]),[
    'demo_scenario','brew_copy','walkthrough_start','walkthrough_complete','download_click']);
  assert.equal(events.at(-1)[2].file_name,'TokenRail-macOS.zip');
  await page.goto(origin+'layouts/');
  await page.evaluate(() => {
    const video = document.querySelector('video');
    video.play = () => Promise.resolve();
    document.querySelector('[data-time="8.5"]').click();
    video.dispatchEvent(new Event('playing'));
    video.dispatchEvent(new Event('ended'));
  });
  const filmEvents = (await commands()).filter(row => row[0] === 'event');
  assert.deepEqual(filmEvents.map(row => [row[1], row[2].film]), [
    ['walkthrough_select','layouts'], ['walkthrough_start','layouts'], ['walkthrough_complete','layouts']]);
  assert.equal(filmEvents[0][2].chapter, '8.5');
  await page.goto(origin+'download/');
  await page.evaluate(() => {
    document.addEventListener('click', e => e.preventDefault());
    document.querySelectorAll('[href$=".deb"]').forEach(el=>el.click());
  });
  assert.deepEqual((await commands()).filter(x=>x[1]==='download_click').map(x=>x[2].file_name),
    ['TokenRail-ubuntu-amd64.deb','TokenRail-ubuntu-arm64.deb']);
  await page.locator('footer button').click();
  await Promise.all([page.waitForEvent('load'), page.locator('[data-allow=no]').click()]);
  assert.equal(loads,3); // One load per consented page (home, layouts and downloads).
  assert.equal(await page.evaluate(()=>typeof window.dataLayer),'undefined');
  await page.addInitScript(()=>Object.defineProperty(navigator,'globalPrivacyControl',{value:true}));
  await page.reload();
  assert.equal(await page.locator('footer button').isDisabled(),true);
  assert.deepEqual(failures,[]);
  await page.close();
  console.log('GA tag consent, click events, attribution, opt-out and GPC passed using a mocked stream.');
}

async function main() {
  const browser = await chromium.launch({executablePath: process.env.CHROMIUM, headless: true});
  try {
    const page = await browser.newPage({ reducedMotion: 'reduce', hasTouch: true });
    page.setDefaultTimeout(4000);
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    let fail = false;
    await page.route(/^https?:/, route => {
      const url = new URL(route.request().url());
      if (url.origin !== 'https://api.github.com' || !url.pathname.startsWith('/repos/yessur3808/TokenRail')) {
        errors.push(url.href);
        return route.abort();
      }
      if (fail) return route.fulfill({status: 403, json: {message: 'rate limited'}});
      if (!url.pathname.endsWith('/releases')) return route.fulfill({json: {stargazers_count: 1234}});
      const second = url.searchParams.get('page') === '2';
      const assets = [
        {name: 'TokenRail-macOS.zip', id: 1, download_count: 7},
        {name: 'TokenRail-ubuntu-amd64.deb', id: 2, download_count: 3},
        {name: 'TokenRail-ubuntu-amd64.deb.sha256', id: 3, download_count: 6},
        {name: 'TokenRail-demo.mp4', id: 4, download_count: 5}
      ];
      return route.fulfill({json: second
        ? [{assets: [assets[0], {name: 'TokenRail-ubuntu-arm64.deb', id: 5, download_count: 2}]}]
        : [{assets}, ...Array(99).fill({assets: []})]});
    });
    await checkPages(page);
    for (const [path, chapter] of [['demo', 5.5], ['layouts', 8.5]]) {
      await page.goto(new URL(path + '/index.html#t=' + chapter, home).href);
      const video = page.locator('video');
      assert.equal(await video.evaluate(el => el.currentTime), chapter);
      await page.locator('[data-time="2.5"]').click();
      await page.waitForFunction(() => {
        const player = document.querySelector('video');
        return !player.paused && player.currentTime > 2.5 && player.currentTime < 5;
      });
      await video.evaluate(el => el.pause());
    }
    await checkTracking(browser);
    await page.clock.install();
    await page.goto(home);
    await page.getByText('1,234 GitHub stars').waitFor();
    await page.getByText('12 release downloads').waitFor();
    const info = page.locator('#info');
    await page.tap('[data-mode=exhaust]');
    assert.match(await info.innerText(), /100%/);
    assert.match(await info.innerText(), /132,000/);
    await page.clock.fastForward(11000);
    assert.match(await info.innerText(), /132,000/);
    assert.match(await info.innerText(), /\b0%/);
    await page.tap('[data-mode=exhaust]');
    await page.tap('#settings');
    await page.clock.fastForward(11000);
    assert.ok(await page.locator('#models').isVisible());
    await page.tap('[data-mode=exhaust]');
    await page.tap('[data-mode=offline]');
    await page.clock.fastForward(11000);
    assert.match(await info.innerText(), /Cached/);
    assert.equal(await page.locator('#rows button:nth-child(2) circle').count(), 0);
    assert.equal(await page.locator('#rows button:last-child circle').count(), 28);
    await page.tap('[data-mode=normal]');
    await page.tap('#settings');
    await page.check('#compact');
    await page.check('#counts');
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('.reading:visible').count(), 0);
    await page.tap('[data-mode=reset]');
    assert.match(await info.innerText(), /New session/);
    await page.evaluate(() => Object.defineProperty(navigator, 'clipboard', {value: undefined}));
    await page.tap('#copy');
    assert.equal(await page.evaluate(() => window.getSelection().toString()), 'brew install --cask yessur3808/tokenrail/tokenrail');
    fail = true;
    await page.goto(home, {waitUntil: 'networkidle'});
    assert.equal(await page.locator('#stars').innerText(), 'GitHub stars');
    assert.equal(await page.locator('#downloads').innerText(), 'Release downloads');
    assert.deepEqual(errors, []);
    console.log(paths.length + ' pages, local links, metadata, layouts, quota states and GitHub counters passed.');
  } finally {
    await browser.close();
  }
}

main().catch(error => { console.error(error); process.exitCode = 1; });
