import { describe, expect, it } from "vitest";
import config from "../../src-tauri/tauri.conf.json";
import { guardFileDrops } from "./file-drop-guard";

function drag(type: string, types: string[], prevented = false) {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(event, "dataTransfer", { value: { types, dropEffect: "copy" } });
  if (prevented) event.preventDefault();
  document.body.dispatchEvent(event);
  return event as DragEvent;
}

describe("guardFileDrops", () => {
  it("keeps a file dropped outside a drop zone from opening in the window", () => {
    const stop = guardFileDrops();
    expect(drag("drop", ["Files"]).defaultPrevented).toBe(true);
    expect(drag("dragover", ["Files"]).dataTransfer?.dropEffect).toBe("none");
    // A drop zone that already took it, and dragged text, are left alone.
    expect(drag("dragover", ["Files"], true).dataTransfer?.dropEffect).toBe("copy");
    expect(drag("drop", ["text/plain"]).defaultPrevented).toBe(false);
    stop();
    expect(drag("drop", ["Files"]).defaultPrevented).toBe(false);
  });

  it("has the webview's own file drop turned on for the HTML drop zone", () => {
    expect(config.app.windows[0].dragDropEnabled).toBe(false);
  });
});
