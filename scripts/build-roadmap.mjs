// Builds docs/roadmap.html, and the parts of docs/index.html that change with a release (the
// version at the top, the number of releases, the latest three, "Being built now").
//
//   node scripts/build-roadmap.mjs            build from scripts/releases.json, no network
//   node scripts/build-roadmap.mjs --fetch    first add new releases from GitHub (needs gh)
//
// Run it with --fetch after a release, look at the result and commit scripts/releases.json and
// docs/. --fetch only adds releases that are not in the file yet, with the first paragraph of
// their notes; a text you change in the file stays. The plans are the lists right below.
import { readFileSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';

const REPO = 'tekikaito/tmop';

// ---- the plans: change them here ----
// issue, title, text; "now" also has a state, and a short text for the download page.
const NOW = [
  { issue: 342, title: 'Assistant in TMOP, experimental', state: 'in testing, next as 0.29.0',
    text: 'Two questions you can ask a model of your choice: *Explain these candidates* on Disk Space and *Diagnose these findings* on Findings. It works with a model on your own computer, or with a provider you choose. It is off until you switch it on, and you see what is sent before it is sent.',
    short: 'Ask a model of your choice to explain what TMOP found. Off until you switch it on.' },
  { issue: 397, title: 'Names in other scripts', state: 'done, in the next release',
    text: 'Chinese, Japanese, Korean, Thai and other names show as text instead of boxes. TMOP uses fonts your system already has; without such a font the boxes stay.',
    short: 'Chinese, Japanese, Korean, Thai and other names as text instead of boxes, with fonts your system already has. Without such a font the boxes stay.' },
];
const NEXT = [
  { issue: 398, title: 'TMOP in other languages', text: 'English and German first. After that one language at a time, starting with Simplified Chinese.' },
  { issue: 395, title: 'The assistant can look things up', text: 'While it answers, the model may ask TMOP for more detail. It can only read; it changes nothing on your computer.' },
];
const LATER = [
  { issue: 343, title: 'Assistant: follow-up questions, Linux and macOS sources, a restore list', text: 'Ask again about an answer, and get findings on Linux and macOS too.' },
  { issue: 220, title: 'Show when the CPU is being held back', text: 'A sign on the Performance page when the processor is throttled.' },
  { issue: 217, title: 'Graphics cards and disks easier to find', text: 'Make the separate cards for each graphics card and disk, and the GPU activity, easier to reach.' },
  { issue: 246, title: "Nightly comparison with the system's own tools", text: "Check TMOP's values every night against what the operating system itself reports." },
];

// ---- the releases ----
const file = p => new URL('../' + p, import.meta.url);
const DATA = file('scripts/releases.json');
let data = JSON.parse(readFileSync(DATA, 'utf8'));
if (process.argv.includes('--fetch')) {
  const lines = execFileSync('gh', ['api', '--paginate', `repos/${REPO}/releases?per_page=100`, '--jq',
    '.[] | select((.draft or .prerelease) | not) | {tag: .tag_name, date: .published_at[0:10], body: .body}'],
  { encoding: 'utf8', maxBuffer: 1 << 26 }).split('\n').filter(l => l.trim());
  for (const r of lines.map(l => JSON.parse(l))) {
    if (data.some(q => q.tag === r.tag)) continue;
    const first = (r.body || '').replace(/\r/g, '').split(/\n\s*\n/).map(p => p.trim())
      .find(p => p && !/^(#|<|!\[|\||```)/.test(p)) || '';
    data.push({ tag: r.tag, date: r.date, text: first.replace(/\s*\n\s*/g, ' ').replace(/\[([^\]]+)\]\([^)]+\)/g, '$1').replace(/\*\*/g, '') });
    console.log('added ' + r.tag);
  }
  const num = t => t.replace(/^v/, '').split('.').map(Number);
  data.sort((a, b) => num(b.tag).reduce((s, n, i) => s || n - num(a.tag)[i], 0));
  writeFileSync(DATA, '[\n' + data.map(r => '  ' + JSON.stringify(r)).join(',\n') + '\n]\n');
}

const esc = s => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const md = s => esc(s).replace(/`([^`]+)`/g, '<code>$1</code>').replace(/\*([^*]+)\*/g, '<i>$1</i>');
const rel = data.map(r => {
  const v = r.tag.replace(/^v/, '');
  let text = r.text.replace(new RegExp('^TMOP ' + v.replace(/\./g, '\\.') + ' (is )?'), '')
    .replace(/ Thanks (for the report|to ).*$/, '').replace(/ Your settings carry over unchanged\.$/, '');
  text = text.charAt(0).toUpperCase() + text.slice(1);
  return { tag: r.tag, v, date: r.date, text, minor: /\.0$/.test(v) };
});
const first = rel[rel.length - 1], latest = rel[0];
const url = r => `https://github.com/${REPO}/releases/tag/${r.tag}`;

