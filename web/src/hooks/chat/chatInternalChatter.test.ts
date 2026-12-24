import { describe, expect, it } from "vite-plus/test";
import type { LedgerEvent } from "../../types";
import {
  collapseInternalAgentChatter,
  countInternalAgentChatter,
  findChatterGroupIdForEvent,
  formatInternalChatterParticipants,
  formatInternalChatterTooltip,
  isInternalAgentChatter,
  summarizeInternalChatter,
} from "./chatInternalChatter";

function msg(
  id: string,
  by: string,
  to: string[],
  extra?: Partial<LedgerEvent> & { dataExtra?: Record<string, unknown> },
): LedgerEvent {
  return {
    id,
    ts: `2026-12-23T11:00:0${id.slice(-1)}Z`,
    kind: "chat.message",
    group_id: "g1",
    by,
    data: { text: `msg ${id}`, to, ...(extra?.dataExtra ?? {}) },
    ...extra,
  };
}

describe("chatInternalChatter", () => {
  it("classifies pure agent-to-agent messages as internal chatter and keeps user/broadcast/question messages visible", () => {
    expect(isInternalAgentChatter(msg("1", "claude-1", ["design"]))).toBe(true);
    expect(isInternalAgentChatter(msg("2", "design", ["claude-1", "agy"]))).toBe(true);
    expect(isInternalAgentChatter(msg("3", "user", ["claude-1"]))).toBe(false);
    expect(isInternalAgentChatter(msg("4", "design", ["user"]))).toBe(false);
    expect(isInternalAgentChatter(msg("5", "design", ["@user"]))).toBe(false);
    expect(isInternalAgentChatter(msg("6", "claude-1", ["@all"]))).toBe(false);
    expect(isInternalAgentChatter(msg("7", "claude-1", []))).toBe(false);
    expect(
      isInternalAgentChatter(
        msg("8", "claude-1", ["design"], { dataExtra: { question: { v: 1, prompt: "pick one" } } }),
      ),
    ).toBe(false);
    expect(isInternalAgentChatter(msg("9", "claude-1", ["design"], { _streaming: true }))).toBe(
      false,
    );
    // 纯 Agent 跨群/跨设备互发纳入内部协作折叠，避免刷屏主聊天流。
    expect(
      isInternalAgentChatter(
        msg("10", "claude-1", ["tibo"], {
          dataExtra: { dst_group_id: "g2", dst_group_title: "Dispatch", dst_to: ["tibo"] },
        }),
      ),
    ).toBe(true);
    expect(
      isInternalAgentChatter(
        msg("11", "connect:12D3KooWJ88grhDGasQ6CHSBhYzzz", ["waterbang"], {
          dataExtra: {
            src_instance_id: "inst-2",
            src_group_id: "g_dispatch",
            src_group_title: "Dispatch",
            connect_message: { sender: { id: "tibo", generation: "1" } },
          },
        }),
      ),
    ).toBe(true);
    expect(
      isInternalAgentChatter(
        msg("12", "group_bridge:g_other", ["waterbang"], {
          dataExtra: { src_group_id: "g_other", source_platform: "group_bridge_session" },
        }),
      ),
    ).toBe(true);
    expect(isInternalAgentChatter(msg("13", "g2::worker", ["claude-1"]))).toBe(true);
    expect(
      isInternalAgentChatter(
        msg("14", "claude-1", ["design"], { dataExtra: { dst_instance_id: "inst-remote" } }),
      ),
    ).toBe(true);
    // 跨群但涉及人类用户（发给 user/@all 或人类发出）、共享工作组真人（sg）、外部 IM 平台（如钉钉）不得折叠。
    expect(
      isInternalAgentChatter(
        msg("14b", "claude-1", ["user"], { dataExtra: { dst_group_id: "g2", dst_to: ["tibo"] } }),
      ),
    ).toBe(false);
    expect(
      isInternalAgentChatter(
        msg("14c", "claude-1", ["tibo"], { dataExtra: { dst_group_id: "g2", dst_to: ["@all"] } }),
      ),
    ).toBe(false);
    expect(
      isInternalAgentChatter(
        msg("14d", "user", ["tibo"], { dataExtra: { dst_group_id: "g2", dst_to: ["tibo"] } }),
      ),
    ).toBe(false);
    expect(
      isInternalAgentChatter(
        msg("14e", "connect:12D3KooWJ88grhDGasQ6CHSBhYzzz", ["waterbang"], {
          dataExtra: {
            src_instance_id: "inst-2",
            src_group_id: "g_dispatch",
            connect_message: { sender: { id: "user" } },
          },
        }),
      ),
    ).toBe(false);
    // 共享工作组（sg）中：真人发言、公屏群聊（group_chat）、发给本人或 @all 一律保持展开；
    // 纯 Agent 互发以及 Agent 发给其他真人的非本人旁路汇报纳入折叠。
    expect(
      isInternalAgentChatter(
        msg("15a", "user:mumudemacb", ["mumu-agent"], {
          dataExtra: { sg: { author: "mumudemacb", seq: 1, wire_group: "g_shared" } },
        }),
      ),
    ).toBe(false);
    expect(
      isInternalAgentChatter(
        msg("15b", "mumu-agent", ["dev-expert"], {
          dataExtra: {
            group_chat: true,
            sg: { author: "mumudemacb", seq: 2, wire_group: "g_shared" },
          },
        }),
      ),
    ).toBe(false);
    expect(
      isInternalAgentChatter(
        msg("15c", "mumu-agent", ["user"], {
          dataExtra: { sg: { author: "mumudemacb", seq: 3, wire_group: "g_shared" } },
        }),
      ),
    ).toBe(false);
    expect(
      isInternalAgentChatter(
        msg("15d", "mumu-agent", ["@all"], {
          dataExtra: { sg: { author: "mumudemacb", seq: 4, wire_group: "g_shared" } },
        }),
      ),
    ).toBe(false);
    expect(
      isInternalAgentChatter(
        msg("15e", "mumu-agent", ["dev-expert"], {
          dataExtra: { sg: { author: "mumudemacb", seq: 5, wire_group: "g_shared" } },
        }),
      ),
    ).toBe(true);
    expect(
      isInternalAgentChatter(
        msg("15f", "mumu-agent", ["user:mumudemacb"], {
          dataExtra: { sg: { author: "mumudemacb", seq: 6, wire_group: "g_shared" } },
        }),
      ),
    ).toBe(true);
    expect(
      isInternalAgentChatter(
        msg("16", "remote-user", ["claude-1"], { dataExtra: { source_platform: "dingtalk" } }),
      ),
    ).toBe(false);
  });

  it("folds shared-group sideband agent segments with readable shared participant names", () => {
    const events = [
      msg("s1", "user:mumudemacb", ["mumu-agent"], {
        dataExtra: {
          text: "请部署阶段 1",
          sg: { author: "mumudemacb", seq: 1, wire_group: "g_shared" },
        },
      }),
      msg("s2", "mumudemacb-fd490571", ["dev-expert"], {
        dataExtra: {
          sender_title: "木木",
          text: "阶段 1 已通，待发 tools/list schema",
          sg: { author: "mumudemacb", seq: 2, wire_group: "g_shared" },
        },
      }),
      msg("s3", "mumudemacb-fd490571", ["user:mumudemacb"], {
        dataExtra: {
          sender_title: "木木",
          text: "请完成一次本人钉钉授权",
          refs: [{ kind: "task_ref", task_id: "T007", title: "创建海坤智能体" }],
          sg: { author: "mumudemacb", seq: 3, wire_group: "g_shared" },
        },
      }),
    ];
    const collapsed = collapseInternalAgentChatter(events, { enabled: true });
    expect(collapsed).toHaveLength(2);
    expect(collapsed[0].id).toBe("s1");
    const meta = collapsed[1]._chatterGroup!;
    expect(meta.hasSharedGroup).toBe(true);
    expect(meta.events.map((e) => e.id)).toEqual(["s2", "s3"]);

    const sharedNames = new Map([
      ["dev-expert", "开发专家"],
      ["user:mumudemacb", "mumudeMacBook-Air.local"],
    ]);
    // 即使名字表缺失远端 Agent，仍通过 sender_title 兜底展示「木木」而非裸 ID
    expect(formatInternalChatterParticipants(meta, sharedNames)).toBe(
      "木木 → 开发专家、mumudeMacBook-Air.local",
    );
    expect(summarizeInternalChatter(meta)).toBe("T007 · 创建海坤智能体");
  });

  it("tags cross-group agent segments with readable cross-group participant labels", () => {
    const events = [
      msg("c1", "waterbang", ["tibo"], {
        dataExtra: {
          dst_group_id: "g_dispatch",
          dst_group_title: "Dispatch",
          dst_to: ["tibo"],
          text: "!416 已全部修齐",
        },
      }),
      msg("c2", "connect:12D3KooW", ["waterbang"], {
        dataExtra: {
          src_instance_id: "inst-2",
          src_group_id: "g_dispatch",
          src_group_title: "Dispatch",
          connect_message: { sender: { id: "tibo", title: "tibo" } },
          text: "增量二审通过",
        },
      }),
    ];
    const collapsed = collapseInternalAgentChatter(events, { enabled: true });
    expect(collapsed).toHaveLength(1);
    const meta = collapsed[0]._chatterGroup!;
    expect(meta.hasCrossGroup).toBe(true);
    expect(formatInternalChatterParticipants(meta, new Map())).toBe("waterbang ↔ Dispatch · tibo");
  });

  it("collapses contiguous internal segments into single placeholder rows and preserves surrounding user messages", () => {
    const events = [
      msg("e1", "user", ["claude-1"]),
      msg("e2", "claude-1", ["design"]),
      msg("e3", "design", ["claude-1"]),
      msg("e4", "claude-1", ["user"]),
      msg("e5", "testagy", ["claude-1"]),
    ];
    const collapsed = collapseInternalAgentChatter(events, { enabled: true });
    expect(collapsed).toHaveLength(4);
    expect(collapsed[0].id).toBe("e1");
    expect(collapsed[1]._chatterGroup?.groupId).toBe("chatter:e2");
    expect(collapsed[1]._chatterGroup?.events.map((e) => e.id)).toEqual(["e2", "e3"]);
    expect(collapsed[1]._chatterGroup?.senders).toEqual(["claude-1", "design"]);
    expect(collapsed[2].id).toBe("e4");
    expect(collapsed[3]._chatterGroup?.groupId).toBe("chatter:e5");
    expect(collapsed[3]._chatterGroup?.events.map((e) => e.id)).toEqual(["e5"]);
  });

  it("reveals segments that are explicitly expanded or contain a jump/highlight target", () => {
    const events = [
      msg("e1", "user", ["claude-1"]),
      msg("e2", "claude-1", ["design"]),
      msg("e3", "design", ["claude-1"]),
      msg("e4", "claude-1", ["user"]),
    ];

    const expanded = collapseInternalAgentChatter(events, {
      enabled: true,
      expandedGroupIds: new Set(["chatter:e2"]),
    });
    expect(expanded.map((e) => e.id)).toEqual(["e1", "e2", "e3", "e4"]);
    expect(expanded[1]._chatterExpandedHeader).toEqual({
      groupId: "chatter:e2",
      count: 2,
      senders: ["claude-1", "design"],
    });

    const revealedByJump = collapseInternalAgentChatter(events, {
      enabled: true,
      keepVisibleIds: new Set(["e3"]),
    });
    expect(revealedByJump.map((e) => e.id)).toEqual(["e1", "e2", "e3", "e4"]);
    expect(revealedByJump[1]._chatterExpandedHeader?.groupId).toBe("chatter:e2");
  });

  it("counts internal chatter segments and resolves target event ids back to their group id", () => {
    const events = [
      msg("e1", "user", ["claude-1"]),
      msg("e2", "claude-1", ["design"]),
      msg("e3", "design", ["claude-1"]),
      msg("e4", "claude-1", ["user"]),
      msg("e5", "testagy", ["claude-1"]),
    ];
    expect(countInternalAgentChatter(events)).toEqual({ groups: 2, messages: 3 });
    expect(findChatterGroupIdForEvent(events, "e3")).toBe("chatter:e2");
    expect(findChatterGroupIdForEvent(events, "e5")).toBe("chatter:e5");
    expect(findChatterGroupIdForEvent(events, "e1")).toBeNull();
  });

  it("formats sender-to-recipient directions clearly for single, multi-recipient, fan-in, and two-way chatter", () => {
    const names = new Map([
      ["claude-1", "dev"],
      ["agy", "AGY CLI"],
    ]);

    // 单个发件人发给多个收件人（单条或多条）
    expect(
      formatInternalChatterParticipants(
        { senders: ["design"], recipients: ["claude-1", "agy"] },
        names,
      ),
    ).toBe("design → dev、AGY CLI");

    expect(
      formatInternalChatterParticipants(
        { senders: ["design"], recipients: ["claude-1", "agy", "testagy"] },
        names,
      ),
    ).toBe("design → dev、AGY CLI +1");

    // 两人互相来回协作
    expect(
      formatInternalChatterParticipants(
        { senders: ["claude-1", "design"], recipients: ["design", "claude-1"] },
        names,
      ),
    ).toBe("dev ↔ design");

    // 多人发给同一位收件人
    expect(
      formatInternalChatterParticipants(
        { senders: ["design", "agy"], recipients: ["claude-1"] },
        names,
      ),
    ).toBe("design、AGY CLI → dev");

    // 三人及以上多向互发汇总全部参与方
    expect(
      formatInternalChatterParticipants(
        { senders: ["claude-1", "design"], recipients: ["design", "agy"] },
        names,
      ),
    ).toBe("dev、design、AGY CLI");

    // 悬停明细按顺序列出每条收发方向
    expect(
      formatInternalChatterTooltip(
        { events: [msg("e1", "design", ["claude-1", "agy"]), msg("e2", "claude-1", ["design"])] },
        names,
      ),
    ).toBe("design → dev、AGY CLI\ndev → design");
  });

  it("summarizes internal chatter by latest linked task first, then cleaned first-line snippet", () => {
    const taskMap = new Map([["T1210", { id: "T1210", title: "公网链接自动走局域网" } as never]]);

    expect(
      summarizeInternalChatter(
        {
          events: [
            msg("e1", "claude-1", ["testagy"], { dataExtra: { text: "请审核" } }),
            msg("e2", "testagy", ["claude-1"], {
              dataExtra: { text: "复核通过", refs: [{ kind: "task_ref", task_id: "T1210" }] },
            }),
          ],
        },
        taskMap,
      ),
    ).toBe("T1210 · 公网链接自动走局域网");

    expect(
      summarizeInternalChatter({
        events: [
          msg("e1", "claude-1", ["design"], {
            dataExtra: { text: "### **筛选面板** 已完成 `Popover` 对齐\n第二行细节" },
          }),
        ],
      }),
    ).toBe("筛选面板 已完成 Popover 对齐");

    expect(
      summarizeInternalChatter({
        events: [msg("e1", "claude-1", ["design"], { dataExtra: { text: "   \n```ts\n```" } })],
      }),
    ).toBeNull();
  });
});
