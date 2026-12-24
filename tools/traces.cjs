// Regenerate the bundled 24-unit drawing paths from the provider SVGs.
// npm install --prefix /tmp/tokenrail-paths svgpath@2.6.0 svg-path-properties@2.0.0
// NODE_PATH=/tmp/tokenrail-paths/node_modules node tools/traces.cjs
const fs = require('node:fs');
const path = require('node:path');
const svgpath = require('svgpath');
const { svgPathProperties } = require('svg-path-properties');
const icons = path.join(__dirname, '..', 'icons');

// Equal arc-length spacing keeps a constant pen speed through tight curves.
// Store tenths of a point relative to the center, in screen coordinates.
function sample(d) {
  const curve = new svgPathProperties(d);
  const count = Math.ceil(curve.getTotalLength() / 0.55);
  return Array.from({ length: count + 1 }, (_, i) => {
    const p = curve.getPointAtLength(curve.getTotalLength() * i / count);
    return [Math.round((p.x - 12) * 10), Math.round((p.y - 12) * 10)];
  });
}

// Unknown providers display an initial. Trace its surrounding counter.
const traces = { fallback: [0, 1, 2].map(i =>
  Array.from({ length: 49 }, (_, j) => {
    const angle = (i + j / 48) * Math.PI * 2 / 3;
    return [Math.round(120 * Math.sin(angle)), Math.round(-120 * Math.cos(angle))];
  })) };
for (const file of fs.readdirSync(icons).sort()) {
  if (!file.endsWith('.svg') || file === 'TokenRail.svg') continue;
  const svg = fs.readFileSync(path.join(icons, file), 'utf8');
  if (!svg.includes('viewBox="0 0 24 24"')) throw Error(file);
  const id = path.basename(file, '.svg').replace('-color', '');
  const paths = Array.from(svg.matchAll(/<path\b[^>]*\sd="([^"]+)"/g), m => m[1]);
  // The first path masks Antigravity's color layers with its silhouette.
  if (id === 'antigravity') paths.length = 1;
  const loops = paths.flatMap(d => svgpath(d).abs().unshort().unarc().toString().split(/(?=M)/))
    .map(sample).filter(points => points.length > 3).sort((a,b) => b.length - a.length);
  // Three moving tips divide the longest outline. Keep the holes separate
  // so no line ever jumps across empty space inside the glyph.
  const main = loops.shift();
  const end = main.length - 1;
  traces[id] = [0, 1, 2].map(i =>
    main.slice(Math.round(i * end / 3), Math.round((i + 1) * end / 3) + 1)
  ).concat(loops);
}
const lines = Object.entries(traces).map(([id, strokes]) =>
  '  ' + JSON.stringify(id) + ': ' + JSON.stringify(strokes));
fs.writeFileSync(path.join(icons, 'traces.json'), '{\n' + lines.join(',\n') + '\n}\n');
