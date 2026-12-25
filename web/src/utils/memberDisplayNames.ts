import type { Actor, SharedGroupAgent, SharedGroupPerson } from "../types";

type Member = Pick<Actor, "id" | "title">;

export type SharedDisplayGroup = {
  handle?: string;
  people?: readonly SharedGroupPerson[];
  agents?: readonly SharedGroupAgent[];
};

export function memberLabel(member: Member): string {
  return member.title?.trim().replace(/\s+/g, " ") || member.id;
}

/** 仅用于前端展示：统一返回成员名称（title || id），不拼接 ID 前后缀。 */
export function memberDisplayNames(members: readonly Member[]): Map<string, string> {
  const labels = new Map<string, string>();
  for (const member of members) {
    if (!member.id) continue;
    labels.set(member.id, memberLabel(member));
  }
  return labels;
}

/**
 * 共享群聊统一名称表（仅用于前端显示，不改底层地址）：
 * 将本机 actors、远端共享 agents 与共享真人成员（含已移出成员以保留旧记录署名）
 * 按 ID 去重后统一映射为展示名称。
 */
export function sharedGroupDisplayNames(
  actors: readonly Member[],
  shared: SharedDisplayGroup | null | undefined,
): Map<string, string> {
  if (!shared) return memberDisplayNames(actors);

  const merged: Member[] = [];
  const seen = new Set<string>();
  const push = (id: string, title?: string) => {
    if (!id || seen.has(id)) return;
    seen.add(id);
    merged.push({ id, title });
  };

  for (const actor of actors) push(actor.id, actor.title);
  for (const agent of shared.agents ?? []) push(agent.id, agent.title);
  for (const person of shared.people ?? []) {
    const handle = String(person.handle || "").trim();
    if (!handle) continue;
    push(`user:${handle}`, String(person.name || "").trim() || handle);
  }
  return memberDisplayNames(merged);
}
