import { describe, expect, it } from "vitest";
import {
  BLOCK_BEGIN,
  BLOCK_END,
  CFG_MAX_BYTES,
  CfgError,
  type CfgSetting,
  type CfgValues,
  exportCfg,
  readCfg,
  suggestedCfgName,
} from "./cs2-cfg";

const SETTINGS: CfgSetting[] = [
  { name: "cl_crosshairstyle", type: "choice", default: 7, values: [3, 4, 6, 7] },
  { name: "cl_crosshair_length", type: "number", default: 8, min: 0, max: 30 },
  { name: "cl_crosshairdot", type: "boolean", default: false },
  { name: "viewmodel_offset_x", type: "number", default: 1, min: -2, max: 2.5 },
  { name: "cl_crosshaircolor_r", type: "number", default: 0, min: 0, max: 255, integer: true },
];

const bytes = (text: string) => Uint8Array.from(text, (c) => c.charCodeAt(0));
const utf8Bytes = (input: string) => Uint8Array.from(new TextEncoder().encode(input));
const text = (data: Uint8Array) => String.fromCharCode(...data);
const read = (cfg: string) => readCfg(bytes(cfg), SETTINGS);

/** Imports, changes `changes` on the screen and exports. */
function edit(cfg: string, changes: CfgValues) {
  const file = read(cfg);
  const result = exportCfg(file, SETTINGS, { ...file.values, ...changes });
  return { ...result, text: text(result.bytes) };
}

const code = (run: () => unknown) => {
  try {
    run();
  } catch (error) {
    return (error as CfgError).code;
  }
  return undefined;
};

