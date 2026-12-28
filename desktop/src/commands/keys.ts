const NAMED: Record<string, string> = {
  ArrowLeft: "Left",
  ArrowRight: "Right",
  ArrowUp: "Up",
  ArrowDown: "Down",
  Backquote: "`",
  Backslash: "\\",
  BracketLeft: "[",
  BracketRight: "]",
  Comma: ",",
  Equal: "=",
  Minus: "-",
  Period: ".",
  Quote: "'",
  Semicolon: ";",
  Slash: "/",
  Tab: "Tab",
  Enter: "Enter",
  Delete: "Delete",
  Home: "Home",
  End: "End",
  PageUp: "PageUp",
  PageDown: "PageDown",
};

type KeyPress = Pick<KeyboardEvent, "key" | "code" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey">;

/**
 * Names a key press, such as `Ctrl+Shift+P`. Returns `undefined` for presses that cannot
 * be shortcuts: plain typing, lone modifiers and anything with the Windows key.
 */
export function chordOf(event: KeyPress): string | undefined {
  if (event.metaKey) return undefined;
  const key = keyName(event);
  if (!key) return undefined;
  const isFunctionKey = /^F\d+$/.test(key);
  if (!event.ctrlKey && !event.altKey && !isFunctionKey) return undefined;
  const parts = [];
  if (event.ctrlKey) parts.push("Ctrl");
  if (event.altKey) parts.push("Alt");
  if (event.shiftKey) parts.push("Shift");
  return [...parts, key].join("+");
}

function keyName({ key, code }: KeyPress): string | undefined {
  // Letters follow the keyboard layout. Everything else uses the physical key, because
  // Shift changes what a digit or symbol key types.
  if (/^[a-z]$/i.test(key)) return key.toUpperCase();
  if (/^F\d+$/.test(key)) return key;
  if (/^Digit\d$/.test(code)) return code.slice(5);
  if (code !== "") return NAMED[code];
  // On-screen keyboards, remapping tools and remote sessions send no physical key.
  if (key in NAMED) return NAMED[key];
  return /^[!-~]$/.test(key) ? key : undefined;
}
