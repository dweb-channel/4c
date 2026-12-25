import { useCallback, useMemo, useState } from "react";
import { FileIcon } from "../../components/Icons";
import { disambiguateGroupLabels } from "../../pages/chat/chatMentionSuggestions";
import {
  chetAttachmentUrl,
  type ChetAttachment,
  type ChetGroupContext,
} from "../../services/api/chet";
import { useGroupStore } from "../../stores";
import {
  useAttachmentPreviewStore,
  type AttachmentPreviewItem,
} from "../../stores/useAttachmentPreviewStore";
import { classNames } from "../../utils/classNames";
import { safeAttachmentFilename } from "../../utils/messageAttachmentLinks";
import { chetPreviewPanelGroupId } from "./chetDraftAttachments";
import { useChetScope } from "./chetScope";
import { formatAttachmentSize } from "./chetText";

/** Renders clickable (when listed locally) or static chips for Groups linked to a Chet request. */
export function ChetRequestGroupChips({
  groups,
  onOpenGroup,
}: {
  groups: readonly ChetGroupContext[];
  onOpenGroup?: (groupId: string) => void;
}) {
  const knownGroups = useGroupStore((state) => state.groups);
  const knownById = useMemo(
    () => new Map(knownGroups.map((group) => [String(group.group_id || "").trim(), group])),
    [knownGroups],
  );
  // Only disambiguate duplicates within this message's own Group list; keep old unknown Groups as-is.
  const qualifiers = useMemo(
    () =>
      disambiguateGroupLabels(
        groups.map((group) => {
          const meta = knownById.get(group.group_id);
          return {
            groupId: group.group_id,
            label: group.group_title?.trim() || group.group_id,
            scopeUrl: meta?.active_scope_url,
            known: Boolean(meta),
          };
        }),
        { onlyWhenDuplicateName: true, fallbackIdOnUnknownDir: false },
      ),
    [groups, knownById],
  );
  if (!groups.length) return null;
  return (
    <div className="mt-1.5 flex flex-wrap gap-1.5" data-chet-request-groups>
      {groups.map((group) => {
        const label = group.group_title?.trim() || group.group_id;
        const qualifier = qualifiers.get(group.group_id);
        const accessibleName = qualifier ? `${label} (${qualifier})` : label;
        const canOpen = Boolean(onOpenGroup && knownById.has(group.group_id));
        const chipContent = (
          <>
            <span aria-hidden="true" className="opacity-65">
              @
            </span>
            <span className="max-w-[14rem] truncate">{label}</span>
            {qualifier ? (
              <span
                data-chet-group-chip-qualifier={group.group_id}
                className="max-w-[7rem] shrink-0 truncate font-normal text-[var(--color-text-muted)]"
              >
                {qualifier}
              </span>
            ) : null}
          </>
        );
        if (canOpen) {
          return (
            <button
              key={group.group_id}
              type="button"
              data-chet-group-chip={group.group_id}
              onClick={() => onOpenGroup?.(group.group_id)}
              title={accessibleName}
              className="inline-flex max-w-full items-baseline gap-1 rounded-md border border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)]/80 px-2 py-0.5 text-[11px] font-medium leading-4 text-[var(--color-text-secondary)] transition-colors hover:border-[var(--color-border-focus)] hover:text-[var(--color-text-primary)]"
            >
              {chipContent}
            </button>
          );
        }
        return (
          <span
            key={group.group_id}
            data-chet-group-chip={group.group_id}
            title={accessibleName}
            className="inline-flex max-w-full items-baseline gap-1 rounded-md border border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)]/50 px-2 py-0.5 text-[11px] leading-4 text-[var(--color-text-muted)]"
          >
            {chipContent}
          </span>
        );
      })}
    </div>
  );
}

/** Raster MIME types that the backend serves inline; all other types are served as downloads. */
const INLINE_CHET_IMAGE_MIMES = new Set([
  "image/png",
  "image/jpeg",
  "image/gif",
  "image/webp",
  "image/bmp",
  "image/avif",
]);

function isInlineChetImage(attachment: ChetAttachment): boolean {
  const raw = String(attachment.mime_type || "");
  const mime = raw.split(";", 1)[0]?.trim().toLowerCase() || "";
  return INLINE_CHET_IMAGE_MIMES.has(mime);
}

function attachmentFailureKey(attachment: ChetAttachment, index: number): string {
  return `${attachment.sha256 || attachment.path}:${index}`;
}