describe("reading", () => {
  it("understands the CS2 syntax", () => {
    const file = read(
      [
        "\xEF\xBB\xBFCL_CrosshairStyle 4",
        '  cl_crosshair_length\t"2" // comment ; cl_crosshair_length 9',
        "cl_crosshairdot true;viewmodel_offset_x -1.5 ;cl_crosshaircolor_r 10//x",
        '// cl_crosshairstyle "3"',
        'echo "a; cl_crosshairstyle 3 // still inside quotes"',
        '"cl_crosshaircolor_r" "200"',
      ].join("\r\n"),
    );
    expect(file.values).toEqual({
      cl_crosshairstyle: 4,
      cl_crosshair_length: 2,
      cl_crosshairdot: true,
      viewmodel_offset_x: -1.5,
      cl_crosshaircolor_r: 200,
    });
    expect(file.read).toHaveLength(5);
  });

  it("takes the last top-level occurrence and counts the other lines", () => {
    const file = read('cl_crosshair_length 3\nsensitivity 1\n\ncl_crosshair_length "5"\ncl_crosshair_length\n');
    expect(file.values.cl_crosshair_length).toBe(5);
    // The bare name only prints the value in the game.
    expect(file.otherLines).toBe(2);
  });

  it("uses defaults for what the file doesn't set", () => {
    expect(read("").values.cl_crosshairstyle).toBe(7);
    expect(read("").read).toEqual([]);
  });

  it("never reads inside bind or alias, only warns", () => {
    const file = read(
      [
        'bind "h" "cl_crosshair_length 2; toggle cl_crosshairdot"',
        'alias big "cl_crosshair_length 9"',
        'bind "j" "cl_crosshairstyle"',
      ].join("\n"),
    );
    expect(file.read).toEqual([]);
    expect(file.notices).toEqual([
      { kind: "override", name: "cl_crosshair_length", via: "bind" },
      { kind: "override", name: "cl_crosshairdot", via: "bind" },
      { kind: "override", name: "cl_crosshair_length", via: "alias" },
    ]);
  });

  it("warns about an exec that runs after a setting, not before", () => {
    const file = read("exec first\ncl_crosshair_length 2\nexec other.cfg\n");
    expect(file.notices).toEqual([{ kind: "exec", file: "other.cfg", settings: ["cl_crosshair_length"] }]);
  });

  it("reports identical exec notices once without losing warnings for different settings", () => {
    const file = read(
      'cl_crosshair_length "2"\nexec practice.cfg\nexec practice.cfg\ncl_crosshairdot 1\nexec practice.cfg\n',
    );
    const expected = [
      { kind: "exec", file: "practice.cfg", settings: ["cl_crosshair_length"] },
      { kind: "exec", file: "practice.cfg", settings: ["cl_crosshair_length", "cl_crosshairdot"] },
    ];
    expect(file.notices).toEqual(expected);
    expect(exportCfg(file, SETTINGS, file.values).notices).toEqual(expected);
  });

  it("decodes UTF-8 notices and diff text without changing the file bytes", () => {
    const original = utf8Bytes('cl_crosshair_length "padrão"\nexec configuração.cfg\n// café\n');
    const file = readCfg(original, SETTINGS);
    expect(file.notices).toEqual([
      { kind: "invalidValue", name: "cl_crosshair_length", raw: "padrão" },
      { kind: "exec", file: "configuração.cfg", settings: ["cl_crosshair_length"] },
    ]);
    expect(exportCfg(file, SETTINGS, file.values).bytes).toEqual(original);
    const changed = exportCfg(file, SETTINGS, { ...file.values, cl_crosshair_length: 12 });
    expect(changed.changed).toEqual([{ name: "cl_crosshair_length", before: "padrão", after: "12" }]);
    expect(changed.bytes).toEqual(utf8Bytes('cl_crosshair_length "12"\nexec configuração.cfg\n// café\n'));

    const legacy = read('cl_crosshair_length "padr\xe3o"\nexec configura\xe7\xe3o.cfg\n');
    expect(legacy.notices).toEqual(file.notices);
    expect(exportCfg(legacy, SETTINGS, legacy.values).bytes).toEqual(legacy.bytes);
  });

  it("ignores CS:GO names", () => {
    const file = read("cl_crosshairsize 0\ncl_crosshairgap -3\n");
    expect(file.read).toEqual([]);
    expect(file.otherLines).toBe(2);
    expect(edit("cl_crosshairsize 0\n", { cl_crosshair_length: 4 }).text).toContain("cl_crosshairsize 0\n");
  });

  describe("old names", () => {
    const settings: CfgSetting[] = [
      { name: "len", type: "number", default: 8, min: 0, max: 255, integer: true, legacy: "size" },
      { name: "r", type: "number", default: 0, min: 0, max: 255, legacy: "color" },
      { name: "g", type: "number", default: 255, min: 0, max: 255, legacy: "color" },
    ];
    const load = (cfg: string) => readCfg(bytes(cfg), settings);

    it("reports them in one notice, without converting their values", () => {
      const file = load('SIZE 2\ncolor "1"; size 3\n');
      expect(file.notices).toEqual([{ kind: "legacy", names: ["size", "color"] }]);
      expect(file.values).toEqual({ len: 8, r: 0, g: 255 });
    });

    it.each([
      "size 2\nlen 4\ncolor 1\nr 5",
      "len 4\nsize 2\ng 5\ncolor 1",
      "size\ncolor",
      '// size 2\nbind "h" "size 2; color 1"\nalias x "color 1"\necho size 2',
    ])("says nothing for %j", (cfg) => {
      expect(load(cfg).notices).toEqual([]);
    });

    it("still reports when the game rejects the current line", () => {
      expect(load("size 2\nlen 4.5").notices).toContainEqual({ kind: "legacy", names: ["size"] });
    });

    it("keeps the old lines on export and drops the notice once the current name is written", () => {
      const file = load("size 2\ncolor 1\n");
      expect(text(exportCfg(file, settings, file.values).bytes)).toBe("size 2\ncolor 1\n");
      const result = exportCfg(file, settings, { ...file.values, len: 4 });
      expect(text(result.bytes)).toContain("size 2\ncolor 1\n");
      expect(result.notices).toEqual([{ kind: "legacy", names: ["color"] }]);
    });
  });

  it.each(['cl_crosshairstyle "9"', "cl_crosshair_length 99", "cl_crosshair_length abc", "cl_crosshairdot 2"])(
    "keeps and reports a value the screen can't show: %s",
    (line) => {
      const file = read(line);
      expect(file.read).toEqual([]);
      expect(file.notices).toEqual([expect.objectContaining({ kind: "invalidValue" })]);
      expect(text(exportCfg(file, SETTINGS, file.values).bytes)).toBe(line);
    },
  );

  it("refuses a fraction for an integer setting, and replaces it only when the person changes it", () => {
    const cfg = 'cl_crosshaircolor_r "1.5"\n';
    expect(read(cfg).notices).toEqual([
      { kind: "invalidValue", name: "cl_crosshaircolor_r", raw: "1.5", ignored: true },
    ]);
    // The game never ran that line: it stays, and the new value goes in the block.
    expect(edit(cfg, { cl_crosshaircolor_r: 9 }).text).toBe(
      `${cfg}${BLOCK_BEGIN}\ncl_crosshaircolor_r "9"\n${BLOCK_END}\n`,
    );
  });

  it("refuses UTF-16, NUL bytes and files over 1 MiB", () => {
    expect(code(() => read("\xFF\xFEa\0"))).toBe("utf16");
    expect(code(() => read("\xFE\xFF\0a"))).toBe("utf16");
    expect(code(() => read("a\0"))).toBe("binary");
    expect(code(() => readCfg(new Uint8Array(CFG_MAX_BYTES + 1).fill(97), SETTINGS))).toBe("tooLarge");
    expect(code(() => readCfg(new Uint8Array(CFG_MAX_BYTES).fill(97), SETTINGS))).toBeUndefined();
  });
});

