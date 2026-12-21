import { Bot } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "../../components/ui/button";
import type { SharedGroupAgent } from "../../types";
import type { SharedGroupSummary, SharedMember } from "./sharedGroupApi";

/** 共享组成员名单：每位成员下方列出他带进来的 Agent。 */
export function SharedMemberList({
  summary,
  busy,
  onRemove,
}: {
  summary: SharedGroupSummary;
  busy: boolean;
  onRemove: (member: SharedMember) => void;
}) {
  const { t } = useTranslation("layout");
  const members = summary.members ?? [];
  const active = members.filter((member) => !member.removed);
  // 旧服务不返回 agents，此时不知道对方有没有 Agent，不显示「没有」。
  const known = Array.isArray(summary.agents);
  const agents = (summary.agents ?? []).filter((agent) => agent.enabled);
  const canRemove = !!summary.owner && !summary.read_only;
  const alone = canRemove && active.length <= 1;

  return (
    <section aria-labelledby="shared-members" className="space-y-2">
      <h3 id="shared-members" className="text-sm font-semibold">
        {t("shared.members", { count: active.length })}
      </h3>
      <ul className="space-y-3">
        {members.map((member) => {
          const self = member.handle === summary.handle;
          const own = agents.filter((agent) => agent.handle === member.handle);
          return (
            <li key={member.handle} className="text-sm">
              <div className="flex min-h-7 items-center gap-2">
                <span
                  aria-hidden="true"
                  className="grid h-6 w-6 shrink-0 place-items-center rounded-full bg-[var(--glass-tab-bg)] text-xs font-medium uppercase text-[var(--color-text-secondary)]"
                >
                  {Array.from(member.name || member.handle)[0]}
                </span>
                <div className="flex min-w-0 flex-col sm:flex-row sm:items-center sm:gap-2">
                  <span
                    title={member.name || member.handle}
                    className={
                      member.removed
                        ? "truncate text-[var(--color-text-muted)] line-through"
                        : "truncate font-medium"
                    }
                  >
                    {member.name || member.handle}
                  </span>
                  {/* 成员名可重名，名字和 handle 不同时直接显示 handle，便于认人。 */}
                  {member.name && member.name !== member.handle && (
                    <span className="shrink-0 font-mono text-xs text-[var(--color-text-secondary)]">
                      user:{member.handle}
                    </span>
                  )}
                </div>
                {self && (
                  <span className="shrink-0 text-xs text-[var(--color-text-muted)]">
                    {t("shared.you")}
                  </span>
                )}
                {member.owner && (
                  <span className="shrink-0 rounded bg-[var(--glass-tab-bg)] px-1.5 text-xs">
                    {t("shared.owner")}
                  </span>
                )}
                {canRemove && !member.owner && !member.removed && (
                  <Button
                    size="sm"
                    variant="ghost"
                    className="ml-auto shrink-0"
                    disabled={busy}
                    onClick={() => onRemove(member)}
                  >
                    {t("shared.remove")}
                  </Button>
                )}
              </div>
              {!member.removed && (own.length > 0 || (known && !self)) && (
                <ul className="mt-1 space-y-1 pl-8">
                  {own.length > 0 ? (
                    own.map((agent) => <AgentRow key={agent.id} agent={agent} />)
                  ) : (
                    <li className="text-xs text-[var(--color-text-muted)]">
                      {t("shared.noAgents")}
                    </li>
                  )}
                </ul>
              )}
            </li>
          );
        })}
      </ul>
      {alone && (
        <p className="text-xs text-[var(--color-text-secondary)]">{t("shared.aloneHint")}</p>
      )}
    </section>
  );
}

function AgentRow({ agent }: { agent: SharedGroupAgent }) {
  const title = agent.title && agent.title !== agent.id ? agent.title : "";
  return (
    <li className="flex min-w-0 items-center gap-1.5 text-xs text-[var(--color-text-secondary)]">
      <Bot aria-hidden="true" size={14} className="shrink-0" />
      {title && <span className="truncate text-[var(--color-text-primary)]">{title}</span>}
      <span
        className={`truncate font-mono ${title ? "text-[var(--color-text-muted)]" : "text-[var(--color-text-primary)]"}`}
      >
        {agent.id}
      </span>
    </li>
  );
}
