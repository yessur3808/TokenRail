// Fictional snapshots from the film. The preview never contacts an account.
const samples = [
  { name: 'GPT-6.3 Astra', tool: 'Codex', icon: 'openai', label: 'Weekly', used: [38, 41], tokens: [69012, 72982], note: 'Shared · Resets in 2d 4h' },
  { name: 'Opus 5.5', tool: 'Claude Code', icon: 'claude', label: 'Session', used: [72, 74], tokens: [99684, 102196], note: 'Updated just now · Resets in 1h 42m' },
  { name: 'Gemini 4 Neon', tool: 'Cursor', icon: 'gemini', badge: 'cursor', label: 'Account', used: [54, 56], tokens: [53676, 55210], note: 'Shared · Resets in 3h 30m' },
  { name: 'Gemini 4 Neon', tool: 'Antigravity', icon: 'gemini', badge: 'antigravity-color', label: 'Tokens', tokens: [46008, 48008], total: [72648, 74648] },
  { name: 'Grok 4.7', tool: 'Grok', icon: 'grok', label: 'Cap', used: [30.3, 32.8], tokens: [24216, 26216], note: 'Daily cap · 80,000 tokens' }
];
const rows = document.querySelector('#rows');
const info = document.querySelector('#info');
const models = document.querySelector('#models');
const settings = document.querySelector('#settings');
const toggles = document.querySelector('#toggles');
const preview = document.querySelector('.preview');
const tint = document.querySelector('#tint');
const refresh = document.querySelector('#refresh');
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const counts = document.querySelector('#counts');
const compact = document.querySelector('#compact');
const scenarios = document.querySelectorAll('[data-mode]');
const outcome = document.querySelector('#outcome');
const timer = document.querySelector('#timer');
let snapshot = 0;
let mode = 'normal';
let countdown;

function reading(item) {
  const session = item.label === 'Session';
  const offline = mode === 'offline' && item.used && item.label !== 'Cap';
  let used = item.used?.[snapshot];
  let tokens = item.tokens[snapshot];
  let note = item.note;
  if (offline) {
    note = 'Cached ' + used + '% · 16 min ago · Local counts only';
    used = undefined;
  } else if (session && (mode === 'exhaust' || mode === 'reset')) {
    used = mode === 'exhaust' ? 100 : 0;
    tokens = snapshot ? 134512 : 132000;
    note = used ? 'Session exhausted · Waiting for reset' : 'New session · Daily tokens retained';
  }
  return {used, tokens, note};
}

function select(index) {
  const item = samples[index];
  const row = rows.children[index];
  for (const button of rows.children) button.setAttribute('aria-pressed', button === row);
  const {used, tokens, note} = reading(item);
  const forecast = item.label === 'Session' && mode === 'normal';
  const cap = item.label === 'Cap';
  let secondLabel = cap ? 'Token cap used' : item.label + ' quota used';
  let secondValue = used + '%';
  if (item.total) {
    secondLabel = 'Including cache reads';
    secondValue = item.total[snapshot].toLocaleString('en-US');
  } else if (used == null) {
    secondLabel = 'Shared quota';
    secondValue = 'Offline';
  }
  const breakdown = 'No live quota · High ' + (snapshot ? '32.7k' : '30.7k') + ' · Medium 15.3k';
  info.innerHTML = `
    <strong>${item.name} · ${item.tool}</strong>
    <dl>
      <div><dt>${cap ? 'Tokens today' : 'New tokens today'}</dt><dd>${tokens.toLocaleString('en-US')}</dd></div>
      <div><dt>${secondLabel}</dt><dd>${secondValue}</dd></div>
    </dl>
    ${forecast ? '<div class="forecast"><svg viewBox="0 0 74 20" aria-hidden="true"><path d="M1 18L12 16 19 16 24 12 36 10 40 11 52 7"/><path stroke-dasharray="3 3" d="M52 7L73 1"/></svg>At this pace · 100% in ~19m</div>' : ''}
    <div class="note">${note || breakdown}</div>`;
  const offset = row.offsetTop + row.offsetHeight / 2 - rows.parentElement.offsetHeight / 2;
  info.style.setProperty('--offset', offset + 'px');
}

