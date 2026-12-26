import "./styles/tokens.css";
import { mount, unmount } from "svelte";

async function mountWorkspace(target: HTMLElement, isCanvas: boolean) {
  target.innerHTML = "";
  if (isCanvas) {
    const [{ default: CanvasApp }] = await Promise.all([
      import("./canvas/CanvasApp.svelte"),
      import("./canvas/styles.css"),
    ]);
    mount(CanvasApp, { target });
  } else {
    const [{ default: SpotlightApp }] = await Promise.all([
      import("./spotlight/SpotlightApp.svelte"),
      import("./spotlight/styles.css"),
    ]);
    mount(SpotlightApp, { target });
  }
}

async function bootstrap() {
  const target = document.getElementById("app");
  if (!target) {
    throw new Error("Missing #app mount point");
  }

  const params = new URLSearchParams(window.location.search);
  const hash = window.location.hash || "";
  const isSetupPreview = params.get("view") === "setup" || hash.startsWith("#setup");
  let isCanvas = params.get("view") === "canvas" || hash.startsWith("#canvas");

  if (isSetupPreview) {
    const [{ default: SetupView }] = await Promise.all([
      import("./onboarding/SetupView.svelte"),
      import("./onboarding/styles.css"),
    ]);
    mount(SetupView, { target });
    return;
  }

  if ("__TAURI_INTERNALS__" in window) {
    try {
      const { getCurrentWebviewWindow } = await import("@tauri-apps/api/webviewWindow");
      if (!isCanvas && getCurrentWebviewWindow().label === "canvas") {
        isCanvas = true;
      }
    } catch {
      // Fallback strictly to URL/hash routing.
    }

    try {
      const { commands } = await import("./bindings");
      const status = await commands.getModelStatus();
      if (status.status === "ok" && !status.data.ready) {
        const [{ default: SetupView }] = await Promise.all([
          import("./onboarding/SetupView.svelte"),
          import("./onboarding/styles.css"),
        ]);
        const app = mount(SetupView, {
          target,
          props: {
            onReady: () => {
              void unmount(app).then(() => mountWorkspace(target, isCanvas));
            },
          },
        });
        return;
      }
    } catch {
      // Continue to workspace if check unavailable.
    }
  }

  await mountWorkspace(target, isCanvas);
}

void bootstrap();
