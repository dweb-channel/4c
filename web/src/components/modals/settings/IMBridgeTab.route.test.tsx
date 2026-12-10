// @vitest-environment happy-dom
import { act, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { IMBridgeTab } from "./IMBridgeTab";
import * as api from "../../../services/api";

vi.mock("react-i18next", () => {
  const t = (key: string, fallback?: string | Record<string, unknown>) => {
    let value =
      typeof fallback === "string"
        ? fallback
        : typeof fallback?.defaultValue === "string"
          ? fallback.defaultValue
          : key;
    if (fallback && typeof fallback === "object") {
      for (const [name, replacement] of Object.entries(fallback)) {
        if (name === "defaultValue") continue;
        value = value.split(`{{${name}}}`).join(String(replacement));
      }
    }
    return value;
  };
  return {
    Trans: ({ children }: { children?: unknown }) => children,
    useTranslation: () => ({ t }),
  };
});

vi.mock("../../../services/api", async (importOriginal) => {
  const original = await importOriginal<typeof import("../../../services/api")>();
  return {
    ...original,
    fetchIMAuthorized: vi.fn(),
    fetchIMPending: vi.fn(),
    setIMRoute: vi.fn(),
    revokeIMChat: vi.fn(),
    setIMVerbose: vi.fn(),
    setIMPaused: vi.fn(),
    setIMChatManagement: vi.fn(),
  };
});

const chats: api.IMAuthorizedChat[] = [
  {
    platform: "dingtalk",
    chat_id: "dm-1",
    thread_id: 0,
    verbose: false,
    authorized_at: 1,
    chat_type: "direct",
    route: "group",
    owner_user_id: "staff-1",
    owner_name: "Alice",
  },
  {
    platform: "dingtalk",
    chat_id: "grp-1",
    thread_id: 0,
    verbose: false,
    authorized_at: 1,
    chat_type: "group",
    route: "group",
  },
];

function props(): ComponentProps<typeof IMBridgeTab> {
  return {
    isDark: false,
    groupId: "group-a",
    imStatus: {
      group_id: "group-a",
      enabled: true,
      configured: true,
      platform: "dingtalk",
      running: true,
      subscribers: 2,
    },
    imPlatform: "dingtalk",
    onPlatformChange: vi.fn(),
    imBotTokenEnv: "",
    setImBotTokenEnv: vi.fn(),
    imAppTokenEnv: "",
    setImAppTokenEnv: vi.fn(),
    imMattermostUrl: "",
    setImMattermostUrl: vi.fn(),
    imFeishuDomain: "",
    setImFeishuDomain: vi.fn(),
    imFeishuAppId: "",
    setImFeishuAppId: vi.fn(),
    imFeishuAppSecret: "",
    setImFeishuAppSecret: vi.fn(),
    imDingtalkAppKey: "key",
    setImDingtalkAppKey: vi.fn(),
    imDingtalkAppSecret: "secret",
    setImDingtalkAppSecret: vi.fn(),
    imDingtalkRobotCode: "bot",
    setImDingtalkRobotCode: vi.fn(),
    imWecomBotId: "",
    setImWecomBotId: vi.fn(),
    imWecomSecret: "",
    setImWecomSecret: vi.fn(),
    imWeixinAccountId: "",
    setImWeixinAccountId: vi.fn(),
    imSecretSaved: () => true,
    weixinLoginStatus: null,
    onStartWeixinLogin: vi.fn(),
    onVerifyWeixin: vi.fn(),
    onLogoutWeixin: vi.fn(),
    imBusy: false,
    onSaveConfig: vi.fn(),
    onRemoveConfig: vi.fn(),
    onStartBridge: vi.fn(),
    onStopBridge: vi.fn(),
  };
}

describe("IMBridgeTab direct chat routing to Chet", () => {
  let container: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;

  beforeEach(async () => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    vi.mocked(api.fetchIMAuthorized).mockResolvedValue({ ok: true, result: { authorized: chats } });
    vi.mocked(api.fetchIMPending).mockResolvedValue({ ok: true, result: { pending: [] } });
    container = document.createElement("div");
    document.body.append(container);
    root = createRoot(container);
    await act(async () => {
      root.render(<IMBridgeTab {...props()} />);
    });
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    container.remove();
    vi.clearAllMocks();
  });

  it("shows route selector only for direct chats, hides verbose and displays owner info when routed to Chet", async () => {
    const dmRow = container.querySelector<HTMLElement>('[data-im-authorized-chat="dm-1"]')!;
    const groupRow = container.querySelector<HTMLElement>('[data-im-authorized-chat="grp-1"]')!;

    expect(dmRow.querySelector('[data-im-chat-type="direct"]')).toBeTruthy();
    expect(groupRow.querySelector('[data-im-chat-type="group"]')).toBeTruthy();
    expect(dmRow.querySelector('button[aria-label="Route for this direct chat"]')).toBeTruthy();
    expect(groupRow.querySelector('button[aria-label="Route for this direct chat"]')).toBeNull();

    // Switch direct chat route to Chet
    vi.mocked(api.setIMRoute).mockResolvedValue({ ok: true, result: { route: "chet" } });
    const routeButton = dmRow.querySelector<HTMLButtonElement>(
      'button[aria-label="Route for this direct chat"]',
    )!;
    await act(async () => routeButton.click());
    const chetOption = Array.from(document.querySelectorAll<HTMLElement>('[role="option"]')).find(
      (node) => node.textContent?.includes("Chet"),
    );
    expect(chetOption).toBeTruthy();
    await act(async () => chetOption!.click());

    expect(api.setIMRoute).toHaveBeenCalledWith("group-a", "dm-1", "chet", 0);
    expect(dmRow.dataset.imChatRoute).toBe("chet");
    expect(dmRow.querySelector("[data-im-chat-owner]")).toBeTruthy();
    expect(dmRow.querySelector('button[aria-label="Messages forwarded to this chat"]')).toBeNull();
    expect(dmRow.querySelector("[data-im-chet-route-info]")?.textContent).toContain(
      "Connected as Alice",
    );
    expect(dmRow.querySelector("[data-im-chet-route-info]")?.textContent).toContain("/send @actor");
  });

  it("surfaces route_requires_direct_chat error clearly when backend rejects routing", async () => {
    vi.mocked(api.setIMRoute).mockResolvedValue({
      ok: false,
      error: { code: "route_requires_direct_chat", message: "direct chat required" },
    });
    const dmRow = container.querySelector<HTMLElement>('[data-im-authorized-chat="dm-1"]')!;
    const routeButton = dmRow.querySelector<HTMLButtonElement>(
      'button[aria-label="Route for this direct chat"]',
    )!;
    await act(async () => routeButton.click());
    const chetOption = Array.from(document.querySelectorAll<HTMLElement>('[role="option"]')).find(
      (node) => node.textContent?.includes("Chet"),
    );
    await act(async () => chetOption!.click());

    expect(container.textContent).toContain("Only direct chats can be routed to Chet");
  });

  it("auto-scrolls once to authorized chats when focusTarget targets authorized section", async () => {
    const section = container.querySelector<HTMLElement>("[data-im-authorized-section]")!;
    const scrollIntoView = vi.fn();
    section.scrollIntoView = scrollIntoView;

    await act(async () => {
      root.render(<IMBridgeTab {...props()} focusTarget={{ section: "authorized", nonce: 42 }} />);
    });
    expect(scrollIntoView).toHaveBeenCalledTimes(1);

    // Re-rendering with the same nonce must not scroll again.
    await act(async () => {
      root.render(<IMBridgeTab {...props()} focusTarget={{ section: "authorized", nonce: 42 }} />);
    });
    expect(scrollIntoView).toHaveBeenCalledTimes(1);
  });

  it("keeps full chat_id in tooltip and distinguishes paused state on Chet-routed chats", async () => {
    const longId = "cid8i7kzzIBUt9VT9PW0zttxb3EE/yZllJHbgaRNXspcJQ=";
    vi.mocked(api.fetchIMAuthorized).mockResolvedValue({
      ok: true,
      result: {
        authorized: [
          {
            chat_id: longId,
            thread_id: 0,
            platform: "dingtalk",
            authorized_at: 1710000000,
            chat_type: "direct",
            route: "chet",
            paused: true,
            owner_user_id: "staff-1",
            owner_name: "Alice",
          },
        ],
      },
    });
    await act(async () => {
      root.render(<IMBridgeTab {...props()} groupId="group-b" />);
    });
    const copyBtn = container.querySelector<HTMLButtonElement>("[data-im-chat-id-copy]")!;
    expect(copyBtn.textContent).toBe("cid8i7…pcJQ=");
    expect(copyBtn.title).toContain(longId);
    const routeInfo = container.querySelector<HTMLElement>("[data-im-chet-route-info]")!;
    expect(routeInfo.dataset.imChetStatus).toBe("paused");
    expect(routeInfo.textContent).toContain("Paused");
  });
});
