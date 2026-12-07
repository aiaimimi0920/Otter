// Client-side timeline state for Acts 3–5 (Two-Way Projection, 2.5x Magnifier, Callout & Stamps, 3x Live Repair Loupe, 60fps Record HUD, AI Export) & 104.0s Editorial Sync.

const RAW_RATE_KNOTS = [
  [0, 0.25], [0.45, 0.64], [4.8, 0.25], [5.55, 0.66], [7.0, 0.88], [8.35, 0.64],
  [9.4, 0.55], [10.7, 0.64], [11.12, 1.0], [11.31, 0.62], [12.2, 0.24], [13.4, 0.62],
  [14.17, 1.0], [14.34, 0.62], [15.7, 0.24], [17.1, 0.62], [17.77, 1.0], [18.14, 0.62],
  [21.62, 1.0], [21.81, 0.62], [23.25, 1.0], [23.44, 0.62], [24.1, 0.24], [26.1, 0.62],
  [29.15, 0.24], [30.0, 0.62], [32.72, 1.0], [32.91, 0.62], [34.3, 1.0], [34.49, 0.62],
  [35.15, 0.24], [36.3, 0.62], [37.12, 1.0], [37.31, 0.62], [38.1, 0.24], [39.1, 0.62],
  [40.02, 1.0], [40.21, 0.62], [41.2, 0.24], [42.4, 0.62], [43.22, 1.0], [43.41, 0.62],
  [46.9, 0.24], [48.2, 0.62], [49.12, 1.0], [49.31, 0.62], [50.8, 0.24], [52.0, 0.62],
  [54.9, 0.24], [56.2, 0.62], [56.97, 1.0], [57.34, 0.62], [60.57, 1.0], [60.76, 0.62],
  [63.47, 1.0], [63.64, 0.62], [65.25, 0.24], [66.9, 0.64], [67.12, 1.0], [67.31, 0.62],
  [74.75, 0.96], [77.5, 0.62], [78.42, 1.0], [78.61, 0.62], [81.12, 1.0], [81.31, 0.62],
  [82.35, 0.24], [83.0, 0.64], [83.67, 1.0], [83.86, 0.62], [84.99, 1.0], [85.18, 0.62],
  [86.52, 1.0], [86.8, 0.25], [88.2, 0.72], [92.0, 0.25], [92.6, 0.72], [95.22, 1.0],
  [95.41, 0.72], [96.7, 0.25], [98.2, 0.64], [98.97, 1.0], [99.16, 0.64], [101.77, 1.0],
  [101.96, 0.64], [104.27, 1.0], [104.46, 0.64], [105.17, 1.0], [105.37, 0.64], [107.97, 1.0],
  [108.16, 0.66], [108.92, 1.0], [109.12, 0.64], [111.5, 0.25], [113.5, 0.62], [115.0, 0.25],
  [116.8, 0.62], [119.07, 1.0], [119.26, 0.62], [120.07, 1.0], [120.26, 0.62], [121.87, 1.0],
  [122.06, 0.62], [123.67, 1.0], [123.86, 0.62], [125.0, 0.24], [127.0, 0.68], [127.77, 1.0],
  [127.96, 0.68], [131.17, 1.0], [131.36, 0.68], [131.77, 1.0], [131.96, 0.68], [132.47, 1.0],
  [132.66, 0.68], [133.07, 1.0], [133.26, 0.68], [134.07, 1.0], [134.26, 0.68], [134.67, 1.0],
  [134.86, 0.68], [138.97, 1.0], [139.16, 0.68], [139.67, 1.0], [139.86, 0.68], [140.37, 1.0],
  [140.56, 0.68], [140.97, 1.0], [141.16, 0.68], [142.07, 1.0], [142.26, 0.68], [142.77, 1.0],
  [142.96, 0.68], [147.47, 1.0], [147.66, 0.68], [147.97, 1.0], [148.16, 0.68], [148.77, 1.0],
  [148.96, 0.68], [149.32, 1.0], [149.51, 0.68], [151.4, 0.78], [153.6, 0.25], [154.4, 0.72],
  [155.7, 0.25], [157.8, 0.92], [160.57, 1.0], [160.76, 0.68], [164.3, 0.28], [167.0, 1.0],
];

