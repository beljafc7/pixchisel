import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { createUpdateController, type UpdateState } from "./controller";
import { UpdateDialog } from "./UpdateDialog";

function setup(check = vi.fn(async (_automatic: boolean): Promise<string | null> => "1.0.1")) {
  const render = vi.fn<(state: UpdateState) => void>();
  const install = vi.fn(async (_version: string, progress: (percent: number) => void) => {
    progress(30);
    progress(100);
  });
  return { controller: createUpdateController({ check, install }, render), render, check, install };
}

describe("software updates", () => {
  it("keeps daily checks silent offline or when no update is available", async () => {
    const { controller, check, render } = setup();
    check.mockResolvedValueOnce(null).mockRejectedValueOnce("offline");
    await controller.check(true);
    await controller.check(true);
    expect(render).not.toHaveBeenCalled();
    expect(check).toHaveBeenCalledWith(true);
  });

  it("reports the outcome of manual checks and allows retry", async () => {
    const { controller, check, render } = setup();
    check.mockRejectedValueOnce("offline").mockResolvedValueOnce(null);
    await controller.check(false);
    expect(render).toHaveBeenLastCalledWith({ phase: "unavailable" });
    await controller.check(false);
    expect(render).toHaveBeenLastCalledWith({ phase: "current" });
    expect(check).toHaveBeenCalledWith(false);
  });

  it("defers installation until a click and blocks busy or repeated requests", async () => {
    const { controller, install, render } = setup();
    await controller.check(true);
    expect(render).toHaveBeenLastCalledWith({ phase: "available", version: "1.0.1", automatic: true });
    await controller.install(true);
    expect(install).not.toHaveBeenCalled();
    await Promise.all([controller.install(false), controller.install(false)]);
    expect(install).toHaveBeenCalledExactlyOnceWith("1.0.1", expect.any(Function));
    expect(render).toHaveBeenCalledWith({ phase: "installing", percent: 30 });
    controller.dismiss();
    expect(render).toHaveBeenLastCalledWith({ phase: "installing", percent: 100 });
  });

  it("discards late responses and respects Remind Me Later", async () => {
    const { controller, install, render } = setup();
    const request = controller.check(false);
    controller.dismiss();
    await request;
    expect(render).toHaveBeenLastCalledWith({ phase: "idle" });
    await controller.check(true);
    controller.dismiss();
    await controller.install(false);
    expect(install).not.toHaveBeenCalled();
  });

  it("requires another check after a failed installation", async () => {
    const { controller, install, render } = setup();
    install.mockRejectedValueOnce("installFailed");
    await controller.check(false);
    await controller.install(false);
    await controller.install(false);
    expect(install).toHaveBeenCalledTimes(1);
    expect(render).toHaveBeenLastCalledWith({ phase: "failed" });
    await controller.check(false);
    expect(render).toHaveBeenLastCalledWith({ phase: "available", version: "1.0.1", automatic: false });
  });

  it("labels the one-click action and disables it during processing", () => {
    const props = { onDismiss: vi.fn(), onInstall: vi.fn(), onRetry: vi.fn() };
    const state = { phase: "available", version: "1.0.1", automatic: false } as const;
    const markup = renderToStaticMarkup(<UpdateDialog {...props} state={state} busy />);
    expect(markup).toContain("PixChisel 1.0.1");
    expect(markup).toContain("Remind Me Later");
    expect(markup).toContain('disabled="">Update and Restart');
    expect(markup).toContain("Wait for image processing");
  });
});
