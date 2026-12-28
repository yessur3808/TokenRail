// Public GA4 web-stream ID only. An unset ID keeps both the tag and prompt off.
(() => {
  const id = 'G-4R9QZBRGT4';
  const root = '/TokenRail/';
  if (!/^G-[A-Z0-9]{6,16}$/.test(id) || location.origin !== 'https://yessur3808.github.io' ||
      !location.pathname.startsWith(root)) return;

  const pref = 'TokenRail:analytics:v1';
  const restricted = navigator.globalPrivacyControl === true || navigator.doNotTrack === '1';
  let enabled = false;
  const footer = document.querySelector('footer');
  const settings = document.createElement('button');
  settings.type = 'button';
  settings.textContent = 'Privacy settings';
  footer.append(settings);

  const box = document.createElement('aside');
  box.className = 'privacy-choice';
  box.setAttribute('aria-label', 'Website analytics');
  box.innerHTML = '<p>Allow Google Analytics to count page views, demo actions and download clicks? This sets analytics cookies on this site only. <a href="/TokenRail/privacy/">Details</a></p><div><button type="button" data-allow="no">Decline</button><button type="button" data-allow="yes">Allow</button></div>';
  document.body.append(box);
  function choice() {
    try {
      const {value, until} = JSON.parse(localStorage.getItem(pref));
      if (Date.now() < until && (value === 'yes' || value === 'no')) return value;
    } catch { /* Storage may be disabled. */ }
    return null;
  }
  function clearCookies() {
    for (const name of ['_tr_ga', '_tr_ga_' + id.slice(2)]) {
      document.cookie = name + '=;Max-Age=0;Path=' + root + ';SameSite=Lax;Secure';
    }
  }

  function gtag() { window.dataLayer.push(arguments); }
  function enable() {
    if (enabled || restricted) return;
    enabled = true;
    window.dataLayer = window.dataLayer || [];
    gtag('consent', 'default', {ad_storage: 'denied', ad_user_data: 'denied',
      ad_personalization: 'denied', analytics_storage: 'granted'});
    gtag('js', new Date());
    // Retain only known campaign tags. Never forward arbitrary query values.
    const page = new URL(location.pathname, location.origin);
    const params = new URLSearchParams(location.search);
    const campaigns = {
      utm_source: ['producthunt','hackernews','dailydev','github','linkedin','bluesky','mastodon','devto','reddit','newsletter'],
      utm_medium: ['launch','social','referral','email'],
      utm_campaign: ['tokenrail','preview','launch']
    };
    for (const [key, values] of Object.entries(campaigns)) {
      if (values.includes(params.get(key))) page.searchParams.set(key, params.get(key));
    }
    let referrer = '';
    try { referrer = new URL(document.referrer).origin; } catch { /* Direct visit. */ }
    gtag('config', id, {
      allow_google_signals: false, allow_ad_personalization_signals: false,
      cookie_prefix: '_tr', cookie_domain: 'none', cookie_path: root,
      cookie_expires: 15552000, cookie_update: false,
      page_location: page.href, page_referrer: referrer
    });
    const tag = document.createElement('script');
    tag.async = true;
    tag.referrerPolicy = 'no-referrer';
    tag.src = 'https://www.googletagmanager.com/gtag/js?id=' + id;
    document.head.append(tag);
  }
  function record(name, fields = {}) {
    if (enabled) gtag('event', name, {...fields, send_to: id});
  }
  const saved = choice();
  box.hidden = restricted || saved !== null;
  if (restricted) {
    settings.textContent = 'Analytics off';
    settings.disabled = true;
    clearCookies();
    return;
  }
  settings.onclick = () => {
    box.hidden = false;
    box.querySelector('button').focus({preventScroll:true});
  };
  box.addEventListener('click', event => {
    const value = event.target.closest('[data-allow]')?.dataset.allow;
    if (!value) return;
    try { localStorage.setItem(pref, JSON.stringify({value, until: Date.now() + 15552000000})); }
    catch { /* This choice lasts only on the current page. */ }
    box.hidden = true;
    if (value === 'yes') enable();
    else {
      clearCookies();
      if (enabled) {
        window['ga-disable-' + id] = true;
        enabled = false;
        location.reload();
      }
    }
  });
  window.addEventListener('storage', event => {
    if ((event.key === pref || event.key === null) && enabled && choice() !== 'yes') {
      window['ga-disable-' + id] = true;
      enabled = false;
      location.reload();
    }
  });
  if (saved === 'yes') enable();
  else clearCookies();

  const film = document.querySelector('video')?.dataset.film || 'quotas';
  document.addEventListener('click', event => {
    const el = event.target.closest('a,button');
    if (!el || !enabled) return;
    if (el.matches('[data-mode]')) {
      record('demo_scenario', {scenario: el.dataset.mode});
    } else if (el.matches('#rows button, #settings, #replay, #refresh, #tint')) {
      record('demo_interaction', {control: el.id || 'model'});
    } else if (el.matches('[data-time]')) {
      record('walkthrough_select', {film, chapter: el.dataset.time});
    } else if (el.matches('a[href]')) {
      const url = new URL(el.href);
      const file = url.pathname.split('/').pop();
      if (url.hostname === 'github.com' && url.pathname.startsWith('/yessur3808/TokenRail/')) {
        if (/^TokenRail-(macOS\.zip|ubuntu-(arm64|amd64)\.deb|windows-(arm64|x64)\.zip)$/.test(file)) {
          record('download_click', {file_name: file, platform_name: file.split('-')[1].split('.')[0]});
        } else if (file.endsWith('.sha256') || file === 'SHA256SUMS') record('checksum_click');
        else if (url.pathname.includes('/workflows/windows.yml')) record('windows_preview');
        else record('github_visit');
      } else if (url.hostname === 'github.com') record('github_visit');
      else if (el.hasAttribute('download')) record('media_download', {file_name:file});
    }
  });
  document.addEventListener('tokenrail:brew_copy', () => record('brew_copy'));
  for (const video of document.querySelectorAll('video')) {
    video.addEventListener('playing', () => record('walkthrough_start', {film}), {once:true});
    video.addEventListener('ended', () => record('walkthrough_complete', {film}));
  }
})();