const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
const month = s => MONTHS[+s.slice(5, 7) - 1];
const dayMonth = s => +s.slice(8, 10) + ' ' + month(s);
const clock = new Date();
const iso = t => new Date(t).toISOString().slice(0, 10);
const today = iso(Date.UTC(clock.getFullYear(), clock.getMonth(), clock.getDate()));

// ---- chart: one mark per release, stacked by day; it grows wider with time ----
const DAY = 86400000;
const d = s => Date.UTC(+s.slice(0, 4), +s.slice(5, 7) - 1, +s.slice(8, 10));
const byDay = {};
for (const r of [...rel].reverse()) (byDay[r.date] ||= []).push(r);
const T0 = d(first.date) - 4 * DAY, T1 = d(today) + 14 * DAY;
const X0 = 24, SZ = 9, SH = 14, GAP = 3, PER_DAY = 10.78;
const X1 = Math.max(1016, Math.round(X0 + (T1 - T0) / DAY * PER_DAY)), W = X1 + 24;
const BASE = Math.max(214, 60 + Math.max(...Object.values(byDay).map(l => l.length)) * (SH + GAP));
const x = t => X0 + (t - T0) / (T1 - T0) * (X1 - X0);
let marks = '';
for (const day of Object.keys(byDay)) {
  byDay[day].forEach((r, i) => {
    const cx = x(d(day) + DAY / 2), y = BASE - 6 - (i + 1) * (SH + GAP) + GAP;
    // Not a tab stop: the same links are in the list under "Shipped".
    marks += `<a href="${url(r)}" tabindex="-1"><rect class="${r.minor ? 'minor' : 'patch'}" x="${(cx - SZ / 2).toFixed(1)}" y="${y}" width="${SZ}" height="${SH}"><title>${r.v}, ${r.date}: ${esc(r.text)}</title></rect></a>\n`;
  });
}
let axis = `<line class="ax" x1="${X0}" y1="${BASE}" x2="${X1}" y2="${BASE}"/>`;
for (let t = T0 + ((8 - new Date(T0).getUTCDay()) % 7) * DAY; t < T1; t += 7 * DAY) axis += `<line class="tick" x1="${x(t).toFixed(1)}" y1="${BASE}" x2="${x(t).toFixed(1)}" y2="${BASE + 5}"/>`;
const label = (s, year) => month(s).slice(0, 3) + (year ? ' ' + s.slice(0, 4) : '');
const text = (at, s) => `<text x="${(at + 5).toFixed(1)}" y="${BASE + 20}">${s}</text>`;
axis += text(X0, label(iso(T0), true));
for (let y = +first.date.slice(0, 4), m = +first.date.slice(5, 7); Date.UTC(y, m, 1) < T1; m++) {
  const t = Date.UTC(y, m, 1), at = x(t), jan = iso(t).slice(5, 7) === '01';
  axis += `<line class="grid" x1="${at.toFixed(1)}" y1="34" x2="${at.toFixed(1)}" y2="${BASE}"/>`;
  if (X1 - at > (jan ? 70 : 34)) axis += text(at, label(iso(t), jan));
}
const nx = x(d(today) + DAY / 2).toFixed(1);
const now = `<line class="now" x1="${nx}" y1="34" x2="${nx}" y2="${BASE + 26}"/><text class="now-label" x="${nx}" y="${BASE + 40}" text-anchor="middle">updated ${+today.slice(8)} ${month(today).slice(0, 3)}</text>`;
const svg = `<svg viewBox="0 0 ${W} ${BASE + 48}" style="min-width:${Math.round(W * 0.71)}px" role="img" aria-labelledby="ct cd"><title id="ct">TMOP releases by day</title><desc id="cd">${rel.length} releases from ${dayMonth(first.date)} ${first.date.slice(0, 4)} to ${dayMonth(latest.date)} ${latest.date.slice(0, 4)}. All of them are listed as text under Shipped.</desc>${axis}\n${marks}${now}</svg>`;