/** Renders sent Chet attachments: clickable raster image thumbnails (opening AttachmentLightbox) and file downloads. */
export function ChetRequestAttachments({
  requestId,
  attachments,
  hasText,
}: {
  requestId: string;
  attachments: readonly ChetAttachment[];
  hasText: boolean;
}) {
  const further = useChetScope();
  const chetId = further?.id;
  const previewGroupId = chetPreviewPanelGroupId(chetId);
  const messageKey = `chet-request:${requestId}`;
  const [failedImages, setFailedImages] = useState<Record<string, true>>({});

  const markImageFailed = useCallback((key: string) => {
    setFailedImages((prev) => (prev[key] ? prev : { ...prev, [key]: true }));
  }, []);

  const canRenderInline = useCallback(
    (attachment: ChetAttachment, index: number) =>
      isInlineChetImage(attachment) && !failedImages[attachmentFailureKey(attachment, index)],
    [failedImages],
  );

  const previewItems = useMemo<AttachmentPreviewItem[]>(() => {
    const list: AttachmentPreviewItem[] = [];
    attachments.forEach((attachment, index) => {
      if (!canRenderInline(attachment, index)) return;
      const title = attachment.title?.trim() || attachment.path.split("/").pop() || "image";
      const directUrl = chetAttachmentUrl(attachment.sha256, chetId, { filename: title });
      const downloadUrl = chetAttachmentUrl(attachment.sha256, chetId, {
        download: true,
        filename: title,
      });
      list.push({
        title,
        resource: {
          kind: "attachment",
          messageKey,
          eventId: requestId,
          index,
          blobGroupId: previewGroupId,
          blobPath: attachment.path,
          directUrl,
          downloadUrl,
          media: "image",
          isSvg: false,
        },
      });
    });
    return list;
  }, [attachments, canRenderInline, chetId, messageKey, previewGroupId, requestId]);

  if (!attachments.length) return null;

  const images = attachments
    .map((attachment, index) => ({ attachment, index }))
    .filter(({ attachment, index }) => canRenderInline(attachment, index));
  const files = attachments
    .map((attachment, index) => ({ attachment, index }))
    .filter(({ attachment, index }) => !canRenderInline(attachment, index));

  return (
    <div
      data-chet-request-attachments
      className={classNames("flex flex-col gap-2", hasText ? "mt-2" : "mt-1")}
    >
      {images.length > 0 ? (
        <div className="flex flex-wrap gap-2">
          {images.map(({ attachment, index }) => {
            const title = attachment.title?.trim() || attachment.path.split("/").pop() || "image";
            const src = chetAttachmentUrl(attachment.sha256, chetId, { filename: title });
            const failureKey = attachmentFailureKey(attachment, index);
            return (
              <button
                key={`${attachment.sha256 || attachment.path}-${index}`}
                type="button"
                data-chet-attachment-image={attachment.sha256}
                onClick={() =>
                  useAttachmentPreviewStore
                    .getState()
                    .view(previewGroupId, messageKey, previewItems, index)
                }
                title={title}
                className="group relative overflow-hidden rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
              >
                <img
                  src={src}
                  alt={title}
                  loading="lazy"
                  onError={() => markImageFailed(failureKey)}
                  className="block max-h-44 max-w-[220px] object-cover transition-transform duration-150 group-hover:scale-[1.02]"
                />
              </button>
            );
          })}
        </div>
      ) : null}
      {files.length > 0 ? (
        <div className="flex flex-wrap gap-1.5">
          {files.map(({ attachment, index }) => {
            const title = attachment.title?.trim() || attachment.path.split("/").pop() || "file";
            const downloadHref = chetAttachmentUrl(attachment.sha256, chetId, {
              download: true,
              filename: title,
            });
            const sizeLabel = formatAttachmentSize(attachment.bytes);
            return (
              <a
                key={`${attachment.sha256 || attachment.path}-${index}`}
                href={downloadHref}
                download={safeAttachmentFilename(title, "file")}
                data-chet-attachment-file={attachment.sha256}
                title={title}
                className="inline-flex max-w-full items-center gap-1.5 rounded-md border border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)]/80 px-2.5 py-1 text-xs leading-4 text-[var(--color-text-secondary)] no-underline transition-colors hover:border-[var(--color-border-focus)] hover:text-[var(--color-text-primary)]"
              >
                <FileIcon
                  size={13}
                  aria-hidden="true"
                  className="flex-none text-[var(--color-text-muted)]"
                />
                <span className="max-w-[14rem] truncate text-[var(--color-text-primary)]">
                  {title}
                </span>
                {sizeLabel ? (
                  <span className="flex-none tabular-nums text-[var(--color-text-muted)]">
                    {sizeLabel}
                  </span>
                ) : null}
              </a>
            );
          })}
        </div>
      ) : null}
    </div>
  );
}
