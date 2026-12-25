import { describe, expect, it } from "vite-plus/test";

import {
  buildToLabel,
  buildVisibleReadStatusEntries,
  computeObligationSummary,
  getSenderDisplayName,
} from "../../src/components/messageBubble/model";
import { memberDisplayNames } from "../../src/utils/memberDisplayNames";

function typedFixture<T>(value: unknown): T {
  return value as unknown as T;
}

describe("messageBubble model", () => {
  it("uses destination recipients for remote records and each local recipient display name", () => {
    expect(
      buildToLabel({
        hasDestination: true,
        dstGroupId: "g-2",
        dstTo: ["@foreman", "alice"],
        groupLabelById: { "g-2": "第二组" },
        recipients: ["ignored"],
        displayNameMap: new Map([["alice", "Local Alice"]]),
        destinationNames: new Map([["alice", "Alice"]]),
        userLabel: "You",
      }),
    ).toBe("@foreman, Alice");

    expect(
      buildToLabel({
        hasDestination: false,
        dstGroupId: "",
        dstTo: [],
        groupLabelById: {},
        recipients: ["alice", "bob"],
        displayNameMap: new Map([
          ["alice", "Alice"],
          ["bob", "Bob"],
        ]),
      }),
    ).toBe("Alice, Bob");
  });

  it("keeps only actors present in read status", () => {
    expect(
      buildVisibleReadStatusEntries(
        typedFixture<Parameters<typeof buildVisibleReadStatusEntries>[0]>([
          { id: "a-1" },
          { id: "a-2" },
          { id: "a-3" },
        ]),
        typedFixture<Parameters<typeof buildVisibleReadStatusEntries>[1]>({
          "a-1": true,
          "a-3": false,
        }),
      ),
    ).toEqual([
      ["a-1", true],
      ["a-3", false],
    ]);
  });

  it("counts requested replies without inventing cancellation or unrequested obligations", () => {
    expect(
      computeObligationSummary(
        typedFixture<Parameters<typeof computeObligationSummary>[0]>({
          hideDirectUserObligationSummary: false,
          obligationStatus: {
            alice: { reply_requested: true, replied: true, cancelled: false },
            bob: { reply_requested: true, replied: false, cancelled: false },
          },
        }),
      ),
    ).toEqual({ replied: 1, cancelled: 0, total: 2 });

    expect(
      computeObligationSummary(
        typedFixture<Parameters<typeof computeObligationSummary>[0]>({
          hideDirectUserObligationSummary: false,
          obligationStatus: { alice: { reply_requested: false, replied: true, cancelled: false } },
        }),
      ),
    ).toBeNull();
  });

  it("shows plain sender names without ID prefixes or suffixes while preserving historical sender_title snapshots", () => {
    const dev = typedFixture<Parameters<typeof getSenderDisplayName>[0]["senderActor"]>({
      id: "dev",
    });
    const claudeDev = typedFixture<Parameters<typeof getSenderDisplayName>[0]["senderActor"]>({
      id: "claude-1",
      title: "dev",
    });
    const displayNameMap = memberDisplayNames([
      { id: "dev" },
      { id: "claude-1", title: "dev" },
      { id: "remote-1", title: "代码审阅" },
    ]);

    expect(displayNameMap.get("dev")).toBe("dev");
    expect(displayNameMap.get("claude-1")).toBe("dev");

    // 同名成员（id="dev" 与 id="claude-1", title="dev"）都不携带 ID 前后缀。
    expect(getSenderDisplayName({ senderId: "dev", senderActor: dev, displayNameMap })).toBe("dev");
    expect(
      getSenderDisplayName({
        senderId: "claude-1",
        senderActor: claudeDev,
        senderTitle: "dev",
        displayNameMap,
      }),
    ).toBe("dev");

    // 历史消息保留发送时的 sender_title 快照，后续改名不改写历史。
    expect(
      getSenderDisplayName({
        senderId: "claude-1",
        senderActor: claudeDev,
        senderTitle: "旧名称",
        displayNameMap,
      }),
    ).toBe("旧名称");

    // 远端成员无本地 actor 与快照时，从 displayNameMap 获取纯净名称。
    expect(getSenderDisplayName({ senderId: "remote-1", senderActor: null, displayNameMap })).toBe(
      "代码审阅",
    );
  });
});
