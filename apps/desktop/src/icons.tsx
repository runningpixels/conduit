/*
 * Shared inline SVG icons for the v5 workspace. Stroke-based, currentColor,
 * so they inherit text color and respond to theme tokens. viewBox 0 0 24 24.
 */
import type { SVGProps } from 'react';

type IconProps = SVGProps<SVGSVGElement>;

/* `cu-icon` lets a look retarget stroke geometry through --icon-stroke /
 * --icon-cap / --icon-join (tokens.css). The CSS matches only the default
 * attribute values, so an icon a caller gives its own strokeWidth keeps it. */
function Svg({ children, className, ...rest }: IconProps & { children: React.ReactNode }) {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.7}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      {...rest}
      className={className ? `cu-icon ${className}` : 'cu-icon'}
    >
      {children}
    </svg>
  );
}

export interface BrandMarkProps extends IconProps {
  /** Custom-logo image path/URL. When supplied, renders an `<img>` instead of
   *  the built-in currentColor glyph — the white-label seam for a packaged
   *  rebrand's own mark. Omit (the default) to keep today's inline SVG.
   *
   *  Callers should only ever pass an already-validated `data:image/...`
   *  URI (see `brand/logo.ts`'s `isValidLogoDataUri`) — this component does
   *  not re-validate, it just renders whatever `src` it is given. */
  src?: string;
}

export const BrandMark = ({ src, ...p }: BrandMarkProps) =>
  src ? (
    // A user-supplied brand logo may be an SVG. It MUST reach the DOM only
    // as `<img src="data:image/svg+xml;base64,...">`, never inlined as
    // markup: an <img> treats SVG as a bitmap-equivalent, script-inert by
    // spec, whereas dangerouslySetInnerHTML/parsing-and-reinjecting it would
    // execute any <script>, event handler, or <foreignObject> payload the
    // file carries. Do not "helpfully" inline this for crisper scaling —
    // that turns a themeable image into an XSS vector. alt="" because the
    // mark is always shown beside a text wordmark or heading that already
    // says what it is (decorative, not informational).
    <img src={src} alt="" className={p.className} />
  ) : (
    <svg viewBox="0 0 24 24" fill="none" aria-hidden="true" {...p}>
      <circle cx="12" cy="12" r="3.1" fill="currentColor" />
      <g stroke="currentColor" strokeWidth={1.6} strokeLinecap="round">
        <path d="M12 9V3.6" />
        <path d="M14.6 13.5l3.8 3.8" />
        <path d="M9.4 13.5l-3.8 3.8" />
      </g>
      <circle cx="12" cy="3.2" r="1.7" fill="currentColor" />
      <circle cx="18.8" cy="17.7" r="1.7" fill="currentColor" opacity={0.6} />
      <circle cx="5.2" cy="17.7" r="1.7" fill="currentColor" opacity={0.6} />
    </svg>
  );

export const BotGlyph = (p: IconProps) => (
  <svg viewBox="0 0 24 24" fill="none" aria-hidden="true" {...p}>
    <circle cx="12" cy="12" r="3" fill="currentColor" />
    <g stroke="currentColor" strokeWidth={1.6} strokeLinecap="round">
      <path d="M12 9V4" />
      <path d="M14.6 13.5l3.4 3.4" />
      <path d="M9.4 13.5l-3.4 3.4" />
    </g>
  </svg>
);

export const MoonIcon = (p: IconProps) => (
  <Svg {...p}><path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z" /></Svg>
);
export const SunIcon = (p: IconProps) => (
  <Svg {...p}>
    <circle cx="12" cy="12" r="4" />
    <path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" />
  </Svg>
);

/* Sidebar / panel glyphs: the same frame with the divider on the side the
 * surface lives on, so the two toggles read as a matched pair (V9 §4). */
export const SidebarIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="3" y="4" width="18" height="16" rx="2.5" />
    <path d="M9 4v16" />
  </Svg>
);
export const PanelIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="3" y="4" width="18" height="16" rx="2.5" />
    <path d="M15 4v16" />
  </Svg>
);