describe("writing", () => {
  it("replaces only the value of the last occurrence, keeping name, quotes and comment", () => {
    const cfg = 'cl_crosshair_length 1\r\n  CL_Crosshair_Length\t\t"2"   // tail\r\nsay x';
    const result = edit(cfg, { cl_crosshair_length: 12 });
    expect(result.text).toBe('cl_crosshair_length 1\r\n  CL_Crosshair_Length\t\t"12"   // tail\r\nsay x');
    expect(result.changed).toEqual([{ name: "cl_crosshair_length", before: "2", after: "12" }]);
    expect(result.added).toEqual([]);
  });

  it("keeps the unquoted and true/false styles", () => {
    const cfg = "cl_crosshairdot false; cl_crosshair_length 2;x\n";
    expect(edit(cfg, { cl_crosshairdot: true, cl_crosshair_length: 3 }).text).toBe(
      "cl_crosshairdot true; cl_crosshair_length 3;x\n",
    );
  });

  it("treats a value put back to the imported one as unchanged", () => {
    const result = edit('cl_crosshair_length "2.0"\n', { cl_crosshair_length: 2 });
    expect(result.text).toBe('cl_crosshair_length "2.0"\n');
    expect([...result.changed, ...result.added]).toEqual([]);
  });

  it("adds missing settings in one block and reuses it on the next export", () => {
    const first = edit("sensitivity 1\n", { cl_crosshair_length: 4 });
    expect(first.text).toBe(`sensitivity 1\n${BLOCK_BEGIN}\ncl_crosshair_length "4"\n${BLOCK_END}\n`);
    expect(first.added).toEqual([{ name: "cl_crosshair_length", before: null, after: "4" }]);

    const second = edit(first.text, { cl_crosshair_length: 5, cl_crosshairdot: true });
    expect(second.text).toBe(
      `sensitivity 1\n${BLOCK_BEGIN}\ncl_crosshair_length "5"\ncl_crosshairdot "1"\n${BLOCK_END}\n`,
    );
  });

  it("closes a block whose end line was removed instead of adding another header", () => {
    const result = edit(`${BLOCK_BEGIN}\ncl_crosshair_length "4"\n`, { cl_crosshairdot: true });
    expect(result.text).toBe(`${BLOCK_BEGIN}\ncl_crosshair_length "4"\ncl_crosshairdot "1"\n${BLOCK_END}\n`);
  });

  it("keeps the file's line ending and missing final newline", () => {
    expect(edit("a\r\nb", { cl_crosshairdot: true }).text).toBe(
      `a\r\nb\r\n${BLOCK_BEGIN}\r\ncl_crosshairdot "1"\r\n${BLOCK_END}`,
    );
    expect(edit("a\n", { cl_crosshairdot: true }).text).toBe(`a\n${BLOCK_BEGIN}\ncl_crosshairdot "1"\n${BLOCK_END}\n`);
  });

  // Regression: only the changed settings were written, so the game kept its own values for the rest.
  it("writes every setting of the screen when there is no file", () => {
    const result = exportCfg(null, SETTINGS, { cl_crosshairstyle: 4 });
    expect(text(result.bytes)).toBe(
      [
        BLOCK_BEGIN,
        'cl_crosshairstyle "4"',
        'cl_crosshair_length "8"',
        'cl_crosshairdot "0"',
        'viewmodel_offset_x "1"',
        'cl_crosshaircolor_r "0"',
        BLOCK_END,
        "",
      ].join("\r\n"),
    );
    expect(result.added).toHaveLength(SETTINGS.length);
  });

  it("lists the screen's settings the file doesn't set", () => {
    expect(read("cl_crosshairstyle 9\ncl_crosshair_length 2\n").missing).toEqual([
      "cl_crosshairdot",
      "viewmodel_offset_x",
      "cl_crosshaircolor_r",
    ]);
  });

  // Regression: a typed value within half a slider step of the file's one was treated as unchanged and lost.
  it.each([
    ["1.132763", 1.13],
    ["2", 2.4],
    ["1.5", 1.500001],
  ])("writes a value typed close to the file's %s: %s", (inFile, typed) => {
    const settings: CfgSetting[] = [{ name: "gap", type: "number", default: 0, min: 0, max: 5 }];
    const file = readCfg(bytes(`gap "${inFile}"\n`), settings);
    expect(text(exportCfg(file, settings, { gap: typed }).bytes)).toBe(`gap "${typed}"\n`);
  });

  it("leaves the file's exact text when the value is the imported one", () => {
    const settings: CfgSetting[] = [{ name: "gap", type: "number", default: 0, min: 0, max: 5 }];
    const file = readCfg(bytes('gap "1.132763"\n'), settings);
    const back = exportCfg(file, settings, { gap: 1.132763 });
    expect(text(back.bytes)).toBe('gap "1.132763"\n');
    expect(back.changed).toEqual([]);
  });

  it("warns when an exec follows the block a setting is added to", () => {
    const result = edit(`${BLOCK_BEGIN}\n${BLOCK_END}\nexec other\n`, { cl_crosshairdot: true });
    expect(result.notices).toEqual([{ kind: "exec", file: "other", settings: ["cl_crosshairdot"] }]);
  });

  it("never clamps a bad value from the screen", () => {
    expect(code(() => edit("", { cl_crosshair_length: 99 }))).toBe("invalidValue");
  });

  it("suggests a name that is not the original's", () => {
    expect(suggestedCfgName()).toBe("freeboost.cfg");
    expect(suggestedCfgName("minhacfg.CFG")).toBe("minhacfg-freeboost.cfg");
    expect(suggestedCfgName("minhacfg-freeboost.cfg")).toBe("minhacfg-freeboost-2.cfg");
    expect(suggestedCfgName("minhacfg-freeboost-2.cfg")).toBe("minhacfg-freeboost-3.cfg");
  });

  it("falls back to a usable export suggestion for a CFG name without a stem", () => {
    expect(suggestedCfgName(".CFG")).toBe("freeboost.cfg");
  });
});