function configure(open) {
  settings.setAttribute('aria-expanded', open);
  models.hidden = !open;
  info.hidden = open;
  if (!open) {
    const active = rows.querySelector('button[aria-pressed="true"]:not([hidden])') ||
      rows.querySelector('button:not([hidden])');
    if (active) select(Number(active.dataset.index));
    else {
      info.style.setProperty('--offset', '0px');
      info.innerHTML = '<strong>All models hidden</strong><p>Use the gear to show a model.</p>';
    }
  }
}

// Spread the orb colors over the filled arc, including a fractional last dot.
function dots(percent) {
  if (percent == null) return '';
  const progress = percent * 28 / 100;
  return Array.from({length: 28}, (_, i) => {
    const angle = Math.PI * i / 14;
    const amount = Math.min(1, Math.max(0, progress - i));
    const t = Math.min(1, i / Math.max(2, progress - 1));
    const r = .8 + (.45 + .32 * t) * amount;
    const x = 22 + 18.5 * Math.sin(angle), y = 22 - 18.5 * Math.cos(angle);
    const pair = t < .5 ? 'var(--pink), var(--violet)' : 'var(--violet), var(--blue)';
    const color = 'color-mix(in srgb, ' + pair + ' ' + (t < .5 ? t * 200 : t * 200 - 100) + '%)';
    const fill = amount ? 'color-mix(in srgb, var(--guide), ' + color + ' ' + amount * 100 + '%)' : 'var(--guide)';
    return `<circle cx="${x}" cy="${y}" r="${r}" style="fill:${fill}"/>`;
  }).join('');
}

function renderReadings() {
  samples.forEach((item, i) => {
    const row = rows.children[i];
    const {used, tokens} = reading(item);
    const showTokens = counts.checked || used == null;
    const value = showTokens ? Math.round(tokens / 1000) + 'k' : used + '%';
    const label = showTokens ? 'Tokens' : item.label;
    row.classList.toggle('exhausted', used >= 100);
    row.querySelector('.reading').innerHTML = value + '<small>' + label + '</small>';
    row.querySelector('svg').innerHTML = dots(used);
    row.setAttribute('aria-label', [item.name, item.tool, value, label, used >= 100 ? 'exhausted' : ''].filter(Boolean).join(', '));
  });
}

samples.forEach((item, index) => {
  const button = document.createElement('button');
  button.dataset.index = index;
  button.innerHTML = `
    <span class="ring">
      <svg viewBox="0 0 44 44" aria-hidden="true"></svg>
      <img src="assets/${item.icon}.svg" alt="">
      ${item.badge ? '<img class="badge" src="assets/' + item.badge + '.svg" alt="">' : ''}
    </span><span class="reading"></span>`;
  button.addEventListener('pointerenter', event => {
    if (event.pointerType === 'mouse' && models.hidden) select(index);
  });
  button.addEventListener('focus', () => { if (models.hidden) select(index); });
  button.addEventListener('click', () => { configure(false); select(index); });
  rows.append(button);
  const label = document.createElement('label');
  label.append(item.name + ' · ' + item.tool);
  const toggle = document.createElement('input');
  toggle.type = 'checkbox';
  toggle.checked = true;
  toggle.onchange = () => { button.hidden = !toggle.checked; };
  label.append(toggle);
  toggles.append(label);
});
renderReadings();
select(1);

