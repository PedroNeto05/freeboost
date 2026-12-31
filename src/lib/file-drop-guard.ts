function block(event: DragEvent) {
  if (event.defaultPrevented || !event.dataTransfer?.types.includes("Files")) return;
  event.preventDefault();
  event.dataTransfer.dropEffect = "none";
}

// With `dragDropEnabled: false` (tauri.conf.json, needed for HTML drop zones) the webview would open a
// file dropped anywhere on the window, leaving the app. Drop zones call preventDefault first.
export function guardFileDrops(target: Window = window): () => void {
  target.addEventListener("dragover", block);
  target.addEventListener("drop", block);
  return () => {
    target.removeEventListener("dragover", block);
    target.removeEventListener("drop", block);
  };
}
