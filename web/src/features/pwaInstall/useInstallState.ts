import { useSyncExternalStore } from "react";
import { installVersion, readInstallState, subscribeInstall, type InstallState } from "./install";

/** The install state, re-read whenever the browser offers, installs or switches display mode. */
export function useInstallState(): InstallState {
  useSyncExternalStore(subscribeInstall, installVersion, installVersion);
  return readInstallState();
}
