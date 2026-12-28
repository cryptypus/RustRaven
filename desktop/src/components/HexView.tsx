import { useEffect, useRef } from "react";

const PER_LINE = 16;

interface HexViewProps {
  bytes: number[];
  /** Bytes to point out. */
  marked?: { start: number; length: number } | undefined;
}

/** Bytes as numbers and as characters. */
export function HexView({ bytes, marked }: HexViewProps) {
  const line = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (marked) line.current?.scrollIntoView({ block: "nearest" });
  }, [marked]);
  const markedLine = marked && Math.floor(marked.start / PER_LINE) * PER_LINE;
  const lines = Array.from({ length: Math.ceil(bytes.length / PER_LINE) }, (_, i) => i * PER_LINE);
  const isMarked = (at: number) =>
    marked !== undefined && at >= marked.start && at < marked.start + marked.length;
  const cells = (start: number, text: (byte: number) => string, space: string) =>
    bytes.slice(start, start + PER_LINE).map((byte, index) => (
      // oxlint-disable-next-line react/no-array-index-key -- bytes have no identity but their place
      <span key={index} className={isMarked(start + index) ? "bg-accent text-editor" : ""}>
        {text(byte)}
        {space}
      </span>
    ));
  return (
    <pre className="data leading-5 select-text">
      {lines.map((start) => (
        <div key={start} ref={start === markedLine ? line : undefined} className="flex">
          <span className="w-12 flex-none text-secondary select-none">
            {start.toString(16).padStart(4, "0")}
          </span>
          <span className="w-[49ch] flex-none">
            {cells(start, (byte) => byte.toString(16).padStart(2, "0"), " ")}
          </span>
          <span className="text-secondary">
            {cells(
              start,
              (byte) => (byte > 31 && byte < 127 ? String.fromCharCode(byte) : "."),
              "",
            )}
          </span>
        </div>
      ))}
    </pre>
  );
}
