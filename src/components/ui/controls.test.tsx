import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { buttonVariants } from "./button";
import { Checkbox } from "./checkbox";
import { Input } from "./input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./select";
import { Slider } from "./slider";
import { Switch } from "./switch";
import { Tabs, TabsList } from "./tabs";
import { toggleVariants } from "./toggle";

// The owner found the controls too thin. jsdom does not measure, so the sizes are checked by class.
const slot = (name: string) => document.querySelector(`[data-slot=${name}]`);

describe("control sizes", () => {
  it("keeps fields and selects 40px tall (36px for small selects and list items)", () => {
    render(
      <>
        <Input />
        <Select open value="a">
          <SelectTrigger>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="a">A</SelectItem>
          </SelectContent>
        </Select>
      </>,
    );
    expect(slot("input")).toHaveClass("h-10", "px-3");
    expect(slot("select-trigger")).toHaveClass("data-[size=default]:h-10", "data-[size=sm]:h-9", "pl-3");
    expect(slot("select-item")).toHaveClass("min-h-9");
    expect(toggleVariants()).toContain("h-10");
  });

  // Regression: a first round thickened fields and selects and left every button thin.
  it("keeps every button size, the default matching the 40px fields", () => {
    const heights = {
      default: "h-10",
      xs: "h-8",
      sm: "h-9",
      lg: "h-11",
      icon: "size-10",
      "icon-xs": "size-8",
      "icon-sm": "size-9",
      "icon-lg": "size-11",
    } as const;
    for (const variant of ["default", "outline", "secondary", "ghost", "destructive", "link"] as const) {
      for (const [size, height] of Object.entries(heights)) {
        const classes = buttonVariants({ variant, size: size as keyof typeof heights }).split(" ");
        expect(classes, `${variant} ${size}`).toContain(height);
      }
    }
    expect(buttonVariants({ size: "sm" })).toContain("text-sm");
  });

  it("keeps tabs and toggles as thick as the buttons", () => {
    render(
      <Tabs value="a">
        <TabsList />
      </Tabs>,
    );
    expect(slot("tabs-list")).toHaveClass("group-data-horizontal/tabs:h-11");
    expect(toggleVariants({ size: "sm" })).toContain("h-9");
    expect(toggleVariants({ size: "lg" })).toContain("h-11");
  });

  it("keeps the larger slider, switch and checkbox", () => {
    render(
      <>
        <Slider value={[1]} />
        <Switch />
        <Checkbox />
      </>,
    );
    expect(slot("slider-track")).toHaveClass("data-horizontal:h-2");
    expect(slot("slider-thumb")).toHaveClass("size-5");
    expect(slot("switch")).toHaveClass("data-[size=default]:h-6", "data-[size=default]:w-11", "px-0.5");
    expect(slot("switch-thumb")).toHaveClass(
      "group-data-[size=default]/switch:size-4.5",
      "group-data-[size=default]/switch:data-checked:translate-x-5",
    );
    expect(slot("checkbox")).toHaveClass("size-5");
  });

  // Regression: collapsible headers with small, cramped text, each one drawn its own way.
  it("draws every collapsible header the same way", () => {
    const sources = import.meta.glob<string>(["/src/**/*.tsx", "!/src/components/ui/**", "!/src/**/*.test.tsx"], {
      query: "?raw",
      import: "default",
      eager: true,
    });
    const own = Object.keys(sources).filter((file) => sources[file].includes("<CollapsibleTrigger"));
    // The shared header; the "How to" button at the end of a hardware row; the benchmark round row, a table line
    // with columns; the scan group row with its checkbox.
    expect(own.map((file) => file.split("/").pop()).sort()).toEqual([
      "check-row.tsx",
      "collapsible-header.tsx",
      "cs2-full-bench.tsx",
      "deepscan-group-card.tsx",
    ]);
    const header = sources["/src/components/layout/collapsible-header.tsx"];
    expect(header).toContain("min-h-12");
    expect(header).toContain("text-[15px]");
    expect(header).toContain('className="size-5');
  });

  it("lets no screen shrink a control with its own measures", () => {
    const sources = import.meta.glob<string>(["/src/**/*.tsx", "!/src/components/ui/**", "!/src/**/*.test.tsx"], {
      query: "?raw",
      import: "default",
      eager: true,
    });
    // Each opening tag, up to where it closes.
    const tag = /<(?:Input|SelectTrigger|Slider|Switch|Checkbox)\b[\s\S]*?(?:\/>|\n\s*>|">)/g;
    const local = /size="sm"|className=[^\n]*(?:(?<![\w-])(?:h|size)-[\d.[]|data-\[slot=slider)/;
    const tags = Object.entries(sources).flatMap(([file, code]) =>
      [...code.matchAll(tag)].map(([found]) => ({ file, found })),
    );

    expect(tags.length).toBeGreaterThan(10);
    expect(tags.filter(({ found }) => local.test(found))).toEqual([]);

    // Buttons, tabs and toggles: no local height (except taller ones for card-like buttons) and no xs buttons.
    const buttons = /<(?:Button|TabsList|TabsTrigger|ToggleGroupItem|ToggleGroup)\b[\s\S]*?(?:\/>|\n\s*>|">|}>)/g;
    const shorter = /size="(?:xs|icon-xs)"|(?<![\w-])(?:h|size)-(?:\[|[1-8](?:\.5)?(?![\d./])|9(?![\d./]))/;
    const buttonTags = Object.entries(sources).flatMap(([file, code]) =>
      [...code.matchAll(buttons)].map(([found]) => ({ file, found })),
    );
    expect(buttonTags.length).toBeGreaterThan(40);
    expect(
      buttonTags.filter(
        // The info button beside a name is the one place where only the smallest fits.
        ({ file, found }) => shorter.test(found.replace(/\[&[^\s"]*/g, "")) && !(file.endsWith("info-popover.tsx") && found.includes('"icon-xs"')),
      ),
    ).toEqual([]);
  });
});
