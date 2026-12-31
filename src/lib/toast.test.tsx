import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { act, fireEvent, screen, within } from "@testing-library/react";
import ts from "typescript";
import { expect, it, vi } from "vitest";
import { renderWithProviders } from "@/test/render";
import { toast } from "./toast";

it("routes app notice calls through the toast wrapper", () => {
  const violations = readdirSync("src", { encoding: "utf8", recursive: true })
    .filter((file) => /\.tsx?$/.test(file) && file !== join("lib", "toast.ts"))
    .filter((file) => {
      const source = readFileSync(join("src", file), "utf8");
      if (!source.includes("sonner")) return false;
      const syntax = ts.createSourceFile(file, source, ts.ScriptTarget.Latest);
      return syntax.statements.some((statement) => {
        if (!(ts.isImportDeclaration(statement) || ts.isExportDeclaration(statement))) return false;
        if (!statement.moduleSpecifier || !ts.isStringLiteral(statement.moduleSpecifier)) return false;
        if (statement.moduleSpecifier.text !== "sonner") return false;
        if (!ts.isImportDeclaration(statement)) return true;
        const bindings = statement.importClause?.namedBindings;
        return (
          statement.importClause?.name ||
          !bindings ||
          !ts.isNamedImports(bindings) ||
          bindings.elements.some((element) => (element.propertyName ?? element.name).text === "toast")
        );
      });
    });
  expect(violations).toEqual([]);
});

it("keeps even the oldest persistent notices expanded and dismissible, and deduplicates repeats", async () => {
  renderWithProviders(<div />, { language: "pt-BR" });
  toast.error("Oldest error");
  for (let i = 0; i < 12; i++) toast.warning(`Warning ${i}`);
  toast.error("Oldest error");
  const oldest = (await screen.findByText("Oldest error")).closest("li")!;
  expect(screen.getAllByRole("listitem")).toHaveLength(13);
  for (const notice of screen.getAllByRole("listitem")) {
    expect(notice).toHaveAttribute("data-expanded", "true");
    expect(notice).toHaveAttribute("data-visible", "true");
    expect(within(notice).getByRole("button", { name: "Fechar notificação" })).toBeVisible();
  }
  fireEvent.click(within(oldest).getByRole("button", { name: "Fechar notificação" }));
  expect(oldest).toHaveAttribute("data-removed", "true");
});

it("expires confirmations after ten seconds and leaves important notices until dismissed", async () => {
  vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout", "requestAnimationFrame", "cancelAnimationFrame"] });
  try {
    renderWithProviders(<div />);
    const id = toast.loading("Working", { description: "Old text" });
    const dismissed = toast.loading("Discarded");
    await act(() => vi.advanceTimersByTimeAsync(20));
    expect(
      within(screen.getByText("Working").closest("li")!).getByRole("button", {
        name: "Close notification",
      }),
    ).toBeVisible();

    toast.success("Done", { id });
    toast.dismiss(dismissed);
    toast("Plain confirmation");
    toast.info("Info confirmation");
    toast.success("Tool result", { persistent: true });
    toast.info("Next step", { action: { label: "Check", onClick: () => {} } });
    toast.warning("Warning");
    toast.error("Error");
    await act(() => vi.advanceTimersByTimeAsync(50));
    expect(screen.queryByText("Old text")).not.toBeInTheDocument();
    await act(() => vi.advanceTimersByTimeAsync(9_800));
    for (const text of ["Done", "Plain confirmation", "Info confirmation"])
      expect(screen.getByText(text)).toBeVisible();
    expect(screen.queryByText("Discarded")).not.toBeInTheDocument();
    await act(() => vi.advanceTimersByTimeAsync(600));
    for (const text of ["Done", "Plain confirmation", "Info confirmation"]) {
      expect(screen.queryByText(text)).not.toBeInTheDocument();
    }
    for (const text of ["Tool result", "Next step", "Warning", "Error"]) expect(screen.getByText(text)).toBeVisible();
  } finally {
    vi.useRealTimers();
  }
});
