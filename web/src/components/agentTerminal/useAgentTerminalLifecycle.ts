import { useCallback, useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import type { Actor } from "../../types";
import { useObservabilityStore, useTerminalSignalsStore } from "../../stores";
import { copyTextToClipboard } from "../../utils/copy";
import { getStoppedTerminalOutputText } from "../../utils/stoppedTerminalOutput";
import { fetchTerminalTail } from "../../services/api/diagnostics";
import {
  shouldFetchStoppedTerminalTail,
  shouldReconcileStoppedActorStatus,
} from "../AgentTab.model";
import { useAgentTerminalConnection } from "./useAgentTerminalConnection";
import { attachTerminalTouchScroll } from "./terminalTouchScroll";
import { getTerminalTheme } from "./terminalTheme";
import { fitTerminalViewport, type TerminalSize } from "./terminalViewportSize";

const STOPPED_TAIL_FETCH_DELAY_MS = 350;
const STOPPED_ACTOR_STATUS_REFRESH_MS = 3000;

interface UseAgentTerminalLifecycleParams {
  actor: Actor;
  groupId: string;
  termEpoch: number;
  isVisible: boolean;
  isRunning: boolean;
  isHeadless: boolean;
  isBusy: boolean;
  fallbackTransitioning: boolean;
  canControl: boolean;
  isSmallScreen: boolean;
  workingState: string;
  onStatusChange?: () => void;
}

export function useAgentTerminalLifecycle({
  actor,
  groupId,
  termEpoch,
  isVisible,
  isRunning,
  isHeadless,
  isBusy,
  fallbackTransitioning,
  canControl,
  isSmallScreen,
  workingState,
  onStatusChange,
}: UseAgentTerminalLifecycleParams) {
  const observabilityLoaded = useObservabilityStore((s) => s.loaded);
  const loadObservability = useObservabilityStore((s) => s.load);
  const terminalScrollbackLines = useObservabilityStore((s) => s.terminalScrollbackLines);
  const setTerminalSignal = useTerminalSignalsStore((s) => s.setSignal);
  const clearTerminalSignal = useTerminalSignalsStore((s) => s.clearSignal);

  const termRef = useRef<HTMLDivElement>(null);
  const terminalRef = useRef<Terminal | null>(null);
  // While this window does not write, it shows the PTY at the writer's size.
  const followSizeRef = useRef<TerminalSize | null>(null);
  const fitAddonRef = useRef<FitAddon | null>(null);
  const terminalOptionsSnapshotRef = useRef({
    canControl,
    scrollbackLines: terminalScrollbackLines,
  });
  const [activated, setActivated] = useState(false);
  // Bumped to trigger a fresh WebSocket connection from the reconnect button
  const [reconnectTrigger, setReconnectTrigger] = useState(0);
  const [stoppedTerminalText, setStoppedTerminalText] = useState("");
  const [stoppedTerminalLoading, setStoppedTerminalLoading] = useState(false);
  const pasteStateRef = useRef<{ inFlight: boolean; lastAt: number }>({
    inFlight: false,
    lastAt: 0,
  });
  const canControlRef = useRef(canControl);

  const fitTerminalToContainer = useCallback(
    (fitAddon: FitAddon | null, container: HTMLDivElement | null) =>
      fitTerminalViewport({
        fitAddon,
        container,
        terminal: terminalRef.current,
        followSize: followSizeRef.current,
      }),
    [],
  );

  useEffect(() => {
    canControlRef.current = canControl;
  }, [canControl]);

  // Activate the terminal only after the user has visited this actor tab at least once.
  // The work area retains visited terminals and connections for bounded navigation reuse.
  useEffect(() => {
    if (!isVisible) return;
    const timer = window.setTimeout(() => setActivated(true), 0);
    return () => window.clearTimeout(timer);
  }, [isVisible]);

  useEffect(() => {
    let cancelled = false;
    let loadingTimer: number | null = null;
    const clearTextTimer = window.setTimeout(() => {
      if (!cancelled) setStoppedTerminalText("");
    }, 0);
    if (
      !shouldFetchStoppedTerminalTail({
        activated,
        isRunning,
        isHeadless,
        groupId,
        actorId: actor.id,
        isActorBusy: isBusy || fallbackTransitioning,
      })
    ) {
      loadingTimer = window.setTimeout(() => {
        if (!cancelled) setStoppedTerminalLoading(false);
      }, 0);
      return () => {
        cancelled = true;
        window.clearTimeout(clearTextTimer);
        if (loadingTimer) window.clearTimeout(loadingTimer);
      };
    }

    loadingTimer = window.setTimeout(() => {
      if (!cancelled) setStoppedTerminalLoading(true);
    }, 0);
    const timer = window.setTimeout(() => {
      fetchTerminalTail(groupId, actor.id, 8000, true, true)
        .then((resp) => {
          if (cancelled) return;
          setStoppedTerminalText(
            resp.ok ? getStoppedTerminalOutputText(resp.result.text || "", workingState) : "",
          );
        })
        .catch(() => {
          if (!cancelled) setStoppedTerminalText("");
        })
        .finally(() => {
          if (!cancelled) setStoppedTerminalLoading(false);
        });
    }, STOPPED_TAIL_FETCH_DELAY_MS);

    return () => {
      cancelled = true;
      window.clearTimeout(clearTextTimer);
      if (loadingTimer) window.clearTimeout(loadingTimer);
      window.clearTimeout(timer);
    };
  }, [
    activated,
    actor.id,
    fallbackTransitioning,
    groupId,
    isBusy,
    isHeadless,
    isRunning,
    termEpoch,
    workingState,
  ]);

  useEffect(() => {
    if (!activated || observabilityLoaded) return;
    void loadObservability();
  }, [activated, loadObservability, observabilityLoaded]);

  // A daemon restart can restore an enabled actor after the Web client cached
  // running=false. While that actor is visible, reconcile against the daemon
  // until the authoritative running state arrives; otherwise the terminal
  // never connects and the stale stopped state becomes self-sustaining.
  useEffect(() => {
    if (
      !onStatusChange ||
      !shouldReconcileStoppedActorStatus({
        activated,
        isVisible,
        isRunning,
        isActorEnabled: actor.enabled !== false,
        isActorBusy: isBusy,
      })
    ) {
      return;
    }

    onStatusChange();
    const timer = window.setInterval(onStatusChange, STOPPED_ACTOR_STATUS_REFRESH_MS);
    return () => window.clearInterval(timer);
  }, [activated, actor.enabled, isBusy, isRunning, isVisible, onStatusChange]);

  useEffect(() => {
    terminalOptionsSnapshotRef.current.canControl = canControl;
    if (terminalRef.current) {
      terminalRef.current.options.disableStdin = !canControl || !isVisible;
      terminalRef.current.options.cursorBlink = canControl && isVisible;
    }
  }, [canControl, isVisible]);

  useEffect(() => {
    terminalOptionsSnapshotRef.current.scrollbackLines = terminalScrollbackLines;
    if (terminalRef.current) {
      terminalRef.current.options.scrollback = terminalScrollbackLines;
    }
  }, [terminalScrollbackLines]);

  // Initialize once; live option changes above must not recreate the WebSocket-bound xterm.
  useEffect(() => {
    if (!termRef.current || isHeadless || !isRunning || !activated) return;

    const term = new Terminal({
      cursorBlink: terminalOptionsSnapshotRef.current.canControl,
      // Avoid an extra blinking "outline" cursor when the terminal isn't focused.
      // Some runtimes render their own cursor; xterm's inactive cursor can look like a second cursor.
      cursorInactiveStyle: "none",
      fontSize: 13,
      fontFamily: '"JetBrains Mono", "Fira Code", "SF Mono", Menlo, Monaco, monospace',
      theme: getTerminalTheme(),
      disableStdin: !terminalOptionsSnapshotRef.current.canControl,
      // Bigger scrollback improves history browsing without going "infinite" and hurting perf.
      // Default is 8k lines; the user can override it in Global → Developer settings.
      scrollback: terminalOptionsSnapshotRef.current.scrollbackLines || 8000,
      allowProposedApi: true,
    });

    const fitAddon = new FitAddon();
    term.loadAddon(fitAddon);
    term.open(termRef.current);
    // Ensure focus works consistently across browsers (and prevents the inactive cursor style).
    const onMouseDown = () => term.focus();
    term.element?.addEventListener("mousedown", onMouseDown);

    const copySelection = async (): Promise<boolean> => {
      try {
        const sel = term.getSelection ? term.getSelection() : "";
        if (!sel) return false;
        return await copyTextToClipboard(sel);
      } catch {
        return false;
      }
    };

    // High-ROI copy UX:
    // - If text is selected, Ctrl/Cmd+C copies (instead of sending SIGINT to the runtime)
    // - Right-click copies selection (common web terminal behavior)
    term.attachCustomKeyEventHandler((ev) => {
      const key = (ev.key || "").toLowerCase();
      const isCopy = (ev.ctrlKey || ev.metaKey) && !ev.shiftKey && key === "c";
      const isCopyShift = (ev.ctrlKey || ev.metaKey) && ev.shiftKey && key === "c";
      const isPaste = (ev.ctrlKey || ev.metaKey) && !ev.altKey && key === "v";
      if (isCopy || isCopyShift) {
        if (term.hasSelection?.()) {
          void copySelection();
          return false; // prevent ^C from reaching the runtime
        }
      }
      if (isPaste && canControlRef.current) {
        // xterm.js intentionally doesn't map Ctrl+V to paste by default (to preserve terminal semantics),
        // but for CCCC agents the high-ROI expectation is "Ctrl/Cmd+V pastes text into the PTY".
        const readText = navigator.clipboard?.readText;
        if (typeof readText === "function") {
          // Prevent the browser's default paste behavior (xterm's textarea may also handle paste),
          // otherwise we can end up pasting the same payload multiple times.
          ev.preventDefault();
          ev.stopPropagation();

          const now = Date.now();
          if (pasteStateRef.current.inFlight) return false;
          if (now - pasteStateRef.current.lastAt < 250) return false;
          pasteStateRef.current.inFlight = true;
          pasteStateRef.current.lastAt = now;

          void readText
            .call(navigator.clipboard)
            .then((text: string) => {
              const t = (text || "").toString();
              if (!t) return;
              try {
                term.paste(t);
              } catch {
                // ignore
              }
            })
            .catch(() => {
              // If clipboard read is blocked, fall back to default behavior.
            })
            .finally(() => {
              pasteStateRef.current.inFlight = false;
            });
          return false;
        }
      }
      return true;
    });

    const onContextMenu = (ev: MouseEvent) => {
      if (!term.hasSelection?.()) return;
      ev.preventDefault();
      void copySelection();
    };
    term.element?.addEventListener("contextmenu", onContextMenu);

    terminalRef.current = term;
    fitAddonRef.current = fitAddon;

    // Initial fit: group/actor switches can mount the terminal before the dock
    // has its final dimensions. Retry across a few frames so xterm does not
    // keep a stale tiny geometry until the next manual resize.
    let fitFrame = 0;
    let fitAttempts = 0;
    const scheduleInitialFit = () => {
      fitFrame = requestAnimationFrame(() => {
        fitAttempts += 1;
        const fitted = fitTerminalToContainer(fitAddon, termRef.current);
        if (!fitted && fitAttempts < 8) scheduleInitialFit();
      });
    };
    scheduleInitialFit();

    return () => {
      if (fitFrame) cancelAnimationFrame(fitFrame);
      term.element?.removeEventListener("contextmenu", onContextMenu);
      term.element?.removeEventListener("mousedown", onMouseDown);
      term.dispose();
      terminalRef.current = null;
      fitAddonRef.current = null;
      // A new terminal learns the PTY size again from its own attach.
      followSizeRef.current = null;
    };
  }, [actor.id, groupId, isHeadless, isRunning, activated, fitTerminalToContainer]);

  const fitTerminalBeforeAttach = useCallback(() => {
    fitTerminalToContainer(fitAddonRef.current, termRef.current);
  }, [fitTerminalToContainer]);

  const connection = useAgentTerminalConnection({
    takeoverOnAttach: false,
    activated,
    isVisible,
    isRunning,
    isHeadless,
    groupId,
    actorId: actor.id,
    actorRuntime: actor.runtime,
    canControl,
    termEpoch,
    reconnectTrigger,
    terminalRef,
    fitBeforeAttach: fitTerminalBeforeAttach,
    followSizeRef,
    onStatusChange,
    setTerminalSignal,
    clearTerminalSignal,
    setReconnectTrigger,
  });

  // Follow xterm's lifetime, while reading connection ownership live on each move.
  useEffect(() => {
    const term = terminalRef.current;
    if (!term) return;
    return attachTerminalTouchScroll(term, connection.canSendInput);
  }, [actor.id, groupId, isHeadless, isRunning, activated, connection.canSendInput]);

  // Size xterm's wrapper to the full followed PTY grid only while read-only,
  // clip stale out-of-grid helper textarea coords after shrink/refit,
  // and clear both those styles and any scroll offset when taking control.
  useEffect(() => {
    const termElement = terminalRef.current?.element;
    if (termElement) {
      termElement.style.minWidth = connection.terminalWritable ? "" : "100%";
      termElement.style.width = connection.terminalWritable ? "" : "fit-content";
      // Use `clip` (not `hidden`) so stale out-of-grid helper textarea coords do not inflate
      // termRef's scroll size, without making `.xterm` a scroll container that traps wheel chaining.
      termElement.style.overflow = connection.terminalWritable ? "" : "clip";
    }
    if (connection.terminalWritable && termRef.current) {
      termRef.current.scrollLeft = 0;
      termRef.current.scrollTop = 0;
    }
  }, [actor.id, groupId, isHeadless, isRunning, activated, connection.terminalWritable]);

  // Fit terminal on visibility change and resize (with debounce to reduce jitter)
  useEffect(() => {
    if (!isVisible || !fitAddonRef.current) return;

    let resizeTimeout: ReturnType<typeof setTimeout> | null = null;
    const fit = () => {
      fitTerminalToContainer(fitAddonRef.current, termRef.current);
    };
    const debouncedFit = () => {
      if (resizeTimeout) clearTimeout(resizeTimeout);
      resizeTimeout = setTimeout(fit, 100);
    };

    // Fit when becoming visible. Multiple frames cover group switches where the
    // inspector is visible before its flex container has settled.
    const initialTimers = [
      window.setTimeout(fit, 0),
      window.setTimeout(fit, 50),
      window.setTimeout(fit, 160),
    ];

    window.addEventListener("resize", debouncedFit);
    const container = termRef.current;
    let ro: ResizeObserver | null = null;
    if (container) {
      ro = new ResizeObserver(() => debouncedFit());
      ro.observe(container);
    }

    return () => {
      window.removeEventListener("resize", debouncedFit);
      if (ro) ro.disconnect();
      if (resizeTimeout) clearTimeout(resizeTimeout);
      for (const timer of initialTimers) window.clearTimeout(timer);
    };
  }, [activated, actor.id, fitTerminalToContainer, groupId, isHeadless, isRunning, isVisible]);

  // A jump can focus the pane before its PTY is ready. Hand focus to the PTY
  // once it connects only if that pane still has focus.
  useEffect(() => {
    if (!canControl || !isVisible || !connection.terminalReady || !connection.terminalWritable) {
      return;
    }
    if (isSmallScreen) return;
    const term = terminalRef.current;
    if (!term) return;
    const pane = termRef.current?.closest("[data-runtime-actor-id]");
    if (pane && document.activeElement === pane) {
      try {
        term.focus();
      } catch {
        // ignore
      }
    }
  }, [canControl, isVisible, isSmallScreen, connection.terminalReady, connection.terminalWritable]);

  return {
    termRef,
    stoppedTerminalOutputText: getStoppedTerminalOutputText(stoppedTerminalText, workingState),
    stoppedTerminalLoading,
    ...connection,
  };
}
