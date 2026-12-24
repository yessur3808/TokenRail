// Static examples from the walkthrough. No connection to a local TokenRail ledger.
const samples = [
  { name: 'GPT-6 Astra', tool: 'Codex', icon: 'openai', color: '#b69aff', used: 38, tokens: '69.0k', note: 'Weekly quota · Resets Jan 16 at 14:30' },
  { name: 'Opus 5.5', tool: 'Claude Code', icon: 'claude', color: '#ff9e80', used: 72, tokens: '99.7k', note: 'Session resets Jan 16 at 15:00  ·  Week 43%' },
  { name: 'Gemini 4 Neon', tool: 'Cursor', icon: 'gemini', badge: 'cursor', color: '#87b8ff', used: 54, tokens: '53.7k', note: 'Cursor quota · Resets Jan 16 at 15:30' },
  { name: 'Gemini 4 Neon', tool: 'Antigravity', icon: 'gemini', badge: 'antigravity-color', color: '#87b8ff', tokens: '46.0k', total: '72.6k', note: 'High 30.7k  ·  Medium 15.3k' },
  { name: 'Grok 4.7', tool: 'Grok', icon: 'grok', color: '#eceef6', used: 21, tokens: '15.3k', note: 'Grok quota · Resets Jan 16 at 16:30' }
];

const rows = document.querySelector('#rows');
const info = document.querySelector('#info');
const models = document.querySelector('#models');
const settings = document.querySelector('#settings');
const toggles = document.querySelector('#toggles');
const preview = document.querySelector('.preview');

function select(index) {
  const item = samples[index];
  const row = rows.children[index];
  const title = item.name + ' · ' + item.tool;
  for (const button of rows.children) {
    button.setAttribute('aria-pressed', button === row);
  }
  info.innerHTML = `
    <strong>${title}</strong>
    <dl>
      <div><dt>New tokens today</dt><dd>${item.tokens}</dd></div>
      <div><dt>${item.total ? 'Including cache reads' : 'Shared quota used'}</dt>
        <dd style="color:${item.color}">${item.total ?? item.used + '%'}</dd>
      </div>
    </dl>
    <div class="note">${item.note}</div>`;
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
    else info.innerHTML = '<strong>All models hidden</strong><p>Use the gear to show a model.</p>';
  }
}

samples.forEach((item, index) => {
  const button = document.createElement('button');
  const title = item.name + ' · ' + item.tool;
  const value = item.total ? item.tokens + ' tokens' : item.used + '%';
  button.dataset.index = index;
  button.setAttribute('aria-label', title + ', ' + value);
  button.innerHTML = `
    <span class="ring">
      <svg viewBox="0 0 44 44" aria-hidden="true">
        <circle cx="22" cy="22" r="20" stroke="#383940"/>
        <circle cx="22" cy="22" r="20" stroke="${item.color}" pathLength="100"
          stroke-dasharray="${item.used || 0} 100" stroke-linecap="${item.used ? 'round' : 'butt'}"/>
      </svg>
      <img src="assets/${item.icon}.svg" alt="">
      ${item.badge ? '<img class="badge" src="assets/' + item.badge + '.svg" alt="">' : ''}
    </span>
    <span>${item.total ? item.tokens + '<small>tokens</small>' : value}</span>`;
  button.addEventListener('pointerenter', event => {
    if (event.pointerType === 'mouse' && models.hidden) select(index);
  });
  button.addEventListener('click', () => {
    if (!models.hidden) configure(false);
    refreshSample();
    select(index);
  });
  rows.append(button);

  const label = document.createElement('label');
  label.append(title);
  const toggle = document.createElement('input');
  toggle.type = 'checkbox';
  toggle.checked = true;
  toggle.onchange = () => { button.hidden = !toggle.checked; };
  label.append(toggle);
  toggles.append(label);
});

const refresh = document.querySelector('#refresh');
function refreshSample() {
  if (!window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
    refresh.querySelector('svg').animate(
      [{ transform: 'rotate(0deg)', color: '#70f6d1' }, { transform: 'rotate(360deg)' }],
      { duration: 550, easing: 'ease-out' }
    );
  }
}
refresh.onclick = () => {
  refreshSample();
  // Alternate between two illustrative snapshots. No local account access.
  const next = samples[0].used === 38;
  const values = next ? [41, 74, 56, null, 22] : [38, 72, 54, null, 21];
  samples.forEach((item, i) => {
    const row = rows.children[i];
    if (item.total) {
      item.tokens = next ? '48.0k' : '46.0k';
      item.total = next ? '74.6k' : '72.6k';
      item.note = next ? 'High 32.7k  ·  Medium 15.3k' : 'High 30.7k  ·  Medium 15.3k';
      row.lastElementChild.firstChild.nodeValue = item.tokens;
    } else {
      item.used = values[i];
      row.lastElementChild.textContent = item.used + '%';
      row.querySelector('circle:last-child').setAttribute('stroke-dasharray', item.used + ' 100');
    }
    row.setAttribute('aria-label', item.name + ' · ' + item.tool + ', ' +
      (item.total ? item.tokens + ' tokens' : item.used + '%'));
  });
  configure(false);
};
settings.onclick = () => configure(models.hidden);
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
select(1);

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