// ---- lists ----
const li = (r, t) => `<li${r.minor ? '' : ' class="patch"'}><span class="v"><a href="${url(r)}">${r.v}</a></span><span class="d">${r.date}</span><p>${md(t)}</p></li>\n`;
let shipped = '', cur = '';
for (const r of rel) {
  const m = r.date.slice(0, 7);
  if (m !== cur) {
    const n = rel.filter(q => q.date.startsWith(m)).length;
    shipped += `${cur ? '</ul>\n' : ''}<h3 class="month">${month(r.date)} ${m.slice(0, 4)}, ${n} release${n === 1 ? '' : 's'}</h3>\n<ul class="rel">\n`;
    cur = m;
  }
  shipped += li(r, r.text);
}
shipped += '</ul>';
const plan = list => '<ul class="plan">\n' + list.map(p => `<li><div><h3>${esc(p.title)}</h3>${p.state ? `<span class="state">${esc(p.state)}</span>` : ''}</div><a class="ref" href="https://github.com/${REPO}/issues/${p.issue}" aria-label="Issue ${p.issue}: ${esc(p.title)}">#${p.issue}</a><p>${md(p.text)}</p></li>\n`).join('') + '</ul>';

// ---- the page; head and brand mark come from the download page ----
const INDEX = file('docs/index.html');
let index = readFileSync(INDEX, 'utf8');
const take = re => { const m = re.exec(index); if (!m) throw new Error('docs/index.html: not found: ' + re); return m[0]; };
const icon = take(/<link rel="icon"[^\n]*/);
const mark = take(/<svg viewBox="0 0 32 32" aria-hidden="true">.*?<\/svg>/);
const about = 'What is being built for TMOP, what comes after it, and every release so far.';

