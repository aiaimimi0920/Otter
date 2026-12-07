// Native right-angle dark edit strips, Detail Magnifier & Live Repair Loupes, 60fps Recording HUD, AI Handoff toast, and studio cards.

import { buildReceiverWallpaperSvg, buildIntroAndOutroCardsSvg } from "./stage-wallpapers.mjs";

function editStripButtonsSvg(prefix, activeFirst = false) {
  const icons = [
    `<path d="M3 6h4m5 0h9M3 12h10m5 0h3M3 18h4m5 0h9" /><circle cx="9.5" cy="6" r="2.2" /><circle cx="15.5" cy="12" r="2.2" /><circle cx="9.5" cy="18" r="2.2" />`,
    `<path d="M5 3v17l5-6h9L5 3Z" />`,
    `<path d="m8 5-5 5 5 5" /><path d="M3 10h10a5 5 0 0 1 0 10" />`,
    `<path d="m16 5 5 5-5 5" /><path d="M21 10H11a5 5 0 0 0 0 10" />`,
    `<path d="M12 3v8m-4-4 4 4 4-4" /><path d="m3 12 9 4 9-4M3 17l9 4 9-4" />`,
    `<path d="M8 3H3v5m13-5h5v5M3 16v5h5m13-5v5h-5M8 8h8m-4 0v9" />`,
    `<path d="M3 5h11M8 3v2m3 0c-1 6-4 9-8 11m2-8c1 3 4 6 7 7m1 6 4-11 4 11m-6.5-4h5" />`,
    `<rect x="5" y="6" width="14" height="12" rx="1" />`,
    `<path d="M5 18 19 6M13 6h6v6" />`,
    `<path d="m18.5 3.5 2 2L6 20l-3 1 1-3L18.5 3.5Z" />`,
    `<path d="M5 8V5h14v3M12 5v14M9 19h6" />`,
    `<rect x="4" y="4" width="7" height="7" /><rect x="13" y="4" width="7" height="7" opacity=".4" /><rect x="4" y="13" width="7" height="7" opacity=".4" /><rect x="13" y="13" width="7" height="7" />`,
    `<path d="m14 3 7 7-10 10H7l-5-5L14 3Z" /><path d="M11 20h10" />`,
    `<path d="M6 2v16h16M2 6h16v16" />`,
  ];
  return icons
    .map((body, idx) => {
      const x = 10 + idx * 43;
      const on = activeFirst && idx === 1;
      const dim = idx >= 2 && idx <= 4 ? ' opacity="0.45"' : "";
      return `
        <rect id="${prefix}edit-button-${idx}" x="${x}" y="9" width="36" height="36" rx="2" fill="${on ? "#2D3918" : "#1C242C"}" stroke="${on ? "#d9ff38" : "none"}" />
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"${dim} x="${x + 3}" y="12" width="30" height="30" color="${on ? "#d9ff38" : "#C6D0D8"}" id="${prefix}edit-icon-${idx}">${body}</svg>`;
    })
    .join("");
}

function swatchesSvg() {
  const colors = ["#ef4444", "#f4a177", "#ffe6f1", "#743c59", "#aab98a", "#5b817b", "#8998c1", "#d9ff38"];
  return [205, 226, 247]
    .map((y) => colors.map((c, i) => `<rect x="${8 + i * 29}" y="${y}" width="24" height="17" rx="1.5" fill="${c}" />`).join(""))
    .join("");
}

function streamPacketsSvg() {
  return ["out", "in"]
    .map((dir) =>
      [0, 1, 2]
        .map(
          (i) => `
          <g id="packet-${dir}-${i}">
            <rect x="-14" y="-9" width="28" height="18" rx="3" fill="${dir === "out" ? "#d9ff38" : "#38BDF8"}" stroke="#131C26" stroke-width="1.5" />
            <path d="M-11-7 0 2 11-7" fill="none" stroke="#131C26" stroke-width="1.4" />
          </g>`,
        )
        .join(""),
    )
    .join("");
}

