import { useEffect } from "react";
import { getAuthHeaders, onAuthChange } from "../api/base";
import { leaveLanRoute, startLanRoute } from "./lanRoute";

/** Only a signed-in page asks for the direct route, and a change of who that is ends it. */
export function useLanRoute(signedIn: boolean) {
  useEffect(() => {
    if (!signedIn) return;
    const stop = startLanRoute(getAuthHeaders);
    const unsubscribe = onAuthChange(leaveLanRoute);
    return () => {
      unsubscribe();
      stop();
    };
  }, [signedIn]);
}
