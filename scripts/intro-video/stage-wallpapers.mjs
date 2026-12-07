// Luminous daylight studio wallpapers, frosted Windows 11 taskbars, elevation shadows, and intro/outro cards.

export function buildStudioGradientsAndFiltersSvg() {
  return `
    <filter id="dwm-shadow" x="-12%" y="-10%" width="124%" height="126%" color-interpolation-filters="sRGB">
      <feDropShadow dx="0" dy="12" stdDeviation="14" flood-color="#0F1E2E" flood-opacity="0.18" />
      <feDropShadow dx="0" dy="2" stdDeviation="3" flood-color="#0F1E2E" flood-opacity="0.10" />
    </filter>
    <filter id="panel-shadow" x="-14%" y="-12%" width="128%" height="132%" color-interpolation-filters="sRGB">
      <feDropShadow dx="0" dy="10" stdDeviation="12" flood-color="#09111A" flood-opacity="0.30" />
    </filter>
    <filter id="aurora-blur" x="-20%" y="-20%" width="140%" height="140%">
      <feGaussianBlur stdDeviation="44" />
    </filter>
    <linearGradient id="studio-room-grad" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#E8EFF7" />
      <stop offset="0.5" stop-color="#DCE7F3" />
      <stop offset="1" stop-color="#D2E0EE" />
    </linearGradient>
    <linearGradient id="sender-sky-grad" x1="0" y1="0" x2="0.85" y2="1">
      <stop offset="0" stop-color="#EAF2FB" />
      <stop offset="0.42" stop-color="#D7E7F7" />
      <stop offset="0.76" stop-color="#DCEEEA" />
      <stop offset="1" stop-color="#EDEAE2" />
    </linearGradient>
    <linearGradient id="receiver-pearl-grad" x1="0" y1="0" x2="0.9" y2="1">
      <stop offset="0" stop-color="#F6F2EB" />
      <stop offset="0.46" stop-color="#EAE6F1" />
      <stop offset="0.82" stop-color="#DCE8F0" />
      <stop offset="1" stop-color="#E5EFEA" />
    </linearGradient>
    <linearGradient id="intro-canvas-grad" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#F2F6FC" />
      <stop offset="0.52" stop-color="#E7EFF9" />
      <stop offset="1" stop-color="#E2ECE9" />
    </linearGradient>
    <linearGradient id="pin-card-glass" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#FFFFFF" stop-opacity="0.84" />
      <stop offset="1" stop-color="#EEF3F8" stop-opacity="0.78" />
    </linearGradient>
    <pattern id="studio-grid" width="48" height="48" patternUnits="userSpaceOnUse">
      <path d="M48 0H0V48" fill="none" stroke="#64748B" stroke-opacity="0.075" stroke-width="1" />
    </pattern>`;
}

