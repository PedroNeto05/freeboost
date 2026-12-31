import { screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { cs2ProfilePhoto } from "@/lib/cs2-profile-photos";
import { cs2Profile } from "@/test/fixtures";
import { renderWithProviders } from "@/test/render";
import { ProfileCard } from "./cs2-profile-card";

vi.mock("@/lib/cs2-profile-photos", () => import("@/test/cs2-profile-photos"));

beforeEach(() => {
  vi.mocked(cs2ProfilePhoto).mockReturnValue("photo.webp");
});

function renderCard() {
  const onSelect = vi.fn<() => void>();
  const { user } = renderWithProviders(<ProfileCard profile={cs2Profile()} selected={false} onSelect={onSelect} />);
  const card = screen.getByRole("button");
  return { user, onSelect, card };
}

describe("ProfileCard", () => {
  it("selects on click", async () => {
    const { user, card, onSelect } = renderCard();

    await user.click(card);

    expect(onSelect).toHaveBeenCalledTimes(1);
  });

  it("renders the photo without a video element", async () => {
    const { user, card, onSelect } = renderCard();

    expect(card.querySelector("video")).toBeNull();
    await user.hover(card);
    await user.tab();

    expect(card).toHaveFocus();
    expect(onSelect).not.toHaveBeenCalled();
    expect(within(card).getByRole("img")).toHaveAttribute("src", "photo.webp");
    expect(card.querySelector("video")).toBeNull();
  });
});