const SOURCE_HUD_EVENTS = [
  ["Ctrl + 1 · Snap & Loupe", 1.2, 3.1],
  ["Alt + R · Pixel Ruler", 6.85, 7.35],
  ["Alt + Drag · Solid Redact", 7.15, 7.85],
  ["Ctrl + 5 · Translate", 8.35, 9.25],
  ["Ctrl + 2 · Live Pin (60fps)", 9.5, 10.5],
  ["Shift + 1 · Loom Art", 11.5, 12.3],
  ["Shift + 1 · Loom Art", 21.9, 22.6],
  ["Ctrl + Scroll · Zoom", 28.1, 29.2],
  ["Ctrl + 1 · Anchor", 30.5, 31.6],
  ["Shift + 1 · Image Search", 32.8, 33.6],
  ["Esc · Dismiss Anchor", 37.5, 38.1],
  ["Tab · Node Params", 40.3, 41.0],
  ["Enter · Run Search", 45.6, 46.2],
  ["Tab · Collapse", 50.2, 50.8],
  ["Alt + Scroll · Opacity", 59.0, 59.8],
  ["Alt + Scroll · Opacity", 61.0, 61.6],
  ["Ctrl + Shift + 4 · Clean", 63.8, 64.5],
  ["Tab · Live Color Grade", 67.4, 68.2],
  ["A/B Compare · Wipe", 75.0, 76.6],
  ["Ctrl + E · Edit Strip", 79.7, 80.5],
  ["Ctrl + Scroll · Zoom", 98.1, 99.1],
  ["Ctrl + E · 2.5× Magnifier", 99.5, 100.4],
  ["Enter · Callout Bubble", 109.2, 110.0],
  ["Delete · Clear Review", 120.4, 121.0],
  ["Delete · Clear Review", 122.2, 122.8],
  ["W / B / J · 3× Brush Repair", 128.6, 130.2],
  ["60fps Record · AI PNG Path", 158.0, 159.5],
  ["Shift + Drag · Export PNG", 161.1, 162.8],
];

function buildNormalizedSegments(introSec = 2.7, editorialSec = 98.4) {
  let rawTotal = 0;
  for (let i = 0; i < RAW_RATE_KNOTS.length - 1; i++) {
    rawTotal += (RAW_RATE_KNOTS[i + 1][0] - RAW_RATE_KNOTS[i][0]) * RAW_RATE_KNOTS[i][1];
  }
  const scale = editorialSec / rawTotal;
  const segs = [];
  let acc = 0;
  for (let i = 0; i < RAW_RATE_KNOTS.length; i++) {
    const [oldStart, rawRate] = RAW_RATE_KNOTS[i];
    const rate = rawRate * scale;
    segs.push([Number(oldStart.toFixed(4)), Number(acc.toFixed(5)), Number(rate.toFixed(6))]);
    if (i < RAW_RATE_KNOTS.length - 1) {
      acc += (RAW_RATE_KNOTS[i + 1][0] - oldStart) * rate;
    }
  }
  const toPlayback = (srcT) => {
    let lo = 0;
    for (let i = 0; i < segs.length - 1; i++) {
      if (segs[i + 1][0] <= srcT) lo = i + 1; else break;
    }
    return Number((introSec + segs[lo][1] + (srcT - segs[lo][0]) * segs[lo][2]).toFixed(4));
  };
  const huds = SOURCE_HUD_EVENTS.map(([label, a, b]) => [label, toPlayback(a), toPlayback(b)]);
  const chapters = [
    [introSec + 0.2, toPlayback(10.8), "1/5 · Smart Capture, Live Pin & Redact"],
    [toPlayback(11.3), toPlayback(24.0), "2/5 · Loom Visual Nodes & A/B Compare"],
    [toPlayback(83.0), toPlayback(93.5), "3/5 · Two-Way Projection & 2.5× Review"],
    [toPlayback(127.2), toPlayback(136.5), "4/5 · 3× Pixel Brush Repair & Pass Stamp"],
    [toPlayback(157.6), toPlayback(164.0), "5/5 · 60fps Record, Beautify & AI Export"],
  ];
  return { segs, huds, chapters };
}

