import type { ReactNode } from "react";
import { Tabs, TabsIndicator, TabsList, TabsPanel, TabsTab } from "@ui-sdk/react/tabs";
import { classNames } from "../../utils/classNames";

export type PillTabItem<Value extends string> = {
  id: Value;
  label: ReactNode;
  content: ReactNode;
  panelClassName?: string;
};

/**
 * 基于 @ui-sdk/react/tabs 的紧凑胶囊二级标签页。
 * 面板默认 keepMounted，确保切换子页时不丢失未保存表单草稿。
 */
export function PillTabs<Value extends string>({
  ariaLabel,
  idBase,
  value,
  onChange,
  items,
  className,
}: {
  ariaLabel: string;
  idBase: string;
  value: Value;
  onChange: (value: Value) => void;
  items: readonly PillTabItem<Value>[];
  className?: string;
}) {
  return (
    <Tabs
      value={value}
      onValueChange={(next) => {
        if (next) onChange(next as Value);
      }}
      className={classNames("min-w-0", className)}
    >
      <div className="overflow-x-auto scrollbar-hide">
        <TabsList
          aria-label={ariaLabel}
          data-pill-tabs
          className="relative isolate inline-flex items-center gap-0.5 rounded-[10px] border-0 bg-[var(--glass-tab-bg)] p-[3px]"
        >
          <TabsIndicator className="pointer-events-none rounded-lg bg-[var(--color-bg-primary)] shadow-[0_1px_2px_rgba(24,24,27,0.08),0_0_0_1px_rgba(24,24,27,0.04)] dark:bg-white/14" />
          {items.map((item) => (
            <TabsTab
              key={item.id}
              id={`${idBase}-tab-${item.id}`}
              value={item.id}
              className="relative z-10 min-h-8 shrink-0 whitespace-nowrap rounded-lg border-0 bg-transparent px-3 py-1 text-[13px] font-medium text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-primary)] data-[selected]:font-semibold data-[selected]:text-[var(--color-text-primary)] dark:data-[selected]:text-white pointer-coarse:min-h-10"
            >
              {item.label}
            </TabsTab>
          ))}
        </TabsList>
      </div>
      <div className="min-w-0 pt-4">
        {items.map((item) => (
          <TabsPanel
            key={item.id}
            id={`${idBase}-${item.id}-panel`}
            value={item.id}
            keepMounted
            className={classNames("min-w-0 p-0", item.panelClassName)}
          >
            {item.content}
          </TabsPanel>
        ))}
      </div>
    </Tabs>
  );
}
