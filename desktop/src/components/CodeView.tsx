import { useEffect, useRef } from "react";

import { applyTheme, monaco } from "../rules/monaco";

export type Language = "json" | "html" | "xml" | "css" | "javascript" | "http" | "plaintext";

interface CodeViewProps {
  label: string;
  value: string;
  language: Language;
  /** Without it, the text can only be read. */
  onChange?: (value: string) => void;
  lineNumbers?: boolean;
  /** Points out these texts wherever they appear. */
  marked?: string[];
}

/**
 * Text with colours, folding and search (Ctrl+F). Only `value` and `language` can change
 * later, so give it a key where the others do.
 */
export default function CodeView(props: CodeViewProps) {
  const { label, value, language, onChange, lineNumbers = true, marked } = props;
  const marks = JSON.stringify(marked ?? []);
  const container = useRef<HTMLDivElement>(null);
  const editor = useRef<monaco.editor.IStandaloneCodeEditor>(null);
  const changed = useRef(onChange);
  const readOnly = onChange === undefined;
  useEffect(() => {
    changed.current = onChange;
  }, [onChange]);

  useEffect(() => {
    if (!container.current) return;
    applyTheme();
    const created = monaco.editor.create(container.current, {
      readOnly,
      domReadOnly: readOnly,
      automaticLayout: true,
      fontFamily: "JetBrains Mono Variable",
      fontSize: 12,
      lineNumbers: lineNumbers ? "on" : "off",
      lineNumbersMinChars: 3,
      minimap: { enabled: false },
      scrollBeyondLastLine: false,
      renderLineHighlight: readOnly ? "none" : "line",
      wordWrap: "on",
      tabSize: 2,
      ariaLabel: label,
      largeFileOptimizations: true,
    });
    editor.current = created;
    created.onDidChangeModelContent((event) => {
      // Setting the value from outside is not an edit.
      if (!event.isFlush) changed.current?.(created.getValue());
    });
    return () => {
      created.getModel()?.dispose();
      created.dispose();
    };
  }, [label, readOnly, lineNumbers]);

  useEffect(() => {
    const model = editor.current?.getModel();
    if (!model) return;
    if (model.getLanguageId() !== language) monaco.editor.setModelLanguage(model, language);
    if (model.getValue() !== value) model.setValue(value);

    const texts = JSON.parse(marks) as string[];
    if (texts.length === 0) return;
    const collection = editor.current?.createDecorationsCollection(
      texts.flatMap((text) =>
        model.findMatches(text, false, false, true, null, false, 200).map(({ range }) => ({
          range,
          options: {
            inlineClassName: "changed-text",
            overviewRuler: { color: "#00d66b", position: monaco.editor.OverviewRulerLane.Full },
          },
        })),
      ),
    );
    return () => collection?.clear();
  }, [value, language, marks]);

  return <div ref={container} className="h-full min-h-0" />;
}
