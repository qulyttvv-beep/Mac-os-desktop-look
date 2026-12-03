// Routes the page's <video>/<audio> through an equalizer: pre-gain, bass shelf, ten bands,
// volume boost and a limiter so boosts do not clip. Nothing is touched until the settings
// ask for a change, and an element is only routed once the page may play sound (an
// AudioContext that is not running would silence it).
(() => {
  let eq = eqNormalize(null);
  let ctx = null;
  let chain = null;
  const hooked = new WeakSet();
  const pending = new Set();
  const db = (d) => Math.pow(10, d / 20);
  const neutral = (e) => !e.on || (e.bands.every((b) => b === 0) && e.bass === 0 && e.boost === 1);
  // the state on the page's root element, for a look in DevTools: "waiting", "on" or the error
  const mark = (s) => {
    try {
      document.documentElement.dataset.macEq = s;
    } catch (e) {}
  };

  function makeChain() {
    const pre = ctx.createGain();
    const bass = ctx.createBiquadFilter();
    bass.type = "lowshelf";
    bass.frequency.value = 90;
    const peaks = EQ_BANDS.map((f, i) => {
      const b = ctx.createBiquadFilter();
      b.type = i === 0 ? "lowshelf" : i === EQ_BANDS.length - 1 ? "highshelf" : "peaking";
      b.frequency.value = f;
      b.Q.value = 1.1;
      return b;
    });
    const boost = ctx.createGain();
    const lim = ctx.createDynamicsCompressor();
    lim.knee.value = 0;
    lim.attack.value = 0.002;
    lim.release.value = 0.2;
    pre.connect(bass);
    let last = bass;
    for (const p of peaks) {
      last.connect(p);
      last = p;
    }
    last.connect(boost);
    boost.connect(lim);
    lim.connect(ctx.destination);
    return { pre, bass, peaks, boost, lim };
  }

  function apply() {
    if (!chain) return;
    const t = ctx.currentTime;
    const k = 0.03;
    const bands = eq.on ? eq.bands : EQ_BANDS.map(() => 0);
    const bass = eq.on ? eq.bass : 0;
    const boost = eq.on ? eq.boost : 1;
    const peak = Math.max(0, ...bands, bass * 0.8);
    chain.pre.gain.setTargetAtTime(db(-0.6 * peak), t, k);
    chain.bass.gain.setTargetAtTime(bass, t, k);
    chain.peaks.forEach((p, i) => p.gain.setTargetAtTime(bands[i], t, k));
    chain.boost.gain.setTargetAtTime(boost, t, k);
    const limit = peak > 0 || boost > 1;
    chain.lim.threshold.setTargetAtTime(limit ? -1.5 : 0, t, k);
    chain.lim.ratio.setTargetAtTime(limit ? 20 : 1, t, k);
  }

  function running() {
    if (!ctx) {
      try {
        ctx = new AudioContext({ latencyHint: "playback" });
      } catch (e) {
        return false;
      }
      ctx.addEventListener("statechange", flush);
    }
    if (ctx.state !== "running") ctx.resume().catch(() => {});
    return ctx.state === "running";
  }

  function hook(el) {
    if (!(el instanceof HTMLMediaElement) || hooked.has(el)) return;
    if (neutral(eq) || !running()) {
      pending.add(el);
      mark("waiting");
      return;
    }
    pending.delete(el);
    hooked.add(el);
    try {
      const src = ctx.createMediaElementSource(el);
      if (!chain) chain = makeChain();
      src.connect(chain.pre);
      apply();
      mark("on");
    } catch (e) {
      // the page already routes this element itself
      mark("error: " + (e && e.message));
    }
  }

  function flush() {
    for (const el of Array.from(pending)) hook(el);
  }

  function scan(root) {
    if (root.querySelectorAll) root.querySelectorAll("video, audio").forEach(hook);
  }

  function update(e) {
    eq = eqNormalize(e);
    apply();
    flush();
  }

  document.addEventListener("play", (e) => hook(e.target), true);
  document.addEventListener("playing", (e) => hook(e.target), true);
  for (const ev of ["pointerdown", "keydown"]) {
    document.addEventListener(ev, () => pending.size && !neutral(eq) && running() && flush(), true);
  }
  new MutationObserver((ms) => {
    for (const m of ms) for (const n of m.addedNodes) if (n.nodeType === 1) (n.matches && n.matches("video, audio") ? hook(n) : scan(n));
  }).observe(document.documentElement, { childList: true, subtree: true });
  document.addEventListener("DOMContentLoaded", () => scan(document));

  chrome.storage.local.get("eq", (r) => update(r.eq));
  chrome.storage.onChanged.addListener((ch, area) => {
    if (area === "local" && ch.eq) update(ch.eq.newValue);
  });
  // wake the background so it connects to Mac Desktop
  try {
    chrome.runtime.sendMessage({ hello: true }, () => void chrome.runtime.lastError);
  } catch (e) {}
})();
