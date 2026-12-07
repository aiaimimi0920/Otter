// SVG <defs>, studio daylight monitors, browser gallery, v0.3.4 capture/redaction/Live-Pin/A-B-Compare elements, and Loom node graph.

import { buildStudioGradientsAndFiltersSvg, buildSenderWallpaperSvg } from "./stage-wallpapers.mjs";

const HAND_PATCH_PATH =
  "M825.5183 544.4627L828.0918 545.101L831.5676 545.8792L833.2524 545.947L834.7935 545.3861" +
  "L836.4471 543.8478L837.5711 542.8427L838.176 542.7503L838.7673 543.0884L839.2562 543.847" +
  "L839.3453 544.7936L839.1918 545.6582L838.7204 546.4683L837.9006 547.4903L836.838 548.4304" +
  "L835.6217 549.2988L835.2595 549.4732L836.1824 550.3717L838.2879 551.4784L840.8034 552.3081" +
  "L843.2778 553.025L845.4994 553.7488L847.6594 554.5376L849.3889 555.3129L850.3835 556.0576" +
  "L850.6263 556.6077L850.4522 557.1819L849.868 557.5648L848.9214 557.6539L847.5338 557.3502" +
  "L846.1154 556.8448L844.1228 556.1654L842.1064 555.5371L840.131 555.0217L838.5179 554.8" +
  "L838.036 554.7626L839.3315 555.866L841.1328 556.9557L843.0264 558.182L844.9577 559.3946" +
  "L846.6633 560.6893L848.3143 561.8336L849.2407 562.8586L849.4152 563.689L849.1181 564.3931" +
  "L848.4724 564.8409L847.5223 564.8036L846.3158 564.1786L844.7332 563.2222L842.761 561.8968" +
  "L840.8674 560.6705L839.2062 559.615L837.7331 558.9593L836.472 558.6521L836.1098 558.8265" +
  "L837.2413 559.9471L838.5027 561.1906L839.7812 562.5982L841.1862 564.0024L842.1775 565.0888" +
  "L842.4238 565.7654L842.1506 566.4182L841.4467 566.5893L840.5683 566.3982L839.5942 565.944" +
  "L838.391 564.9772L837.2595 563.8566L836.0357 562.5993L834.7606 561.3182L833.7796 560.6111" +
  "L833.0483 560.707L833.0349 561.6058L833.3154 562.6104L833.3431 563.622L833.1486 564.842" +
  "L832.7491 565.9665L832.435 566.9747L831.8234 567.2825L831.01 567.1528L830.5792 566.6711" +
  "L830.3808 565.892L830.3908 564.8668L830.4281 563.9167L829.9425 562.8164L829.245 561.8358" +
  "L828.8041 561.443L827.8539 560.9375L826.4081 560.3569L825.3246 559.602L824.3742 558.6283" +
  "L823.6358 557.535L823.0578 556.298L822.5724 555.6659L820.8498 555.1436L818.9394 554.6896Z";

function gradeRowsSvg() {
  const rows = [
    ["Transfer Strength", "transfer-strength", 216, "100", 110],
    ["Gamma", "gamma", 153.93, "1", 154],
    ["Exposure", "exposure", 171, "0", 198],
    ["Contrast", "contrast", 171, "0", 242],
    ["Highlights", "highlights", 171, "0", 286],
    ["Shadows", "shadows", 171, "0", 330],
    ["Whites", "whites", 171, "0", 374],
    ["Blacks", "blacks", 171, "0", 418],
    ["Temperature", "temperature", 171, "0", 462],
    ["Tint", "tint", 171, "0", 506],
  ];
  return rows
    .map(([label, key, knobX, val, y], idx) => {
      const sep = idx < rows.length - 1 ? `<path d="M0 ${y + 22}H270" stroke="#2D3640" />` : "";
      return `
        <circle cx="15" cy="${y}" r="7" fill="#08b4ca" />
        <text x="30" y="${y + 4}" font-size="11" fill="#A6B2BC">${label}</text>
        <path d="M126 ${y}H216" stroke="#262E36" stroke-width="6" stroke-linecap="round" />
        <path id="grade-track-${key}" d="M126 ${y}H${knobX}" stroke="#d9ff38" stroke-width="6" stroke-linecap="round" />
        <circle id="grade-knob-${key}" cx="${knobX}" cy="${y}" r="5.5" fill="#d9ff38" />
        <rect x="223" y="${y - 15}" width="40" height="30" rx="2" fill="#1C242C" stroke="#343E48" />
        <text id="grade-value-${key}" x="243" y="${y + 4}" text-anchor="middle" font-size="12" fill="#E2E8EE">${val}</text>
        ${sep}`;
    })
    .join("");
}

