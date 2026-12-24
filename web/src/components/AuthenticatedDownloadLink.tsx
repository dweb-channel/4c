import { useEffect, useRef, useState, type ComponentProps } from "react";
import { useTranslation } from "react-i18next";
import { readFrameProof } from "../features/connect/protocol";
import { filenameFromContentDisposition } from "../services/api/base";
import { routeFetch, routeState } from "../services/lan/lanRoute";
import { useGroupStore } from "../stores/useGroupStore";
import { useUIStore } from "../stores/useUIStore";
import { classNames } from "../utils/classNames";

const GROUP_BLOB_PATH_RE = /^\/api\/v1\/groups\/([^/]+)\/blobs\/[^/]+$/;

function isSharedGroup(encodedGroupId: string): boolean {
  let groupId: string;
  try {
    groupId = decodeURIComponent(encodedGroupId);
  } catch {
    return false;
  }
  const { groupDoc, groups } = useGroupStore.getState();
  if (groupDoc?.group_id === groupId && groupDoc.shared_group) return true;
  return groups.some((group) => group.group_id === groupId && Boolean(group.shared));
}

function triggerBrowserDownload(href: string, download?: ComponentProps<"a">["download"]) {
  const link = document.createElement("a");
  link.href = href;
  if (typeof download === "string") link.download = download;
  else if (download) link.setAttribute("download", "");
  document.body.appendChild(link);
  link.click();
  link.remove();
}

/** Held in memory until saved, so a larger file is left to the browser's own download. */
const DIRECT_DOWNLOAD_BYTES = 256 * 1024 * 1024;

function isUnavailableStatus(status: number): boolean {
  return status === 404 || status === 410 || status === 502 || status === 503 || status === 504;
}

export type AuthenticatedDownloadLinkProps = ComponentProps<"a"> & {
  /** 固定尺寸图标按钮在加载时原地显示轻量转圈，避免文字撑破按钮。 */
  iconOnly?: boolean;
};

// A navigation download leaves the embedded cookie partition. Fetching the
// authorized resource in the target document preserves its existing session.
// For shared-group blob downloads outside Connect, a click-time HEAD triggers
// on-demand daemon caching without buffering large files in JS or saving 404s.
export function AuthenticatedDownloadLink({
  href,
  download,
  onClick,
  children,
  className,
  iconOnly = false,
  ...props
}: AuthenticatedDownloadLinkProps) {
  const { t } = useTranslation(["layout", "chat"]);
  const [pending, setPending] = useState(false);
  const request = useRef<AbortController | null>(null);
  const lastError = useRef("");
  useEffect(
    () => () => {
      request.current?.abort();
    },
    [],
  );
  return (
    <a
      {...props}
      href={href}
      download={download}
      className={classNames(className, pending && "cursor-wait opacity-75")}
      aria-busy={pending || undefined}
      onClick={(event) => {
        onClick?.(event);
        if (event.defaultPrevented || !href) return;
        const embedded = Boolean(readFrameProof(window.location));
        const url = new URL(href, window.location.href);
        if (url.origin !== window.location.origin) return;
        // The browser's own download would take the public route.
        const direct =
          !embedded && routeState() === "lan" && url.pathname.startsWith("/api/v1/groups/");
        if (embedded) {
          if (!url.pathname.startsWith("/api/v1/groups/")) return;
        } else {
          if (
            event.button !== 0 ||
            event.metaKey ||
            event.ctrlKey ||
            event.shiftKey ||
            event.altKey
          )
            return;
          const match = GROUP_BLOB_PATH_RE.exec(url.pathname);
          if (!direct && (!match || !isSharedGroup(match[1]))) return;
        }
        event.preventDefault();
        if (request.current) return;
        const controller = new AbortController();
        request.current = controller;
        setPending(true);
        void (async () => {
          const response = await routeFetch(url, {
            method: embedded || direct ? "GET" : "HEAD",
            credentials: "same-origin",
            redirect: "error",
            signal: controller.signal,
          }).catch((error: unknown) => {
            if (!embedded && !controller.signal.aborted)
              throw new Error(t("chat:attachmentNotOnDevice"));
            throw error;
          });
          if (!response.ok) {
            throw new Error(
              !embedded && isUnavailableStatus(response.status)
                ? t("chat:attachmentNotOnDevice")
                : t("connect.downloadFailed", { status: response.status }),
            );
          }
          if (controller.signal.aborted) return;
          if (lastError.current) {
            const ui = useUIStore.getState();
            if (ui.errorMsg === lastError.current) ui.dismissError?.();
            lastError.current = "";
          }
          const size = Number(response.headers.get("content-length") ?? Number.NaN);
          if (!embedded && !(direct && size <= DIRECT_DOWNLOAD_BYTES)) {
            void response.body?.cancel();
            triggerBrowserDownload(url.toString(), download);
            return;
          }
          const blob = await response.blob().catch((error: unknown) => {
            if (embedded || controller.signal.aborted) throw error;
            return null;
          });
          if (!blob) {
            // The LAN route went away half way: the browser fetches it over the public one.
            triggerBrowserDownload(url.toString(), download);
            return;
          }
          if (controller.signal.aborted) return;
          // A file to save, never a page of this origin, whatever the host calls it.
          const objectUrl = URL.createObjectURL(
            new Blob([blob], { type: "application/octet-stream" }),
          );
          triggerBrowserDownload(
            objectUrl,
            typeof download === "string"
              ? download
              : filenameFromContentDisposition(
                  response.headers.get("content-disposition") ?? "",
                  "download",
                ),
          );
          window.setTimeout(() => URL.revokeObjectURL(objectUrl), 30000);
        })()
          .catch((error: unknown) => {
            if (!controller.signal.aborted) {
              const message = error instanceof Error ? error.message : t("connectionFailed");
              lastError.current = message;
              useUIStore.getState().showError(message);
            }
          })
          .finally(() => {
            request.current = null;
            if (!controller.signal.aborted) setPending(false);
          });
      }}
    >
      {pending && iconOnly ? (
        <>
          <span
            aria-hidden="true"
            className="inline-block h-3.5 w-3.5 animate-spin rounded-full border-[1.5px] border-current border-t-transparent"
          />
          <span className="sr-only" role="status">
            {t("connect.downloading")}
          </span>
        </>
      ) : (
        <>
          {children}
          {pending ? (
            <span className="ml-1 shrink-0 whitespace-nowrap text-xs" role="status">
              {t("connect.downloading")}
            </span>
          ) : null}
        </>
      )}
    </a>
  );
}
