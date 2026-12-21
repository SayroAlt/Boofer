import { normalizeProviderId } from "../core/providers.js";

/**
 * Crisp geometric SVG provider marks & monochrome UI line icons.
 * Designed for Boofer's dark purple-obsidian aesthetic — zero noisy emojis.
 */

export function providerLogo(idOrName, size = 18) {
  const id = normalizeProviderId(idOrName);
  const s = Number(size) || 18;
  const attrs = `width="${s}" height="${s}" viewBox="0 0 24 24" aria-hidden="true" class="bf-provider-svg"`;

  switch (id) {
    case "claude-code":
      // Anthropic-inspired precision starburst in terracotta
      return `<svg ${attrs} fill="none">
        <rect width="24" height="24" rx="6" fill="rgba(217,119,87,0.16)"/>
        <g stroke="#D97757" stroke-width="2" stroke-linecap="round">
          <line x1="12" y1="4.5" x2="12" y2="19.5"/>
          <line x1="5.5" y1="8.25" x2="18.5" y2="15.75"/>
          <line x1="18.5" y1="8.25" x2="5.5" y2="15.75"/>
        </g>
        <circle cx="12" cy="12" r="2.2" fill="#D97757"/>
      </svg>`;

    case "chatgpt":
      // Interwoven hexagonal knot emblem
      return `<svg ${attrs} fill="none">
        <rect width="24" height="24" rx="6" fill="rgba(16,163,127,0.16)"/>
        <g stroke="#10A37F" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
          <path d="M12 5.2a3.3 3.3 0 0 1 3.1 2.2l1.8 1.05a3.3 3.3 0 0 1 1.2 4.5l-.02.04a3.3 3.3 0 0 1-1.2 4.5l-1.8 1.04a3.3 3.3 0 0 1-4.5-1.2"/>
          <path d="M12 18.8a3.3 3.3 0 0 1-3.1-2.2L7.1 15.55a3.3 3.3 0 0 1-1.2-4.5l.02-.04a3.3 3.3 0 0 1 1.2-4.5l1.8-1.04a3.3 3.3 0 0 1 4.5 1.2"/>
          <polygon points="12,8.8 14.8,10.4 14.8,13.6 12,15.2 9.2,13.6 9.2,10.4"/>
        </g>
      </svg>`;

    case "codex":
      // Precision code-node emblem in emerald
      return `<svg ${attrs} fill="none">
        <rect width="24" height="24" rx="6" fill="rgba(16,185,129,0.16)"/>
        <path d="M8.5 8.5L5.2 12l3.3 3.5M15.5 8.5l3.3 3.5-3.3 3.5" stroke="#10B981" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>
        <path d="M13.2 7.2L10.8 16.8" stroke="#34D399" stroke-width="1.9" stroke-linecap="round"/>
      </svg>`;

    case "gemini":
      // 4-point astral diamond in Google blue
      return `<svg ${attrs} fill="none">
        <rect width="24" height="24" rx="6" fill="rgba(66,133,244,0.16)"/>
        <path d="M12 4.2c.6 4.1 3.7 7.2 7.8 7.8-4.1.6-7.2 3.7-7.8 7.8-.6-4.1-3.7-7.2-7.8-7.8 4.1-.6 7.2-3.7 7.8-7.8Z" fill="url(#bf-gem-${s})"/>
        <defs>
          <linearGradient id="bf-gem-${s}" x1="4" y1="4" x2="20" y2="20" gradientUnits="userSpaceOnUse">
            <stop offset="0%" stop-color="#60A5FA"/>
            <stop offset="55%" stop-color="#4285F4"/>
            <stop offset="100%" stop-color="#8B5CF6"/>
          </linearGradient>
        </defs>
      </svg>`;

    case "antigravity":
      // Orbital prism / gravity ring emblem in Boofer-aligned indigo/violet
      return `<svg ${attrs} fill="none">
        <rect width="24" height="24" rx="6" fill="rgba(139,92,246,0.2)"/>
        <ellipse cx="12" cy="12.5" rx="7.6" ry="3.2" transform="rotate(-24 12 12.5)" stroke="#A78BFA" stroke-width="1.7"/>
        <path d="M12 5.2L15.4 15.8H8.6L12 5.2Z" stroke="#E9D5FF" stroke-width="1.7" stroke-linejoin="round"/>
        <circle cx="17.8" cy="9.4" r="1.4" fill="#C4B5FD"/>
      </svg>`;

    default:
      // Boofer violet node
      return `<svg ${attrs} fill="none">
        <rect width="24" height="24" rx="6" fill="rgba(150,62,255,0.18)"/>
        <circle cx="12" cy="12" r="4.5" stroke="#C084FC" stroke-width="1.8"/>
        <circle cx="12" cy="12" r="1.5" fill="#E9D5FF"/>
      </svg>`;
  }
}