export function buildCollabAndExportScript() {
  const { segs, huds, chapters } = buildNormalizedSegments(2.7, 98.4);

  return `
function editPointer(r) {
  const q = ease((r - 77.8) / 0.55);
  let x = lerp(708, 720, q), y = lerp(500, 500, q);
  if (r >= 80.5) { const u = ease((r - 80.5) / 0.5); x = lerp(720, 534, u); y = lerp(500, 151, u); }
  return { x, y };
}

function editedState(time) {
  const r = Math.max(0, Math.min(duration, time)), s = gradedState(Math.min(r, 77.8));
  s["edit-toolbar"] = { opacity: ease((r - 79.95) / 0.2) };
  s["edit-properties"] = { opacity: ease((r - 81.35) / 0.2) };
  s["edit-button-0"] = { fill: r >= 81.15 ? "#2D3918" : "#1C242C", stroke: r >= 81.15 ? "#d9ff38" : "none" };
  s["edit-icon-0"] = { color: r >= 81.15 ? "#d9ff38" : "#C6D0D8" };
  if (r >= 77.8) {
    const p = editPointer(r), presses = [[78.45, 78.57], [81.15, 81.27]], down = presses.some(([a, b]) => r >= a && r < b);
    s.cursor = { transform: \`translate(\${p.x} \${p.y}) scale(\${down ? 0.9 : 1})\`, opacity: r < 82.3 ? ease((r - 77.8) / 0.12) : 1 - ease((r - 82.3) / 0.25) };
    let pulse = null;
    for (const [a] of presses) if (r >= a && r < a + 0.32) pulse = a;
    const age = pulse === null ? 1 : (r - pulse) / 0.32, origin = pulse === null ? p : editPointer(pulse);
    s["click-ripple"] = { cx: origin.x, cy: origin.y, r: 8 + 14 * age, opacity: pulse === null ? 0 : 0.72 * (1 - age) };
    s["grade-settings"].opacity = 0;
    s["ab-compare"].opacity = 0;
  }
  return s;
}

const projectionMoves = [[83, 83.7, 378, 688], [84.4, 85.1, 880.5, 389], [92.6, 93.6, 1103, 914]];
function projectionPointer(r) {
  let x = 467, y = 590.5;
  for (const [a, b, tx, ty] of projectionMoves) {
    if (r < a) break;
    const q = ease((r - a) / (b - a));
    x = lerp(x, tx, q);
    y = lerp(y, ty, q);
    if (r < b) break;
  }
  return { x, y };
}

function projectedState(time) {
  const r = Math.max(0, Math.min(duration, time)), s = editedState(Math.min(r, 83));
  const q = ease((r - 87.2) / 1.8), z = ease((r - 90.8) / 1.2);
  s["sender-workspace"] = { transform: \`translate(\${52 * q} \${266 * q}) scale(\${1 - 0.6 * q})\`, opacity: 1 };
  s["computer-pair"] = { opacity: q };
  s["projection-camera"] = { transform: \`translate(\${-2030 * z} \${-665 * z}) scale(\${1 + 1.5 * z})\` };
  s["receiver-desktop"] = { opacity: q };
  s["device-dialog"] = { opacity: r < 86.7 ? ease((r - 84) / 0.18) : 1 - ease((r - 86.7) / 0.2) };
  s["target-tick"] = { opacity: r >= 85.35 ? 1 : 0 };
  s["target-status"] = { text: r >= 85.35 ? "Syncing…" : "Connected" };
  s["target-symbol"] = { text: r >= 85.35 ? "✓" : "—" };
  s["target-device-row"] = { fill: r >= 84.8 ? "#222E38" : "#182028" };
  const f = ease((r - 89) / 1.55);
  s["travel-envelope"] = {
    transform: \`translate(\${lerp(610, 1100, f)} \${480 - 65 * Math.sin(Math.PI * f)})\`,
    opacity: r >= 89 && r < 90.55 ? Math.min(ease((r - 89) / 0.15), 1 - ease((r - 90.35) / 0.2)) : 0,
  };
  s["receive-prompt"] = { opacity: r < 94.25 ? ease((r - 92.3) / 0.22) : 1 - ease((r - 94.25) / 0.2) };
  s["received-pin"] = { opacity: ease((r - 94.45) / 0.4) };
  s["accept-button"] = { fill: r >= 94.05 ? "#465828" : "#2D3918" };
  s["projection-cursor"] = { opacity: 0, transform: "translate(534 151)" };
  s["projection-ripple"] = { opacity: 0 };
  if (r >= 83) {
    s.cursor.opacity = 0;
    s["click-ripple"].opacity = 0;
    const p = projectionPointer(r), presses = [[83.82, 83.94], [85.35, 85.47], [94.05, 94.17]], down = presses.some(([a, b]) => r >= a && r < b);
    s["projection-cursor"] = {
      transform: \`translate(\${p.x} \${p.y}) scale(\${down ? 0.9 : 1})\`,
      opacity: r < 86.6 ? ease((r - 83) / 0.15) : r < 92.6 ? 1 - ease((r - 86.6) / 0.2) : r < 95.5 ? ease((r - 92.6) / 0.2) : 1 - ease((r - 95.5) / 0.3),
    };
    let pulse = null;
    for (const [a] of presses) if (r >= a && r < a + 0.32) pulse = a;
    const age = pulse === null ? 1 : (r - pulse) / 0.32, origin = pulse === null ? p : projectionPointer(pulse);
    s["projection-ripple"] = { cx: origin.x, cy: origin.y, r: 8 + 14 * age, opacity: pulse === null ? 0 : 0.72 * (1 - age) };
  }
  return s;
}

const annotationMoves = [
  [97, 97.7, 720, 500], [100, 100.5, 863, 193], [100.9, 101.3, 794, 528], [101.45, 102.1, 842, 568],
  [102.4, 103, 906, 193], [103.35, 103.85, 757.5, 134.5], [104.45, 105, 700, 650],
  [105.2, 105.9, 810, 570], [106.1, 106.7, 992, 193], [107, 107.6, 700, 650], [107.9, 108.3, 666, 696],
];
function annotationPointer(r) {
  let x = 1103, y = 914;
  for (const [a, b, tx, ty] of annotationMoves) {
    if (r < a) break;
    const q = ease((r - a) / (b - a));
    x = lerp(x, tx, q);
    y = lerp(y, ty, q);
    if (r < b) break;
  }
  return { x, y };
}

function annotatedState(time) {
  const r = Math.max(0, Math.min(duration, time)), s = projectedState(Math.min(r, 97));
  const z = ease((r - 98.2) / 0.8), scale = 0.5741626794 * (1 + 0.5 * z);
  const x = 720 + (605.1675 - 720) * (1 + 0.5 * z), y = 500 + (320 - 500) * (1 + 0.5 * z);
  s["received-pin"] = { ...s["received-pin"], transform: \`translate(\${x} \${y}) scale(\${scale})\` };
  s["receiver-edit-toolbar"] = { opacity: ease((r - 99.7) / 0.2) };
  s["paw-magnifier"] = { opacity: ease((r - 100.65) / 0.28) };
  s["receiver-annotation"] = { opacity: r >= 101.45 ? 1 : 0 };
  const d = ease((r - 101.45) / 0.65);
  s["palm-rectangle"] = { width: 48 * d, height: 40 * d, opacity: 1 };
  s["annotation-review-badge"] = { opacity: ease((r - 102.05) / 0.2) };
  const a = ease((r - 105.2) / 0.7);
  s["palm-arrow"] = { d: \`M700 650L\${lerp(700, 810, a)} \${lerp(650, 570, a)}\`, opacity: r >= 105.2 ? 1 : 0 };
  s["palm-arrowhead"] = { opacity: r >= 105.9 ? 1 : 0 };
  const text = "Missing fingers", count = Math.floor(clamp((r - 108) / 1.4) * text.length);
  s["annotation-callout-box"] = { opacity: r >= 107.6 ? 1 : 0 };
  s["annotation-text"] = { text: text.slice(0, count), opacity: r >= 107.75 ? 1 : 0 };
  s["annotation-caret"] = { d: \`M\${700 + count * 10.6} 652V677\`, opacity: r >= 107.75 && r < 109.8 ? (Math.floor(r * 3) % 2 ? 1 : 0) : 0 };
  for (const i of [1, 7, 8, 10]) {
    const active = r < 100.6 ? i === 1 : r < 103.1 ? i === 7 : r < 106.8 ? i === 8 : i === 10;
    s["receiver-edit-button-" + i] = { fill: active ? "#2D3918" : "#1C242C", stroke: active ? "#d9ff38" : "none" };
    s["receiver-edit-icon-" + i] = { color: active ? "#d9ff38" : "#C6D0D8" };
  }
  s["receiver-rect-properties"] = { opacity: r >= 100.6 && r < 103.1 ? 1 : 0 };
  s["receiver-line-properties"] = { opacity: r >= 103.1 && r < 106.8 ? 1 : 0 };
  s["receiver-text-properties"] = { opacity: r >= 106.8 ? 1 : 0 };
  s["receiver-arrow-toggle"] = { fill: r >= 104 ? "#d9ff38" : "#DCE4EC" };
  if (r >= 97) {
    s["projection-cursor"].opacity = 0;
    s["projection-ripple"].opacity = 0;
    const p = annotationPointer(r);
    const presses = [[97.8, 97.92], [100.6, 100.72], [101.45, 102.1], [103.1, 103.22], [104, 104.12], [105.2, 105.9], [106.8, 106.92], [107.75, 107.87]];
    const down = presses.some(([a, b]) => r >= a && r < b);
    s.cursor = { transform: \`translate(\${p.x} \${p.y}) scale(\${down ? 0.9 : 1})\`, opacity: 0 };
    s["projection-cursor"] = { transform: s.cursor.transform, opacity: r < 110 ? ease((r - 97) / 0.15) : 1 - ease((r - 110) / 0.3) };
    let pulse = null;
    for (const [a] of presses) if (r >= a && r < a + 0.32) pulse = a;
    const age = pulse === null ? 1 : (r - pulse) / 0.32, origin = pulse === null ? p : annotationPointer(pulse);
    s["projection-ripple"] = { cx: origin.x, cy: origin.y, r: 8 + 14 * age, opacity: pulse === null ? 0 : 0.72 * (1 - age) };
  }
  return s;
}

const returnMoves = [[118.4, 119, 577, 151], [119.4, 120, 770, 688], [121.2, 121.8, 834, 532.5], [123, 123.6, 760, 628]];
function returnPointer(r) {
  let x = 666, y = 696;
  for (const [a, b, tx, ty] of returnMoves) {
    if (r < a) break;
    const q = ease((r - a) / (b - a));
    x = lerp(x, tx, q);
    y = lerp(y, ty, q);
    if (r < b) break;
  }
  return { x, y };
}

function returnState(time) {
  const r = Math.max(0, Math.min(duration, time)), mapped = r < 83 ? r : r < 84.2 ? 83 : r - 1.2;
  const s = annotatedState(Math.min(mapped, 112)), two = r >= 83.7;
  s["source-flow-34"] = { fill: two ? "#1C242C" : "#2D3918", stroke: two ? "none" : "#829d20" };
  s["source-flow-110"] = { fill: two ? "#2D3918" : "#1C242C", stroke: two ? "#829d20" : "none" };
  s["source-flow-icon-56"] = { color: two ? "#DCE4EC" : "#d9ff38" };
  s["source-flow-icon-133.5"] = { color: two ? "#d9ff38" : "#DCE4EC" };
  s["two-way-tooltip"] = { opacity: r >= 83.55 && r < 84.5 ? 1 : 0 };
  s["return-text-selection"] = { opacity: r >= 120.1 && r < 120.8 ? 1 : 0 };
  s["return-rect-selection"] = { opacity: r >= 121.9 && r < 122.6 ? 1 : 0 };
  s["return-arrow-selection"] = { opacity: r >= 123.7 && r < 124.4 ? 1 : 0 };
  if (r >= 83 && r < 84.2) {
    const q = ease((r - 83) / 0.6), p = { x: lerp(534, 467, q), y: lerp(151, 590.5, q) }, down = r >= 83.7 && r < 83.82;
    s["projection-cursor"] = { transform: \`translate(\${p.x} \${p.y}) scale(\${down ? 0.9 : 1})\`, opacity: ease((r - 83) / 0.1) };
    s.cursor.opacity = 0;
    const a = (r - 83.7) / 0.32;
    s["projection-ripple"] = { cx: 467, cy: 590.5, r: 8 + 14 * clamp(a), opacity: a >= 0 && a < 1 ? 0.72 * (1 - a) : 0 };
  }
  if (r >= 113.2) {
    const out = ease((r - 113.5) / 1.2), inside = ease((r - 117) / 1.2);
    s["projection-camera"] = { transform: \`translate(\${-2030 * (1 - out) - 130 * inside} \${-665 * (1 - out + inside)}) scale(\${2.5 - 1.5 * out + 1.5 * inside})\` };
    const p = returnPointer(r), presses = [[119.1, 119.22], [120.1, 120.22], [121.9, 122.02], [123.7, 123.82]], down = presses.some(([a, b]) => r >= a && r < b);
    s["projection-cursor"] = { transform: \`translate(\${p.x} \${p.y}) scale(\${down ? 0.9 : 1})\`, opacity: r < 125 ? ease((r - 118.4) / 0.15) : 1 - ease((r - 125) / 0.3) };
    let pulse = null;
    for (const [a] of presses) if (r >= a && r < a + 0.32) pulse = a;
    const age = pulse === null ? 1 : (r - pulse) / 0.32, origin = pulse === null ? p : returnPointer(pulse);
    s["projection-ripple"] = { cx: origin.x, cy: origin.y, r: 8 + 14 * age, opacity: pulse === null ? 0 : 0.72 * (1 - age) };
    s["edit-button-1"] = { fill: "#2D3918", stroke: "#d9ff38" };
    s["edit-icon-1"] = { color: "#d9ff38" };
    if (r >= 120.8) { s["annotation-text"].opacity = 0; s["annotation-callout-box"].opacity = 0; }
    if (r >= 122.6) { s["palm-rectangle"].opacity = 0; s["annotation-review-badge"].opacity = 0; s["paw-magnifier"].opacity = 0; }
    if (r >= 124.4) { s["palm-arrow"].opacity = 0; s["palm-arrowhead"].opacity = 0; }
  }
  return s;
}

function updateStreamPackets(s, r, visible) {
  for (const dir of ["out", "in"]) {
    for (let i = 0; i < 3; i++) {
      const u = (((r / 1.5 + i / 3) % 1) + 1) % 1, v = 1 - u;
      const pts = dir === "out" ? [[628, 450], [680, 444], [760, 444], [812, 450]] : [[812, 495], [760, 501], [680, 501], [628, 495]];
      const x = v * v * v * pts[0][0] + 3 * v * v * u * pts[1][0] + 3 * v * u * u * pts[2][0] + u * u * u * pts[3][0];
      const y = v * v * v * pts[0][1] + 3 * v * v * u * pts[1][1] + 3 * v * u * u * pts[2][1] + u * u * u * pts[3][1];
      s[\`packet-\${dir}-\${i}\`] = { transform: \`translate(\${x} \${y})\`, opacity: visible ? Math.min(clamp(u / 0.1), clamp((1 - u) / 0.1)) : 0 };
    }
  }
}

function syncedState(time) {
  const r = Math.max(0, Math.min(duration, time)), s = returnState(r);
  const accepted = r >= 95.37, request = ease((r - 90.2) / 1.55);
  s["travel-envelope"] = {
    transform: \`translate(\${lerp(628, 812, request)} 472.5) scale(.65)\`,
    opacity: r >= 90.2 && r < 91.75 ? Math.min(ease((r - 90.2) / 0.12), 1 - ease((r - 91.6) / 0.15)) : 0,
  };
  const showB = ease((r - 113.5) / 0.5) * (1 - ease((r - 117) / 0.5));
  s["bidirectional-stream"] = { opacity: accepted ? showB : 0 };
  updateStreamPackets(s, r, accepted);
  s["returned-annotations"] = { opacity: 1 };
  s["returned-rectangle"] = { opacity: s["receiver-annotation"].opacity * s["palm-rectangle"].opacity };
  s["returned-rect-shape"] = { width: s["palm-rectangle"].width, height: s["palm-rectangle"].height };
  s["returned-arrow"] = { opacity: s["receiver-annotation"].opacity };
  s["returned-arrow-shaft"] = { ...s["palm-arrow"] };
  s["returned-arrow-tip"] = { ...s["palm-arrowhead"] };
  s["returned-callout-wrap"] = { opacity: s["annotation-callout-box"].opacity };
  s["returned-text"] = { ...s["annotation-text"] };
  return s;
}

const handOutlinePoints = [
  [825.52, 544.46], [828.09, 545.1], [831.57, 545.88], [833.25, 545.95], [834.79, 545.39], [836.45, 543.85], [837.57, 542.84],
  [838.18, 542.75], [838.77, 543.09], [839.26, 543.85], [839.35, 544.79], [839.19, 545.66], [838.72, 546.47], [837.9, 547.49],
  [836.84, 548.43], [835.62, 549.3], [835.26, 549.47], [836.18, 550.37], [838.29, 551.48], [840.8, 552.31], [843.28, 553.03],
  [845.5, 553.75], [847.66, 554.54], [849.39, 555.31], [850.38, 556.06], [850.63, 556.61], [850.45, 557.18], [849.87, 557.56],
  [848.92, 557.65], [847.53, 557.35], [846.12, 556.84], [844.12, 556.17], [842.11, 555.54], [840.13, 555.02], [838.52, 554.8],
  [838.04, 554.76], [839.33, 555.87], [841.13, 556.96], [843.03, 558.18], [844.96, 559.39], [846.66, 560.69], [848.31, 561.83],
  [849.24, 562.86], [849.42, 563.69], [849.12, 564.39], [848.47, 564.84], [847.52, 564.8], [846.32, 564.18], [844.73, 563.22],
  [842.76, 561.9], [840.87, 560.67], [839.21, 559.62], [837.73, 558.96], [836.47, 558.65], [836.11, 558.83], [837.24, 559.95],
  [838.5, 561.19], [839.78, 562.6], [841.19, 564], [842.18, 565.09], [842.42, 565.77], [842.15, 566.42], [841.45, 566.59],
  [840.57, 566.4], [839.59, 565.94], [838.39, 564.98], [837.26, 563.86], [836.04, 562.6], [834.76, 561.32], [833.78, 560.61],
  [833.05, 560.71], [833.03, 561.61], [833.32, 562.61], [833.34, 563.62], [833.15, 564.84], [832.75, 565.97], [832.44, 566.97],
  [831.82, 567.28], [831.01, 567.15], [830.58, 566.67], [830.38, 565.89], [830.39, 564.87], [830.43, 563.92], [829.94, 562.82],
  [829.25, 561.84], [828.8, 561.44], [827.85, 560.94], [826.41, 560.36], [825.32, 559.6], [824.37, 558.63], [823.64, 557.54],
  [823.06, 556.3], [822.57, 555.67], [820.85, 555.14], [818.94, 554.69], [825.52, 544.46],
];
const handFillPoints = [
  [822.96, 552.63], [826.15, 546.79], [828.05, 549.08], [838.11, 544.56], [834.47, 548.01], [829.35, 550.31], [828.94, 553.86],
  [834.71, 552.18], [848.62, 556.49], [836.05, 554.68], [834.71, 556.87], [847.67, 563.22], [834.37, 558.27], [840.95, 565.24],
  [832.49, 558.95], [832.05, 565.92], [830.14, 560.66], [826.79, 558.47], [824.67, 554.99], [825.32, 550.92], [831.26, 550.89],
  [830.78, 556.59], [828.33, 559.19],
];
const handShadePoints = [[825, 546], [823, 549], [821, 553], [825, 555], [829, 556]];
const erasePoints = [[830, 545], [845, 544], [833, 550], [846, 554], [834, 558], [823, 556], [825, 566]];

function strokeTrace(points, u) {
  const lens = [];
  let total = 0;
  for (let i = 1; i < points.length; i++) {
    const d = Math.hypot(points[i][0] - points[i - 1][0], points[i][1] - points[i - 1][1]);
    lens.push(d);
    total += d;
  }
  let remain = clamp(u) * total, d = \`M\${points[0][0]} \${points[0][1]}\`, p = points[0];
  for (let i = 1; i < points.length; i++) {
    const q = lens[i - 1] ? Math.min(1, remain / lens[i - 1]) : 1;
    p = [lerp(points[i - 1][0], points[i][0], q), lerp(points[i - 1][1], points[i][1], q)];
    d += \`L\${p[0]} \${p[1]}\`;
    remain -= lens[i - 1];
    if (remain <= 0) break;
  }
  return { d, x: p[0], y: p[1] };
}

const paintMoves = [
  [127, 127.7, 1050, 151], [128.4, 128.8, 830, 545], [129, 130.2, 825, 566, "erase"], [130.6, 131.1, 929, 165],
  [131.4, 131.7, 975, 205], [132, 132.4, 534, 92], [132.7, 133, 700, 259], [133.7, 134, 760, 373],
  [134.3, 134.6, 600, 92], [135, 135.4, 825.52, 544.46], [135.6, 138, 825.52, 544.46, "outline"],
  [138.4, 138.9, 929, 165], [139.3, 139.6, 975, 247], [140, 140.3, 534, 92], [140.6, 140.9, 700, 259],
  [141.7, 142, 760, 373], [142.4, 142.7, 600, 92], [143.1, 143.5, 822.96, 552.63], [143.7, 147, 828.33, 559.19, "fill"],
  [147.1, 147.4, 534, 92], [147.65, 147.9, 700, 259], [148.45, 148.7, 760, 373], [149, 149.25, 600, 92],
  [149.5, 149.8, 825, 546], [150, 151.3, 829, 556, "shade"],
];
function paintPointer(t) {
  let x = 760, y = 628;
  for (const [a, b, tx, ty, kind] of paintMoves) {
    if (t < a) break;
    if (kind && t < b) return strokeTrace(kind === "erase" ? erasePoints : kind === "outline" ? handOutlinePoints : kind === "shade" ? handShadePoints : handFillPoints, (t - a) / (b - a));
    const q = ease((t - a) / (b - a));
    x = lerp(x, tx, q);
    y = lerp(y, ty, q);
    if (t < b) break;
  }
  return { x, y };
}

function paintedState(time) {
  const r = Math.max(0, Math.min(duration, time)), s = syncedState(Math.min(r, 127));
  const pencil = r >= 131.8 && r < 139.7, brush = r >= 139.7, eraser = r >= 127.8 && r < 131.8;
  s["repair-loupe"] = { opacity: ease((r - 128.2) / 0.25) * (1 - ease((r - 153.5) / 0.3)) };
  s["paint-properties"] = { opacity: pencil || brush ? 1 : 0 };
  s["eraser-properties"] = { opacity: eraser ? 1 : 0 };
  s["paint-prop-back"] = { width: brush ? 218 : 246 };
  s["paint-extra-icon"] = { opacity: brush ? 0 : 1 };
  s["paint-extra-button"] = { opacity: brush ? 0 : 1 };
  s["paint-menu"] = { opacity: (r >= 131.2 && r < 131.8) || (r >= 139 && r < 139.7) ? 1 : 0 };
  s["paint-picker"] = { opacity: (r >= 132.5 && r < 134.1) || (r >= 140.4 && r < 142.1) || (r >= 147.5 && r < 148.8) ? 1 : 0 };
  const hex = r >= 147.5 ? "#EFBDD4" : r < 140 ? "#743C59" : "#FFE6F1";
  const typing = r >= 147.5 ? clamp((r - 148) / 0.4) : r < 140 ? clamp((r - 133.2) / 0.4) : clamp((r - 141.1) / 0.4);
  s["paint-hex"] = { text: typing > 0 ? hex.slice(0, Math.ceil(typing * 7)) : "#EF4444" };
  s["paint-swatch"] = { fill: r >= 148.8 ? "#efbdd4" : brush ? (r >= 142.1 ? "#ffe6f1" : "#ef4444") : r >= 134.1 ? "#743c59" : "#ef4444" };
  s["picker-color-preview"] = { fill: typing >= 1 ? hex : "#ef4444" };
  s["paint-size"] = { text: brush ? (r >= 149.35 ? "1.5" : r >= 142.9 ? "5" : "16") : r >= 134.9 ? "1.15" : "3" };
  s["paint-smoothing"] = { text: brush ? "50" : "0" };
  s["paint-opacity"] = { text: "100" };
  s["paint-brush-icon"] = { opacity: brush ? 1 : 0 };
  s["hand-erasure"] = { d: strokeTrace(erasePoints, (r - 129) / 1.2).d };
  s["hand-outline"] = { d: strokeTrace(handOutlinePoints, (r - 135.6) / 2.4).d, opacity: r >= 135.6 ? 1 : 0 };
  s["hand-fill-stroke"] = { d: strokeTrace(handFillPoints, (r - 143.7) / 3.3).d, opacity: r >= 143.7 ? 1 : 0 };
  s["hand-skin"] = { opacity: r >= 135.6 ? 1 : 0 };
  s["hand-shadow"] = { d: strokeTrace(handShadePoints, (r - 150) / 1.3).d, opacity: r >= 150 ? 1 : 0 };
  s["pass-stamp"] = { opacity: ease((r - 151.35) / 0.2) * (1 - ease((r - 153.7) / 0.25)) };
  if (r >= 127) {
    for (const i of [1, 9, 12]) {
      const active = i === 12 ? eraser : i === 9 ? pencil || brush : !eraser && !pencil && !brush;
      s["edit-button-" + i] = { fill: active ? "#2D3918" : "#1C242C", stroke: active ? "#d9ff38" : "none" };
      s["edit-icon-" + i] = { color: active ? "#d9ff38" : "#C6D0D8", opacity: i === 9 && brush ? 0 : 1 };
    }
    const p = paintPointer(r);
    const presses = [
      [127.8, 127.92], [129, 130.2], [131.2, 131.32], [131.8, 131.92], [132.5, 132.62], [133.1, 133.22],
      [134.1, 134.22], [134.7, 134.82], [135.6, 138], [139, 139.12], [139.7, 139.82], [140.4, 140.52],
      [141, 141.12], [142.1, 142.22], [142.8, 142.92], [143.7, 147], [147.5, 147.62], [148, 148.12],
      [148.8, 148.92], [149.35, 149.47], [150, 151.3],
    ];
    const down = presses.some(([a, b]) => r >= a && r < b);
    s["projection-cursor"] = { transform: \`translate(\${p.x} \${p.y}) scale(\${down ? 0.9 : 1})\`, opacity: r < 152 ? ease((r - 127) / 0.15) : 1 - ease((r - 152) / 0.3) };
    let pulse = null;
    for (const [a] of presses) if (r >= a && r < a + 0.32) pulse = a;
    const age = pulse === null ? 1 : (r - pulse) / 0.32, origin = pulse === null ? p : paintPointer(pulse);
    s["projection-ripple"] = { cx: origin.x, cy: origin.y, r: 8 + 14 * age, opacity: pulse === null ? 0 : 0.72 * (1 - age) };
  }
  return s;
}

const exportMoves = [[159.1, 159.6, 606, 193], [159.95, 160.5, 720, 480], [161.4, 162.8, 1160, 480]];
function exportPointer(t) {
  let x = 829, y = 556;
  for (const [a, b, tx, ty] of exportMoves) {
    if (t < a) break;
    const q = ease((t - a) / (b - a));
    x = lerp(x, tx, q);
    y = lerp(y, ty, q);
    if (t < b) break;
  }
  return { x, y };
}

function editorialSourceState(time) {
  const r = Math.max(0, Math.min(duration, time)), s = paintedState(Math.min(r, 154));
  s["record-hud"] = { opacity: ease((r - 157.8) / 0.3) * (1 - ease((r - 160.9) / 0.35)) };
  s["beautify-pill"] = { opacity: ease((r - 158.6) / 0.4) };
  s["export-folder"] = { opacity: ease((r - 159) / 0.4) };
  s["export-empty"] = { opacity: r < 162.8 ? 1 : 0 };
  s["export-saved-file"] = { opacity: ease((r - 162.8) / 0.25) };
  s["export-item-count"] = { text: r >= 162.8 ? "1 item · Beautified PNG" : "0 items" };
  const p = exportPointer(r);
  s["file-drag-ghost"] = { transform: \`translate(\${p.x + 18} \${p.y + 18})\`, opacity: r >= 161.4 && r < 162.8 && Math.hypot(p.x - 720, p.y - 480) >= 6.8 ? 0.9 : 0 };
  if (r >= 154) {
    const out = ease((r - 154.4) / 1.2), inside = ease((r - 157.8) / 1.2);
    s["projection-camera"] = { transform: \`translate(\${-130 * (1 - out) - 2030 * inside} \${-665 * (1 - out + inside)}) scale(\${2.5 - 1.5 * out + 1.5 * inside})\` };
    s["bidirectional-stream"] = { opacity: ease((r - 154.6) / 0.4) * (1 - ease((r - 158) / 0.4)) };
    updateStreamPackets(s, r, true);
    const down = (r >= 159.7 && r < 159.82) || (r >= 160.6 && r < 160.72) || (r >= 161.4 && r < 162.8);
    s["projection-cursor"] = { transform: \`translate(\${p.x} \${p.y}) scale(\${down ? 0.9 : 1})\`, opacity: ease((r - 159.1) / 0.15) * (1 - ease((r - 164) / 0.3)) };
    let pulse = null;
    for (const x of [159.7, 160.6, 161.4]) if (r >= x && r < x + 0.32) pulse = x;
    const age = pulse === null ? 1 : (r - pulse) / 0.32, origin = pulse === null ? p : exportPointer(pulse);
    s["projection-ripple"] = { cx: origin.x, cy: origin.y, r: 8 + 14 * clamp(age), opacity: pulse === null ? 0 : 0.72 * (1 - age) };
    if (r >= 159.7) {
      s["receiver-text-properties"] = { opacity: 0 };
      s["receiver-edit-button-1"] = { fill: "#2D3918", stroke: "#d9ff38" };
      s["receiver-edit-icon-1"] = { color: "#d9ff38" };
      s["receiver-edit-button-10"] = { fill: "#1C242C", stroke: "none" };
      s["receiver-edit-icon-10"] = { color: "#C6D0D8" };
    }
  }
  return s;
}

const introDuration = 2.7;
const editorialDuration = 98.4;
const playbackDuration = 104.0;
const editSegments = ${JSON.stringify(segs)};
const hudEvents = ${JSON.stringify(huds)};
const chapterEvents = ${JSON.stringify(chapters)};

function originalTime(t) {
  t = Math.max(0, Math.min(editorialDuration, t));
  if (t >= editorialDuration) return 167;
  let lo = 0, hi = editSegments.length - 1;
  while (lo + 1 < hi) {
    const mid = (lo + hi) >> 1;
    if (editSegments[mid][1] <= t) lo = mid; else hi = mid;
  }
  const [oldStart, newStart, rate] = editSegments[lo];
  return oldStart + (t - newStart) / rate;
}

function state(t) {
  const s = editorialSourceState(originalTime(clamp((t - introDuration) / editorialDuration) * editorialDuration));
  s.intro = { opacity: t < 2.2 ? 1 : 1 - ease((t - 2.2) / 0.5) };
  s.outro = { opacity: ease((t - 101.1) / 0.65) };
  let chText = "", chOp = 0;
  for (const [start, end, text] of chapterEvents) {
    if (t >= start && t < end) { chText = text; chOp = Math.min(ease((t - start) / 0.3), ease((end - t) / 0.4)); }
  }
  s.chapter = { opacity: chOp };
  s["chapter-text"] = { text: chText };

  const evt = hudEvents.filter((e) => e[1] <= t).at(-1);
  let hudOp = 0, hudLabel = "", pressed = false;
  if (evt && t < evt[2] + 1.75 && t < 101.0) {
    pressed = t < evt[2];
    hudLabel = evt[0];
    hudOp = t < evt[2] + 1.4 ? 1 : 1 - ease((t - evt[2] - 1.4) / 0.35);
  }
  s["readable-hud"] = { opacity: hudOp };
  s["hud-label"] = { text: hudLabel };
  s["hud-key"] = { fill: pressed ? "#d9ff38" : "#E2E8F0" };
  s["hud-status"] = { text: pressed ? "PRESSED" : "RELEASED" };
  return s;
}
`;
}