// Small seeded generator: the same files on every run.
function random(seed: number) {
  let state = seed;
  const next = (n: number) => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return (state >>> 16) % n;
  };
  const pick = <T>(list: readonly T[]) => list[next(list.length)];
  return { next, pick };
}

describe("any file", () => {
  const CHANGES: CfgValues = {
    cl_crosshairstyle: 3,
    cl_crosshair_length: 11,
    cl_crosshairdot: true,
    viewmodel_offset_x: -0.5,
    cl_crosshaircolor_r: 123,
  };
  const WRITTEN: Record<string, string> = {
    cl_crosshairstyle: "3",
    cl_crosshair_length: "11",
    cl_crosshairdot: "1",
    viewmodel_offset_x: "-0.5",
    cl_crosshaircolor_r: "123",
  };
  // Lines that never set anything at the top level, including every trap.
  const JUNK = [
    "",
    "   ",
    "// cl_crosshairdot 1",
    'bind "h" "cl_crosshair_length 2; cl_crosshairdot 1"',
    'alias x "cl_crosshairstyle 3"',
    'echo "; cl_crosshairdot 1"',
    "unbindall",
    "cl_crosshairsize 2",
    "cl_crosshair_length",
    'name "\xC3\xA7 \x81\xFF // not a comment"',
    "\t sensitivity\t1.0;  volume 0 // ;cl_crosshairdot 1",
    'say "unterminated; cl_crosshairdot 1',
  ];

  it("changes the values that count and not one other byte", () => {
    for (let seed = 1; seed <= 2000; seed++) {
      const { next, pick } = random(seed);
      const bom = next(3) === 0 ? "\xEF\xBB\xBF" : "";
      const eols = next(2) === 0 ? [pick(["\n", "\r\n"])] : ["\n", "\r\n"];
      // [text before the value, value, text after the value, setting set on this line]
      const lines = Array.from({ length: next(25) + 1 }, () => {
        if (next(2) === 0) return { head: pick(JUNK), value: "", tail: "", name: "" };
        const setting = pick(SETTINGS);
        const written = pick([setting.name, setting.name.toUpperCase()]);
        const quote = pick(['"', ""]);
        const value = pick(["4", "0", "1", "2.5", "abc", "99"]);
        return {
          head: pick(["", "  ", "\t", "unbindall; "]) + written + pick([" ", "\t\t"]) + quote,
          value,
          tail: quote + pick(["", " // c", ";", " ; say hi", "   "]),
          name: setting.name,
        };
      });
      const ends = lines.map(() => pick(eols));
      if (next(2) === 0) ends[ends.length - 1] = "";
      const build = (values: string[]) => bom + lines.map((l, i) => l.head + values[i] + l.tail + ends[i]).join("");
      const cfg = build(lines.map((l) => l.value));

      const file = read(cfg);
      expect(text(exportCfg(file, SETTINGS, file.values).bytes), `seed ${seed}`).toBe(cfg);

      const changes = Object.fromEntries(Object.entries(CHANGES).filter(() => next(2) === 0));
      const result = exportCfg(file, SETTINGS, { ...file.values, ...changes });
      const output = text(result.bytes);

      // What the screen really changed, worked out from the generator alone.
      const values = lines.map((l) => l.value);
      const missing: string[] = [];
      for (const [name, value] of Object.entries(changes)) {
        if (file.values[name] === value) continue;
        // Integer and choice settings: the game ignores a line that is not a plain integer.
        const setting = SETTINGS.find((s) => s.name === name)!;
        const integral = setting.type === "choice" || (setting.type === "number" && setting.integer === true);
        const last = lines.map((l) => (integral && !/^[+-]?\d+$/.test(l.value) ? "" : l.name)).lastIndexOf(name);
        if (last < 0) missing.push(`${name} "${WRITTEN[name]}"`);
        else values[last] = WRITTEN[name];
      }
      const replaced = build(values);
      // Everything original first, then only the block (nothing when no setting was missing).
      expect(output.slice(0, replaced.length), `seed ${seed}`).toBe(replaced);
      const added = output
        .slice(replaced.length)
        .split(/\r\n|\n/)
        .filter(Boolean);
      const block = missing.length > 0 ? [...missing, BLOCK_BEGIN, BLOCK_END] : [];
      expect(added.sort(), `seed ${seed}`).toEqual(block.sort());
      const reread = read(output);
      expect(text(exportCfg(reread, SETTINGS, reread.values).bytes), `seed ${seed}`).toBe(output);
    }
  });

  it("round-trips random noise and reads its own output back", () => {
    const words = "bind alias exec // / 0 1 4 true -".split(" ");
    const marks = [" ", " ", " ", "\t", '"', '"', ";", "\xE7", "\x81", "\xFF", "\n", "\n", "\r\n", "\r"];
    const pieces = SETTINGS.map((s) => s.name).concat(words, marks, BLOCK_BEGIN, BLOCK_END);
    for (let seed = 1; seed <= 3000; seed++) {
      const { next, pick } = random(seed);
      let cfg = next(3) === 0 ? "\xEF\xBB\xBF" : "";
      for (let i = next(120); i > 0; i--) cfg += pick(pieces);

      const file = read(cfg);
      expect(text(exportCfg(file, SETTINGS, file.values).bytes), `seed ${seed}`).toBe(cfg);

      const result = exportCfg(file, SETTINGS, { ...file.values, ...CHANGES });
      const reread = read(text(result.bytes));
      for (const { name } of [...result.changed, ...result.added])
        expect(reread.values[name], `seed ${seed} ${name}`).toBe(CHANGES[name]);
    }
  });
});

