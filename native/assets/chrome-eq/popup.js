// The popup: the same settings as Mac Desktop's Control Center, plus the ten bands.
const $ = (id) => document.getElementById(id);
let eq = eqNormalize(null);

function label(f) {
  return f >= 1000 ? f / 1000 + "k" : String(f);
}

function render() {
  $("on").checked = eq.on;
  document.querySelectorAll("#presets button").forEach((b) => b.classList.toggle("sel", b.dataset.p === eq.preset));
  document.querySelectorAll("#bands input").forEach((s, i) => (s.value = eq.bands[i]));
  $("bass").value = eq.bass;
  $("bassv").textContent = "+" + eq.bass + " dB";
  $("boost").value = eq.boost;
  $("boostv").textContent = Math.round(eq.boost * 100) + "%";
}

function save() {
  const stored = Object.assign({}, eq);
  chrome.storage.local.set({ eq: stored });
  chrome.runtime.sendMessage({ set: stored }, () => void chrome.runtime.lastError);
  render();
}

for (const [key, p] of Object.entries(EQ_PRESETS)) {
  const b = document.createElement("button");
  b.textContent = p.name;
  b.dataset.p = key;
  b.onclick = () => {
    eq.preset = key;
    eq.bands = p.bands.slice();
    save();
  };
  $("presets").appendChild(b);
}
EQ_BANDS.forEach((f, i) => {
  const d = document.createElement("div");
  d.className = "band";
  const s = document.createElement("input");
  s.type = "range";
  s.min = -12;
  s.max = 12;
  s.step = 1;
  s.oninput = () => {
    eq.bands[i] = Number(s.value);
    eq.preset = "custom";
    save();
  };
  const l = document.createElement("small");
  l.textContent = label(f);
  d.append(s, l);
  $("bands").appendChild(d);
});
$("on").onchange = () => {
  eq.on = $("on").checked;
  save();
};
$("bass").oninput = () => {
  eq.bass = Number($("bass").value);
  save();
};
$("boost").oninput = () => {
  eq.boost = Number($("boost").value);
  save();
};

chrome.storage.local.get(["eq", "app"], (r) => {
  eq = eqNormalize(r.eq);
  render();
});
chrome.runtime.sendMessage({ hello: true }, (r) => {
  void chrome.runtime.lastError;
  $("status").textContent = r && r.app ? "YouTube · linked to Mac Desktop" : "YouTube · Mac Desktop not running";
});