function nodeRunStripSvg(title) {
  const buttons = [96, 140, 184, 228]
    .map((x) => `<rect x="${x}" y="6" width="38" height="34" rx="2" fill="#26311A" stroke="#7C9328" />`)
    .join("");
  return `
    <rect width="400" height="48" rx="2" fill="#11161C" stroke="#343E48" />
    <text x="12" y="28" fill="#DCE4EC" font-size="11" font-weight="600">${title}</text>
    ${buttons}
    <g stroke="#d9ff38" fill="none" stroke-width="1.6">
      <rect x="109" y="13" width="12" height="18" rx="1.5" />
      <path d="M102 17V27M128 17V27M111 35L115 38L119 35" />
      <rect x="148" y="13" width="13" height="15" rx="1" />
      <path d="M150 19L154 23L160 15M161 23L156 32H166L161 38" />
      <path d="M192 14H212M192 20H212M197 11L193 32M206 11L202 32M209 23L204 32H214L209 38" />
      <path d="M238 29H253L251 25V19Q245 11 240 19V25ZM243 32Q246 36 249 32M256 15H261M258 12L261 15L258 18" />
    </g>
    <rect x="272" y="6" width="116" height="34" rx="2" fill="#1C242C" stroke="#343E48" />
    <path d="M289 15V31L302 23Z" fill="#DCE4EC" />
    <text x="333" y="28" fill="#DCE4EC" font-size="15" font-weight="600">Run</text>
    <path d="M193 46H207L200 39Z" fill="#d9ff38" />`;
}