function simulate(next, automatic = false) {
  clearInterval(countdown);
  timer.textContent = '';
  mode = next;
  for (const button of scenarios) button.setAttribute('aria-pressed', button.dataset.mode === mode);
  outcome.textContent = {
    normal: 'Pick a model or simulate a Claude session limit.',
    exhaust: 'Claude hit 100%. Simulated reset in',
    reset: 'Fresh Claude reading at 0%. Today’s tokens stay.',
    offline: 'Stale quotas give way to local tokens. Caps still work.'
  }[mode];
  if (mode === 'exhaust') {
    const deadline = Date.now() + 10000;
    timer.textContent = '10s';
    countdown = setInterval(() => {
      const seconds = Math.ceil((deadline - Date.now()) / 1000);
      if (seconds <= 0) simulate('reset', true);
      else timer.textContent = seconds + 's';
    }, 1000);
  }
  // A timed reset should not dismiss settings or interrupt another model.
  if (automatic) {
    renderReadings();
    if (models.hidden) configure(false);
    return;
  }
  // Reveal the example for button-initiated scenarios.
  rows.children[1].hidden = false;
  toggles.children[1].querySelector('input').checked = true;
  counts.checked = false;
  renderReadings();
  configure(false);
  select(1);
}
for (const button of scenarios) button.onclick = () => simulate(button.dataset.mode);
counts.onchange = renderReadings;
compact.onchange = () => preview.classList.toggle('compact', compact.checked);

refresh.onclick = () => {
  if (!reduced.matches) refresh.querySelector('svg').animate(
    [{ transform: 'rotate(0deg)' }, { transform: 'rotate(360deg)' }],
    { duration: 550, easing: 'ease-out' }
  );
  snapshot = 1 - snapshot;
  renderReadings();
  configure(false);
};
settings.onclick = () => configure(models.hidden);
tint.onclick = () => {
  const light = preview.classList.toggle('light');
  tint.setAttribute('aria-pressed', light);
  tint.querySelector('span').textContent = light ? 'Dark' : 'Light';
};
document.querySelector('#replay').onclick = () => {
  configure(false);
  if (reduced.matches) return;
  preview.classList.remove('replaying');
  void preview.offsetWidth;
  preview.classList.add('replaying');
};
preview.querySelector('.handle').onanimationend = event => {
  if (event.animationName === 'handle') preview.classList.remove('replaying');
};
document.addEventListener('pointerdown', e => {
  if (!models.hidden && !preview.contains(e.target)) configure(false);
});
preview.addEventListener('keydown', e => {
  if (e.key === 'Escape' && !models.hidden) {
    configure(false);
    settings.focus();
  }
});
new ResizeObserver(() => {
  if (models.hidden) configure(false);
}).observe(rows);

const dialog = document.querySelector('#demo');
const video = dialog.querySelector('video');
function watch(seconds, play = true) {
  dialog.showModal();
  video.currentTime = seconds;
  if (play) video.play().catch(() => { /* Native controls remain available. */ });
}
for (const link of document.querySelectorAll('[data-time]')) {
  link.addEventListener('click', event => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    watch(Number(link.dataset.time));
  });
}
dialog.addEventListener('click', event => {
  if (event.target !== dialog) return;
  const bounds = dialog.getBoundingClientRect();
  if (event.clientX < bounds.left || event.clientX > bounds.right ||
      event.clientY < bounds.top || event.clientY > bounds.bottom) dialog.close();
});
dialog.addEventListener('close', () => {
  video.pause();
  if (location.hash === '#demo') history.replaceState(null, '', location.pathname + location.search);
});
function followHash() {
  if (location.hash === '#demo' && !dialog.open) watch(0, false);
  if (location.hash === '#versions') document.querySelector('#versions').open = true;
}
document.querySelector('a[href="#versions"]').onclick = () => {
  document.querySelector('#versions').open = true;
};
window.addEventListener('hashchange', followHash);
followHash();

const copy = document.querySelector('#copy');
const command = document.querySelector('#command');
copy.hidden = false;
copy.onclick = async () => {
  try {
    await navigator.clipboard.writeText(command.textContent);
    copy.textContent = 'Copied';
    document.dispatchEvent(new Event('tokenrail:brew_copy'));
  } catch {
    const range = document.createRange();
    range.selectNodeContents(command);
    window.getSelection().removeAllRanges();
    window.getSelection().addRange(range);
    copy.textContent = 'Selected';
  }
  setTimeout(() => { copy.textContent = 'Copy'; }, 2500);
};
