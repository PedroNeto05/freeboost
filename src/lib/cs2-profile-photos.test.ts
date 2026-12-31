import { readdirSync } from "node:fs";
import { expect, it } from "vitest";
import { cs2ProfilePhoto } from "./cs2-profile-photos";

it("bundles a photo for every CS2 profile and has no WebM assets", () => {
  for (const id of ["balanced", "performance", "competitive", "skins"]) {
    expect(cs2ProfilePhoto(id)).toBeTruthy();
  }

  const assets = readdirSync("src/assets/cs2-profiles", { encoding: "utf8", recursive: true });
  expect(assets.filter((name) => /\.webm$/i.test(name))).toEqual([]);
});
