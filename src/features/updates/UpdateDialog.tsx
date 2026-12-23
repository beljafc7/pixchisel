import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { createUpdateController, type UpdateService, type UpdateState } from "./controller";
import "./updates.css";

const service: UpdateService = {
  check: (automatic) => invoke<string | null>("check_for_updates", { automatic }),
  install(version, onProgress) {
    const progress = new Channel<number>();
    progress.onmessage = onProgress;
    return invoke<void>("install_update", { version, progress });
  },
};

export function useUpdates(busy: boolean) {
  const [state, setState] = useState<UpdateState>({ phase: "idle" });
  const [controller] = useState(() => createUpdateController(service, setState));

  useEffect(() => {
    if (!isTauri()) return;
    const subscription = listen("check-for-updates", () => void controller.check(false));
    // Rust persists the 24-hour limit across launches and sleep.
    const startup = window.setTimeout(() => void controller.check(true), 1200);
    const hourly = window.setInterval(() => void controller.check(true), 60 * 60 * 1000);
    return () => {
      window.clearTimeout(startup);
      window.clearInterval(hourly);
      void subscription.then((unlisten) => unlisten());
    };
  }, [controller]);

  // A background check must never cover the Cancel button during a batch.
  const visible = state.phase !== "idle" && !(state.phase === "available" && state.automatic && busy);
  return {
    visible,
    dialog: visible && <UpdateDialog state={state} busy={busy} onDismiss={controller.dismiss}
      onInstall={() => void controller.install(busy)} onRetry={() => void controller.check(false)} />,
  };
}

interface Props {
  state: UpdateState;
  busy: boolean;
  onDismiss: () => void;
  onInstall: () => void;
  onRetry: () => void;
}

export function UpdateDialog({ state, busy, onDismiss, onInstall, onRetry }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const element = dialog.current!;
    element.showModal();
    return () => element.close();
  }, []);
  const installing = state.phase === "installing";
  const available = state.phase === "available";
  const titles = {
    idle: "",
    checking: "Checking for updates…",
    current: "PixChisel is up to date",
    unavailable: "Couldn’t check for updates",
    failed: "Update unsuccessful",
    unbundled: "Updates require an installed app",
    available: "Update available",
    installing: "Updating PixChisel",
  };
  return (
    <dialog className="update-dialog" ref={dialog} aria-labelledby="update-title"
      onCancel={(event) => { event.preventDefault(); onDismiss(); }}>
      <p className="section-label">Software update</p>
      <h2 id="update-title" aria-live="polite">{titles[state.phase]}</h2>
      {state.phase === "checking" && <progress aria-label="Checking for updates" />}
      {state.phase === "current" && <p>You have the latest version of PixChisel.</p>}
      {state.phase === "unbundled" && <p>Open the installed release of PixChisel to check for updates.</p>}
      {state.phase === "unavailable" && <p>Check your internet connection or try again later. Image processing still works offline.</p>}
      {state.phase === "failed" && <p>PixChisel couldn’t download, verify, or install the update. Check your connection and make sure the app is installed in a writable location.</p>}
      {available && <p>PixChisel {state.version} is ready. The app will download and verify the update, then restart. Restarting clears the current queue.</p>}
      {available && busy && <p role="status">Wait for image processing to finish before updating.</p>}
      {installing && <>
        <progress aria-label="Update download" value={state.percent || undefined} max={100} />
        <p role="status">{state.percent === 100 ? "Verifying and installing…" : state.percent ? "Downloading… " + state.percent + "%" : "Downloading…"}</p>
      </>}
      {!installing && <div className="update-dialog__actions">
        <button type="button" className="secondary-button" onClick={onDismiss}>{available ? "Remind Me Later" : "Close"}</button>
        {available && <button type="button" className="primary-button" disabled={busy} onClick={onInstall}>Update and Restart</button>}
        {(state.phase === "unavailable" || state.phase === "failed") &&
          <button type="button" className="primary-button" onClick={onRetry}>Try Again</button>}
      </div>}
    </dialog>
  );
}
