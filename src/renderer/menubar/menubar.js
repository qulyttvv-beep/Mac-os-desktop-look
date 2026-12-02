const bar = document.getElementById('bar');
const menusEl = document.getElementById('menus');
const appEl = document.getElementById('appname');
const clockEl = document.getElementById('clock');
const batteryEl = document.getElementById('battery');
const wifiEl = document.getElementById('wifi');

let settings = null;
let fg = { name: 'Finder', finder: true };
let openKind = null;

document.querySelector('.logo').innerHTML = Icons.glyph('logo');
document.getElementById('search').innerHTML = Icons.glyph('search');
document.getElementById('cc').innerHTML = Icons.glyph('control');
wifiEl.innerHTML = Icons.glyph('wifi');

const MENUS_FINDER = ['File', 'Edit', 'View', 'Go', 'Window', 'Help'];
const MENUS_APP = ['File', 'Edit', 'View', 'Window', 'Help'];

// Rebuilt only when the app (or Finder-ness) changes — not on every window-title change,
// which some apps do constantly and which made the menus flicker under the pointer.
let shownMenus = '';
function renderMenus() {
  if (appEl.textContent !== fg.name) appEl.textContent = fg.name;
  const list = fg.finder ? MENUS_FINDER : MENUS_APP;
  const key = list.join('|');
  if (key !== shownMenus) {
    shownMenus = key;
    menusEl.innerHTML = list.map((m) => `<div class="item" data-kind="menu:${m}">${m}</div>`).join('');
  }
  markActive();
}

// The whole height of the bar is clickable — including the very top edge, where the
// pointer ends up when you throw it upwards (the items themselves are only 22px tall).
function itemAt(e) {
  const direct = e.target.closest && e.target.closest('.item');
  if (direct) return direct;
  let best = null;
  let bestD = 8; // also forgive a few pixels between items
  for (const el of bar.querySelectorAll('.item')) {
    if (el.hidden) continue;
    const r = el.getBoundingClientRect();
    if (!r.width) continue;
    const d = e.clientX < r.left ? r.left - e.clientX : e.clientX > r.right ? e.clientX - r.right : 0;
    if (d < bestD) {
      bestD = d;
      best = el;
    }
  }
  return best;
}

// Tell the main process where each menu sits, for hover-switching while a menu is open.
function sendRects() {
  const rects = [...document.querySelectorAll('.item[data-kind]')].map((el) => {
    const r = el.getBoundingClientRect();
    return { kind: el.dataset.kind, left: r.left, right: r.right, align: el.closest('.right') ? 'right' : 'left' };
  });
  api.send('menu:rects', rects);
}
new ResizeObserver(sendRects).observe(bar);
new MutationObserver(sendRects).observe(bar, { childList: true, subtree: true, characterData: true });

function markActive() {
  document.querySelectorAll('.item[data-kind]').forEach((el) => el.classList.toggle('active', el.dataset.kind === openKind));
}

function anchorFor(el) {
  const r = el.getBoundingClientRect();
  return el.closest('.right') ? { x: r.right, align: 'right' } : { x: r.left, align: 'left' };
}

bar.addEventListener('mousedown', (e) => {
  if (e.button !== 0) return;
  const it = itemAt(e);
  if (!it) return;
  if (it.dataset.act === 'spotlight') {
    api.invoke('act', { type: 'open', what: 'spotlight' });
    return;
  }
  if (!it.dataset.kind) return;
  api.send('menu:toggle', { kind: it.dataset.kind, ...anchorFor(it) });
});

bar.addEventListener('mousemove', (e) => {
  if (!openKind) return;
  const it = itemAt(e);
  if (!it || !it.dataset.kind || it.dataset.kind === openKind || it.dataset.kind === hoverSent) return;
  hoverSent = it.dataset.kind;
  api.send('menu:hover', { kind: it.dataset.kind, ...anchorFor(it) });
});

let hoverSent = null;
api.on('popup:state', (k) => {
  openKind = k;
  hoverSent = null;
  markActive();
});

api.on('foreground', (info) => {
  fg = info;
  renderMenus();
});

// ---- clock ----
function formatClock(d) {
  const s = (settings && settings.menubar) || {};
  const parts = [];
  if (s.showDate !== false) {
    parts.push(d.toLocaleDateString(undefined, { weekday: 'short', month: 'short', day: 'numeric' }).replace(/,/g, ''));
  }
  const opts = { hour: 'numeric', minute: '2-digit', hour12: !s.clock24 };
  if (s.seconds) opts.second = '2-digit';
  parts.push(d.toLocaleTimeString(undefined, opts));
  return parts.join(' ');
}

// Checked every second rather than timed to the next minute: a long timer comes back late
// after the PC wakes from sleep, and the clock then showed the wrong time for a while.
let tickTimer = null;
function tick() {
  const t = formatClock(new Date());
  if (clockEl.textContent !== t) clockEl.textContent = t;
  if (tickTimer) return;
  // start on a second boundary so a clock with seconds ticks on time
  tickTimer = setTimeout(() => {
    tickTimer = setInterval(tick, 1000);
    tick();
  }, 1005 - (Date.now() % 1000));
}

// ---- battery ----
function renderPower(p) {
  const show = p && p.hasBattery && (!settings || settings.menubar.showBattery !== false);
  batteryEl.hidden = !show;
  if (!show) return;
  batteryEl.innerHTML = `<span>${p.percent != null ? p.percent + '%' : ''}</span>${Icons.battery(p.percent, p.charging || p.plugged)}`;
}
api.on('power', renderPower);

// ---- network ----
async function refreshNet() {
  try {
    const w = await api.invoke('sys:wifi');
    if (w.hasWifi) wifiEl.innerHTML = Icons.glyph(w.connected ? 'wifi' : 'wifiOff');
    else wifiEl.innerHTML = Icons.glyph(navigator.onLine ? 'ethernet' : 'wifiOff');
  } catch {
    /* ignore */
  }
}
window.addEventListener('online', refreshNet);
window.addEventListener('offline', refreshNet);

// ---- contrast against wallpaper ----
function updateContrast() {
  const lum = Glass.luminance(0, 0, window.innerWidth, 28);
  bar.classList.toggle('on-light', lum > 0.62);
  bar.classList.toggle('on-dark', lum <= 0.62);
}
Glass.onChange(updateContrast);

const applyGlass = () => document.documentElement.classList.toggle('lg-on', !!(settings && settings.appearance && settings.appearance.liquidGlass));

api.on('settings', (s) => {
  settings = s;
  applyGlass();
  tick();
  api.invoke('sys:power').then(renderPower);
});

(async function init() {
  settings = await api.invoke('settings:get');
  applyGlass();
  fg = await api.invoke('foreground:get');
  renderMenus();
  tick();
  renderPower(await api.invoke('sys:power'));
  refreshNet();
  setInterval(refreshNet, 30000);
  Glass.load();
})();
