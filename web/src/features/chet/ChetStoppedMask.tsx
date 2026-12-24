import { useTranslation } from "react-i18next";
import { cn } from "../../lib/utils";
import { ChetLifecycleKey } from "./ChetLifecycleKey";
import { useChetName } from "./chetScope";
import type { ChetConversation } from "./useChetConversation";

/**
 * Dims the conversation of a stopped Chet and holds its Launch key. It takes no pointer itself, so
 * the history under it still scrolls; it fades both ways.
 */
export function ChetStoppedMask({ chet, shown }: { chet: ChetConversation; shown: boolean }) {
  const { t } = useTranslation("modals");
  const name = useChetName();
  return (
    <div
      data-chet-stopped-mask={shown || undefined}
      inert={!shown}
      className={cn(
        "pointer-events-none absolute inset-0 z-10 flex flex-col items-center justify-center gap-4 bg-black/60 px-6 text-center transition-[opacity,visibility] duration-200 motion-reduce:transition-none",
        shown ? "visible opacity-100" : "invisible opacity-0",
      )}
    >
      {shown ? (
        <>
          <p
            className={cn(
              "text-sm font-medium text-white",
              // Starting: the key says so; its place is kept so the key does not move.
              chet.lifecycleAction === "start" && "invisible",
            )}
            role="status"
          >
            {t("chet.lifecycle.stoppedTitle", { name })}
          </p>
          <ChetLifecycleKey
            chet={chet}
            size="default"
            className="pointer-events-auto min-w-28 !bg-white !text-black hover:!bg-white/90 max-sm:min-h-11"
          />
        </>
      ) : null}
    </div>
  );
}
