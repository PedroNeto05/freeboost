// Runs before every test file (vite.config.ts > test.setupFiles). Guide: docs/testing.md.
//
// Each test starts from a clean app: fake Tauri backend with only the boot defaults, empty query cache,
// every Zustand store in its initial state, empty localStorage and the interface in English.
import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { toast } from "@/lib/toast";
import { afterEach, beforeAll, beforeEach, vi } from "vitest";
import i18n from "@/lib/i18n";
import { queryClient } from "@/lib/queries";
import { setTestLanguage } from "./render";
import { installTauriMocks, resetTauriMocks } from "./tauri";
import { resetAllStores } from "./zustand";

vi.mock("zustand", async () => (await import("./zustand")).zustandWithReset());

// ---- What jsdom lacks and the UI uses (Radix/shadcn, sonner, useIsMobile, TanStack Virtual) ----
if (!window.matchMedia) {
  window.matchMedia = (query: string): MediaQueryList => ({
    matches: false,
    media: query,
    onchange: null,
    addEventListener: () => {},
    removeEventListener: () => {},
    addListener: () => {},
    removeListener: () => {},
    dispatchEvent: () => false,
  });
}
window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
// Radix Select / DropdownMenu use pointer capture and scrollIntoView, which jsdom does not implement.
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.setPointerCapture ??= () => {};
Element.prototype.releasePointerCapture ??= () => {};
Element.prototype.scrollIntoView ??= () => {};

// A `t()` key that exists in no language renders the raw key on screen (dynamic keys such as
// t(`safety.${key}.title`) escape the type check): any test that hits one fails. Test-only setting.
const missingKeys = new Set<string>();
i18n.options.saveMissing = true;
i18n.on("missingKey", (_lngs: readonly string[], ns: string, key: string) => missingKeys.add(`${ns}:${key}`));

beforeAll(() => {
  // Production retries once (src/lib/queries.ts); in tests an error must show up on the first failure.
  const defaults = queryClient.getDefaultOptions();
  queryClient.setDefaultOptions({
    ...defaults,
    queries: { ...defaults.queries, retry: false },
    mutations: { ...defaults.mutations, retry: false },
  });
});

beforeEach(() => {
  installTauriMocks();
  missingKeys.clear();
});

afterEach(async () => {
  cleanup();
  // sonner keeps toasts in a global store and replays the active ones to every new <Toaster />.
  toast.dismiss();
  queryClient.clear();
  resetAllStores();
  localStorage.clear();
  setTestLanguage("en");
  const unmocked = resetTauriMocks();
  if (unmocked.length > 0) {
    throw new Error(
      `The test called Tauri commands it did not mock: ${unmocked.join(", ")}. ` +
        "Mock them with mockTauri({...}) from @/test/tauri (docs/testing.md).",
    );
  }
  if (missingKeys.size > 0) {
    throw new Error(`Missing translation keys (add them to src/locales/en and pt-BR): ${[...missingKeys].join(", ")}`);
  }
});
