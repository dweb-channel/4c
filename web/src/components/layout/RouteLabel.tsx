import { useTranslation } from "react-i18next";
import { useRouteState } from "../../services/lan/lanRoute";

/** Which way a page opened from the public address reaches CCCC. Nothing on a local one. */
export function RouteLabel() {
  const { t } = useTranslation("layout");
  const route = useRouteState();
  if (route === "none") return null;
  const lan = route === "lan";
  return (
    <span data-route={route} title={t(lan ? "routeLanHint" : "routePublicHint")}>
      {t(lan ? "routeLan" : "routePublic")}
    </span>
  );
}