const page = `<!doctype html>
<!-- Written by scripts/build-roadmap.mjs. Change it there. -->
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>TMOP roadmap</title>
<meta name="description" content="${about}">
<link rel="canonical" href="https://tekikaito.github.io/tmop/roadmap.html">
<meta property="og:title" content="TMOP roadmap">
<meta property="og:description" content="${about}">
<meta property="og:type" content="website">
<meta property="og:site_name" content="TMOP">
<meta property="og:url" content="https://tekikaito.github.io/tmop/roadmap.html">
<meta property="og:image" content="https://tekikaito.github.io/tmop/screenshots/summary.png">
<meta property="og:image:width" content="1584">
<meta property="og:image:height" content="877">
<meta property="og:image:alt" content="TMOP's summary page with live CPU, memory, network, disk and GPU monitors">
<meta name="twitter:card" content="summary_large_image">
<meta name="color-scheme" content="dark">
${icon}
<link rel="stylesheet" href="site.css">
</head>
<body>
<div class="wrap">

<header class="top">
  <a class="brand" href="index.html">${mark}TMOP</a>
  <nav aria-label="Site">
    <a href="#now" aria-current="page">Roadmap</a>
    <a href="#shipped">Releases</a>
    <a href="https://github.com/${REPO}">GitHub</a>
    <a class="go" href="index.html#install">Download</a>
  </nav>
</header>

<main>

<div class="intro">
  <h1>What is <span class="grad">next</span> for TMOP.</h1>
  <p class="say">What is being built, what comes after it, and everything that has shipped. The order shows intent and is not a promise: nothing that is not released has a date.</p>
  <p class="note mono">Last updated ${today}. Latest release ${latest.v}.</p>
</div>

<section class="sec" id="timeline">
  <h2>Timeline<small>${rel.length} releases since the first one on ${dayMonth(first.date)} ${first.date.slice(0, 4)}.</small></h2>
  <div class="sec-body">
    <div class="chart scroll" role="region" aria-label="Release chart" tabindex="0">${svg}</div>
    <ul class="legend">
      <li><i class="k-minor"></i>release with new features (0.x.0)</li>
      <li><i></i>fixes (0.x.y)</li>
    </ul>
  </div>
</section>

<section class="sec" id="now">
  <h2>Now<small>Being built or tested.</small></h2>
  <div class="sec-body">
${plan(NOW)}
  </div>
</section>

<section class="sec" id="next">
  <h2>Next<small>Decided, not started.</small></h2>
  <div class="sec-body">
${plan(NEXT)}
  </div>
</section>

<section class="sec" id="later">
  <h2>Later<small>Wanted, in no fixed order.</small></h2>
  <div class="sec-body">
${plan(LATER)}
  </div>
</section>

<section class="sec" id="fixed">
  <h2>Does not change<small>Whatever is built next.</small></h2>
  <div class="sec-body">
    <ul class="fixed">
      <li><b>Every feature is free</b>There is no paid tier, and none is planned.</li>
      <li><b>No telemetry</b>TMOP sends nothing until you switch something on or set it up.</li>
      <li><b>No model and no key inside</b>The assistant is off until you connect a model yourself. It explains; it never acts on your computer.</li>
      <li><b>A missing value is shown as missing</b>What TMOP could not read is never shown as zero or as "no problems".</li>
    </ul>
  </div>
</section>

<section class="sec" id="shipped">
  <h2>Shipped<small>Newest first. Each version links to its release notes.</small></h2>
  <div class="sec-body">
    <div>
${shipped}
    </div>
  </div>
</section>

</main>

<footer>
  <span>TMOP is free and open source under the <a href="https://github.com/${REPO}/blob/main/LICENSE">GPL-3.0</a>.</span>
  <nav aria-label="Project">
    <a href="index.html">Download page</a>
    <a href="https://github.com/${REPO}">Source</a>
    <a href="https://github.com/${REPO}/releases">Releases</a>
    <a href="https://github.com/${REPO}/issues">Suggest something</a>
  </nav>
</footer>

</div>
</body>
</html>
`;
writeFileSync(file('docs/roadmap.html'), page);

// ---- the marked places in the download page ----
const fill = (name, html) => {
  const a = `<!-- build:${name} -->`, b = `<!-- /build:${name} -->`;
  const i = index.indexOf(a), j = index.indexOf(b);
  if (i < 0 || j < i) throw new Error(`docs/index.html: the marks for "${name}" are missing`);
  index = index.slice(0, i + a.length) + html + index.slice(j);
};
const sentence = s => (/^.*?[.!?](?= [A-Z]|$)/.exec(s) || [s])[0];
fill('pill', `<b>${latest.v}</b><span>Released ${dayMonth(latest.date)}. See what is new</span>`);
fill('count', String(rel.length));
fill('latest', '\n' + rel.slice(0, 3).map(r => li(r, sentence(r.text))).join(''));
fill('now', '\n' + NOW.map(p => `<li><b>${esc(p.title)}</b><span class="state">${esc(p.state)}</span><p>${md(p.short)}</p></li>\n`).join(''));
writeFileSync(INDEX, index);

console.log(`${rel.length} releases, latest ${latest.v}: wrote docs/roadmap.html and the marked places in docs/index.html`);
