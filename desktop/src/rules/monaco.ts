import * as monaco from "monaco-editor/editor/editor.api";
// oxlint-disable-next-line import/default -- Vite makes the default export
import EditorWorker from "monaco-editor/editor/editor.worker?worker";
import "monaco-editor/features/find/register";
import "monaco-editor/features/hover/register";
import "monaco-editor/features/folding/register";
import "monaco-editor/features/links/register";
import "monaco-editor/languages/definitions/css/register";
import "monaco-editor/languages/definitions/html/register";
import "monaco-editor/languages/definitions/javascript/register";
import "monaco-editor/languages/definitions/xml/register";
import "monaco-editor/languages/definitions/yaml/register";

self.MonacoEnvironment = { getWorker: () => new EditorWorker() };

// Monaco's own JSON support checks documents and needs another worker. This only colours.
monaco.languages.register({ id: "json" });
monaco.languages.setMonarchTokensProvider("json", {
  tokenizer: {
    root: [
      [/"(?:[^"\\]|\\.)*"(?=\s*:)/, "type"],
      [/"(?:[^"\\]|\\.)*"/, "string"],
      [/-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/, "number"],
      [/\b(?:true|false|null)\b/, "keyword"],
    ],
  },
});
monaco.languages.setLanguageConfiguration("json", {
  brackets: [
    ["{", "}"],
    ["[", "]"],
  ],
});

/** A message as it is transferred: the first line, headers, and then anything. */
monaco.languages.register({ id: "http" });
monaco.languages.setMonarchTokensProvider("http", {
  tokenizer: {
    root: [[/^.*$/, { token: "keyword", next: "@headers" }]],
    headers: [
      [/^$/, { token: "", next: "@body" }],
      [/^[^:]+(?=:)/, "type"],
      [/.+/, "string"],
    ],
    body: [[/.+/, ""]],
  },
});

/** Takes the colours of the current theme. */
export function applyTheme() {
  const style = getComputedStyle(document.documentElement);
  const color = (name: string) => {
    const value = style.getPropertyValue(name).trim();
    // The build shortens colours, but Monaco only accepts the long form.
    return value.length === 4 ? value.replaceAll(/[\da-f]/gi, "$&$&") : value;
  };
  const theme = document.documentElement.dataset.theme ?? "dark";
  const light = theme.endsWith("light");
  const contrast = theme.startsWith("high-contrast");
  monaco.editor.defineTheme("rustraven", {
    base: contrast ? (light ? "hc-light" : "hc-black") : light ? "vs" : "vs-dark",
    inherit: true,
    rules: [
      { token: "comment", foreground: color("--text-secondary").slice(1) },
      { token: "type", foreground: color("--accent").slice(1) },
    ],
    colors: {
      "editor.background": color("--editor"),
      "editor.foreground": color("--text-primary"),
      "editorLineNumber.foreground": color("--text-secondary"),
      "editorCursor.foreground": color("--accent"),
    },
  });
  monaco.editor.setTheme("rustraven");
}

export { monaco };
