import type { ReactNode } from "react";

const icon = (size: number, children: ReactNode) => (
  <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true">
    {children}
  </svg>
);

export const Logo = ({ size = 26 }: { size?: number }) => (
  <svg width={size} height={size} viewBox="0 0 96 96" aria-hidden="true">
    <rect width="96" height="96" rx="21" fill="#FFB938" />
    <g transform="rotate(-55 48 48)">
      <path d="M12 45A29 29 0 0 1 70 45Z" fill="#271A15" />
      <path d="M26 51A29 29 0 0 0 84 51Z" fill="#0B6A60" />
    </g>
  </svg>
);

export const PreviousKey = () => icon(16, <path d="M4 3v10M13 3L6 8l7 5z" />);
export const NextKey = () => icon(16, <path d="M12 3v10M3 3l7 5-7 5z" />);
export const Back = () => icon(16, <path d="M10 3L5 8l5 5" />);
export const Forward = () => icon(16, <path d="M6 3l5 5-5 5" />);
export const Play = () => icon(16, <path d="M4 2.5l10 5.5-10 5.5z" fill="currentColor" stroke="none" />);
export const Pause = () => icon(16, <path d="M4 3h3v10H4zM9 3h3v10H9z" fill="currentColor" stroke="none" />);
export const Undo = () => icon(16, <path d="M6 3L2.5 6.5 6 10M3 6.5h6.5a3.5 3.5 0 0 1 0 7H6" />);
export const Redo = () => icon(16, <path d="M10 3l3.5 3.5L10 10M13 6.5H6.5a3.5 3.5 0 0 0 0 7H10" />);
export const Picture = () => icon(16, <path d="M2 3h12v10H2zM2 11l3.5-3.5 3 3 2-2L14 11.5M10.5 5.5h.01" strokeLinejoin="round" />);
export const Swap = () => icon(16, <path d="M2 5.5h11M10 2.5l3 3-3 3M14 10.5H3M6 7.5l-3 3 3 3" />);
export const Loud = () => icon(16, <path d="M2 6h2.5L8 3v10L4.5 10H2zM10.5 5.5a3.5 3.5 0 0 1 0 5M12.5 3.5a6.4 6.4 0 0 1 0 9" strokeLinejoin="round" />);
export const Muted = () => icon(16, <path d="M2 6h2.5L8 3v10L4.5 10H2zM10.5 6l4 4M14.5 6l-4 4" strokeLinejoin="round" />);
export const Note = () => icon(16, <path d="M6 12.5V3.5l7-1.5v9M6 12.5a2 1.6 0 1 1-4 0 2 1.6 0 0 1 4 0zM13 11a2 1.6 0 1 1-4 0 2 1.6 0 0 1 4 0z" />);
export const Cross = () => icon(12, <path d="M2 2l8 8M10 2l-8 8" />);
export const Plus = () => icon(12, <path d="M6 1v10M1 6h10" />);
export const Minus = () => icon(12, <path d="M1 6h10" />);
export const Square = () => icon(12, <rect x="1.5" y="1.5" width="9" height="9" />);
export const Chevron = () => icon(12, <path d="M2 4l4 4 4-4" />);
export const Gear = () =>
  icon(16, <path d="M2 4.5h7M12 4.5h2M2 11.5h2M7 11.5h7M10.5 2.8v3.4M5.5 9.8v3.4" />);
export const Arrow = () => (
  <svg width="18" height="12" viewBox="0 0 18 12" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true">
    <path d="M1 6h15M11 1l5 5-5 5" />
  </svg>
);
export const Grip = () => (
  <svg width="12" height="20" viewBox="0 0 12 20" fill="var(--dash)" aria-hidden="true">
    {[4, 10, 16].flatMap((y) => [3, 9].map((x) => <circle key={`${x}${y}`} cx={x} cy={y} r="1.5" />))}
  </svg>
);
export const Alert = () =>
  icon(18, <path d="M9 2l8 14H1zM9 7v4M9 13v1" strokeLinejoin="round" />);
export const Replay = () => (
  <svg width="22" height="22" viewBox="0 0 22 22" fill="none" stroke="var(--thread)" strokeWidth="1.6" aria-hidden="true">
    <path d="M3 11a8 8 0 1 0 3-6.2M3 3v4h4" />
  </svg>
);