function frostedTaskbarSvg(clockText = "17:40") {
  return `
    <g transform="translate(0 958)" font-family="system-ui,sans-serif">
      <rect width="1440" height="42" fill="#131C26" fill-opacity="0.86" />
      <path d="M0 0.5H1440" stroke="#FFFFFF" stroke-opacity="0.18" />
      <g transform="translate(616 7)">
        <rect x="0" y="2" width="24" height="24" rx="4" fill="#38BDF8" fill-opacity="0.20" />
        <rect x="4" y="6" width="7" height="7" rx="1" fill="#60A5FA" /><rect x="13" y="6" width="7" height="7" rx="1" fill="#60A5FA" />
        <rect x="4" y="15" width="7" height="7" rx="1" fill="#38BDF8" /><rect x="13" y="15" width="7" height="7" rx="1" fill="#38BDF8" />
        <rect x="40" y="2" width="24" height="24" rx="4" fill="#FBBF24" fill-opacity="0.18" />
        <path d="M44 10h6l2 2h8v9H44Z" fill="#FBBF24" />
        <rect x="80" y="2" width="24" height="24" rx="4" fill="#34D399" fill-opacity="0.18" />
        <circle cx="92" cy="14" r="7" fill="none" stroke="#34D399" stroke-width="2" />
        <rect x="120" y="1" width="26" height="26" rx="5" fill="#243222" stroke="#829D20" />
        <path d="M126 11V7h4M140 11V7h-4M126 17v4h4" fill="none" stroke="#22C55E" stroke-width="2" stroke-linecap="round" />
        <path d="M140 17v4h-4" fill="none" stroke="#FFE600" stroke-width="2" stroke-linecap="round" />
        <rect x="128" y="29" width="10" height="2.4" rx="1.2" fill="#d9ff38" />
        <rect x="162" y="2" width="24" height="24" rx="4" fill="#A78BFA" fill-opacity="0.20" />
        <path d="m174 7 6 4.5-2.2 7.5h-7.6L168 11.5Z" fill="#C4B5FD" />
      </g>
      <g fill="#DCE6F0" font-size="11.5" font-weight="500">
        <rect x="1252" y="9" width="38" height="22" rx="3" fill="#22303E" />
        <text x="1271" y="24" text-anchor="middle" font-size="10.5" fill="#22C55E" font-weight="700">OTTER</text>
        <text x="1322" y="25" fill="#B8C7D6">ENG</text>
        <text x="1414" y="20" text-anchor="end" font-weight="600">${clockText}</text>
        <text x="1414" y="33" text-anchor="end" font-size="9.5" fill="#9FB0C2">Win11 x64</text>
      </g>
    </g>`;
}

export function buildSenderWallpaperSvg() {
  return `
    <rect width="1440" height="1000" fill="url(#sender-sky-grad)" />
    <rect width="1440" height="1000" fill="url(#studio-grid)" />
    <g filter="url(#aurora-blur)" opacity="0.72">
      <ellipse cx="1120" cy="190" rx="340" ry="170" fill="#BAE6FD" />
      <ellipse cx="820" cy="680" rx="420" ry="190" fill="#A7F3D0" opacity="0.55" />
      <ellipse cx="290" cy="830" rx="310" ry="150" fill="#FDE68A" opacity="0.38" />
      <ellipse cx="1220" cy="820" rx="280" ry="150" fill="#DDD6FE" opacity="0.55" />
    </g>
    <path d="M0 760C320 700 620 820 980 748C1180 708 1320 732 1440 770V1000H0Z" fill="#FFFFFF" fill-opacity="0.34" />
    <path d="M0 835C380 785 760 885 1140 822C1275 800 1370 812 1440 830V1000H0Z" fill="#DCE9F5" fill-opacity="0.46" />
    ${frostedTaskbarSvg("17:40")}`;
}

export function buildReceiverWallpaperSvg() {
  return `
    <rect width="1440" height="1000" fill="url(#receiver-pearl-grad)" />
    <rect width="1440" height="1000" fill="url(#studio-grid)" />
    <g filter="url(#aurora-blur)" opacity="0.7">
      <ellipse cx="280" cy="210" rx="320" ry="165" fill="#FDE68A" opacity="0.46" />
      <ellipse cx="1120" cy="260" rx="340" ry="175" fill="#DDD6FE" opacity="0.62" />
      <ellipse cx="760" cy="740" rx="420" ry="185" fill="#BAE6FD" opacity="0.55" />
    </g>
    <path d="M0 775C340 725 710 830 1080 760C1240 730 1355 744 1440 772V1000H0Z" fill="#FFFFFF" fill-opacity="0.38" />
    ${frostedTaskbarSvg("17:41")}`;
}

