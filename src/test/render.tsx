// Renders a component or a screen the way the app does (src/main.tsx + src/App.tsx). Guide: docs/testing.md.
import type { InferDataFromTag } from "@tanstack/react-query";
import { QueryClientProvider } from "@tanstack/react-query";
import { render, type RenderOptions, type RenderResult } from "@testing-library/react";
import userEvent, { type UserEvent } from "@testing-library/user-event";
import type { ReactElement, ReactNode } from "react";
import { vi } from "vitest";
import { PAGE_SCROLL_ATTR } from "@/components/layout/virtual-settings-list";
import { SidebarProvider } from "@/components/ui/sidebar";
import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import i18n, { type Language } from "@/lib/i18n";
import { queries, queryClient } from "@/lib/queries";
import { useSettings } from "@/stores/settings";

/** Both interface languages: screen tests run in each (`describe.each(TEST_LANGUAGES)`). */
export const TEST_LANGUAGES = ["en", "pt-BR"] as const satisfies readonly Language[];

export type QueryName = keyof typeof queries;
/** Data type of each query in `queries` (src/lib/queries.ts), e.g. `QueryData<"tweaks">` = `TweakInfo[]`. */
export type QueryData<K extends QueryName> = InferDataFromTag<unknown, (typeof queries)[K]["queryKey"]>;
export type QuerySeed = { [K in QueryName]?: QueryData<K> };

export interface RenderWithProvidersOptions extends Omit<RenderOptions, "wrapper" | "queries"> {
  /** Interface language for this render (default "en"). Run screen tests in both: `TEST_LANGUAGES`. */
  language?: Language;
  /**
   * Data already in the cache before the first render, like the boot prefetch (`prefetchAll`) leaves it:
   * the screen renders with it right away, no loading state. Queries left out are fetched through the
   * mocked commands (mockTauri), and stay pending/error if the test does that on purpose.
   */
  queryData?: QuerySeed;
  /** Wraps in `SidebarProvider` (components that call `useSidebar`, e.g. LanguageMenu, AppSidebar). */
  sidebar?: boolean;
  /**
   * Wraps in the page scroll container of App.tsx (`data-page-scroll`) and gives it a size, needed by
   * VirtualSettingsList (TanStack Virtual): jsdom has no layout, so without this a virtual list renders 0 rows.
   * With it, the rows that fit in `PAGE_VIEWPORT` at `estimateSize` (plus overscan) are mounted: about 30 rows
   * of 56 px. Keep fixture lists short, or filter/search to reach a row further down.
   */
  pageScroll?: boolean;
}

/** Size of the fake page viewport used by `pageScroll` (about the app window). */
export const PAGE_VIEWPORT = { width: 920, height: 800 };

/**
 * Height every mounted row of a virtual list reports with `pageScroll` (TanStack Virtual measures the rows'
 * `offsetHeight`). Without it jsdom says 0, the measured rows collapse and a long list mounts almost every row.
 */
export const VIRTUAL_ROW_HEIGHT = 56;

/**
 * jsdom reports 0 for every element size: give the page scroll container a real `clientHeight`/`clientWidth`
 * (what TanStack Virtual and VirtualSettingsList read) and the virtual rows inside it (`data-index`) a real
 * `offsetHeight`. The spies are undone after the test (`restoreMocks`).
 */
function stubPageViewport(): void {
  for (const [prop, size] of [
    ["clientHeight", PAGE_VIEWPORT.height],
    ["clientWidth", PAGE_VIEWPORT.width],
  ] as const) {
    const actual = Object.getOwnPropertyDescriptor(Element.prototype, prop)?.get;
    vi.spyOn(Element.prototype, prop, "get").mockImplementation(function (this: Element) {
      return this.hasAttribute(PAGE_SCROLL_ATTR) ? size : (actual?.call(this) ?? 0);
    });
  }
  const offsetHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetHeight")?.get;
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(function (this: HTMLElement) {
    const isVirtualRow = this.hasAttribute("data-index") && this.closest(`[${PAGE_SCROLL_ATTR}]`) !== null;
    return isVirtualRow ? VIRTUAL_ROW_HEIGHT : (offsetHeight?.call(this) ?? 0);
  });
}

export interface RenderWithProvidersResult extends RenderResult {
  /** `userEvent.setup()` for this render: prefer it to fireEvent (real clicks, typing, keyboard). */
  user: UserEvent;
}

/** Puts the interface in `language` (i18next, settings store and `<html lang>`) without calling the backend. */
export function setTestLanguage(language: Language): void {
  useSettings.setState({ language });
  // Resources are bundled and init is synchronous (src/lib/i18n.ts): the language changes right away.
  void i18n.changeLanguage(language);
  document.documentElement.lang = language;
  if (i18n.language !== language) throw new Error(`i18n did not switch to "${language}" synchronously`);
}

/** Fills the shared query cache (the app's own `queryClient`, cleared after each test by src/test/setup.ts). */
export function seedQueries(data: QuerySeed): void {
  for (const [name, value] of Object.entries(data)) {
    queryClient.setQueryData(queries[name as QueryName].queryKey, value as never);
  }
}

/**
 * `render` from Testing Library with the app's providers: TanStack Query (the app's `queryClient`, so
 * `invalidate()`/`setLanguage()` reach the rendered screen), TooltipProvider, the sonner Toaster (toasts show
 * up in the DOM) and, on request, SidebarProvider and the page scroll container.
 */
export function renderWithProviders(
  ui: ReactElement,
  { language = "en", queryData, sidebar = false, pageScroll = false, ...options }: RenderWithProvidersOptions = {},
): RenderWithProvidersResult {
  setTestLanguage(language);
  if (queryData) seedQueries(queryData);
  if (pageScroll) stubPageViewport();

  function Wrapper({ children }: { children: ReactNode }) {
    let content = children;
    if (pageScroll) content = <div {...{ [PAGE_SCROLL_ATTR]: "" }}>{content}</div>;
    if (sidebar) content = <SidebarProvider>{content}</SidebarProvider>;
    return (
      <QueryClientProvider client={queryClient}>
        <TooltipProvider delayDuration={0}>
          {content}
          <Toaster />
        </TooltipProvider>
      </QueryClientProvider>
    );
  }

  const user = userEvent.setup();
  const result: RenderResult = render(ui, { ...options, wrapper: Wrapper });
  return { user, ...result };
}
