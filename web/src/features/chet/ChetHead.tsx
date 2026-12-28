import { classNames } from "../../utils/classNames";

type Grid = 16 | 32;

const SPIRIT_BODY_PATH =
  "M32 12.5C35.2 12.5 36.8 15.2 39.4 17.2C46 22.4 49.5 28.5 49.5 36C49.5 44.8 42.1 50.5 32 50.5C21.9 50.5 14.5 44.8 14.5 36C14.5 26.8 21.5 19.3 28.5 14.8C29.8 14 30.6 12.5 32 12.5Z";

type EyeSpec = { shiftX?: number; shiftY?: number; leftShut?: boolean; rightShut?: boolean };

function renderEye(left: number, shiftY: number, shut: boolean) {
  if (shut) {
    return (
      <rect
        x={left - 0.3}
        y={33.1 + shiftY}
        width={6.4}
        height={2.4}
        rx={1.2}
        fill="var(--chet-eye-fill, #FFF3D6)"
      />
    );
  }
  return (
    <rect
      x={left}
      y={29.2 + shiftY}
      width={5.8}
      height={9.5}
      rx={2.9}
      fill="var(--chet-eye-fill, #FFF3D6)"
    />
  );
}

const EYE_FRAMES: readonly { name: string; spec: EyeSpec }[] = [
  { name: "rest", spec: {} },
  { name: "blink", spec: { leftShut: true, rightShut: true } },
  { name: "work", spec: { shiftX: -2.6 } },
  { name: "glance", spec: { shiftX: 2.6 } },
  { name: "think", spec: { shiftY: -2.6 } },
  { name: "wink", spec: { rightShut: true } },
];

/**
 * Chet's smooth warm ink-drop spirit mascot conveys live activity directly: idle holds a calm
 * gaze, while working animates through natural blinks, glances, upward thinking, a subtle wink,
 * and a gentle bob (previewShell.css). Respects reduced motion by holding the still frame.
 */
export function ChetHead({
  size,
  working = false,
  className,
}: {
  size: Grid;
  working?: boolean;
  className?: string;
}) {
  return (
    <svg
      viewBox="0 0 64 64"
      width={size}
      height={size}
      fill="none"
      aria-hidden="true"
      focusable="false"
      className={classNames("chet-head flex-none", className)}
      data-chet-head={working ? "working" : "idle"}
    >
      <circle
        cx="32"
        cy="32"
        r="30"
        fill="var(--chet-badge-bg, #FAF8F3)"
        stroke="var(--chet-badge-ring, rgba(29, 29, 27, 0.085))"
        strokeWidth="1.6"
      />
      <path
        d={SPIRIT_BODY_PATH}
        fill="var(--chet-body-fill, #232320)"
        stroke="var(--chet-body-stroke, transparent)"
        strokeWidth="0.9"
      />
      <ellipse
        cx="25.8"
        cy="21"
        rx="6.4"
        ry="2.5"
        transform="rotate(-22 25.8 21)"
        fill="#FFFFFF"
        fillOpacity="0.15"
      />
      <circle cx="19.8" cy="39.6" r="2.2" fill="#E88B6B" fillOpacity="0.28" />
      <circle cx="44.2" cy="39.6" r="2.2" fill="#E88B6B" fillOpacity="0.28" />
      {EYE_FRAMES.map(({ name, spec }) => {
        const dx = spec.shiftX ?? 0;
        const dy = spec.shiftY ?? 0;
        return (
          <g key={name} data-frame={name}>
            {renderEye(22.4 + dx, dy, Boolean(spec.leftShut))}
            {renderEye(35.8 + dx, dy, Boolean(spec.rightShut))}
          </g>
        );
      })}
    </svg>
  );
}
