import { screen, within } from "@testing-library/react";
import { expect, it } from "vitest";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import { Spinner } from "@/components/ui/spinner";
import { renderWithProviders } from "@/test/render";

it("localizes the dialog close button", () => {
  renderWithProviders(
    <Dialog open>
      <DialogContent>
        <DialogTitle>Title</DialogTitle>
        <DialogDescription>Description</DialogDescription>
      </DialogContent>
    </Dialog>,
    { language: "pt-BR" },
  );

  expect(within(screen.getByRole("dialog")).getByRole("button", { name: "Fechar" })).toBeInTheDocument();
});

it("localizes the default spinner label and preserves caller labels", () => {
  renderWithProviders(
    <>
      <Spinner />
      <Spinner aria-label="Revertendo" />
    </>,
    { language: "pt-BR" },
  );

  expect(screen.getByRole("status", { name: "Carregando" })).toBeInTheDocument();
  expect(screen.getByRole("status", { name: "Revertendo" })).toBeInTheDocument();
});