/* Status-popover glyphs (V9 §2.2): context use, spend, network posture. */
export const ContextIcon = (p: IconProps) => (
  <Svg {...p}><path d="M4 19V5m0 14h16M8 15v-4m4 4V8m4 7v-2" /></Svg>
);
export const SpendIcon = (p: IconProps) => (
  <Svg {...p}><circle cx="12" cy="12" r="9" /><path d="M12 7v5l3 2" /></Svg>
);
export const ShieldIcon = (p: IconProps) => (
  <Svg {...p}><path d="M12 3 5 6v6c0 4.5 3 8 7 9 4-1 7-4.5 7-9V6l-7-3Z" /></Svg>
);

export const FolderIcon = (p: IconProps) => (
  <Svg {...p}><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z" /></Svg>
);
/** A folder with settings of its own: a project. */
export const ProjectIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z" />
    <circle cx="12" cy="13.5" r="2.5" fill="currentColor" stroke="none" />
  </Svg>
);
export const PinIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M12 17v4" />
    <path d="M8 4h8l-1 7h3l-6 6-6-6h3z" />
  </Svg>
);
export const ArchiveIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M3 6h18v4H3z" />
    <path d="M5 10v9h14v-9" />
    <path d="M10 14h4" />
  </Svg>
);
export const ModelIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M12 8V4H8" />
    <rect x="4" y="8" width="16" height="12" rx="2" />
    <path d="M2 14h2M20 14h2M9 13h.01M15 13h.01M10 17h4" />
  </Svg>
);
export const ChatIcon = (p: IconProps) => (
  <Svg {...p}><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z" /></Svg>
);
export const HistoryIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M3 12a9 9 0 1 0 3-6.7L3 8" />
    <path d="M3 3v5h5" />
    <path d="M12 7v5l3 2" />
  </Svg>
);
export const FilesIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
    <path d="M14 2v6h6" />
  </Svg>
);
export const ConnectorsIcon = (p: IconProps) => (
  <Svg {...p}>
    <circle cx="6" cy="12" r="3" />
    <circle cx="18" cy="6" r="3" />
    <circle cx="18" cy="18" r="3" />
    <path d="M8.7 10.7 15.3 7.3M8.7 13.3l6.6 3.4" />
  </Svg>
);
export const ActivityCheckIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M9 11 12 14 22 4" />
    <path d="M21 12v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11" />
  </Svg>
);
export const SettingsIcon = (p: IconProps) => (
  <Svg {...p}>
    <circle cx="12" cy="12" r="3" />
    <path d="M19.4 15a1.6 1.6 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.6 1.6 0 0 0-2.7 1.1V21a2 2 0 1 1-4 0v-.1A1.6 1.6 0 0 0 6.6 19l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1A1.6 1.6 0 0 0 3 13.4H3a2 2 0 1 1 0-4h.1A1.6 1.6 0 0 0 4.6 6.6l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1A1.6 1.6 0 0 0 9 4.6V4a2 2 0 1 1 4 0v.1A1.6 1.6 0 0 0 17.4 6l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.6 1.6 0 0 0 1.1 2.7H21a2 2 0 1 1 0 4h-.1a1.6 1.6 0 0 0-1.5 1z" />
  </Svg>
);
export const ChevronRight = (p: IconProps) => (
  <Svg {...p}><path d="m9 18 6-6-6-6" /></Svg>
);
export const ChevronDown = (p: IconProps) => (
  <Svg {...p}><path d="m6 9 6 6 6-6" /></Svg>
);
export const ChevronLeft = (p: IconProps) => (
  <Svg {...p}><path d="m15 18-6-6 6-6" /></Svg>
);
export const PlusIcon = (p: IconProps) => (
  <Svg {...p}><path d="M12 5v14M5 12h14" /></Svg>
);
export const AttachIcon = (p: IconProps) => (
  <Svg {...p}><path d="m21.4 11.1-9 9a5 5 0 0 1-7-7l9-9a3.3 3.3 0 0 1 4.7 4.7l-9 9a1.7 1.7 0 0 1-2.4-2.4l8.3-8.2" /></Svg>
);
export const SendIcon = (p: IconProps) => (
  <Svg {...p}><path d="M12 19V5M5 12l7-7 7 7" /></Svg>
);
export const StopIcon = (p: IconProps) => (
  <Svg {...p}><rect x="6" y="6" width="12" height="12" rx="2" /></Svg>
);
/** Motion player. */
export const PlayIcon = (p: IconProps) => (
  <Svg {...p}><path d="M7 4.5v15l12-7.5z" /></Svg>
);
export const PauseIcon = (p: IconProps) => (
  <Svg {...p}><path d="M8 5v14M16 5v14" /></Svg>
);
export const LoopIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M17 2l3 3-3 3" />
    <path d="M4 11V9a4 4 0 0 1 4-4h12" />
    <path d="M7 22l-3-3 3-3" />
    <path d="M20 13v2a4 4 0 0 1-4 4H4" />
  </Svg>
);
/** Read aloud. */
export const SpeakerIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M11 5 6 9H3v6h3l5 4V5z" />
    <path d="M15.5 8.5a5 5 0 0 1 0 7M18.5 5.5a9 9 0 0 1 0 13" />
  </Svg>
);
/** Dictate. */
export const MicIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="9" y="3" width="6" height="11" rx="3" />
    <path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21" />
  </Svg>
);
export const CopyIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="9" y="9" width="13" height="13" rx="2" />
    <path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" />
  </Svg>
);
/** Sites an artifact connects to (ADR-010). */
export const GlobeIcon = (p: IconProps) => (
  <Svg {...p}>
    <circle cx="12" cy="12" r="9" />
    <path d="M3 12h18" />
    <path d="M12 3c2.5 2.6 3.8 5.6 3.8 9s-1.3 6.4-3.8 9c-2.5-2.6-3.8-5.6-3.8-9S9.5 5.6 12 3z" />
  </Svg>
);

