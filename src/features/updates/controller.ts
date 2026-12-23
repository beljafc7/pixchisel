export type UpdateState =
  | { phase: "idle" | "checking" | "current" | "unavailable" | "failed" | "unbundled" }
  | { phase: "available"; version: string; automatic: boolean }
  | { phase: "installing"; percent: number };

export interface UpdateService {
  check: (automatic: boolean) => Promise<string | null>;
  install: (version: string, progress: (percent: number) => void) => Promise<void>;
}

export function createUpdateController(service: UpdateService, render: (state: UpdateState) => void) {
  let state: UpdateState = { phase: "idle" };
  let request = 0;
  function show(next: UpdateState) {
    state = next;
    render(next);
  }

  async function check(automatic: boolean) {
    if (state.phase === "installing" || state.phase === "checking") return;
    if (automatic && state.phase !== "idle") return;
    const id = ++request;
    if (!automatic) show({ phase: "checking" });
    try {
      const version = await service.check(automatic);
      if (id !== request) return;
      if (version) show({ phase: "available", version, automatic });
      else if (!automatic) show({ phase: "current" });
    } catch (error) {
      if (id === request && !automatic) {
        show({ phase: error === "unbundled" ? "unbundled" : "unavailable" });
      }
    }
  }

  function dismiss() {
    if (state.phase === "installing") return;
    request++;
    show({ phase: "idle" });
  }

  async function install(busy: boolean) {
    if (busy || state.phase !== "available") return;
    const { version } = state;
    show({ phase: "installing", percent: 0 });
    try {
      await service.install(version, (percent) => {
        if (state.phase === "installing") show({ phase: "installing", percent });
      });
    } catch {
      show({ phase: "failed" });
    }
  }

  return { check, dismiss, install };
}
