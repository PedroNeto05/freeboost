import { expect, it } from "vitest";
import { SECTIONS } from "@/components/games/cs2-setup-sections";
import { GROUPS, type Group } from "@/previa/config";

it.each(Object.keys(GROUPS) as Group[])("puts every %s setting in exactly one section", (group) => {
  for (const tier of ["main", "more"] as const) {
    const keys = SECTIONS[group][tier].flatMap((section) => section.keys);
    expect(keys.sort()).toEqual([...GROUPS[group][tier]].sort());
  }
});
