const whole = new Intl.NumberFormat("en");
const oneDecimal = new Intl.NumberFormat("en", { maximumFractionDigits: 1 });
const dateTime = new Intl.DateTimeFormat("en-CA", {
  dateStyle: "short",
  timeStyle: "medium",
  hourCycle: "h23",
});

const date = new Intl.DateTimeFormat("en-CA", { dateStyle: "short" });
const time = new Intl.DateTimeFormat("en-CA", { timeStyle: "medium", hourCycle: "h23" });

export function formatCount(count: number): string {
  return whole.format(count);
}

export function formatBytes(bytes: number): string {
  const units = ["bytes", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${oneDecimal.format(value)} ${units[unit]}`;
}

/** Formats a backend timestamp (UTC microseconds) in the local time zone. */
export function formatTimestamp(micros: number): string {
  return dateTime.format(micros / 1000).replace(",", "");
}

export function formatTime(micros: number): string {
  return time.format(micros / 1000);
}

/** The time for today, otherwise the date. */
export function formatStarted(micros: number, now = new Date()): string {
  const today = new Date(micros / 1000).toDateString() === now.toDateString();
  return today ? formatTime(micros) : date.format(micros / 1000);
}

export function formatRate(bytesPerSecond: number): string {
  return `${formatBytes(Math.round(bytesPerSecond))}/s`;
}

/** Network speeds count in thousands of bits. */
export function formatLinkSpeed(bitsPerSecond: number): string {
  if (bitsPerSecond >= 1e9) return `${oneDecimal.format(bitsPerSecond / 1e9)} Gbps`;
  return `${oneDecimal.format(bitsPerSecond / 1e6)} Mbps`;
}

export function formatDuration(seconds: number): string {
  const minutes = Math.floor(seconds / 60);
  const parts: [number, string][] = [
    [Math.floor(minutes / 1440), "d"],
    [Math.floor(minutes / 60) % 24, "h"],
    [minutes % 60, "min"],
  ];
  const first = parts.findIndex(([value]) => value > 0);
  if (first === -1) return "less than a minute";
  return parts
    .slice(first, first + 2)
    .map(([value, unit]) => `${value} ${unit}`)
    .join(" ");
}

/** Starts a message with a capital, unless its first word is a name such as `pid:`. */
export function sentence(message: string): string {
  return /^[a-z]+(\s|$)/.test(message)
    ? message.charAt(0).toUpperCase() + message.slice(1)
    : message;
}
