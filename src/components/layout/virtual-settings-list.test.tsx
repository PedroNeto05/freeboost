import { fireEvent, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { renderWithProviders } from "@/test/render";
import { PAGE_SCROLL_ATTR, VirtualSettingsList } from "./virtual-settings-list";

const ROW_HEIGHT = 56;
const rows = (count: number) => Array.from({ length: count }, (_, i) => `Row ${i + 1}`);

function List({ items }: { items: readonly string[] }) {
  return (
    <VirtualSettingsList
      items={items}
      getKey={(x) => x}
      renderItem={(x) => <button type="button">{x}</button>}
      estimateSize={ROW_HEIGHT}
      aria-label="Rows"
    />
  );
}

/** Scrolls the page container (what App.tsx scrolls) to `top`: jsdom has no layout, so the offset is set by hand. */
function scrollPage(top: number) {
  const scroller = document.querySelector<HTMLElement>(`[${PAGE_SCROLL_ATTR}]`);
  if (!scroller) throw new Error("render with pageScroll: true");
  Object.defineProperty(scroller, "scrollTop", { configurable: true, value: top });
  fireEvent.scroll(scroller);
}

describe("VirtualSettingsList", () => {
  it("renders a labelled list whose items tell their position in the whole list", () => {
    renderWithProviders(<List items={rows(3)} />, { pageScroll: true });

    const list = screen.getByRole("list", { name: "Rows" });
    const items = within(list).getAllByRole("listitem");
    expect(items).toHaveLength(3);
    expect(items[1]).toHaveAttribute("aria-posinset", "2");
    expect(items[1]).toHaveAttribute("aria-setsize", "3");
    expect(within(items[1]).getByRole("button", { name: "Row 2" })).toBeInTheDocument();
  });

  it("mounts only the rows near the visible area of a long list", () => {
    renderWithProviders(<List items={rows(500)} />, { pageScroll: true });

    const mounted = screen.getAllByRole("listitem");
    expect(mounted.length).toBeGreaterThan(5);
    expect(mounted.length).toBeLessThan(100);
    expect(mounted[0]).toHaveAttribute("aria-setsize", "500");
    expect(screen.getByRole("button", { name: "Row 1" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Row 500" })).not.toBeInTheDocument();
  });

  it("mounts the rows further down when the page scrolls", () => {
    renderWithProviders(<List items={rows(500)} />, { pageScroll: true });

    scrollPage(400 * ROW_HEIGHT);

    expect(screen.getByRole("button", { name: "Row 401" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Row 1" })).not.toBeInTheDocument();
  });

  it("keeps the focused row mounted when the page scrolls away from it", () => {
    renderWithProviders(<List items={rows(500)} />, { pageScroll: true });
    const first = screen.getByRole("button", { name: "Row 1" });
    first.focus();

    scrollPage(400 * ROW_HEIGHT);

    expect(screen.getByRole("button", { name: "Row 401" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Row 1" })).toHaveFocus();
  });

  it("follows the items when the list changes (e.g. a search)", () => {
    const { rerender } = renderWithProviders(<List items={rows(5)} />, { pageScroll: true });
    expect(screen.getAllByRole("listitem")).toHaveLength(5);

    rerender(<List items={["Row 4"]} />);

    const items = screen.getAllByRole("listitem");
    expect(items).toHaveLength(1);
    expect(items[0]).toHaveAttribute("aria-setsize", "1");
    expect(screen.getByRole("button", { name: "Row 4" })).toBeInTheDocument();
  });
});