// Proven in the game's console: an integer convar rejects "4.4" (and "8.0") and keeps the value it had.
describe("lines the game rejects for integer settings", () => {
  const settings: CfgSetting[] = [{ name: "len", type: "number", default: 8, min: 0, max: 255, integer: true }];
  const run = (content: string, len: number) => {
    const file = readCfg(bytes(content), settings);
    return { file, out: text(exportCfg(file, settings, { len }).bytes) };
  };

  it.each(["4.4", "8.0", "4.", "abc"])(
    "does not read %s alone, warns, and adds the new value without touching it",
    (raw) => {
      const content = `len "${raw}"\n`;
      const { file, out } = run(content, 3);
      expect(file.values).toEqual({ len: 8 });
      expect(file.notices).toEqual([{ kind: "invalidValue", name: "len", raw, ignored: true }]);
      expect(out).toBe(`${content}${BLOCK_BEGIN}\nlen "3"\n${BLOCK_END}\n`);
      expect(run(content, 8).out).toBe(content);
    },
  );

  it("reads and rewrites the last valid line when a rejected one follows it", () => {
    const { file, out } = run('len "5"\nlen "4.4"\n', 3);
    expect(file.values).toEqual({ len: 5 });
    expect(out).toBe('len "3"\nlen "4.4"\n');
    expect(readCfg(bytes(out), settings).values).toEqual({ len: 3 });
  });
});
