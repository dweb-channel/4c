import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  SettingsCard,
  SettingsNotice,
  SettingsRow,
} from "../../components/modals/settings/SettingsKit";
import { Button } from "../../components/ui/button";
import { Input } from "../../components/ui/input";
import { deleteChet, renameChet, type FurtherChet } from "../../services/api/chets";
import { useChetsStore } from "../../stores/useChetsStore";
import { CHET_NAME_MAX, chetManageErrorText } from "./chetErrors";

/** The name and folder of a Chet the user added. */
export function ChetIdentitySettings({
  chet,
  onBusyChange,
}: {
  chet: FurtherChet;
  /** Holds the dialog open while the host answers. */
  onBusyChange: (busy: boolean) => void;
}) {
  const { t } = useTranslation(["modals", "common"]);
  const nameId = useId();
  const refresh = useChetsStore((state) => state.refresh);
  const [name, setName] = useState(chet.name);
  // A rename made elsewhere replaces the name shown, but not one being typed.
  const [saved, setSaved] = useState(chet.name);
  if (saved !== chet.name) {
    setSaved(chet.name);
    if (name === saved) setName(chet.name);
  }
  const [busy, setBusyState] = useState(false);
  const setBusy = (next: boolean) => {
    setBusyState(next);
    onBusyChange(next);
  };
  const [error, setError] = useState("");
  const changed = Boolean(name.trim()) && name.trim() !== chet.name;
  const rename = async () => {
    if (busy || !changed) return;
    setBusy(true);
    setError("");
    const response = await renameChet(chet.id, name.trim());
    if (response.ok) {
      setName(response.result.chet.name);
      await refresh();
    } else setError(chetManageErrorText(t, response.error));
    setBusy(false);
  };
  return (
    <SettingsCard>
      <SettingsRow label={t("modals:chet.manage.name")} htmlFor={nameId}>
        <form
          className="flex w-full max-w-sm items-center gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            void rename();
          }}
        >
          <Input
            id={nameId}
            className="min-w-0 flex-1"
            value={name}
            maxLength={CHET_NAME_MAX}
            autoComplete="off"
            disabled={busy}
            onChange={(event) => {
              setName(event.target.value);
              setError("");
            }}
          />
          {changed ? (
            <Button type="submit" variant="secondary" disabled={busy}>
              {t("modals:chet.manage.rename")}
            </Button>
          ) : null}
        </form>
      </SettingsRow>
      <SettingsRow label={t("modals:chet.manage.folder")}>
        <span className="min-w-0 select-text break-all text-xs text-[var(--color-text-secondary)]">
          {chet.folder}
        </span>
      </SettingsRow>
      {error ? (
        <SettingsNotice tone="error" className="my-3">
          {error}
        </SettingsNotice>
      ) : null}
    </SettingsCard>
  );
}

/** Takes a Chet the user added off the list, last in its settings. */
export function ChetDeleteSettings({
  chet,
  onBusyChange,
  onDeleted,
}: {
  chet: FurtherChet;
  onBusyChange: (busy: boolean) => void;
  onDeleted: () => void;
}) {
  const { t } = useTranslation(["modals", "common"]);
  const refresh = useChetsStore((state) => state.refresh);
  const [busy, setBusyState] = useState(false);
  const setBusy = (next: boolean) => {
    setBusyState(next);
    onBusyChange(next);
  };
  const [error, setError] = useState("");
  const remove = async () => {
    if (busy) return;
    if (
      !window.confirm(
        t("modals:chet.manage.deleteConfirm", { name: chet.name, folder: chet.folder }),
      )
    )
      return;
    setBusy(true);
    setError("");
    const response = await deleteChet(chet.id);
    if (response.ok || response.error.code === "chet_not_found") {
      onBusyChange(false);
      onDeleted();
      await refresh();
      return;
    }
    setError(chetManageErrorText(t, response.error));
    setBusy(false);
  };
  return (
    <SettingsCard>
      <SettingsRow label={t("modals:chet.manage.delete")} help={t("modals:chet.manage.deleteHint")}>
        <Button
          type="button"
          variant="destructive"
          disabled={busy}
          onClick={() => void remove()}
          data-chet-delete
        >
          {busy ? t("modals:chet.manage.deleting") : t("common:delete")}
        </Button>
      </SettingsRow>
      {error ? (
        <SettingsNotice tone="error" className="my-3">
          {error}
        </SettingsNotice>
      ) : null}
    </SettingsCard>
  );
}
