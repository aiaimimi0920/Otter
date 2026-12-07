// Client-side timeline state for Acts 1 & 2 (UI Snap, Loupe, Ruler, Solid Redaction, Live Pin, Loom Nodes, Color Grade & A/B Compare).

export function buildCaptureAndNodesScript() {
  return `
const duration = 167;
const clamp = (v) => Math.max(0, Math.min(1, v));
const ease = (v) => { v = clamp(v); return v * v * (3 - 2 * v); };
const lerp = (a, b, v) => a + (b - a) * v;

function baseState(t) {
  t = Math.max(0, Math.min(duration, t));
  const real = t;
  const knots = [0, 1.5, 2, 5.2, 5.8, 6.35, 6.65, 8.2, 8.45];
  const speeds = [1.95, 1.3, 1.95, 1.3, 1.95, 1.3, 1.95, 1.3];
  let elapsed = 0, mapped = false;
  for (let i = 0; i < speeds.length; i++) {
    const span = (knots[i + 1] - knots[i]) / speeds[i];
    if (real <= elapsed + span) {
      t = knots[i] + (real - elapsed) * speeds[i];
      mapped = true;
      break;
    }
    elapsed += span;
  }
  if (!mapped) t = 8.45 + (real - elapsed);

  const approach = ease(t / 1.5);
  const drag = ease((t - 2) / 3.2);
  const move = ease((t - 6.65) / 1.55);
  const compose = ease((t - 9.25) / 1.65);

  let x = lerp(110, 185.5, approach), y = lerp(140, 199.75, approach);
  if (t >= 2) { x = 185.5 + 440 * drag; y = 199.75 + 627 * drag; }
  if (t >= 5.8) {
    const hover = ease((t - 5.8) / 0.55);
    x = lerp(625.5, 405.5, hover);
    y = lerp(826.75, 449.75, hover);
  }
  if (t >= 6.65) { x = lerp(185.5, 805, move) + 220; y = lerp(199.75, 170, move) + 250; }
  const split = ease((real - 14.35) / 0.8);
  if (real >= 13.6) {
    const travel = ease((real - 13.6) / 0.5);
    x = lerp(1035, 716, travel);
    y = lerp(632, 492, travel);
  }

  const snapOp = ease((t - 0.35) / 0.35) * (1 - ease((t - 1.7) / 0.25));
  const loupeOp = ease((t - 2.1) / 0.25) * (1 - ease((t - 5.45) / 0.25));
  const rulerOp = ease((real - 6.85) / 0.25) * (1 - ease((real - 8.35) / 0.25));
  const redactSweep = ease((real - 7.1) / 0.55);
  const livePinOp = ease((real - 9.4) / 0.4) * (1 - ease((real - 26.4) / 0.5));
  const pinX = lerp(185.5, 805, move) - 305 * compose - 270 * split;
  const pinY = lerp(199.75, 170, move);

  return {
    "uia-snap": { opacity: snapOp },
    "pixel-loupe": {
      opacity: loupeOp,
      transform: \`translate(\${Math.min(760, x + 20)} \${Math.min(835, y + 18)})\`,
    },
    "pixel-ruler": { opacity: rulerOp, transform: \`translate(\${pinX} \${pinY})\` },
    "solid-redact-mask": { width: 298 * redactSweep },
    "solid-redact-label": { opacity: ease((real - 7.55) / 0.2) },
    "live-pin-card": { opacity: livePinOp },
    "live-bar-0": { width: Math.round(132 + 26 * Math.sin(real * 3.1)) },
    "live-bar-1": { width: Math.round(168 + 24 * Math.cos(real * 2.6)) },
    "live-bar-2": { width: Math.round(108 + 30 * Math.sin(real * 3.8 + 1.1)) },
    "art-panel": { opacity: ease((real - 11.8) / 0.2) * (1 - ease((real - 14.3) / 0.15)) },
    "art-result": { opacity: ease((real - 15.2) / 0.4) },
    "art-wire": { opacity: ease((real - 15.2) / 0.4) },
    "remove-row": { fill: real >= 14.1 && real < 14.3 ? "#2D3918" : "#1C242C" },
    translation: { opacity: real >= 9.25 ? 1 : 0 },
    browser: { opacity: 1 - compose, transform: \`translate(\${-760 * compose} 0)\` },
    arrow: { opacity: t >= 1.5 && t < 5.8 ? 0 : 1 },
    crosshair: { opacity: t >= 1.5 && t < 5.8 ? 1 : 0 },
    "size-bg": { width: (String(Math.round(800 * drag)).length + String(Math.round(1140 * drag)).length + 3) * 7.0 + 18 },
    "size-label": { text: Math.round(800 * drag) + " x " + Math.round(1140 * drag) },
    selection: { opacity: t >= 1.5 && t < 5.8 ? 1 : 0 },
    box: { width: 440 * drag, height: 627 * drag },
    "box-inner": { width: 440 * drag, height: 627 * drag },
    pin: { opacity: t >= 5.8 ? 1 : 0, transform: \`translate(\${pinX} \${pinY}) scale(.55)\` },
    pinlabel: { opacity: move * (1 - compose) },
    cursor: {
      transform: \`translate(\${x} \${y})\`,
      opacity: real >= 13.6 && real < 14.55 ? 1 - ease((real - 14.35) / 0.2) : t < 8.7 ? 1 : 0,
    },
  };
}

function previousState(time) {
  const r = Math.max(0, Math.min(duration, time)), s = baseState(r);
  s["mini-pin"] = { opacity: 0, transform: "translate(386 420)" };
  s["color-node"] = { opacity: 0 };
  s["color-wire"] = { opacity: 0 };
  s["wire-arrow"] = { d: "M788 199L804 206L788 213Z" };
  s["wire-path"] = { d: "M670 206H810" };
  s["art-row-0"] = { fill: "#1C242C" };
  if (r <= 17.2) return s;

  const shrink = ease((r - 18.15) / 0.45);
  const smallDrag = ease((r - 19) / 0.65);
  const resultDrag = ease((r - 20.4) / 0.65);
  const mx = lerp(386, 80, smallDrag), my = lerp(420, 145, smallDrag), rx = lerp(810, 500, resultDrag);

  s.pin = {
    opacity: 1 - shrink,
    transform: \`translate(\${lerp(230, 386, shrink)} \${lerp(170, 420, shrink)}) scale(\${lerp(0.55, 0.16, shrink)})\`,
  };
  s["mini-pin"] = { opacity: shrink, transform: \`translate(\${mx} \${my})\` };
  s["art-result"].transform = \`translate(\${rx} 170)\`;
  const sx = lerp(670, mx + 128, shrink), sy = lerp(206, my + 64, shrink), ex = rx, ey = 206;
  s["wire-path"] = { d: \`M\${sx} \${sy}C\${sx + 60} \${sy} \${ex - 60} \${ey} \${ex} \${ey}\` };
  s["wire-arrow"] = { d: \`M\${ex - 22} \${ey - 7}L\${ex - 6} \${ey}L\${ex - 22} \${ey + 7}Z\` };

  let x = lerp(716, 450, ease((r - 17.2) / 0.55)), y = lerp(492, 484, ease((r - 17.2) / 0.55));
  if (r >= 18.6) { x = 450; y = 484; }
  if (r >= 19) { x = mx + 64; y = my + 64; }
  if (r >= 19.85) { const q = ease((r - 19.85) / 0.45); x = lerp(144, 1030, q); y = lerp(209, 470, q); }
  if (r >= 20.4) { x = rx + 220; y = 470; }
  if (r >= 21.3) { const q = ease((r - 21.3) / 0.35); x = lerp(720, 920, q); y = lerp(470, 835, q); }
  if (r >= 22.65) { const q = ease((r - 22.65) / 0.5); x = lerp(920, 716, q); y = lerp(835, 407, q); }
  const pressed = (r >= 17.8 && r < 17.9) || (r >= 18 && r < 18.1);
  s.cursor = { transform: \`translate(\${x} \${y}) scale(\${pressed ? 0.9 : 1})\`, opacity: r >= 23.45 ? 1 - ease((r - 23.45) / 0.2) : 1 };
  s.arrow = { opacity: 1 };
  s.crosshair = { opacity: 0 };
  s["art-panel"].opacity = ease((r - 22.15) / 0.2) * (1 - ease((r - 23.4) / 0.15));
  s["art-row-0"].fill = r >= 23.15 && r < 23.4 ? "#2D3918" : "#1C242C";
  s["color-node"].opacity = ease((r - 23.65) / 0.35);
  s["color-wire"].opacity = ease((r - 23.65) / 0.35);
  return s;
}

function priorState(time) {
  const r = Math.max(0, Math.min(duration, time)), s = previousState(r);
  s["square-selection"] = { opacity: 0 };
  s["square-box"] = { width: 0, height: 0 };
  s["square-size"] = { text: "0 x 0" };
  s["square-size-bg"] = { width: 100 };
  s["blank-pin"] = { opacity: 0 };
  s["search-node"] = { opacity: 0 };
  s["search-wire"] = { opacity: 0 };
  s["art-row-1"] = { fill: "#1C242C" };
  s["color-wire-path"] = { d: "M940 206H958" };
  s["art-panel"].transform = "translate(560 340)";
  if (r <= 25.8) return s;

  const move = ease((r - 26.9) / 0.65), rx = lerp(500, 240, move), ry = lerp(170, 25, move);
  s["art-result"].transform = \`translate(\${rx} \${ry})\`;
  s["wire-path"].d = \`M208 209C268 209 \${rx - 60} \${ry + 36} \${rx} \${ry + 36}\`;
  s["wire-arrow"].d = \`M\${rx - 22} \${ry + 29}L\${rx - 6} \${ry + 36}L\${rx - 22} \${ry + 43}Z\`;
  s["color-wire-path"].d = \`M\${rx + 440} \${ry + 36}C\${rx + 510} \${ry + 36} 900 206 958 206\`;

  let x = lerp(920, 720, ease((r - 25.8) / 0.6)), y = lerp(835, 470, ease((r - 25.8) / 0.6));
  if (r >= 26.9) { x = rx + 220; y = ry + 300; }
  if (r >= 27.9) { const q = ease((r - 27.9) / 0.5); x = lerp(460, 80, q); y = lerp(325, 720, q); }
  const drag = ease((r - 28.7) / 0.7);
  if (r >= 28.7) { x = 80 + 180 * drag; y = 720 + 180 * drag; }
  if (r >= 30.6) { const q = ease((r - 30.6) / 0.35); x = lerp(260, 300, q); y = lerp(900, 950, q); }
  if (r >= 31.7) { const q = ease((r - 31.7) / 0.5); x = lerp(300, 486, q); y = lerp(950, 769, q); }

  s.cursor = { transform: \`translate(\${x} \${y})\`, opacity: r >= 32.5 ? 1 - ease((r - 32.5) / 0.2) : 1 };
  s.arrow.opacity = r >= 28.4 && r < 29.8 ? 0 : 1;
  s.crosshair.opacity = r >= 28.4 && r < 29.8 ? 1 : 0;
  s["square-selection"].opacity = r >= 28.4 && r < 29.8 ? 1 : 0;
  s["square-box"] = { width: 180 * drag, height: 180 * drag };
  const size = Math.round(180 * drag);
  s["square-size"].text = size + " x " + size;
  s["square-size-bg"].width = (String(size).length * 2 + 3) * 6.8 + 18;
  s["blank-pin"].opacity = r >= 29.8 ? 1 : 0;
  s["art-panel"].opacity = ease((r - 31.25) / 0.2) * (1 - ease((r - 32.45) / 0.15));
  s["art-panel"].transform = "translate(330 660)";
  s["art-row-1"].fill = r >= 32.2 && r < 32.45 ? "#2D3918" : "#1C242C";
  s["search-node"].opacity = ease((r - 32.65) / 0.35);
  s["search-wire"].opacity = ease((r - 32.65) / 0.35);
  return s;
}

function selectedState(time) {
  const r = Math.max(0, Math.min(duration, time)), s = priorState(r);
  function pointer(x, y, pressed = false, opacity = 1) {
    s.cursor = { transform: \`translate(\${x} \${y}) scale(\${pressed ? 0.9 : 1})\`, opacity };
    s.arrow.opacity = 1;
    s.crosshair.opacity = 0;
  }
  function approach(a, b, start, end) {
    const q = ease((r - start) / (end - start));
    return [lerp(a[0], b[0], q), lerp(a[1], b[1], q)];
  }
  if (r >= 7.6 && r < 9) {
    const p = approach([1000, 850], [720, 483.5], 7.6, 8.05);
    pointer(...p, r >= 8.15 && r < 8.27, r >= 8.7 ? 1 - ease((r - 8.7) / 0.3) : 1);
  }
  if (r >= 10.6 && r < 14.55) {
    let p = approach([920, 835], [720, 483.5], 10.6, 11.05);
    if (r >= 13.6) p = approach([720, 483.5], [716, 516.5], 13.6, 14.1);
    pointer(...p, (r >= 11.15 && r < 11.27) || (r >= 14.2 && r < 14.3), r >= 14.35 ? 1 - ease((r - 14.35) / 0.2) : 1);
  }
  if (r >= 21.3 && r < 23.65) {
    let p = approach([720, 470], [720, 483.5], 21.3, 21.55);
    if (r >= 22.65) p = approach([720, 483.5], [716, 432.5], 22.65, 23.15);
    pointer(...p, (r >= 21.65 && r < 21.77) || (r >= 23.28 && r < 23.4), r >= 23.45 ? 1 - ease((r - 23.45) / 0.2) : 1);
  }
  if (r >= 30.2 && r < 32.7) {
    let p = approach([260, 900], [170, 810], 30.2, 30.65);
    if (r >= 31.7) p = approach([170, 810], [166, 801], 31.7, 32.2);
    pointer(...p, (r >= 30.75 && r < 30.87) || (r >= 32.33 && r < 32.45), r >= 32.5 ? 1 - ease((r - 32.5) / 0.2) : 1);
  }
  const target = r < 17.2 ? s.pin : r < 25.8 ? s["art-result"] : s["blank-pin"];
  const match = (target.transform || "translate(80 720)").match(/translate\\(([-.\\d]+) ([-.\\d]+)\\)/);
  const x = Number(match[1]), y = Number(match[2]);
  const w = r < 25.8 ? 440 : 180, h = r < 25.8 ? 627 : 180;
  s["art-panel"].transform = \`translate(\${x + w / 2 - 160} \${y + h / 2 - 118})\`;
  return s;
}

function zoomState(time) {
  const real = Math.max(0, Math.min(duration, time));
  const old = real < 27.9 ? real : real < 29.9 ? 27.9 : real - 2;
  const s = selectedState(old);
  if (real < 27.9) return s;
  const z = 1 - 0.5 * ease((real - 28.25) / 0.8), ax = 460, ay = 250, lx = 220, ly = 225, px = ax - lx * z, py = ay - ly * z;
  s["art-result"].transform = \`translate(\${px} \${py}) scale(\${z})\`;
  const ix = px, iy = py + 36 * z, ox = px + 440 * z;
  s["wire-path"].d = \`M208 209C268 209 \${ix - 60} \${iy} \${ix} \${iy}\`;
  s["wire-arrow"].d = \`M\${ix - 22} \${iy - 7}L\${ix - 6} \${iy}L\${ix - 22} \${iy + 7}Z\`;
  s["color-wire-path"].d = \`M\${ox} \${iy}C\${ox + 70} \${iy} 900 206 958 206\`;
  if (real < 29.9) {
    const q = ease((real - 27.9) / 0.3);
    s.cursor = { transform: \`translate(460 \${lerp(325, 250, q)})\`, opacity: 1 };
    s.arrow.opacity = 1;
    s.crosshair.opacity = 0;
  } else if (old < 28.4) {
    const q = ease((old - 27.9) / 0.5);
    s.cursor = { transform: \`translate(\${lerp(460, 80, q)} \${lerp(250, 720, q)})\`, opacity: 1 };
  }
  return s;
}

const pointerMoves = [
  [0, 1.5 / 1.95, 185.5, 199.75], [1.153846153846, 2.794871794872, 625.5, 826.75],
  [3.25641025641, 3.538461538462, 405.5, 449.75], [3.769230769231, 4.564102564103, 1025, 420],
  [7.6, 8.05, 720, 483.5], [13.6, 14.1, 716, 516.5], [17.2, 17.75, 450, 484],
  [19, 19.65, 144, 209], [19.85, 20.3, 1030, 470], [20.4, 21.05, 720, 470],
  [21.3, 21.55, 720, 483.5], [22.65, 23.15, 716, 432.5], [25.8, 26.4, 720, 470],
  [26.9, 27.55, 460, 325], [27.9, 28.2, 460, 250], [29.9, 30.4, 80, 720],
  [30.7, 31.4, 260, 900], [32.2, 32.65, 170, 810], [33.7, 34.2, 166, 801], [36.5, 37, 170, 810],
];
const pointerPresses = [
  [1.153846153846, 2.794871794872], [3.769230769231, 4.564102564103], [8.15, 8.27],
  [11.15, 11.27], [14.2, 14.3], [17.8, 17.9], [18, 18.1], [19, 19.65], [20.4, 21.05],
  [21.65, 21.77], [23.28, 23.4], [26.9, 27.55], [30.7, 31.4], [32.75, 32.87], [34.33, 34.45], [37.15, 37.27],
];

function pointerAt(t) {
  let x = 110, y = 140;
  for (const [a, b, tx, ty] of pointerMoves) {
    if (t < a) break;
    const q = ease((t - a) / (b - a));
    x = lerp(x, tx, q);
    y = lerp(y, ty, q);
    if (t < b) break;
  }
  return { x, y };
}

function cursorState(time) {
  const r = Math.max(0, Math.min(duration, time)), s = zoomState(Math.min(r, 36.5)), p = pointerAt(r);
  const down = pointerPresses.some(([a, b]) => r >= a && r < b);
  s.cursor = { transform: \`translate(\${p.x} \${p.y}) scale(\${down ? 0.9 : 1})\`, opacity: r >= 38.1 ? 1 - ease((r - 38.1) / 0.25) : 1 };
  const cross = (r >= 1.5 / 1.95 && r < 3.25641025641) || (r >= 30.4 && r < 31.8);
  s.arrow.opacity = cross ? 0 : 1;
  s.crosshair.opacity = cross ? 1 : 0;
  let pulse = null;
  for (const [a] of pointerPresses) if (r >= a && r < a + 0.32) pulse = a;
  const age = pulse === null ? 1 : (r - pulse) / 0.32, origin = pulse === null ? p : pointerAt(pulse);
  s["click-ripple"] = { cx: origin.x, cy: origin.y, r: 8 + 14 * age, opacity: pulse === null ? 0 : 0.72 * (1 - age) };
  if (r >= 37.85) { s["blank-pin"].opacity = 0; s["search-wire"].opacity = 0; }
  return s;
}

pointerMoves.push([39.3, 39.9, 550, 825], [42.5, 43.1, 260, 754], [48.3, 49, 855, 784], [52.1, 52.65, 756, 746], [52.8, 53.65, 964, 248]);
pointerPresses.push([40.05, 40.17], [43.25, 43.37], [49.15, 49.27], [52.8, 53.65]);

function transferState(time) {
  const r = Math.max(0, Math.min(duration, time)), s = cursorState(r);
  s["search-settings"] = { opacity: r >= 50.4 ? 1 - ease((r - 50.4) / 0.3) : ease((r - 40.7) / 0.3) };
  s["search-toggle"] = { d: r >= 40.7 && r < 50.4 ? "M193 278H207L200 270Z" : "M193 230h14l-7 8Z" };
  const text = "Vast starry sky".slice(0, Math.floor(clamp((r - 43.55) / 1.5) * 15));
  s["query-text"] = { text };
  s["query-field"] = { stroke: r >= 43.25 ? "#d9ff38" : "#829d20" };
  s["query-caret"] = { opacity: r >= 43.37 && r < 45.6 ? 1 : 0, transform: \`translate(\${text.length * 7} 0)\` };
  s["search-loading"] = { opacity: r >= 45.85 && r < 46.55 ? 1 : 0 };
  const grow = ease((r - 46.2) / 0.35);
  s["search-output"] = { transform: \`translate(750 \${734 - 200 * grow})\` };
  s["results-bg"] = { height: 132 + 238 * grow };
  s["output-backplate"] = { height: 180 + 238 * grow };
  s["star-results"] = { opacity: ease((r - 46.55) / 0.3) };
  s["candidate-two"] = { stroke: r >= 49.3 ? "#d9ff38" : "#343E48" };
  s["chosen-preview"] = { opacity: ease((r - 49.3) / 0.15) };

  const q = ease((r - 52.8) / 0.85), x = lerp(756, 964, q), y = lerp(746, 248, q);
  s["style-wire"] = { opacity: r >= 52.8 ? 1 : 0 };
  s["style-wire-path"] = { d: \`M756 746C\${756 + 70 * q} 746 \${x - 70 * q} \${y} \${x} \${y}\` };
  s["style-wire-arrow"] = { opacity: r >= 53.65 ? 1 : 0 };
  s["color-processing"] = { opacity: r >= 53.65 && r < 54.5 ? 1 : 0 };
  s["color-result"] = { opacity: ease((r - 54.5) / 0.35) };

  if (r >= 39.3 && r < 42.5) s.cursor.opacity = r < 41.3 ? ease((r - 39.3) / 0.15) : 1 - ease((r - 41.3) / 0.25);
  if (r >= 42.5 && r < 48.3) s.cursor.opacity = r < 46.8 ? ease((r - 42.5) / 0.15) : 1 - ease((r - 46.8) / 0.25);
  if (r >= 48.3 && r < 52.1) s.cursor.opacity = r < 50.8 ? ease((r - 48.3) / 0.15) : 1 - ease((r - 50.8) / 0.25);
  if (r >= 52.1) s.cursor.opacity = r < 54.15 ? ease((r - 52.1) / 0.15) : 1 - ease((r - 54.15) / 0.25);
  return s;
}

const cleanIds = [
  "clean-endpoint-0", "clean-endpoint-1", "clean-endpoint-2", "clean-endpoint-3", "clean-endpoint-4",
  "clean-endpoint-5", "clean-endpoint-6", "clean-endpoint-7", "clean-endpoint-8", "clean-endpoint-9",
  "clean-endpoint-10", "clean-endpoint-11", "clean-endpoint-12", "clean-endpoint-13", "clean-endpoint-14",
  "clean-endpoint-15", "clean-endpoint-16", "clean-endpoint-17", "clean-endpoint-18", "clean-endpoint-19",
  "clean-endpoint-20", "clean-endpoint-21", "clean-endpoint-22", "clean-endpoint-23", "clean-endpoint-24",
  "clean-endpoint-25", "clean-endpoint-26", "search-toggle", "clean-endpoint-28", "clean-endpoint-29", "clean-endpoint-30",
];

pointerMoves.push([56.3, 56.9, 550, 825], [58.1, 58.75, 144, 394], [60, 60.5, 460, 250], [61.8, 62.4, 1170, 483.5], [62.65, 63.4, 720, 500]);
pointerPresses.push([57, 57.1], [57.2, 57.3], [58.1, 58.75], [60.6, 60.72], [62.5, 62.6], [62.65, 63.4]);

function arrangedState(time) {
  const r = Math.max(0, Math.min(duration, time)), s = transferState(r);
  const collapse = ease((r - 57.4) / 0.4), move = ease((r - 58.1) / 0.65);
  const mx = lerp(486, 80, move), my = lerp(761, 330, move);
  const a = lerp(1, 0.15, ease((r - 59) / 0.65)), b = 1 - 0.48 * ease((r - 60.95) / 0.65);
  const drag = ease((r - 62.65) / 0.75), cx = 970 - 450 * drag, cy = 170 + 16.5 * drag;

  s["color-node"].transform = \`translate(\${cx} \${cy})\`;
  s["color-result"].transform = \`translate(\${cx} \${cy})\`;
  s["mini-search"] = { opacity: collapse * a, transform: \`translate(\${mx} \${my})\` };
  s["opacity-value"] = {
    opacity: (r >= 59 && r < 59.85) || (r >= 60.95 && r < 61.65) ? 1 : 0,
    transform: r < 60 ? \`translate(\${mx + 1} \${my + 140})\` : "translate(397 460)",
  };
  s["opacity-text"] = { text: "Opacity " + Math.round((r < 60 ? a : b) * 100) + "%" };
  s["style-wire-arrow"].d = "M942 241L958 248L942 255Z";
  s["color-wire-arrow"] = { d: \`M\${cx - 20} \${cy + 30}L\${cx - 7} \${cy + 36}L\${cx - 20} \${cy + 42}Z\` };
  if (r >= 57.4) {
    s["search-node"].opacity = 1 - collapse;
    s["chosen-preview"].opacity = 1 - collapse;
    const sx = lerp(756, mx + 131, collapse), sy = lerp(746, my + 64, collapse);
    s["style-wire-path"].d = \`M\${sx} \${sy}C\${sx + 100} \${sy} \${cx - 100} \${cy + 78} \${cx - 6} \${cy + 78}\`;
    s["style-wire-arrow"].d = \`M\${cx - 28} \${cy + 71}L\${cx - 12} \${cy + 78}L\${cx - 28} \${cy + 85}Z\`;
  }
  if (r >= 60.95) s["art-result"].opacity = b;
  if (r >= 62.65) s["color-wire-path"].d = \`M570 155.5C640 155.5 \${cx - 70} \${cy + 36} \${cx - 12} \${cy + 36}\`;
  if (r >= 56.3) s.cursor.opacity = r < 64.9 ? ease((r - 56.3) / 0.15) : 1 - ease((r - 64.9) / 0.25);
  for (const id of cleanIds) { if (!s[id]) s[id] = {}; s[id].opacity = r >= 64.05 ? 0 : 1; }
  if (r >= 64.05) for (const id of ["art-wire", "color-wire", "style-wire", "search-wire"]) s[id].opacity = 0;
  return s;
}

const priorMoves = pointerMoves.map((a) => [...a]), priorPresses = pointerPresses.map((a) => [...a]);
for (const a of pointerMoves) if (a[0] >= 61.8) { a[0] += 1; a[1] += 1; }
for (const a of pointerPresses) if (a[0] >= 62.5) { a[0] += 1; a[1] += 1; }
pointerMoves.push([61.75, 62.45, 130, 612.5]);
pointerMoves.sort((a, b) => a[0] - b[0]);
pointerPresses.push([61.75, 62.45]);
pointerPresses.sort((a, b) => a[0] - b[0]);
const shiftedMoves = pointerMoves.map((a) => [...a]), shiftedPresses = pointerPresses.map((a) => [...a]);

function layoutState(time) {
  const r = Math.max(0, Math.min(duration, time)), mapped = r < 61.6 ? r : r < 62.6 ? 61.6 : r - 1;
  pointerMoves.splice(0, pointerMoves.length, ...priorMoves);
  pointerPresses.splice(0, pointerPresses.length, ...priorPresses);
  const s = arrangedState(mapped);
  pointerMoves.splice(0, pointerMoves.length, ...shiftedMoves);
  pointerPresses.splice(0, pointerPresses.length, ...shiftedPresses);
  if (r >= 61.6) {
    const q = ease((r - 61.75) / 0.7), x = lerp(350, 20, q), y = lerp(137.5, 500, q);
    s["art-result"].transform = \`translate(\${x} \${y}) scale(0.5)\`;
    s["wire-path"].d = \`M208 209C268 209 \${x - 60} \${y + 18} \${x} \${y + 18}\`;
    s["wire-arrow"].d = \`M\${x - 22} \${y + 11}L\${x - 6} \${y + 18}L\${x - 22} \${y + 25}Z\`;
    const drag = ease((mapped - 62.65) / 0.75), cx = 970 - 450 * drag, cy = 170 + 16.5 * drag;
    s["color-wire-path"].d = \`M\${x + 220} \${y + 18}C\${x + 290} \${y + 18} \${cx - 70} \${cy + 36} \${cx - 12} \${cy + 36}\`;
    const p = pointerAt(r), down = pointerPresses.some(([a, b]) => r >= a && r < b);
    s.cursor.transform = \`translate(\${p.x} \${p.y}) scale(\${down ? 0.9 : 1})\`;
    let pulse = null;
    for (const [a] of pointerPresses) if (r >= a && r < a + 0.32) pulse = a;
    const age = pulse === null ? 1 : (r - pulse) / 0.32, origin = pulse === null ? p : pointerAt(pulse);
    s["click-ripple"] = { cx: origin.x, cy: origin.y, r: 8 + 14 * age, opacity: pulse === null ? 0 : 0.72 * (1 - age) };
    if (r < 62.6) { s.cursor.opacity = 1; s["opacity-value"].opacity = 0; }
  }
  return s;
}

const gradeMoves = [
  [66.9, 67.1, 720, 500], [68.35, 68.8, 368 + (90 * 0.9) / 2.9, 364],
  [69, 69.65, 368 + (90 * 0.65) / 2.9, 364], [69.65, 70.3, 368 + (90 * 0.88) / 2.9, 364],
  [70.55, 71, 413, 408], [71.15, 71.8, 437.75, 408], [71.8, 72.45, 415.7, 408],
  [72.7, 73.15, 413, 452], [73.3, 73.95, 397.25, 452], [73.95, 74.6, 417.5, 452],
  [74.75, 75.15, 585, 500], [75.2, 76.25, 850, 500], [76.3, 77.3, 708, 500],
];
const gradePresses = [[67.15, 67.27], [69, 70.3], [71.15, 72.45], [73.3, 74.6], [75.2, 77.3]];
function gradePointer(r) {
  let x = 720, y = 500;
  for (const [a, b, tx, ty] of gradeMoves) {
    if (r < a) break;
    const q = ease((r - a) / (b - a));
    x = lerp(x, tx, q);
    y = lerp(y, ty, q);
    if (r < b) break;
  }
  return { x, y };
}
function gradedState(time) {
  const r = Math.max(0, Math.min(duration, time)), s = layoutState(Math.min(r, 66.9));
  const gamma = 1 - 0.25 * ease((r - 69) / 0.65) + 0.23 * ease((r - 69.65) / 0.65);
  const exposure = 55 * ease((r - 71.15) / 0.65) - 49 * ease((r - 71.8) / 0.65);
  const contrast = -35 * ease((r - 73.3) / 0.65) + 45 * ease((r - 73.95) / 0.65);
  s["grade-settings"] = { opacity: ease((r - 67.8) / 0.25) * (1 - ease((r - 74.75) / 0.25)) };
  s["violet-art"] = { filter: r >= 67.8 ? "url(#live-grade)" : "none" };
  for (const [name, value, y, pos] of [
    ["gamma", gamma, 154, 126 + (90 * (gamma - 0.1)) / 2.9],
    ["exposure", exposure, 198, 126 + (90 * (exposure + 100)) / 200],
    ["contrast", contrast, 242, 126 + (90 * (contrast + 100)) / 200],
  ]) {
    s["grade-knob-" + name] = { cx: pos };
    s["grade-track-" + name] = { d: \`M126 \${y}H\${pos}\` };
    s["grade-value-" + name] = { text: name === "gamma" ? value.toFixed(2) : Math.round(value).toString() };
  }
  for (const ch of ["r", "g", "b"]) {
    s["grade-gamma-" + ch] = { exponent: 1 / gamma };
    s["grade-linear-" + ch] = { slope: Math.pow(2, exposure / 100) * (1 + contrast / 100), intercept: -contrast / 200 };
  }

  const abOp = ease((r - 74.9) / 0.25) * (1 - ease((r - 77.45) / 0.25));
  const wipeX = r < 76.25 ? lerp(65, 330, ease((r - 75.2) / 1.05)) : lerp(330, 188, ease((r - 76.3) / 1.0));
  s["ab-compare"] = { opacity: abOp };
  s["ab-wipe-rect"] = { width: wipeX };
  s["ab-wipe-handle"] = { transform: \`translate(\${wipeX} 0)\` };

  if (r >= 66.9) {
    const p = gradePointer(r), down = gradePresses.some(([a, b]) => r >= a && r < b);
    s.cursor = { transform: \`translate(\${p.x} \${p.y}) scale(\${down ? 0.9 : 1})\`, opacity: r < 77.5 ? ease((r - 66.9) / 0.12) : 1 - ease((r - 77.5) / 0.22) };
    let pulse = null;
    for (const [a] of gradePresses) if (r >= a && r < a + 0.32) pulse = a;
    const age = pulse === null ? 1 : (r - pulse) / 0.32, origin = pulse === null ? p : gradePointer(pulse);
    s["click-ripple"] = { cx: origin.x, cy: origin.y, r: 8 + 14 * age, opacity: pulse === null ? 0 : 0.72 * (1 - age) };
  }
  return s;
}
`;
}