/** A browser window: the chat's "Use the browser" tick. */
export const BrowserIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="3" y="4" width="18" height="16" rx="2" />
    <path d="M3 9h18" />
    <path d="M6.5 6.5h.01M9 6.5h.01" />
  </Svg>
);

export const ExternalIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6" />
    <path d="M15 3h6v6" />
    <path d="M10 14 21 3" />
  </Svg>
);
export const DownloadIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M12 3v12m0 0 4-4m-4 4-4-4" />
    <path d="M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2" />
  </Svg>
);
export const GithubIcon = (p: IconProps) => (
  <Svg {...p}><path d="M9 19c-5 1.5-5-2.5-7-3m14 6v-3.5c0-1 .1-1.4-.5-2 2.8-.3 5.5-1.4 5.5-6a4.6 4.6 0 0 0-1.3-3.2 4.3 4.3 0 0 0-.1-3.2s-1-.3-3.4 1.3a11.7 11.7 0 0 0-6 0C7.3 1.3 6.3 1.6 6.3 1.6a4.3 4.3 0 0 0-.1 3.2A4.6 4.6 0 0 0 5 8c0 4.6 2.7 5.7 5.5 6-.6.6-.6 1.2-.5 2V20" /></Svg>
);
export const SlackIcon = (p: IconProps) => (
  <Svg {...p}><path d="M22 2 11 13M22 2l-7 20-4-9-9-4 20-7z" /></Svg>
);
export const CheckIcon = (p: IconProps) => (
  <Svg {...p}><path d="M20 6 9 17l-5-5" /></Svg>
);
export const AlertIcon = (p: IconProps) => (
  <Svg {...p}><path d="M12 9v4M12 17h.01M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z" /></Svg>
);
export const InfoIcon = (p: IconProps) => (
  <Svg {...p}>
    <circle cx="12" cy="12" r="9" />
    <path d="M12 16v-4M12 8h.01" />
  </Svg>
);
export const ShareIcon = (p: IconProps) => (
  <Svg {...p}>
    <circle cx="18" cy="5" r="3" />
    <circle cx="6" cy="12" r="3" />
    <circle cx="18" cy="19" r="3" />
    <path d="M8.6 13.5l6.8 4M15.4 6.5l-6.8 4" />
  </Svg>
);
export const LockIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="3" y="11" width="18" height="11" rx="2" />
    <path d="M7 11V7a5 5 0 0 1 10 0v4" />
  </Svg>
);
export const FileIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
    <path d="M14 2v6h6M9 13h6M9 17h6" />
  </Svg>
);
export const FilePlainIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
    <path d="M14 2v6h6" />
  </Svg>
);
export const SearchIcon = (p: IconProps) => (
  <Svg {...p}>
    <circle cx="11" cy="11" r="7" />
    <path d="m20 20-3.5-3.5" />
  </Svg>
);
/** Research: a page with a magnifier on it. */
export const ResearchIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M12 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h5" />
    <path d="M8 8h4M8 12h2" />
    <circle cx="16" cy="15" r="3.5" />
    <path d="m21 20-2.6-2.6" />
  </Svg>
);
export const MoreIcon = (p: IconProps) => (
  <Svg {...p}>
    <circle cx="12" cy="5" r="1.2" fill="currentColor" stroke="none" />
    <circle cx="12" cy="12" r="1.2" fill="currentColor" stroke="none" />
    <circle cx="12" cy="19" r="1.2" fill="currentColor" stroke="none" />
  </Svg>
);
export const ForkIcon = (p: IconProps) => (
  <Svg {...p}>
    <circle cx="6" cy="6" r="2.5" />
    <circle cx="18" cy="6" r="2.5" />
    <circle cx="12" cy="19" r="2.5" />
    <path d="M6 8.5v3a3 3 0 0 0 3 3h6a3 3 0 0 0 3-3v-3" />
  </Svg>
);
export const SlidersIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M4 8h10" />
    <path d="M14 8a2 2 0 1 0 4 0 2 2 0 0 0-4 0" />
    <path d="M18 8h2" />
    <path d="M4 16h4" />
    <path d="M8 16a2 2 0 1 0 4 0 2 2 0 0 0-4 0" />
    <path d="M12 16h8" />
  </Svg>
);
export const PencilIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M12 20h9" />
    <path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z" />
  </Svg>
);
export const RetryIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8" />
    <path d="M3 3v5h5" />
  </Svg>
);
export const TrashIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M3 6h18" />
    <path d="M8 6V4h8v2" />
    <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6" />
    <path d="M10 11v6M14 11v6" />
  </Svg>
);
export const SkillIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M4 19.5A2.5 2.5 0 0 1 6.5 17H20" />
    <path d="M6.5 2H20v20H6.5A2.5 2.5 0 0 1 4 19.5v-15A2.5 2.5 0 0 1 6.5 2Z" />
    <path d="M8 7h8M8 11h5" />
  </Svg>
);
export const MemoryIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M12 4a4 4 0 0 0-4 4v1a3 3 0 0 0-2 5.2V15a3 3 0 0 0 3 3h1v2" />
    <path d="M12 4a4 4 0 0 1 4 4v1a3 3 0 0 1 2 5.2V15a3 3 0 0 1-3 3h-1v2" />
    <path d="M12 4v16" />
  </Svg>
);
/** Workflows: three steps in a row, the last one done. */
export const WorkflowIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="3" y="4" width="6" height="6" rx="1.5" />
    <rect x="15" y="14" width="6" height="6" rx="1.5" />
    <path d="M9 7h3a3 3 0 0 1 3 3v4" />
    <path d="M6 10v4a3 3 0 0 0 3 3h6" />
  </Svg>
);
/** A house: the Home destination. */
export const HomeIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M3 10.5 12 3l9 7.5" />
    <path d="M5 9.5V20a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V9.5" />
    <path d="M10 21v-6h4v6" />
  </Svg>
);
/** Four rounded tiles: the Apps destination. */
export const AppsIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="4" y="4" width="7" height="7" rx="2" />
    <rect x="13" y="4" width="7" height="7" rx="2" />
    <rect x="4" y="13" width="7" height="7" rx="2" />
    <rect x="13" y="13" width="7" height="7" rx="3.5" />
  </Svg>
);
export const SlidesIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="3" y="4" width="18" height="12" rx="2" />
    <path d="M12 16v3M8 20h8" />
  </Svg>
);
/** Writing: a page with a pen across its corner. */
export const WritingIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M13 4H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-6" />
    <path d="M8 16h4M8 12h3" />
    <path d="m18.4 3.6 2 2L13 13l-2.8.8.8-2.8 7.4-7.4Z" />
  </Svg>
);
export const IdeaIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M9 18h6M10 21h4" />
    <path d="M12 3a6 6 0 0 0-3.6 10.8c.7.6 1.1 1.3 1.1 2.2h5c0-.9.4-1.6 1.1-2.2A6 6 0 0 0 12 3Z" />
  </Svg>
);
export const KnowledgeIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M12 3 3 7.5 12 12l9-4.5L12 3Z" />
    <path d="M3 12.5 12 17l9-4.5" />
    <path d="M3 16.5 12 21l9-4.5" />
  </Svg>
);
/*
 * Solid twins of the rail's icons: the rail draws the current destination
 * filled inside its accent pill, the rest as outlines (the way a native nav
 * rail marks where you are). Same grid and stroke as the outlines, so swapping
 * one for the other never shifts its size. Holes are even-odd cut-outs, so they
 * show whatever is behind the icon; shapes with holes skip the stroke, which
 * would otherwise close them.
 */