const ICONS = {
  workspace: `<rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/>`,
  chat: `<path d="M21 11.5a8.38 8.38 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.38 8.38 0 0 1-3.8-.9L3 21l1.9-5.7a8.38 8.38 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.38 8.38 0 0 1 3.8-.9h.5a8.48 8.48 0 0 1 8 8v.5Z"/>`,
  enhance: `<path d="M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9L12 3Z"/><path d="M19 16l.8 2.2L22 19l-2.2.8L19 22l-.8-2.2L16 19l2.2-.8L19 16Z"/>`,
  orchestra: `<circle cx="12" cy="5" r="2.5"/><circle cx="5" cy="18" r="2.5"/><circle cx="19" cy="18" r="2.5"/><path d="M10.8 7.2L6.2 15.8M13.2 7.2l4.6 8.6M7.5 18h9"/>`,
  live: `<circle cx="12" cy="12" r="3"/><path d="M6.3 6.3a8 8 0 0 0 0 11.4M17.7 6.3a8 8 0 0 1 0 11.4"/>`,
  models: `<path d="M4 19V9M10 19V5M16 19v-7M22 19v-4"/>`,
  tokens: `<path d="M6 6l12 12M18 6L6 18"/><circle cx="6" cy="6" r="2.2"/><circle cx="6" cy="18" r="2.2"/>`,
  storage: `<ellipse cx="12" cy="5" rx="8" ry="3"/><path d="M4 5v14c0 1.7 3.6 3 8 3s8-1.3 8-3V5"/><path d="M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3"/>`,
  settings: `<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3h.1a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8v.1a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1Z"/>`,
  search: `<circle cx="11" cy="11" r="7"/><path d="M21 21l-4.3-4.3"/>`,
  plus: `<path d="M12 5v14M5 12h14"/>`,
  send: `<path d="M22 2L11 13"/><path d="M22 2l-7 20-4-9-9-4 20-7Z"/>`,
  copy: `<rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>`,
  check: `<path d="M20 6L9 17l-5-5"/>`,
  play: `<polygon points="6,4 20,12 6,20"/>`,
  pause: `<rect x="6" y="4" width="4" height="16" rx="1"/><rect x="14" y="4" width="4" height="16" rx="1"/>`,
  stop: `<rect x="5" y="5" width="14" height="14" rx="2"/>`,
  shield: `<path d="M12 3l7 3v5c0 4.6-3 8.5-7 10-4-1.5-7-5.4-7-10V6l7-3Z"/>`,
  alert: `<path d="M10.3 3.9L1.8 18.5a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/>`,
  folder: `<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z"/>`,
  file: `<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8Z"/><polyline points="14 2 14 8 20 8"/>`,
  diff: `<path d="M12 3v18M4 8h4M6 6v4M16 16h4"/>`,
  users: `<path d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M23 21v-2a4 4 0 0 0-3-3.87M16 3.13a4 4 0 0 1 0 7.75"/>`,
  menu: `<line x1="4" y1="7" x2="20" y2="7"/><line x1="4" y1="12" x2="20" y2="12"/><line x1="4" y1="17" x2="20" y2="17"/>`,
  x: `<line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/>`,
  chevron: `<polyline points="9 18 15 12 9 6"/>`,
  external: `<path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/><polyline points="15 3 21 3 21 9"/><line x1="10" y1="14" x2="21" y2="3"/>`,
  link: `<path d="M10 13a5 5 0 0 0 7.5.5l2-2a5 5 0 0 0-7.1-7.1l-1.1 1.1"/><path d="M14 11a5 5 0 0 0-7.5-.5l-2 2a5 5 0 0 0 7.1 7.1l1.1-1.1"/>`,
  trash: `<polyline points="3 6 5 6 21 6"/><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/><path d="M10 11v6M14 11v6"/>`,
  refresh: `<polyline points="23 4 23 10 17 10"/><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"/>`,
  ghost: `<path d="M12 3C7.6 3 5 6.2 5 10.5V20l2.4-1.8L9.8 20l2.2-1.8L14.2 20l2.4-1.8L19 20v-9.5C19 6.2 16.4 3 12 3Z"/><circle cx="9.5" cy="10.5" r="1"/><circle cx="14.5" cy="10.5" r="1"/>`,
  bell: `<path d="M18 8a6 6 0 0 0-12 0c0 7-3 9-3 9h18s-3-2-3-9"/><path d="M13.73 21a2 2 0 0 1-3.46 0"/>`,
  palette: `<circle cx="13.5" cy="6.5" r="1"/><circle cx="17.5" cy="10.5" r="1"/><circle cx="8.5" cy="7.5" r="1"/><circle cx="6.5" cy="12.5" r="1"/><path d="M12 2a10 10 0 1 0 0 20 2.5 2.5 0 0 0 2.5-2.5c0-.6-.2-1.1-.6-1.5-.4-.4-.6-.9-.6-1.5A2.5 2.5 0 0 1 15.8 14H18a4 4 0 0 0 4-4c0-4.4-4.5-8-10-8Z"/>`,
  calendar: `<rect x="3" y="4" width="18" height="18" rx="2"/><line x1="16" y1="2" x2="16" y2="6"/><line x1="8" y1="2" x2="8" y2="6"/><line x1="3" y1="10" x2="21" y2="10"/>`,
  bot: `<rect x="3" y="8" width="18" height="12" rx="3"/><path d="M12 4v4"/><circle cx="9" cy="14" r="1.2"/><circle cx="15" cy="14" r="1.2"/>`,
};

export function uiIcon(name, size = 16, extraClass = "") {
  const path = ICONS[name] ?? ICONS.workspace;
  const s = Number(size) || 16;
  return `<svg width="${s}" height="${s}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" class="bf-icon ${extraClass}">${path}</svg>`;
}
