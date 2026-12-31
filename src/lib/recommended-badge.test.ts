import { expect, it } from "vitest";
import { badgeVariants } from "@/components/ui/badge";

// The owner asked for "Recommended" as a solid green seal with black text, not as small green text.
it("draws Recommended with the badge variant of its own tokens", () => {
  expect(badgeVariants({ variant: "recommended" }).split(" ")).toEqual(
    expect.arrayContaining(["h-5.5", "bg-recommended", "text-recommended-foreground", "font-medium", "text-xs"]),
  );
  const row = Object.values(
    import.meta.glob<string>("/src/components/tweak-row.tsx", { query: "?raw", import: "default", eager: true }),
  )[0];
  expect(row).toContain('<Badge variant="recommended">{t("row.recommended")}</Badge>');
});