export function buildIntroAndOutroCardsSvg() {
  const pills = [
    [120, "Smart Capture & 60fps Record"],
    [392, "Live Pin & 60fps Board"],
    [624, "Solid Redact & Pixel Ruler"],
    [886, "Loom Visual Nodes"],
    [1092, "Two-Way Device Sync"],
  ]
    .map(
      ([x, label]) => `
      <g transform="translate(${x} 676)">
        <rect width="${label.length * 8.2 + 28}" height="36" rx="4" fill="#FFFFFF" fill-opacity="0.86" stroke="#CBD5E1" />
        <circle cx="15" cy="18" r="4" fill="#16A34A" />
        <text x="27" y="23" font-size="13.5" font-weight="600" fill="#1E293B">${label}</text>
      </g>`,
    )
    .join("");

  return `
  <g id="intro" opacity="0" font-family="system-ui,sans-serif">
    <rect width="1440" height="1000" fill="url(#intro-canvas-grad)" />
    <rect width="1440" height="1000" fill="url(#studio-grid)" />
    <g filter="url(#aurora-blur)" opacity="0.78">
      <ellipse cx="1140" cy="240" rx="330" ry="200" fill="#BAE6FD" />
      <ellipse cx="960" cy="720" rx="360" ry="190" fill="#A7F3D0" opacity="0.65" />
      <ellipse cx="260" cy="200" rx="260" ry="150" fill="#E0E7FF" opacity="0.7" />
    </g>
    <g transform="translate(116 218)" filter="url(#dwm-shadow)">
      <rect width="88" height="88" rx="16" fill="#131C26" stroke="#2D3C4C" stroke-width="1.5" />
      <use href="#otter-brand-mark" transform="translate(0 0)" />
    </g>
    <g transform="translate(226 245)">
      <rect width="316" height="34" rx="4" fill="#131C26" />
      <text x="158" y="22" text-anchor="middle" font-size="12.5" font-weight="700" letter-spacing="1.4" fill="#d9ff38">WINDOWS NATIVE · WIN32 &amp; DIRECT2D</text>
    </g>
    <text x="116" y="446" font-size="118" font-weight="800" fill="#0F1D2E" letter-spacing="-4">Otter</text>
    <text x="120" y="522" font-size="38" font-weight="600" fill="#1E3246">Capture it. Pin it. Make it yours.</text>
    <text x="122" y="586" font-size="21" fill="#475B70">Zero-WebView desktop workbench for screenshots, live pins, visual node graphs, and cross-screen collaboration.</text>
    ${pills}
  </g>

  <g id="outro" opacity="0" font-family="system-ui,sans-serif">
    <rect width="1440" height="1000" fill="url(#intro-canvas-grad)" />
    <rect width="1440" height="1000" fill="url(#studio-grid)" />
    <g filter="url(#aurora-blur)" opacity="0.78">
      <ellipse cx="1100" cy="260" rx="340" ry="200" fill="#A7F3D0" opacity="0.68" />
      <ellipse cx="340" cy="760" rx="340" ry="180" fill="#BAE6FD" />
      <ellipse cx="1160" cy="760" rx="280" ry="160" fill="#DDD6FE" opacity="0.72" />
    </g>
    <g transform="translate(116 226)" filter="url(#dwm-shadow)">
      <rect width="88" height="88" rx="16" fill="#131C26" stroke="#2D3C4C" stroke-width="1.5" />
      <use href="#otter-brand-mark" />
    </g>
    <g transform="translate(226 253)">
      <rect width="328" height="34" rx="4" fill="#131C26" />
      <text x="164" y="22" text-anchor="middle" font-size="12.5" font-weight="700" letter-spacing="1.4" fill="#d9ff38">FREE &amp; OPEN SOURCE · MIT LICENSE</text>
    </g>
    <text x="116" y="454" font-size="118" font-weight="800" fill="#0F1D2E" letter-spacing="-4">Otter</text>
    <text x="120" y="530" font-size="38" font-weight="600" fill="#1E3246">Turn your desktop into a creative workspace.</text>
    <text x="122" y="592" font-size="21" fill="#475B70">Instant native capture · 60fps recording &amp; Live Pin · Irreversible redaction · Loom visual nodes · Two-way sync</text>
    <g transform="translate(120 656)" filter="url(#dwm-shadow)">
      <rect width="416" height="48" rx="5" fill="#131C26" />
      <text x="208" y="30" text-anchor="middle" font-size="17" font-family="monospace" font-weight="700" fill="#d9ff38">github.com/aiaimimi0920/Otter</text>
    </g>
  </g>`;
}