export function buildOverlaysAndReceiverSvg() {
  return `
      <g id="edit-properties" opacity="0" transform="translate(320 186.5)" filter="url(#panel-shadow)" font-family="system-ui,sans-serif">
        <rect width="190" height="536" rx="3" fill="#11161C" stroke="#343E48" />
        <rect x="6" y="6" width="42" height="40" rx="2" fill="#1C242C" /><rect x="51" y="6" width="42" height="40" rx="2" fill="#1C242C" />
        <rect x="96" y="6" width="42" height="40" rx="2" fill="#1C242C" /><rect x="141" y="6" width="42" height="40" rx="2" fill="#1C242C" />
        <text x="27" y="31" text-anchor="middle" fill="#DCE4EC" font-size="14">⇄</text><text x="72" y="31" text-anchor="middle" fill="#DCE4EC" font-size="14">⇅</text>
        <text x="117" y="31" text-anchor="middle" fill="#DCE4EC" font-size="14">□</text><text x="162" y="31" text-anchor="middle" fill="#DCE4EC" font-size="13">⤢</text>
        <rect x="6" y="50" width="178" height="40" rx="2" fill="#182028" /><text x="16" y="75" font-size="12" fill="#8C9AA6">W</text><text x="172" y="75" text-anchor="end" font-size="14" fill="#DCE4EC">400</text>
        <rect x="6" y="94" width="178" height="40" rx="2" fill="#182028" /><text x="16" y="119" font-size="12" fill="#8C9AA6">H</text><text x="172" y="119" text-anchor="end" font-size="14" fill="#DCE4EC">627</text>
        <rect x="6" y="138" width="178" height="40" rx="2" fill="#182028" /><text x="16" y="163" font-size="12" fill="#8C9AA6">Opacity · ≥5%</text><text x="172" y="163" text-anchor="end" font-size="14" fill="#DCE4EC">100%</text>
        <rect x="6" y="182" width="178" height="40" rx="2" fill="#182028" /><text x="16" y="207" font-size="12" fill="#8C9AA6">Lock (L)</text><text x="172" y="207" text-anchor="end" font-size="13" fill="#9AA8B4">Unlocked</text>
        <rect x="6" y="236" width="86" height="40" rx="2" fill="#182028" /><text x="49" y="261" text-anchor="middle" font-size="11" fill="#8C9AA6">Original</text>
        <rect x="98" y="236" width="86" height="40" rx="2" fill="#182028" /><text x="141" y="261" text-anchor="middle" font-size="11" fill="#8C9AA6">Translated</text>
        <circle cx="16" cy="307" r="5" fill="#22C55E" /><text x="28" y="312" font-size="12" font-weight="600" fill="#DCE4EC">Loom</text>
        <rect x="108" y="290" width="76" height="33" rx="2" fill="#1C242C" stroke="#343E48" /><text x="146" y="311" text-anchor="middle" font-size="11" fill="#DCE4EC">Connected</text>
        <rect x="6" y="337" width="86" height="42" rx="2" fill="#2D3918" stroke="#829d20" /><text x="49" y="363" text-anchor="middle" font-size="12" font-weight="600" fill="#d9ff38">Project ↑</text>
        <rect x="98" y="337" width="86" height="42" rx="2" fill="#1C242C" /><text x="141" y="363" text-anchor="middle" font-size="12" fill="#C6D0D8">Receive ↓</text>
        <rect x="6" y="386" width="24" height="36" rx="2" fill="#1C242C" /><text x="18" y="409" text-anchor="middle" font-size="12" fill="#C6D0D8">⇄</text>
        <rect x="34" y="386" width="72" height="36" rx="2" fill="#2D3918" stroke="#829d20" id="source-flow-34" />
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" x="58" y="392" width="24" height="24" color="#d9ff38" id="source-flow-icon-56"><path d="M3 12h18m-5-5 5 5-5 5" /></svg>
        <rect x="110" y="386" width="74" height="36" rx="2" fill="#1C242C" id="source-flow-110" />
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" x="135" y="392" width="24" height="24" color="#DCE4EC" id="source-flow-icon-133.5"><path d="M3 7h18m-4-4 4 4-4 4M21 17H3m4-4-4 4 4 4" /></svg>
        <rect x="6" y="430" width="24" height="39" rx="2" fill="#1C242C" /><rect x="34" y="430" width="72" height="39" rx="2" fill="#1C242C" /><rect x="110" y="430" width="74" height="39" rx="2" fill="#1C242C" />
        <text x="70" y="454" text-anchor="middle" font-size="11" fill="#C6D0D8">QR Code</text><text x="147" y="454" text-anchor="middle" font-size="11" fill="#C6D0D8">Share Link</text>
        <rect x="6" y="480" width="178" height="44" rx="2" fill="#182028" stroke="#2D3640" />
        <rect x="34" y="484" width="48" height="36" rx="2" fill="#1C242C" /><text x="58" y="507" text-anchor="middle" font-size="12" fill="#d9ff38">🖥 1</text>
        <rect x="85" y="484" width="48" height="36" rx="2" fill="#1C242C" /><text x="109" y="507" text-anchor="middle" font-size="12" fill="#9AA8B4">品 0</text>
        <rect x="136" y="484" width="44" height="36" rx="2" fill="#1C242C" /><text x="158" y="507" text-anchor="middle" font-size="12" fill="#9AA8B4">👤 0</text>
      </g>

      <g id="edit-toolbar" opacity="0" transform="translate(506 124)" filter="url(#panel-shadow)">
        <rect width="622" height="54" rx="3" fill="#11161C" stroke="#343E48" stroke-width="1.4" />
        ${editStripButtonsSvg("", true)}
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" x="400" y="12" width="30" height="30" color="#d9ff38" id="paint-brush-icon" opacity="0">
          <path d="m11 11 8-8a1.4 1.4 0 0 1 2 2l-8 8" /><path d="M10 11c-4 0-4 4-5 6-1 2-2 3-3 4 6 1 12-2 12-6 0-2-2-4-4-4Z" fill="currentColor" />
        </svg>
      </g>

      <g id="repair-loupe" opacity="0" transform="translate(948 396)" filter="url(#panel-shadow)" font-family="system-ui,sans-serif">
        <rect width="204" height="226" rx="4" fill="#11161C" stroke="#d9ff38" stroke-width="1.6" />
        <rect x="1" y="1" width="202" height="28" rx="3" fill="#1A2430" />
        <text x="12" y="19" font-size="11.5" font-weight="700" fill="#d9ff38">3.0× Pixel Repair Loupe</text>
        <clipPath id="repair-zoom-clip"><rect x="10" y="36" width="184" height="162" rx="3" /></clipPath>
        <rect x="10" y="36" width="184" height="162" rx="3" fill="#F1F5F9" />
        <g clip-path="url(#repair-zoom-clip)">
          <use href="#export-composite" transform="translate(-846 -987) scale(3.0)" />
        </g>
        <rect x="10" y="36" width="184" height="162" rx="3" fill="none" stroke="#343E48" stroke-width="1.4" />
        <text x="102" y="215" text-anchor="middle" font-size="10.5" fill="#9FB0C2">Eraser (W) → Pencil (B) → Brush (J)</text>
      </g>

      <g id="cursor" transform="translate(110 140)">
        <path id="arrow" d="M0 0L0 26L7 19L13 32L19 29L13 17L24 17Z" fill="white" stroke="#0F1D2E" stroke-width="2" stroke-linejoin="round" />
        <g id="crosshair" opacity="0">
          <path d="M-11 0H11M0-11V11" stroke="white" stroke-width="3.2" />
          <path d="M-11 0H11M0-11V11" stroke="#11161C" stroke-width="1.4" />
        </g>
      </g>

      <g id="opacity-value" opacity="0" filter="url(#panel-shadow)">
        <rect width="136" height="30" rx="2" fill="#11161C" stroke="#d9ff38" stroke-width="1.2" />
        <text id="opacity-text" x="68" y="20" text-anchor="middle" font-family="monospace" font-size="13" font-weight="700" fill="#d9ff38">Opacity 100%</text>
      </g>

      <g id="device-dialog" opacity="0" transform="translate(480 290) scale(1.5)" filter="url(#panel-shadow)" font-family="system-ui,sans-serif" font-size="11" fill="#E2E8EE">
        <rect width="320" height="220" rx="2" fill="#11161C" stroke="#343E48" />
        <rect x="8" y="8" width="99" height="28" rx="2" fill="#2D3918" stroke="#829d20" />
        <rect x="110" y="8" width="99" height="28" rx="2" fill="#1C242C" />
        <rect x="212" y="8" width="100" height="28" rx="2" fill="#1C242C" />
        <text x="58" y="26" text-anchor="middle" fill="#d9ff38" font-weight="600">Devices</text>
        <text x="160" y="26" text-anchor="middle">Device groups</text>
        <text x="262" y="26" text-anchor="middle">Users</text>
        <rect id="target-device-row" x="8" y="46" width="304" height="50" rx="2" fill="#182028" stroke="#2D3640" />
        <text x="16" y="65" font-weight="600">Studio desktop</text>
        <text x="16" y="82" font-size="9" fill="#8C9AA6">studio-desktop · LAN paired</text>
        <text id="target-status" x="248" y="73" text-anchor="end" font-size="9.5" fill="#22C55E">Connected</text>
        <rect x="260" y="60" width="14" height="14" rx="1.5" fill="#1C242C" stroke="#7C8A94" />
        <path id="target-tick" opacity="0" d="m263 66 3 4 6-7" stroke="#d9ff38" stroke-width="2" fill="none" />
        <text id="target-symbol" x="294" y="73" text-anchor="middle">—</text>
        <rect x="223" y="182" width="28" height="28" rx="2" fill="#1C242C" /><text x="237" y="201" text-anchor="middle" font-size="17">↻</text>
        <rect x="255" y="182" width="57" height="28" rx="2" fill="#2D3918" stroke="#829D20" /><text x="283" y="200" text-anchor="middle" fill="#d9ff38">Confirm</text>
      </g>

      <g id="returned-annotations" opacity="0" transform="translate(520 186.5) scale(1.1611111111) translate(-547.75125 -230)">
        <g id="returned-rectangle">
          <rect x="794" y="528" width="48" height="40" fill="none" stroke="#ef4444" stroke-width="2.8" id="returned-rect-shape" />
          <circle cx="854" cy="524" r="11" fill="#ef4444" stroke="#ffffff" stroke-width="1.6" />
          <text x="854" y="529" text-anchor="middle" fill="#ffffff" font-family="system-ui,sans-serif" font-size="14" font-weight="800">!</text>
        </g>
        <g id="returned-arrow" stroke="#ef4444" stroke-width="2.8" fill="none">
          <path d="M700 650L810 570" id="returned-arrow-shaft" />
          <path d="M799 570L810 570L807 581" stroke-linecap="round" stroke-linejoin="round" id="returned-arrow-tip" />
        </g>
        <g id="returned-callout-wrap">
          <rect id="returned-callout-bg" x="688" y="644" width="184" height="40" rx="3" fill="#11161C" fill-opacity=".95" stroke="#ef4444" stroke-width="2" />
          <text id="returned-text" x="700" y="671" font-family="system-ui,sans-serif" font-size="21" font-weight="700" fill="#FFE4E6">Missing fingers</text>
        </g>
        <g id="return-text-selection" opacity="0"><rect x="684" y="640" width="192" height="48" rx="3" fill="none" stroke="#131C26" stroke-width="2" stroke-dasharray="6 4" /></g>
        <g id="return-rect-selection" opacity="0"><rect x="789" y="512" width="79" height="60" rx="3" fill="none" stroke="#131C26" stroke-width="2" stroke-dasharray="6 4" /></g>
        <g id="return-arrow-selection" opacity="0"><path d="M700 650L810 570" fill="none" stroke="#131C26" stroke-width="8" stroke-opacity=".28" stroke-linecap="round" /></g>
      </g>

      <g id="pass-stamp" opacity="0" transform="translate(888 552)" filter="url(#panel-shadow)">
        <circle r="18" fill="#16A34A" stroke="#ffffff" stroke-width="2.4" />
        <path d="M-6.5 0.5L-1.5 5.5L7.5 -5" fill="none" stroke="#ffffff" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round" />
      </g>

      <g id="two-way-tooltip" opacity="0" filter="url(#panel-shadow)">
        <rect x="404" y="615" width="176" height="30" rx="2" fill="#11161C" stroke="#d9ff38" stroke-width="1" />
        <text x="492" y="635" font-family="system-ui,sans-serif" font-size="13" font-weight="700" fill="#d9ff38" text-anchor="middle">Two-way sync enabled</text>
      </g>

      <g id="paint-properties" transform="translate(506 64) scale(1.5)" opacity="0" filter="url(#panel-shadow)" font-family="system-ui,sans-serif" font-size="12" fill="#DCE4EC">
        <rect id="paint-prop-back" width="246" height="38" rx="2" fill="#11161C" stroke="#343E48" />
        <rect x="5" y="5" width="28" height="28" rx="2" fill="#1C242C" />
        <rect x="35" y="5" width="58" height="28" rx="2" fill="#1C242C" />
        <rect x="95" y="5" width="58" height="28" rx="2" fill="#1C242C" />
        <rect x="155" y="5" width="56" height="28" rx="2" fill="#1C242C" />
        <rect x="213" y="5" width="28" height="28" rx="2" fill="#1C242C" id="paint-extra-button" />
        <rect id="paint-swatch" x="10" y="10" width="18" height="18" rx="1.5" fill="#ef4444" />
        <text x="41" y="23" font-size="10" fill="#8C9AA6">W</text><text x="84" y="24" text-anchor="end" id="paint-size">20</text>
        <text x="101" y="23" font-size="10" fill="#8C9AA6">α</text><text x="144" y="24" text-anchor="end" id="paint-opacity">100</text>
        <text x="160" y="23" font-size="10" fill="#8C9AA6">S</text><text x="202" y="24" text-anchor="end" id="paint-smoothing">0</text>
        <text x="227" y="24" text-anchor="middle" font-size="12" id="paint-extra-icon">✎</text>
      </g>

      <g id="paint-menu" opacity="0" transform="translate(903 184)" filter="url(#panel-shadow)" font-family="system-ui,sans-serif" font-size="15" fill="#DCE4EC">
        <rect width="198" height="88" rx="2" fill="#11161C" stroke="#343E48" />
        <rect x="5" y="5" width="188" height="37" rx="2" fill="#1C242C" /><text x="18" y="29">✎  Pencil (B)</text>
        <rect x="5" y="46" width="188" height="37" rx="2" fill="#1C242C" /><text x="18" y="70">🖌  Brush (J)</text>
      </g>

      <g id="paint-picker" opacity="0" transform="translate(560 76)" filter="url(#panel-shadow)" font-family="system-ui,sans-serif" font-size="12" fill="#DCE4EC">
        <rect width="248" height="318" rx="2" fill="#11161C" stroke="#343E48" />
        <rect x="8" y="8" width="232" height="108" fill="url(#paint-sv-white)" />
        <rect x="8" y="8" width="232" height="108" fill="url(#paint-sv-black)" />
        <rect x="8" y="124" width="232" height="12" rx="2" fill="url(#paint-hue)" />
        <rect x="8" y="144" width="232" height="12" rx="2" fill="#9b708c" />
        <rect x="8" y="171" width="26" height="26" rx="2" fill="#1C242C" /><rect id="picker-color-preview" x="11" y="174" width="20" height="20" rx="1.5" fill="#ef4444" />
        <rect x="38" y="171" width="26" height="26" rx="2" fill="#1C242C" /><text x="51" y="189" text-anchor="middle" font-size="12">⌖</text>
        <rect x="68" y="171" width="132" height="26" rx="2" fill="#1C242C" /><text id="paint-hex" x="76" y="189" font-family="monospace">#EF4444</text>
        <rect x="204" y="171" width="36" height="26" rx="2" fill="#1C242C" /><text x="222" y="189" text-anchor="middle" font-size="10">100%</text>
        ${swatchesSvg()}
        <rect x="8" y="284" width="77" height="26" rx="2" fill="#1C242C" /><text x="46.5" y="301" text-anchor="middle">Cancel</text>
        <rect x="155" y="284" width="85" height="26" rx="2" fill="#2D3918" stroke="#829d20" /><text x="197.5" y="301" text-anchor="middle" fill="#d9ff38">✓ Apply</text>
      </g>

      <g id="eraser-properties" opacity="0" transform="translate(506 64) scale(1.5)" filter="url(#panel-shadow)" font-family="system-ui,sans-serif" font-size="12" fill="#DCE4EC">
        <rect width="124" height="38" rx="2" fill="#11161C" stroke="#343E48" />
        <rect x="5" y="5" width="78" height="28" rx="2" fill="#1C242C" /><text x="12" y="24" font-size="11" fill="#8C9AA6">Eraser</text><text x="74" y="24" text-anchor="end">20</text>
        <rect x="88" y="5" width="30" height="28" rx="2" fill="#1C242C" /><text x="103" y="24" text-anchor="middle">⌫</text>
      </g>
    </g>

    <g id="receiver-desktop" opacity="0" transform="translate(812 266) scale(.4)" font-family="system-ui,sans-serif">
      ${buildReceiverWallpaperSvg()}
      <g transform="translate(28 24)">
        <rect width="276" height="34" rx="4" fill="#FFFFFF" fill-opacity="0.88" stroke="#CBD5E1" />
        <circle cx="18" cy="17" r="5" fill="#22C55E" />
        <text x="32" y="22" fill="#0F1D2E" font-size="14" font-weight="700">Studio desktop · Paired Otter</text>
      </g>

      <g id="received-pin" opacity="0" transform="translate(605.1675 320) scale(0.5741626794)" filter="url(#dwm-shadow)">
        <rect width="400" height="627" fill="url(#pin-card-glass)" />
        <use href="#violet-art" />
        <use href="#painted-hand-art" />
        <rect width="400" height="627" stroke="#1E293B" stroke-width="3" fill="none" />
        <rect x="1.5" y="1.5" width="397" height="624" stroke="#FFFFFF" stroke-width="1.8" fill="none" />
      </g>

      <g id="receive-prompt" opacity="0" transform="translate(996 770)" filter="url(#panel-shadow)">
        <rect width="424" height="174" rx="3" fill="#11161C" stroke="#343E48" />
        <path d="M0 1.5H424" stroke="#d9ff38" stroke-width="3" />
        <text x="16" y="30" fill="#EDF4FF" font-size="15" font-weight="700">Incoming Otter projection</text>
        <rect x="372" y="10" width="36" height="34" rx="2" fill="#1C242C" /><text x="390" y="34" text-anchor="middle" fill="#DCE4EC" font-size="22">×</text>
        <text x="16" y="66" fill="#DCE4EC" font-size="13"><tspan font-weight="700">This computer</tspan><tspan dx="4">shared a pinned Art node</tspan><tspan x="16" dy="21">with live two-way annotation sync.</tspan></text>
        <rect id="accept-button" x="16" y="122" width="172" height="36" rx="2" fill="#2D3918" stroke="#d9ff38" />
        <text x="102" y="145" text-anchor="middle" font-size="13" font-weight="600" fill="#d9ff38">Accept and display</text>
        <rect x="200" y="122" width="80" height="36" rx="2" fill="#1C242C" /><text x="240" y="145" text-anchor="middle" font-size="13" fill="#DCE4EC">Reject</text>
      </g>

      <g id="receiver-edit-toolbar" opacity="0" transform="translate(534 166)" filter="url(#panel-shadow)">
        <rect width="622" height="54" rx="3" fill="#11161C" stroke="#343E48" />
        ${editStripButtonsSvg("receiver-", false)}
      </g>

      <g id="paw-magnifier" opacity="0" transform="translate(932 522)" filter="url(#panel-shadow)">
        <path d="M-90 26L-58 10" stroke="#d9ff38" stroke-width="2.2" stroke-dasharray="4 3" />
        <clipPath id="paw-lens-clip"><circle r="58" /></clipPath>
        <circle r="59" fill="#F8FAFC" stroke="#11161C" stroke-width="4" />
        <g clip-path="url(#paw-lens-clip)">
          <use href="#violet-art" transform="translate(-758.4 -883.2) scale(2.4)" />
        </g>
        <circle r="58" fill="none" stroke="#d9ff38" stroke-width="2.5" />
        <rect x="-44" y="44" width="88" height="22" rx="3" fill="#11161C" stroke="#d9ff38" />
        <text y="59" text-anchor="middle" font-size="11" font-weight="700" fill="#d9ff38">2.5× Magnifier</text>
      </g>

      <g id="receiver-annotation" opacity="0" fill="none" stroke="#ef4444" stroke-width="3">
        <rect id="palm-rectangle" x="794" y="528" width="0" height="0" />
        <g id="annotation-review-badge" opacity="0" stroke="none">
          <circle cx="854" cy="524" r="11" fill="#ef4444" stroke="#ffffff" stroke-width="1.6" />
          <text x="854" y="529" text-anchor="middle" fill="#ffffff" font-size="14" font-weight="800">!</text>
        </g>
        <path id="palm-arrow" d="M700 650L700 650" />
        <path id="palm-arrowhead" opacity="0" d="M799 570L810 570L807 581" stroke-linecap="round" stroke-linejoin="round" />
      </g>
      <rect id="annotation-callout-box" x="688" y="644" width="184" height="40" rx="3" opacity="0" fill="#11161C" fill-opacity=".95" stroke="#ef4444" stroke-width="2" />
      <text id="annotation-text" x="700" y="671" opacity="0" font-size="21" font-weight="700" fill="#FFE4E6" />
      <path id="annotation-caret" d="M700 652V677" opacity="0" stroke="#FFE4E6" stroke-width="1.6" />

      <g id="receiver-line-properties" opacity="0" transform="translate(534 106) scale(1.5)" filter="url(#panel-shadow)" font-size="12" fill="#DCE4EC">
        <rect width="204" height="38" rx="2" fill="#11161C" stroke="#343E48" />
        <rect x="6" y="6" width="26" height="26" rx="2" fill="#ef4444" />
        <text x="42" y="24">Leader · 3 px</text>
        <rect x="140" y="6" width="56" height="26" rx="2" fill="#1C242C" />
        <text x="168" y="24" text-anchor="middle" id="receiver-arrow-toggle" fill="#DCE4EC">↗ Tip</text>
      </g>
      <g id="receiver-rect-properties" opacity="0" transform="translate(534 106) scale(1.5)" filter="url(#panel-shadow)" font-size="12" fill="#DCE4EC">
        <rect width="264" height="38" rx="2" fill="#11161C" stroke="#343E48" />
        <rect x="6" y="6" width="26" height="26" rx="2" fill="#ef4444" />
        <text x="42" y="24">2.5× Magnifier + Review Stamp (!)</text>
      </g>
      <g id="receiver-text-properties" opacity="0" transform="translate(534 106) scale(1.5)" filter="url(#panel-shadow)" font-size="12" fill="#DCE4EC">
        <rect width="256" height="38" rx="2" fill="#11161C" stroke="#343E48" />
        <rect x="6" y="6" width="26" height="26" rx="2" fill="#ef4444" />
        <text x="42" y="24">Callout Bubble · Wrapped Inline</text>
      </g>

      <g id="record-hud" opacity="0" filter="url(#panel-shadow)">
        <rect x="536" y="220" width="368" height="560" fill="none" stroke="#ef4444" stroke-width="2" stroke-dasharray="8 5" />
        <g transform="translate(524 790)">
          <rect width="392" height="40" rx="3" fill="#11161C" stroke="#343E48" />
          <circle cx="18" cy="20" r="5.5" fill="#ef4444" />
          <text x="32" y="25" font-family="monospace" font-size="12.5" font-weight="700" fill="#EDF4FF">00:05 · 60 fps</text>
          <rect x="142" y="8" width="134" height="24" rx="2" fill="#1C242C" stroke="#2D3640" />
          <text x="209" y="24" text-anchor="middle" font-size="11" font-weight="600" fill="#d9ff38">MP4 · GIF · WebP</text>
          <text x="334" y="24" text-anchor="middle" font-size="11" fill="#9FB0C2">🔇 · ✎ Board</text>
        </g>
      </g>

      <g id="beautify-pill" opacity="0" transform="translate(950 236)" filter="url(#panel-shadow)">
        <rect width="460" height="52" rx="3" fill="#11161C" stroke="#343E48" />
        <rect x="8" y="8" width="154" height="36" rx="2" fill="#2D3918" stroke="#829d20" />
        <text x="85" y="30" text-anchor="middle" fill="#d9ff38" font-size="12.5" font-weight="700">✓ AI Local PNG Path</text>
        <text x="174" y="24" fill="#EDF4FF" font-size="12" font-weight="600">Ctrl+S Beautify · Blind Watermark (DCT/DWT)</text>
        <text x="174" y="41" fill="#9FB0C2" font-size="10.5">Long-pin Smart Split · Lossless WebP / PNG</text>
      </g>

      <g id="export-folder" opacity="0" transform="translate(950 300)" filter="url(#dwm-shadow)" fill="#1E293B">
        <rect width="460" height="414" rx="8" fill="#FFFFFF" stroke="#CBD5E1" stroke-width="1.5" />
        <path d="M20 30V18H40L46 23H61V39H20Z" fill="#F59E0B" />
        <text x="76" y="33" font-size="16" font-weight="700">Otter exports</text>
        <path d="M0 51H460M0 104H460" stroke="#E2E8F0" />
        <rect x="53" y="61" width="386" height="32" rx="4" fill="#F1F5F9" />
        <text x="68" y="82" font-size="13" fill="#475569">Pictures  ›  Otter exports</text>
        <rect x="0" y="105" width="111" height="275" fill="#F8FAFC" />
        <text x="18" y="137" font-size="12">Home</text><text x="18" y="170" font-size="12">Desktop</text>
        <rect x="8" y="185" width="94" height="29" rx="4" fill="#DCFCE7" /><text x="18" y="205" font-size="12" font-weight="700" fill="#166534">Pictures</text>
        <text x="282" y="232" id="export-empty" text-anchor="middle" font-size="13" fill="#64748B">Hold Shift + Drag pin to export PNG</text>
        <path d="M0 380H460" stroke="#E2E8F0" />
        <text x="18" y="402" id="export-item-count" font-size="12" fill="#475569">0 items</text>
        <g id="export-saved-file" opacity="0">
          <rect x="134" y="116" width="174" height="250" rx="6" fill="#F0FDF4" stroke="#86EFAC" stroke-width="1.5" />
          <rect x="150" y="128" width="142" height="194" rx="5" fill="url(#beautify-grad)" stroke="#CBD5E1" />
          <rect x="163" y="140" width="116" height="170" rx="3" fill="url(#export-checker)" />
          <use href="#export-composite" transform="translate(163 136) scale(.28)" />
          <text x="221" y="340" text-anchor="middle" font-size="10.5" font-weight="700" fill="#0F172A">otter_beautified_png</text>
          <text x="221" y="356" text-anchor="middle" font-size="10" fill="#15803D">418 KB · Watermark ✓</text>
        </g>
      </g>
    </g>

    <g id="bidirectional-stream" opacity="0">
      <path d="M628 450C680 444 760 444 812 450" fill="none" stroke="#131C26" stroke-width="2.5" stroke-dasharray="5 8" stroke-opacity=".45" />
      <path d="M812 495C760 501 680 501 628 495" fill="none" stroke="#131C26" stroke-width="2.5" stroke-dasharray="5 8" stroke-opacity=".45" />
      <path d="M804 444L812 450L804 456" fill="none" stroke="#16A34A" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" />
      <path d="M636 489L628 495L636 501" fill="none" stroke="#0284C7" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" />
      ${streamPacketsSvg()}
    </g>
  </g>

  <g id="travel-envelope" opacity="0" filter="url(#panel-shadow)">
    <rect x="-28" y="-19" width="56" height="38" rx="4" fill="#d9ff38" stroke="#131C26" stroke-width="2.2" />
    <path d="m-24-14 24 17 24-17" fill="none" stroke="#131C26" stroke-width="2.2" />
  </g>

  <g id="file-drag-ghost" opacity="0" pointer-events="none" filter="url(#dwm-shadow)">
    <rect width="89.314" height="140" rx="3" fill="#FFFFFF" fill-opacity=".86" stroke="#16A34A" stroke-width="2" />
    <use href="#export-composite" transform="scale(.2232854864)" />
  </g>

  <circle id="projection-ripple" opacity="0" fill="none" stroke="#16A34A" stroke-width="2.4" />
  <g id="projection-cursor" opacity="0">
    <path d="M0 0L0 26L7 19L13 32L19 29L13 17L24 17Z" fill="white" stroke="#0F1D2E" stroke-width="2" stroke-linejoin="round" />
  </g>

  <g id="chapter" opacity="0" filter="url(#panel-shadow)" font-family="system-ui,sans-serif">
    <rect x="968" y="24" width="444" height="54" rx="4" fill="#131C26" fill-opacity=".95" stroke="#334155" />
    <rect x="984" y="39" width="4" height="24" rx="1.5" fill="#d9ff38" />
    <text x="1000" y="58" id="chapter-text" fill="#F8FAFC" font-size="19.5" font-weight="700">1 · Capture, Live Pin &amp; Redact</text>
  </g>

  ${buildIntroAndOutroCardsSvg()}

  <g id="readable-hud" opacity="0" transform="translate(1080 872)" filter="url(#panel-shadow)" font-family="system-ui,sans-serif">
    <rect width="332" height="70" rx="4" fill="#131C26" stroke="#334155" />
    <rect id="hud-key" x="12" y="10" width="308" height="34" rx="3" fill="#d9ff38" />
    <text id="hud-label" x="166" y="34" text-anchor="middle" font-size="18.5" font-weight="700" fill="#131C26">Ctrl + 1</text>
    <text id="hud-status" x="166" y="60" text-anchor="middle" font-size="10" font-weight="700" letter-spacing="2" fill="#DCE4EC">PRESSED</text>
  </g>`;
}
