// Keep the plain GitHub links usable if either metric is unavailable.
const repository = 'https://api.github.com/repos/yessur3808/TokenRail';
async function github(path) {
  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), 6000);
  try {
    const response = await fetch(repository + path, {
      credentials: 'omit', referrerPolicy: 'no-referrer', signal: controller.signal
    });
    if (!response.ok) throw new Error('GitHub unavailable');
    return await response.json();
  } finally {
    clearTimeout(timeout);
  }
}

function count(value) {
  if (!Number.isSafeInteger(value) || value < 0) throw new Error('Invalid count');
  return value;
}

async function downloads() {
  let total = 0;
  const seen = new Set();
  for (let page = 1; ; page++) {
    const releases = await github('/releases?per_page=100&page=' + page);
    if (!Array.isArray(releases)) throw new Error('Invalid release list');
    for (const release of releases) {
      if (release.draft) continue;
      for (const asset of release.assets) {
        if (!/^TokenRail-(macOS\.zip|ubuntu-(amd64|arm64)\.deb)$/.test(asset.name)) continue;
        if (asset.id != null && seen.has(asset.id)) continue;
        seen.add(asset.id);
        total += count(asset.download_count);
      }
    }
    if (releases.length < 100) return total;
  }
}

async function showCount(id, request, label) {
  try {
    const value = count(await request);
    document.getElementById(id).textContent =
      value.toLocaleString('en-US') + ' ' + label + (value === 1 ? '' : 's');
  } catch { /* Keep the link label on timeouts, rate limits and invalid data. */ }
}

showCount('stars', github('').then(repo => repo.stargazers_count), 'GitHub star');
showCount('downloads', downloads(), 'release download');
