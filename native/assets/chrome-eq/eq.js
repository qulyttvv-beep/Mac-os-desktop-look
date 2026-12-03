// Shared by the page script and the popup: the bands, the presets, and the defaults.
const EQ_BANDS = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
const EQ_PRESETS = {
  flat:       { name: "Flat",       bands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0] },
  bass:       { name: "Bass",       bands: [6, 5, 4, 2, 0, 0, 0, 0, 0, 0] },
  bassplus:   { name: "Bass+",      bands: [9, 8, 6, 3, 1, 0, 0, 0, 0, 0] },
  vocal:      { name: "Vocal",      bands: [-2, -1, 0, 2, 4, 4, 3, 1, 0, -1] },
  treble:     { name: "Treble",     bands: [0, 0, 0, 0, 0, 1, 2, 4, 5, 6] },
  loudness:   { name: "Loudness",   bands: [5, 4, 2, 0, -1, 0, 1, 3, 4, 4] },
  rock:       { name: "Rock",       bands: [4, 3, 1, -1, -1, 1, 3, 4, 4, 4] },
  electronic: { name: "Electronic", bands: [5, 4, 1, 0, -2, 1, 0, 2, 4, 5] },
};
const EQ_DEFAULT = { on: true, preset: "flat", bands: EQ_PRESETS.flat.bands.slice(), bass: 0, boost: 1 };

/** Settings as stored (by Mac Desktop or the popup), filled in and clamped. */
function eqNormalize(e) {
  const o = Object.assign({}, EQ_DEFAULT, e || {});
  const p = EQ_PRESETS[o.preset];
  const bands = p ? p.bands : (Array.isArray(o.bands) && o.bands.length === 10 ? o.bands : EQ_DEFAULT.bands);
  o.bands = bands.map((v) => Math.max(-12, Math.min(12, Number(v) || 0)));
  o.bass = Math.max(0, Math.min(15, Number(o.bass) || 0));
  o.boost = Math.max(1, Math.min(2, Number(o.boost) || 1));
  o.on = o.on !== false;
  return o;
}