export function buildStageDefsAndWorkspaceSvg(uris) {
  const colorParamDots = Array.from({ length: 10 }, (_, idx) => {
    const y = 116 + idx * 44;
    return `<path d="M0 ${y}A10 10 0 0 0 0 ${y + 20}Z" fill="#08b4ca" stroke="#131C26" stroke-width="1" id="clean-endpoint-${10 + idx}" />`;
  }).join("");

  return `
  <defs>
    ${buildStudioGradientsAndFiltersSvg()}
    <filter id="wire-casing" x="-15%" y="-15%" width="130%" height="130%" color-interpolation-filters="sRGB">
      <feMorphology in="SourceAlpha" operator="dilate" radius="1.45" result="thick" />
      <feFlood flood-color="#131D27" result="dark" />
      <feComposite in="dark" in2="thick" operator="in" result="casing" />
      <feMerge><feMergeNode in="casing" /><feMergeNode in="SourceGraphic" /></feMerge>
    </filter>
    <clipPath id="input-half"><rect width="12" height="24" /></clipPath>
    <clipPath id="output-half"><rect x="12" width="12" height="24" /></clipPath>
    <image id="artwork" width="1122" height="1402" href="${uris.artwork}" />
    <clipPath id="crop"><rect width="800" height="1140" /></clipPath>
    <clipPath id="ab-wipe-clip"><rect id="ab-wipe-rect" x="0" y="0" width="200" height="627" /></clipPath>
    <mask id="hand-alpha-erase" maskUnits="userSpaceOnUse" x="0" y="0" width="400" height="627" style="mask-type:luminance">
      <rect width="400" height="627" fill="white" />
      <g transform="translate(-520 -186.5)">
        <g clip-path="url(#exposed-hand-region)">
          <path id="hand-erasure" d="M830 545" fill="none" stroke="black" stroke-width="20" stroke-linecap="round" stroke-linejoin="round" />
        </g>
      </g>
    </mask>
    <clipPath id="exposed-hand-region"><path d="M827 541L865 530V585H818V557L824 550Z" /></clipPath>
    <mask id="hand-fill-reveal" maskUnits="userSpaceOnUse" x="810" y="530" width="65" height="65" style="mask-type:luminance">
      <path id="hand-outline" d="M826 543" fill="none" stroke="white" stroke-width="8" stroke-linejoin="round" stroke-linecap="round" opacity="0" />
      <path id="hand-fill-stroke" d="M829 550" fill="none" stroke="white" stroke-width="8" stroke-linecap="round" stroke-linejoin="round" />
      <path id="hand-shadow" d="M825 546" fill="none" stroke="white" stroke-width="3" stroke-linecap="round" stroke-linejoin="round" opacity="0" />
    </mask>
    <g id="painted-hand-art" transform="translate(-520 -186.5)">
      <g clip-path="url(#hand-patch-boundary)" mask="url(#hand-fill-reveal)" filter="url(#hand-fine-ink)">
        <image id="hand-skin" href="${uris["hand-skin"]}" width="1254" height="1254" transform="matrix(0.0375877048 -0.0136808057 0.0136808057 0.0375877048 793.802319 536.851205)" opacity="0" />
      </g>
    </g>
    <clipPath id="hand-patch-boundary"><path d="${HAND_PATCH_PATH}" /><rect x="826" y="530" width="50" height="70" /></clipPath>
    <filter id="hand-fine-ink" x="-10%" y="-10%" width="120%" height="120%" color-interpolation-filters="sRGB">
      <feMorphology in="SourceAlpha" operator="dilate" radius=".6" result="edge" />
      <feFlood flood-color="#65364e" result="ink" />
      <feComposite in="ink" in2="edge" operator="in" result="border" />
      <feMerge><feMergeNode in="border" /><feMergeNode in="SourceGraphic" /></feMerge>
    </filter>
    <linearGradient id="paint-sv-white" x2="1" y2="0"><stop offset="0" stop-color="white" /><stop offset="1" stop-color="#ee4272" /></linearGradient>
    <linearGradient id="paint-sv-black" x2="0" y2="1"><stop offset="0" stop-color="#00000000" /><stop offset="1" stop-color="#14181d" /></linearGradient>
    <linearGradient id="paint-hue" x2="1" y2="0">
      <stop offset="0" stop-color="#ef4444" /><stop offset="0.2" stop-color="#d9ff38" />
      <stop offset="0.4" stop-color="#44df90" /><stop offset="0.6" stop-color="#428bff" />
      <stop offset="0.8" stop-color="#bc40ee" /><stop offset="1" stop-color="#ef4444" />
    </linearGradient>
    <linearGradient id="beautify-grad" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#DBEAFE" /><stop offset="0.5" stop-color="#E0E7FF" /><stop offset="1" stop-color="#CCFBF1" />
    </linearGradient>
    <g id="export-composite"><use href="#violet-art" /><use href="#painted-hand-art" /></g>
    <pattern id="export-checker" width="16" height="16" patternUnits="userSpaceOnUse">
      <rect width="16" height="16" fill="#fff" /><path d="M0 0H8V8H0ZM8 8H16V16H8Z" fill="#e9ecec" />
    </pattern>
    <clipPath id="chosen-clip"><rect width="400" height="133.333333" /></clipPath>
    <clipPath id="thumb-clip"><rect width="186" height="62" /></clipPath>
    <image id="star-sheet" width="1254" height="1254" href="${uris["star-sheet"]}" />
    <filter id="live-grade" x="-5%" y="-5%" width="110%" height="110%" color-interpolation-filters="sRGB">
      <feComponentTransfer>
        <feFuncR id="grade-gamma-r" type="gamma" amplitude="1" exponent="1" offset="0" />
        <feFuncG id="grade-gamma-g" type="gamma" amplitude="1" exponent="1" offset="0" />
        <feFuncB id="grade-gamma-b" type="gamma" amplitude="1" exponent="1" offset="0" />
        <feFuncA type="identity" />
      </feComponentTransfer>
      <feComponentTransfer>
        <feFuncR id="grade-linear-r" type="linear" slope="1" intercept="0" />
        <feFuncG id="grade-linear-g" type="linear" slope="1" intercept="0" />
        <feFuncB id="grade-linear-b" type="linear" slope="1" intercept="0" />
        <feFuncA type="identity" />
      </feComponentTransfer>
    </filter>
    <g id="otter-brand-mark" fill="none" stroke-linecap="round" stroke-linejoin="round">
      <path d="M18 38V18h20" stroke="#22C55E" stroke-width="7" />
      <path d="M70 38V18H50" stroke="#22C55E" stroke-width="7" />
      <path d="M18 50v20h20" stroke="#22C55E" stroke-width="7" />
      <path d="M70 50v20H50" stroke="#FFE600" stroke-width="7" />
    </g>
  </defs>

  <g id="projection-camera">
    <g id="computer-pair" opacity="0">
      <rect width="1440" height="1000" fill="url(#studio-room-grad)" />
      <rect width="1440" height="1000" fill="url(#studio-grid)" />
      <g filter="url(#dwm-shadow)" fill="#17222E">
        <rect x="38" y="244" width="604" height="438" rx="12" stroke="#334155" stroke-width="1.5" />
        <rect x="798" y="244" width="604" height="438" rx="12" stroke="#334155" stroke-width="1.5" />
        <path d="M292 682h96l13 65H279ZM1052 682h96l13 65h-122Z" fill="#64748B" />
        <rect x="246" y="741" width="188" height="10" rx="4" fill="#475569" />
        <rect x="1006" y="741" width="188" height="10" rx="4" fill="#475569" />
      </g>
      <rect x="52" y="266" width="576" height="400" fill="url(#sender-sky-grad)" />
      <rect x="812" y="266" width="576" height="400" fill="url(#receiver-pearl-grad)" />
      <g font-family="system-ui,sans-serif" text-anchor="middle" font-size="17" font-weight="700">
        <rect x="190" y="776" width="300" height="34" rx="4" fill="#FFFFFF" fill-opacity="0.88" stroke="#CBD5E1" />
        <text x="340" y="798" fill="#0F1D2E">This computer · Daylight Studio</text>
        <rect x="950" y="776" width="300" height="34" rx="4" fill="#FFFFFF" fill-opacity="0.88" stroke="#CBD5E1" />
        <text x="1100" y="798" fill="#0F1D2E">Studio desktop · Paired Otter</text>
      </g>
    </g>

    <g id="sender-workspace">
      ${buildSenderWallpaperSvg()}

      <g id="browser" filter="url(#dwm-shadow)">
        <rect x="60" y="20" width="637" height="881" rx="8" fill="#FFFFFF" stroke="#CBD5E1" stroke-width="1.4" />
        <path d="M68 20H689Q697 20 697 28V66H60V28Q60 20 68 20" fill="#EEF3F8" />
        <circle cx="82" cy="42" r="5" fill="#F87171" /><circle cx="100" cy="42" r="5" fill="#FBBF24" /><circle cx="118" cy="42" r="5" fill="#34D399" />
        <path d="M146 65V35Q146 29 152 29H356Q362 29 362 35V65" fill="#FFFFFF" />
        <rect x="161" y="40" width="12" height="12" rx="2.5" fill="#22C55E" />
        <text x="182" y="52" fill="#1E293B" font-family="system-ui,sans-serif" font-size="13.5" font-weight="600">Otter illustration · Studio Ref</text>
        <rect x="61" y="66" width="635" height="45" fill="#FFFFFF" />
        <rect x="168" y="74" width="484" height="29" rx="5" fill="#F1F5F9" stroke="#E2E8F0" />
        <text x="186" y="93" fill="#475569" font-family="system-ui,sans-serif" font-size="12.5">https://gallery.local/otter-character-sheet</text>
        <path d="M60 111H697" stroke="#E2E8F0" />
        <g transform="translate(70 120) scale(.55)"><use href="#artwork" /></g>
      </g>

      <g id="uia-snap" opacity="0">
        <rect x="70" y="120" width="617" height="771" fill="#22C55E" fill-opacity=".08" stroke="#16A34A" stroke-width="2.4" stroke-dasharray="8 4" />
        <rect x="70" y="92" width="246" height="26" rx="3" fill="#11161C" stroke="#22C55E" stroke-width="1.2" />
        <text x="82" y="109" fill="#d9ff38" font-family="monospace" font-size="11.5" font-weight="700">UI Element Snap · Wheel ↑/↓</text>
      </g>

      <g id="selection" opacity="0">
        <rect id="box" x="185.5" y="199.75" width="0" height="0" fill="#22C55E" fill-opacity="0.04" stroke="#131C26" stroke-width="4" />
        <rect id="box-inner" x="185.5" y="199.75" width="0" height="0" fill="none" stroke="#d9ff38" stroke-width="2" />
        <rect id="size-bg" x="185.5" y="170" width="116" height="24" rx="2" fill="#11161C" stroke="#d9ff38" stroke-opacity=".75" />
        <text id="size-label" x="194" y="186" fill="#d9ff38" font-family="monospace" font-weight="700" font-size="11.5">0 x 0</text>
      </g>

      <g id="pixel-loupe" opacity="0" transform="translate(210 220)" filter="url(#panel-shadow)" font-family="monospace">
        <rect width="144" height="66" rx="3" fill="#11161C" stroke="#3A4754" stroke-width="1.4" />
        <rect x="8" y="8" width="34" height="34" fill="#687C6C" stroke="#d9ff38" stroke-width="1.4" />
        <path d="M25 8V42M8 25H42" stroke="#ffffff" stroke-opacity=".6" stroke-width="1" />
        <text x="50" y="22" fill="#d9ff38" font-size="11.5" font-weight="700">#687C6C</text>
        <text x="50" y="38" fill="#DCE4EC" font-size="10">sRGB · 8-bit</text>
        <text x="8" y="57" fill="#9AA8B4" font-size="9.5">Tab: RGB · Z: Loupe</text>
      </g>

      <g id="pin" opacity="0" transform="translate(185.5 199.75) scale(.55)" filter="url(#dwm-shadow)">
        <g clip-path="url(#crop)">
          <use href="#artwork" x="-210" y="-145" />
          <g id="translation" opacity="0">
            <ellipse cx="170" cy="110" rx="122" ry="54" fill="#ffffff" />
            <text x="170" y="124" text-anchor="middle" fill="#2f1918" font-family="system-ui,sans-serif" font-size="39" font-weight="700">Good girl</text>
          </g>
          <g id="token-strip" transform="translate(26 1054)">
            <rect width="388" height="54" rx="6" fill="#FFFFFF" fill-opacity="0.92" stroke="#CBD5E1" stroke-width="2" />
            <text x="18" y="35" font-family="monospace" font-size="22" font-weight="700" fill="#334155">Key: sk-otter-4920</text>
            <rect id="solid-redact-mask" x="82" y="6" width="0" height="42" rx="3" fill="#11161C" />
            <text id="solid-redact-label" x="234" y="34" opacity="0" text-anchor="middle" font-family="monospace" font-size="18" font-weight="700" fill="#d9ff38">■ SOLID REDACTED</text>
          </g>
        </g>
        <rect width="800" height="1140" fill="none" stroke="#1E293B" stroke-width="5.5" />
        <rect width="800" height="1140" fill="none" stroke="#ffffff" stroke-width="3.2" />
        <svg x="-21.8182" y="43.6364" width="43.6364" height="43.6364" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" stroke="#131C26" stroke-width="1.2" clip-path="url(#input-half)" id="clean-endpoint-0" /></svg>
        <svg x="778.1818" y="43.6364" width="43.6364" height="43.6364" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" stroke="#131C26" stroke-width="1.2" clip-path="url(#output-half)" id="clean-endpoint-1" /></svg>
        <svg x="387.2727" y="1140" width="25.4545" height="14.5455" viewBox="0 0 14 8"><path d="M0 0h14L7 8Z" fill="#131C26" id="clean-endpoint-2" /></svg>
      </g>

      <g id="pixel-ruler" opacity="0" transform="translate(805 170)" font-family="monospace">
        <path d="M0 -12H440M0 -18V-6M440 -18V-6" stroke="#131C26" stroke-width="3.6" />
        <path d="M0 -12H440M0 -18V-6M440 -18V-6" stroke="#d9ff38" stroke-width="1.8" />
        <rect x="124" y="-39" width="192" height="24" rx="3" fill="#11161C" stroke="#d9ff38" stroke-width="1.2" />
        <text x="220" y="-23" text-anchor="middle" fill="#d9ff38" font-size="11.5" font-weight="700">800 × 1140 px · Alt+R</text>
      </g>

      <g id="live-pin-card" opacity="0" transform="translate(36 734)" filter="url(#dwm-shadow)" font-family="system-ui,sans-serif">
        <rect width="268" height="176" rx="4" fill="#11161C" stroke="#22C55E" stroke-width="1.6" />
        <rect x="1" y="1" width="266" height="28" rx="3" fill="#182430" />
        <circle cx="15" cy="15" r="4.5" fill="#22C55E" />
        <text x="26" y="19" font-size="11" font-weight="700" fill="#EDF4FF">LIVE PIN · 60 fps</text>
        <rect x="172" y="5" width="88" height="20" rx="2" fill="#263318" stroke="#829D20" />
        <text x="216" y="18" text-anchor="middle" font-size="9.5" font-weight="700" fill="#d9ff38">✎ Alt+B Board</text>
        <rect x="12" y="38" width="244" height="102" rx="3" fill="#17212B" stroke="#2A3744" />
        <text x="22" y="57" font-size="10.5" fill="#9FB0C2">Palette &amp; Shader Monitor (WGC)</text>
        <rect x="22" y="68" width="140" height="8" rx="2" fill="#38BDF8" id="live-bar-0" />
        <rect x="22" y="83" width="186" height="8" rx="2" fill="#A78BFA" id="live-bar-1" />
        <rect x="22" y="98" width="112" height="8" rx="2" fill="#34D399" id="live-bar-2" />
        <ellipse cx="204" cy="88" rx="32" ry="20" fill="none" stroke="#d9ff38" stroke-width="2.2" stroke-dasharray="4 3" />
        <text x="14" y="160" font-size="10" fill="#86EFAC">✓ Stays live when source window minimizes</text>
      </g>

      <text id="pinlabel" x="805" y="122" opacity="0" fill="#0F1D2E" font-family="system-ui,sans-serif" font-size="20" font-weight="700">Pinned desktop capture</text>

      <g id="art-wire" opacity="0" filter="url(#wire-casing)">
        <path id="wire-path" d="M670 206H810" fill="none" stroke="#d9ff38" stroke-width="2.8" />
        <path id="wire-arrow" d="M788 199L804 206L788 213Z" fill="#d9ff38" />
      </g>

      <g id="art-result" opacity="0" transform="translate(810 170)" filter="url(#dwm-shadow)">
        <rect width="440" height="627" fill="url(#pin-card-glass)" />
        <image id="cutout" x="20" y="75" width="440" height="550" preserveAspectRatio="xMidYMid meet" href="${uris.cutout}" />
        <rect width="440" height="627" fill="none" stroke="#1E293B" stroke-width="3.2" />
        <rect x="1.5" y="1.5" width="437" height="624" fill="none" stroke="#FFFFFF" stroke-width="1.8" />
        <svg x="-12" y="24" width="24" height="24" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" stroke="#131C26" clip-path="url(#input-half)" id="clean-endpoint-3" /></svg>
        <svg x="428" y="24" width="24" height="24" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" stroke="#131C26" clip-path="url(#output-half)" id="clean-endpoint-4" /></svg>
        <svg x="213" y="627" width="14" height="8" viewBox="0 0 14 8"><path d="M0 0h14L7 8Z" fill="#131C26" id="clean-endpoint-5" /></svg>
      </g>

      <g id="mini-pin" opacity="0" transform="translate(386 420)" filter="url(#dwm-shadow)">
        <clipPath id="mini-clip"><rect width="128" height="128" /></clipPath>
        <g clip-path="url(#mini-clip)"><use href="#artwork" transform="scale(.3878787879) translate(-475 -350)" /></g>
        <rect width="128" height="128" fill="none" stroke="#1E293B" stroke-width="2.5" />
        <rect x="1.2" y="1.2" width="125.6" height="125.6" fill="none" stroke="#FFFFFF" stroke-width="1.5" />
        <svg x="-6" y="58" width="12" height="12" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" clip-path="url(#input-half)" id="clean-endpoint-6" /></svg>
        <svg x="122" y="58" width="12" height="12" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" clip-path="url(#output-half)" id="clean-endpoint-7" /></svg>
      </g>

      <g id="color-wire" opacity="0" filter="url(#wire-casing)">
        <path id="color-wire-path" fill="none" d="M940 206H958" stroke="#d9ff38" stroke-width="2.8" />
        <path id="color-wire-arrow" d="M950 200L963 206L950 212Z" fill="#d9ff38" />
      </g>

      <g id="color-node" opacity="0" transform="translate(970 170)" filter="url(#dwm-shadow)">
        <rect width="400" height="627" fill="url(#pin-card-glass)" stroke="#1E293B" stroke-width="3" />
        <rect x="1.5" y="1.5" width="397" height="624" fill="none" stroke="#FFFFFF" stroke-width="1.8" />
        <svg x="-12" y="24" width="24" height="24" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" stroke="#131C26" clip-path="url(#input-half)" id="clean-endpoint-8" /></svg>
        <svg x="-12" y="66" width="24" height="24" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" stroke="#131C26" clip-path="url(#input-half)" id="clean-endpoint-9" /></svg>
        ${colorParamDots}
        <svg x="388" y="24" width="24" height="24" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" stroke="#131C26" clip-path="url(#output-half)" id="clean-endpoint-20" /></svg>
        <path d="M193 627h14l-7 8Z" fill="#131C26" id="clean-endpoint-21" />
      </g>

      <g id="square-selection" opacity="0">
        <rect id="square-box" x="80" y="720" width="0" height="0" fill="#22C55E" fill-opacity="0.06" stroke="#131C26" stroke-width="3" />
        <rect id="square-size-bg" x="80" y="692" width="104" height="22" rx="2" fill="#11161C" stroke="#d9ff38" />
        <text id="square-size" x="88" y="707" fill="#d9ff38" font-family="monospace" font-size="11" font-weight="700">0 x 0</text>
      </g>

      <g id="blank-pin" opacity="0" transform="translate(80 720)" filter="url(#dwm-shadow)">
        <rect width="180" height="180" fill="url(#pin-card-glass)" stroke="#1E293B" stroke-width="2.5" />
        <svg x="-12" y="24" width="24" height="24" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" clip-path="url(#input-half)" id="clean-endpoint-22" /></svg>
        <svg x="168" y="24" width="24" height="24" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" clip-path="url(#output-half)" id="clean-endpoint-23" /></svg>
        <path d="M83 180h14l-7 8Z" fill="#131C26" id="clean-endpoint-24" />
      </g>

      <g id="search-node" opacity="0" transform="translate(350 710)" filter="url(#dwm-shadow)">
        <rect width="400" height="230" fill="url(#pin-card-glass)" stroke="#1E293B" stroke-width="2.6" />
        <svg x="-12" y="24" width="24" height="24" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" clip-path="url(#input-half)" id="clean-endpoint-25" /></svg>
        <svg x="388" y="24" width="24" height="24" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" clip-path="url(#output-half)" id="clean-endpoint-26" /></svg>
        <path id="search-toggle" d="M193 230h14l-7 8Z" fill="#131C26" />
      </g>

      <g id="search-wire" opacity="0" filter="url(#wire-casing)">
        <path d="M260 756C300 756 310 746 350 746" fill="none" stroke="#d9ff38" stroke-width="2.8" />
        <path d="M328 739L344 746L328 753Z" fill="#d9ff38" />
      </g>

      <g id="chosen-preview" opacity="0" transform="translate(350 758.333333)">
        <g clip-path="url(#chosen-clip)"><use href="#star-sheet" transform="scale(.3189792663) translate(0 -418)" /></g>
      </g>

      <g id="search-settings" opacity="0" filter="url(#panel-shadow)" font-family="system-ui,sans-serif">
        <g transform="translate(30 734)">
          <rect width="320" height="88" rx="3" fill="#11161C" stroke="#343E48" />
          <path d="M10 44H310" stroke="#262E36" />
          <rect x="10" y="11" width="20" height="20" rx="2" fill="#CCD5DC" />
          <text x="42" y="26" fill="#A6B2BC" font-size="13" font-weight="600">Search Query</text>
          <rect id="query-field" x="157" y="6" width="151" height="32" rx="2" fill="#1C242C" stroke="#829d20" />
          <text id="query-text" x="166" y="27" fill="#EDF4FF" font-size="14" />
          <path id="query-caret" opacity="0" d="M166 12V30" stroke="#EDF4FF" />
          <circle cx="20" cy="66" r="10" fill="#08b4ca" />
          <text x="42" y="71" fill="#A6B2BC" font-size="13" font-weight="600">Result Count</text>
          <path d="M157 66H246" stroke="#262E36" stroke-width="6" stroke-linecap="round" />
          <path d="M157 66H191" stroke="#d9ff38" stroke-width="6" stroke-linecap="round" />
          <circle cx="191" cy="66" r="5.5" fill="#d9ff38" />
          <rect x="262" y="51" width="46" height="30" rx="2" fill="#1C242C" stroke="#343E48" />
          <text x="285" y="71" text-anchor="middle" fill="#DCE4EC" font-size="14">3</text>
        </g>
        <g id="search-output" transform="translate(750 734)">
          <rect id="output-backplate" width="210" height="180" rx="3" fill="#11161C" stroke="#343E48" />
          <path d="M10 44H200" stroke="#262E36" />
          <text x="99" y="27" text-anchor="middle" fill="#EDF4FF" font-size="14" font-weight="600">Search Results</text>
          <svg x="181" y="8" width="24" height="24" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" id="clean-endpoint-28" /></svg>
          <rect id="results-bg" x="1" y="48" width="204" height="132" fill="none" />
          <text x="13" y="72" fill="#9AA8B4" font-size="13">Candidates</text>
          <g id="star-results" opacity="0">
            <g transform="translate(12 85)">
              <rect x="-3" y="-3" width="192" height="88" rx="2" fill="#182028" stroke="#343E48" />
              <g clip-path="url(#thumb-clip)"><use href="#star-sheet" transform="scale(.1483253589) translate(0 0)" /></g>
              <text y="79" fill="#DCE4EC" font-size="12">#1 · Milky Way</text>
            </g>
            <g transform="translate(12 183)">
              <rect id="candidate-two" x="-3" y="-3" width="192" height="88" rx="2" fill="#182028" stroke="#343E48" />
              <g clip-path="url(#thumb-clip)"><use href="#star-sheet" transform="scale(.1483253589) translate(0 -418)" /></g>
              <text y="79" fill="#DCE4EC" font-size="12">#2 · Violet night</text>
            </g>
            <g transform="translate(12 281)">
              <rect x="-3" y="-3" width="192" height="88" rx="2" fill="#182028" stroke="#343E48" />
              <g clip-path="url(#thumb-clip)"><use href="#star-sheet" transform="scale(.1483253589) translate(0 -836)" /></g>
              <text y="79" fill="#DCE4EC" font-size="12">#3 · Aurora sky</text>
            </g>
          </g>
          <text id="search-loading" opacity="0" x="13" y="100" font-size="13" fill="#9AA8B4">Searching…</text>
        </g>
        <g transform="translate(350 906)">${nodeRunStripSvg("Image Search")}</g>
      </g>

      <g id="color-result" opacity="0" transform="translate(970 170)">
        <image id="violet-art" x="0" y="65" width="400" height="550" preserveAspectRatio="xMidYMid meet" href="${uris["violet-art"]}" mask="url(#hand-alpha-erase)" />
        <use href="#painted-hand-art" />
        <g id="ab-compare" opacity="0" font-family="system-ui,sans-serif">
          <g clip-path="url(#ab-wipe-clip)">
            <rect width="400" height="627" fill="url(#pin-card-glass)" />
            <image x="0" y="65" width="400" height="550" preserveAspectRatio="xMidYMid meet" href="${uris.cutout}" />
          </g>
          <g id="ab-wipe-handle" transform="translate(200 0)">
            <path d="M0 0V627" stroke="#131C26" stroke-width="4.2" />
            <path d="M0 0V627" stroke="#d9ff38" stroke-width="2.2" />
            <circle cy="314" r="16" fill="#11161C" stroke="#d9ff38" stroke-width="2" />
            <text y="319" text-anchor="middle" font-size="11" font-weight="800" fill="#d9ff38">◀▶</text>
          </g>
          <rect x="8" y="8" width="384" height="32" rx="3" fill="#11161C" fill-opacity="0.94" stroke="#343E48" />
          <text x="18" y="29" font-size="11.5" font-weight="700" fill="#EDF4FF">A/B Pixel Compare</text>
          <rect x="148" y="13" width="52" height="22" rx="2" fill="#2D3918" stroke="#829D20" />
          <text x="174" y="28" text-anchor="middle" font-size="10.5" font-weight="700" fill="#d9ff38">Wipe</text>
          <text x="224" y="28" font-size="10.5" fill="#9AA8B4">Blink · Heat · [A] Align</text>
          <rect x="12" y="588" width="76" height="24" rx="2" fill="#11161C" fill-opacity="0.88" />
          <text x="50" y="604" text-anchor="middle" font-size="10.5" font-weight="700" fill="#FDE68A">A · Source</text>
          <rect x="304" y="588" width="84" height="24" rx="2" fill="#11161C" fill-opacity="0.88" />
          <text x="346" y="604" text-anchor="middle" font-size="10.5" font-weight="700" fill="#C4B5FD">B · Graded</text>
        </g>
      </g>
      <text id="color-processing" x="1170" y="483" text-anchor="middle" opacity="0" fill="#0F1D2E" font-family="system-ui,sans-serif" font-size="16" font-weight="700">Processing…</text>

      <g id="style-wire" opacity="0" filter="url(#wire-casing)">
        <path id="style-wire-path" d="M756 746H756" fill="none" stroke="#d9ff38" stroke-width="2.8" />
        <path id="style-wire-arrow" opacity="0" d="M942 241L958 248L942 255Z" fill="#d9ff38" />
      </g>

      <g id="mini-search" opacity="0" filter="url(#dwm-shadow)">
        <clipPath id="mini-search-clip"><rect width="128" height="128" /></clipPath>
        <g clip-path="url(#mini-search-clip)"><use href="#star-sheet" transform="scale(.3062200957) translate(-418 -418)" /></g>
        <rect width="128" height="128" fill="none" stroke="#1E293B" stroke-width="2.5" />
        <svg x="-6" y="58" width="12" height="12" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" clip-path="url(#input-half)" id="clean-endpoint-29" /></svg>
        <svg x="122" y="58" width="12" height="12" viewBox="0 0 24 24"><path d="m12 1 11 8-4 13H5L1 9Z" fill="#8B5CF6" clip-path="url(#output-half)" id="clean-endpoint-30" /></svg>
      </g>

      <g id="art-panel" opacity="0" transform="translate(560 340)" filter="url(#panel-shadow)" font-family="system-ui,sans-serif">
        <rect width="320" height="236" rx="3" fill="#11161C" stroke="#343E48" stroke-width="1.4" />
        <rect x="8" y="8" width="268" height="34" rx="2" fill="#182028" stroke="#2D3640" />
        <circle cx="24" cy="24" r="5" fill="none" stroke="#BCC7D0" stroke-width="1.4" /><path d="M28 28L32 32" stroke="#BCC7D0" stroke-width="1.4" />
        <text x="41" y="30" fill="#8C9AA6" font-size="14">Search Loom Art…</text>
        <rect x="281" y="8" width="31" height="34" rx="2" fill="#1C242C" /><path d="M291 19L302 30M302 19L291 30" stroke="#DCE4EC" stroke-width="1.6" />
        <rect id="art-row-0" x="8" y="48" width="294" height="38" rx="2" fill="#1C242C" />
        <text x="18" y="73" fill="#EDF4FF" font-size="15" font-weight="500">◈  Color Transfer</text>
        <rect id="art-row-1" x="8" y="90" width="294" height="38" rx="2" fill="#1C242C" />
        <text x="18" y="115" fill="#EDF4FF" font-size="15" font-weight="500">◈  Image Search</text>
        <rect id="remove-row" x="8" y="132" width="294" height="38" rx="2" fill="#1C242C" />
        <text x="18" y="157" fill="#EDF4FF" font-size="15" font-weight="500">◈  Remove Background</text>
        <rect id="art-row-3" x="8" y="174" width="294" height="38" rx="2" fill="#1C242C" />
        <text x="18" y="199" fill="#EDF4FF" font-size="15" font-weight="500">◈  A/B Pixel Compare</text>
        <rect x="307" y="48" width="5" height="176" rx="2" fill="#182028" />
      </g>

      <circle id="click-ripple" cx="0" cy="0" r="0" fill="none" stroke="#16A34A" stroke-width="2.4" opacity="0" />

      <g id="grade-settings" opacity="0" filter="url(#panel-shadow)" font-family="system-ui,sans-serif">
        <g transform="translate(242 210)">
          <rect width="270" height="528" rx="3" fill="#11161C" stroke="#343E48" />
          <path d="m12 1 11 8-4 13H5L1 9Z" transform="translate(8 13) scale(.7)" fill="#8B5CF6" />
          <text x="32" y="27" font-size="13" font-weight="600" fill="#EDF4FF">Input Image</text>
          <path d="M0 44H270" stroke="#2D3640" />
          <path d="m12 1 11 8-4 13H5L1 9Z" transform="translate(8 57) scale(.7)" fill="#8B5CF6" />
          <text x="32" y="71" font-size="13" font-weight="600" fill="#EDF4FF">Reference Image</text>
          <path d="M0 88H270" stroke="#2D3640" />
          ${gradeRowsSvg()}
        </g>
        <g transform="translate(928 210)">
          <rect width="270" height="44" rx="3" fill="#11161C" stroke="#343E48" />
          <text x="18" y="28" font-size="14" font-weight="600" fill="#EDF4FF">Color Transfer Result</text>
          <path d="m12 1 11 8-4 13H5L1 9Z" transform="translate(242 13) scale(.7)" fill="#8B5CF6" />
        </g>
        <g transform="translate(520 822)">${nodeRunStripSvg("Color Transfer")}</g>
      </g>`;
}
