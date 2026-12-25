import type { ReactNode } from "react";
import { classNames } from "../../utils/classNames";

export interface SmoothDisclosureProps {
  open: boolean;
  children: ReactNode;
  className?: string;
  innerClassName?: string;
}

/**
 * 纯 CSS `grid-template-rows: 0fr → 1fr` 平滑高度展开/收起容器（160ms ease-out）。
 * 关闭态通过 `overflow-hidden`、`aria-hidden` 与 `inert` 阻断焦点落入隐藏区域，
 * 同时兼容虚拟列表 `ResizeObserver` 过渡结束后的精确行高测量，并遵守 `prefers-reduced-motion`。
 */
export function SmoothDisclosure({
  open,
  children,
  className,
  innerClassName,
}: SmoothDisclosureProps) {
  return (
    <div
      data-smooth-disclosure={open ? "open" : "closed"}
      aria-hidden={!open || undefined}
      inert={!open || undefined}
      className={classNames(
        "grid transition-[grid-template-rows,opacity] duration-[160ms] ease-out motion-reduce:transition-none",
        open ? "grid-rows-[1fr] opacity-100" : "pointer-events-none grid-rows-[0fr] opacity-0",
        className,
      )}
    >
      <div className={classNames("min-h-0 overflow-hidden", innerClassName)}>{children}</div>
    </div>
  );
}
