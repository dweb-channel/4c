import { useMemo } from "react";
import { buildQrSvgData } from "./qrMatrixUtils";

/** 白底静区高清矢量二维码，供伴侣配对弹窗与一键连接手机向导共用。 */
export function QrMatrixSvg({
  value,
  label,
  expired,
  sizeClassName = "h-48 w-48 sm:h-52 sm:w-52",
}: {
  value: string;
  label: string;
  expired: boolean;
  sizeClassName?: string;
}) {
  const svg = useMemo(() => buildQrSvgData(value), [value]);
  if (!svg) return null;
  return (
    <div
      className={`inline-flex items-center justify-center rounded-xl border border-black/10 bg-white p-3 shadow-sm transition-opacity ${
        expired ? "opacity-35" : ""
      }`}
    >
      <svg
        role="img"
        aria-label={label}
        viewBox={`0 0 ${svg.size} ${svg.size}`}
        shapeRendering="crispEdges"
        className={sizeClassName}
        data-companion-qr-svg
      >
        <rect width={svg.size} height={svg.size} fill="#ffffff" />
        <path d={svg.path} fill="#111827" />
      </svg>
    </div>
  );
}
