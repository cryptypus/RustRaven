import type { KeyboardEvent } from "react";

import { confirmDone, run } from "../stores/notifications";

/** The highlighted text, if `target` is part of it. */
export function selectedText(target: Node): string {
  const selection = window.getSelection();
  if (!selection?.rangeCount || !selection.getRangeAt(0).intersectsNode(target)) return "";
  return selection.toString().trim();
}

/** Whether a key press asks to copy the selected row, not highlighted text. */
export function isCopyRow(event: KeyboardEvent): boolean {
  const { ctrlKey, shiftKey, altKey, key } = event;
  const plain = ctrlKey && !shiftKey && !altKey && key.toLowerCase() === "c";
  return plain && !window.getSelection()?.toString();
}

/** Copies text and says what was copied. */
export function copy(text: string, what: string) {
  run(async () => {
    await navigator.clipboard.writeText(text);
    confirmDone(`Copied ${what}`);
  });
}