export const HomeSolidIcon = (p: IconProps) => (
  <Svg {...p}>
    <path
      fill="currentColor"
      stroke="none"
      d="M11.4 2.5a1 1 0 0 1 1.2 0l8.2 6.8c.3.2.4.5.4.8V20a1.5 1.5 0 0 1-1.5 1.5H15v-5.5a1 1 0 0 0-1-1h-4a1 1 0 0 0-1 1v5.5H4.3A1.5 1.5 0 0 1 2.8 20v-9.9c0-.3.1-.6.4-.8Z"
    />
  </Svg>
);
export const ChatSolidIcon = (p: IconProps) => (
  <Svg {...p}>
    <path fill="currentColor" d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z" />
  </Svg>
);
export const SlidesSolidIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect fill="currentColor" x="3" y="4" width="18" height="12" rx="2" />
    <path d="M12 16v3M8 20h8" />
  </Svg>
);
export const WritingSolidIcon = (p: IconProps) => (
  <Svg {...p}>
    <path
      fill="currentColor"
      fillRule="evenodd"
      stroke="none"
      d="M6 3h8.5L20 8.5V19a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2ZM8.2 11.3h5.6v1.4H8.2ZM8.2 15.3h7.6v1.4H8.2Z"
    />
  </Svg>
);
export const AppsSolidIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect fill="currentColor" x="4" y="4" width="7" height="7" rx="2" />
    <rect fill="currentColor" x="13" y="4" width="7" height="7" rx="2" />
    <rect fill="currentColor" x="4" y="13" width="7" height="7" rx="2" />
    <rect fill="currentColor" x="13" y="13" width="7" height="7" rx="3.5" />
  </Svg>
);
export const SlidersSolidIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M4 8h16M4 16h16" />
    <circle fill="currentColor" cx="15" cy="8" r="2.6" />
    <circle fill="currentColor" cx="9" cy="16" r="2.6" />
  </Svg>
);
export const InboxSolidIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M3 13.5 5.6 5.7A1 1 0 0 1 6.5 5h11a1 1 0 0 1 .9.7l2.6 7.8" />
    <path fill="currentColor" d="M3 13.5h5l1.5 2.5h5l1.5-2.5h5V19a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1Z" />
  </Svg>
);
export const WorkflowSolidIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect fill="currentColor" x="3" y="4" width="6" height="6" rx="1.5" />
    <rect fill="currentColor" x="15" y="14" width="6" height="6" rx="1.5" />
    <path d="M9 7h3a3 3 0 0 1 3 3v4" />
    <path d="M6 10v4a3 3 0 0 0 3 3h6" />
  </Svg>
);
export const AgentsSolidIcon = (p: IconProps) => (
  <Svg {...p}>
    <path fill="currentColor" d="M10 3.5 11.6 8 16 9.5 11.6 11 10 15.5 8.4 11 4 9.5 8.4 8Z" />
    <path fill="currentColor" d="M17.5 14.5 18.3 16.7 20.5 17.5 18.3 18.3 17.5 20.5 16.7 18.3 14.5 17.5 16.7 16.7Z" />
  </Svg>
);
export const KnowledgeSolidIcon = (p: IconProps) => (
  <Svg {...p}>
    <path fill="currentColor" d="M12 3 3 7.5 12 12l9-4.5L12 3Z" />
    <path d="M3 12.5 12 17l9-4.5" />
    <path d="M3 16.5 12 21l9-4.5" />
  </Svg>
);
export const SettingsSolidIcon = (p: IconProps) => (
  <Svg {...p}>
    <path
      fill="currentColor"
      fillRule="evenodd"
      stroke="none"
      d="M19.4 15a1.6 1.6 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.6 1.6 0 0 0-2.7 1.1V21a2 2 0 1 1-4 0v-.1A1.6 1.6 0 0 0 6.6 19l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1A1.6 1.6 0 0 0 3 13.4H3a2 2 0 1 1 0-4h.1A1.6 1.6 0 0 0 4.6 6.6l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1A1.6 1.6 0 0 0 9 4.6V4a2 2 0 1 1 4 0v.1A1.6 1.6 0 0 0 17.4 6l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.6 1.6 0 0 0 1.1 2.7H21a2 2 0 1 1 0 4h-.1a1.6 1.6 0 0 0-1.5 1ZM12 9.4a2.6 2.6 0 1 0 0 5.2 2.6 2.6 0 0 0 0-5.2Z"
    />
  </Svg>
);
/** Inbox: a tray, where what ran without you comes back. */
export const InboxIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M3 13.5 5.6 5.7A1 1 0 0 1 6.5 5h11a1 1 0 0 1 .9.7l2.6 7.8V19a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1Z" />
    <path d="M3 13.5h5l1.5 2.5h5l1.5-2.5h5" />
  </Svg>
);
/** Agents: a large spark and a small one, work that goes on by itself. */
export const AgentsIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M10 3.5 11.6 8 16 9.5 11.6 11 10 15.5 8.4 11 4 9.5 8.4 8Z" />
    <path d="M17.5 14.5 18.3 16.7 20.5 17.5 18.3 18.3 17.5 20.5 16.7 18.3 14.5 17.5 16.7 16.7Z" />
  </Svg>
);
/** Artifacts: the things you made, a square, a circle and a triangle. */
export const ArtifactsIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="3.5" y="3.5" width="7.5" height="7.5" rx="1.8" />
    <circle cx="17" cy="7.25" r="3.75" />
    <path d="M7.25 13.5 11 20.5H3.5l3.75-7Z" />
    <rect x="13.25" y="13.5" width="7.25" height="7" rx="3.5" />
  </Svg>
);
export const ArtifactsSolidIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect fill="currentColor" x="3.5" y="3.5" width="7.5" height="7.5" rx="1.8" />
    <circle fill="currentColor" cx="17" cy="7.25" r="3.75" />
    <path fill="currentColor" d="M7.25 13.5 11 20.5H3.5l3.75-7Z" />
    <rect fill="currentColor" x="13.25" y="13.5" width="7.25" height="7" rx="3.5" />
  </Svg>
);
/** A spreadsheet: a grid with a header row. */
export const SheetIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="3.5" y="4" width="17" height="16" rx="2" />
    <path d="M3.5 9.5h17M3.5 14.75h17M9.5 4v16" />
  </Svg>
);
/** A whiteboard: two boxes joined by an arrow, and a sticky note. */
export const BoardIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="3.5" y="4" width="7" height="5.5" rx="1.2" />
    <rect x="3.5" y="14.5" width="7" height="5.5" rx="1.2" />
    <path d="M7 9.5v5" />
    <path d="M14 4h6.5v6.5l-2 2H14Z" />
    <path d="M10.5 17.25H17" />
  </Svg>
);
/** An image: a frame with a sun and a hill. */
export const ImageIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="3.5" y="4.5" width="17" height="15" rx="2" />
    <circle cx="9" cy="10" r="1.6" />
    <path d="m20.5 16-5-5-8.5 8.5" />
  </Svg>
);
/** An animation: a frame with a play mark in it. */
export const MotionIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="3.5" y="4.5" width="17" height="15" rx="2" />
    <path d="M10 9v6l5-3z" />
  </Svg>
);
/** An app window: a frame with a title bar. */
export const WindowIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="3.5" y="4.5" width="17" height="15" rx="2" />
    <path d="M3.5 9h17M7.5 13h4" />
  </Svg>
);

/** A close mark: two crossed strokes. */
/** A clock: Scheduled tasks, and a chat a scheduled run saved. */
export const ClockIcon = (p: IconProps) => (
  <Svg {...p}>
    <circle cx="12" cy="12" r="9" />
    <path d="M12 7v5l3 2" />
  </Svg>
);
export const ClockSolidIcon = (p: IconProps) => (
  <Svg {...p}>
    <circle cx="12" cy="12" r="9" strokeWidth={2.4} />
    <path d="M12 7v5l3 2" strokeWidth={2.4} />
  </Svg>
);
export const CloseIcon = (p: IconProps) => (
  <Svg {...p}>
    <path d="M6 6l12 12M18 6 6 18" />
  </Svg>
);

/** A terminal prompt: the chat's "Commands" picker. */
export const TerminalIcon = (p: IconProps) => (
  <Svg {...p}>
    <rect x="3" y="4" width="18" height="16" rx="2" />
    <path d="m7 9 3 3-3 3" />
    <path d="M12.5 15H17" />
  </Svg>
);
