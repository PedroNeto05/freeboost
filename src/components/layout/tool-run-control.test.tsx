import { act, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useToolRuns } from "@/stores/tool-runs";
import { renderWithProviders } from "@/test/render";
import { ToolRunControl } from "./tool-run-control";

it.each([
  ["en", "Completed at 4:35 PM", "in 12 min 23 s"],
  ["pt-BR", "Concluído às 16:35", "em 12 min 23 s"],
] as const)("keeps the entire duration in a separate wrapping unit (%s)", (language, label, duration) => {
  const now = new Date();
  now.setHours(16, 35, 0, 0);
  useToolRuns.getState().record("repair-system", { endedAt: now.getTime(), outcome: "finished", durationMs: 743_000 });
  renderWithProviders(
    <ToolRunControl id="repair-system">
      <button>Run</button>
    </ToolRunControl>,
    { language },
  );

  const time = screen.getByText(label);
  const elapsed = screen.getByText(duration);
  expect(time.parentElement).toHaveClass("flex-wrap");
  expect(time.nextElementSibling).toBe(elapsed);
  expect(elapsed).toHaveClass("whitespace-nowrap");
});

it("adds the date when an open page crosses local midnight", async () => {
  vi.useFakeTimers();
  try {
    const endedAt = new Date(2026, 11, 30, 23, 59, 59);
    vi.setSystemTime(endedAt);
    useToolRuns.getState().record("flush-dns", { endedAt: endedAt.getTime(), outcome: "finished", durationMs: 100 });
    renderWithProviders(
      <ToolRunControl id="flush-dns">
        <button>Execute</button>
      </ToolRunControl>,
      {
        language: "pt-BR",
      },
    );
    expect(screen.getByText("Concluído às 23:59")).toBeVisible();
    await act(() => vi.advanceTimersByTimeAsync(1_000));
    expect(screen.getByText("Concluído em 30/12/2026 às 23:59")).toBeVisible();
  } finally {
    vi.useRealTimers();
  }
});
